//! Red-team self test (docs/image-threat-scan.md §11): each test plays an attacker who hides a fake,
//! harmless payload in an image the way real malware does. The payloads only contain marker text
//! ("PIXELFORGE-TEST ..."): nothing here can run. The scanner must flag every one and pass clean images.
use image::{DynamicImage, ImageBuffer, ImageFormat, Rgb};
use image_converter::security::{self, quarantine, Options, Verdict};
use std::{io::Cursor, path::{Path, PathBuf}, sync::Arc, time::{SystemTime, UNIX_EPOCH}};

const MARK: &str = "PIXELFORGE-TEST harmless fake payload";

fn workdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pf-sec-{tag}-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn encoded(fmt: ImageFormat) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(ImageBuffer::from_fn(64, 48, |x, y| Rgb([x as u8 * 4, y as u8 * 5, 120])));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, fmt).unwrap();
    out.into_inner()
}

/// Inserts a PNG chunk (with a correct CRC) just before IEND.
fn png_with_chunk(ty: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let png = encoded(ImageFormat::Png);
    let iend = png.len() - 12;
    let mut chunk = (data.len() as u32).to_be_bytes().to_vec();
    chunk.extend_from_slice(ty);
    chunk.extend_from_slice(data);
    chunk.extend_from_slice(&crc32fast::hash(&chunk[4..]).to_be_bytes());
    [&png[..iend], &chunk, &png[iend..]].concat()
}

/// A real (stored, uncompressed) ZIP holding one text file, as a dropper would append.
fn tiny_zip() -> Vec<u8> {
    let (name, body) = (b"readme.txt".as_slice(), MARK.as_bytes());
    let crc = crc32fast::hash(body).to_le_bytes();
    let n = (body.len() as u32).to_le_bytes();
    let mut z = [b"PK\x03\x04".as_slice(), &[20, 0, 0, 0, 0, 0, 0, 0, 0, 0], &crc, &n, &n, &(name.len() as u16).to_le_bytes(), &[0, 0], name, body].concat();
    let cd_at = (z.len() as u32).to_le_bytes();
    let cd = [b"PK\x01\x02".as_slice(), &[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0], &crc, &n, &n, &(name.len() as u16).to_le_bytes(), &[0; 12], &[0, 0, 0, 0], name].concat();
    let cd_len = (cd.len() as u32).to_le_bytes();
    z.extend_from_slice(&cd);
    z.extend_from_slice(&[b"PK\x05\x06".as_slice(), &[0, 0, 0, 0, 1, 0, 1, 0], &cd_len, &cd_at, &[0, 0]].concat());
    z
}

fn scan_bytes(dir: &Path, name: &str, bytes: &[u8]) -> security::ScanReport {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    security::scan(&p, &Options::default())
}

fn assert_verdict(r: &security::ScanReport, want: Verdict, reason: &str) {
    let why: Vec<String> = r.findings.iter().map(|f| format!("{} [{}] ({})", f.en, f.score, f.detail)).collect();
    assert_eq!(r.verdict, want, "findings: {why:#?}");
    if !reason.is_empty() { assert!(why.iter().any(|w| w.contains(reason)), "expected '{reason}' in {why:#?}"); }
}

#[test]
fn clean_images_pass() {
    let d = workdir("clean");
    for (fmt, name) in [(ImageFormat::Jpeg, "a.jpg"), (ImageFormat::Png, "a.png"), (ImageFormat::Gif, "a.gif"), (ImageFormat::Bmp, "a.bmp"),
        (ImageFormat::Tiff, "a.tiff"), (ImageFormat::Qoi, "a.qoi"), (ImageFormat::Ico, "a.ico"), (ImageFormat::Tga, "a.tga")] {
        let r = scan_bytes(&d, name, &encoded(fmt));
        assert_verdict(&r, Verdict::Clean, "");
        assert!(r.findings.is_empty(), "{name}: {:?}", r.findings);
    }
    // Phones append extra JPEGs (MPF previews) after the main image: still clean.
    let jpg = encoded(ImageFormat::Jpeg);
    assert_verdict(&scan_bytes(&d, "mpf.jpg", &[jpg.clone(), jpg].concat()), Verdict::Clean, "");
}

#[test]
fn polyglot_jpeg_with_zip_is_caught() {
    let d = workdir("zip");
    let r = scan_bytes(&d, "holiday.jpg", &[encoded(ImageFormat::Jpeg), tiny_zip()].concat());
    assert_verdict(&r, Verdict::Malicious, "polyglot");
}

#[test]
fn gifar_style_php_after_gif_header_is_caught() {
    // Classic upload-filter bypass: a GIF header followed by a PHP web shell.
    let d = workdir("gifphp");
    let r = scan_bytes(&d, "avatar.gif", format!("GIF89a;<?php echo '{MARK}'; ?>").as_bytes());
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn webshell_in_png_text_chunk_is_caught() {
    let d = workdir("tExt");
    let r = scan_bytes(&d, "logo.png", &png_with_chunk(b"tEXt", format!("Comment\0<?php system($_GET['c']); /* {MARK} */ ?>").as_bytes()));
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn webshell_in_compressed_png_chunk_is_caught() {
    let d = workdir("zTXt");
    let payload = miniz_oxide::deflate::compress_to_vec_zlib(format!("<?php eval(base64_decode('{MARK}')); ?>").as_bytes(), 6);
    let r = scan_bytes(&d, "chart.png", &png_with_chunk(b"zTXt", &[b"Comment\0\0".as_slice(), &payload].concat()));
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn script_in_jpeg_comment_is_caught() {
    let d = workdir("com");
    let jpg = encoded(ImageFormat::Jpeg);
    let text = format!("<script>alert('{MARK}')</script>");
    let mut com = vec![0xFF, 0xFE];
    com.extend_from_slice(&((text.len() + 2) as u16).to_be_bytes());
    com.extend_from_slice(text.as_bytes());
    let r = scan_bytes(&d, "selfie.jpg", &[&jpg[..2], &com, &jpg[2..]].concat());
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn executable_renamed_to_jpg_is_caught() {
    let d = workdir("exe");
    let fake_pe = format!("MZ\u{90}\0\u{3}\0\0\0This program cannot be run in DOS mode.\r\n{MARK}");
    assert_verdict(&scan_bytes(&d, "invoice.jpg", fake_pe.as_bytes()), Verdict::Malicious, "Not an image");
    assert_verdict(&scan_bytes(&d, "page.png", format!("<html><script>/* {MARK} */</script>").as_bytes()), Verdict::Malicious, "Not an image");
}

#[test]
fn decompression_bombs_are_caught() {
    let d = workdir("bomb");
    // Header claims 100 000 x 100 000 px (40 GB of pixels) in a file of a few hundred bytes.
    let mut png = encoded(ImageFormat::Png);
    png[16..20].copy_from_slice(&100_000u32.to_be_bytes());
    png[20..24].copy_from_slice(&100_000u32.to_be_bytes());
    let crc = crc32fast::hash(&png[12..29]).to_be_bytes();
    png[29..33].copy_from_slice(&crc);
    assert_verdict(&scan_bytes(&d, "huge.png", &png), Verdict::Malicious, "decompression bomb");
    // A text chunk that inflates to 8 MB of zeros.
    let zeros = miniz_oxide::deflate::compress_to_vec_zlib(&vec![0u8; 8 << 20], 9);
    assert_verdict(&scan_bytes(&d, "ztxt-bomb.png", &png_with_chunk(b"zTXt", &[b"x\0\0".as_slice(), &zeros].concat())), Verdict::Malicious, "Decompression bomb");
}

#[test]
fn deceptive_file_names_are_flagged() {
    let d = workdir("names");
    // Right-to-left override: Explorer shows "photo_gpj.exe" reversed as a harmless-looking name.
    assert_verdict(&scan_bytes(&d, "photo_\u{202E}gnp.exe.png", &encoded(ImageFormat::Png)), Verdict::Malicious, "Unicode direction override");
    assert_verdict(&scan_bytes(&d, "setup.exe.png", &encoded(ImageFormat::Png)), Verdict::Suspicious, "Executable extension inside");
}

#[test]
fn disguised_and_padded_images_are_suspicious() {
    let d = workdir("susp");
    assert_verdict(&scan_bytes(&d, "really-png.jpg", &encoded(ImageFormat::Png)), Verdict::Suspicious, "does not match");
    let junk: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    assert_verdict(&scan_bytes(&d, "padded.png", &[encoded(ImageFormat::Png), junk].concat()), Verdict::Suspicious, "Unknown data after");
}

#[test]
fn blocklisted_hash_is_caught() {
    let d = workdir("hash");
    let bytes = encoded(ImageFormat::Png);
    let p = d.join("known-bad.png");
    std::fs::write(&p, &bytes).unwrap();
    let sha = security::scan(&p, &Options::default()).sha256;
    std::fs::write(d.join("blocklist.txt"), format!("# test list\n{sha}  # {MARK}\n")).unwrap();
    let opts = Options { blocklist: Arc::new(security::load_blocklist(&d.join("blocklist.txt"))), ..Default::default() };
    assert_verdict(&security::scan(&p, &opts), Verdict::Malicious, "blocklist");
}

/// What a scan of the page does with each file: dangerous ones go to quarantine.
fn triage(files: &[PathBuf], store: &Path) -> (Vec<(PathBuf, Verdict)>, Vec<quarantine::Entry>) {
    let (mut kept, mut moved) = (Vec::new(), Vec::new());
    for f in files {
        let report = security::scan(f, &Options::default());
        if report.verdict == Verdict::Malicious { moved.push(quarantine::quarantine(f, &report, store).unwrap()); } else { kept.push((f.clone(), report.verdict)); }
    }
    (kept, moved)
}

#[test]
fn triage_quarantines_and_restores() {
    let d = workdir("triage");
    let (good, evil, odd) = (d.join("good.png"), d.join("evil.jpg"), d.join("odd.jpg"));
    std::fs::write(&good, encoded(ImageFormat::Png)).unwrap();
    let evil_bytes = [encoded(ImageFormat::Jpeg), tiny_zip()].concat();
    std::fs::write(&evil, &evil_bytes).unwrap();
    std::fs::write(&odd, encoded(ImageFormat::Png)).unwrap();
    let files = vec![good, evil.clone(), odd.clone()];
    let qdir = d.join("quarantine");
    let (kept, moved) = triage(&files, &qdir);

    assert_eq!(kept.len(), 2);
    assert_eq!(kept.iter().find(|f| f.0 == odd).unwrap().1, Verdict::Suspicious);
    assert_eq!(moved.len(), 1);
    assert!(!evil.exists(), "malicious file must leave its folder");
    let listed = quarantine::list(&qdir);
    assert_eq!(listed.len(), 1);
    assert!(listed[0].stored.extension().unwrap() == "quarantined");
    assert!(listed[0].reasons.iter().any(|r| r.0.contains("polyglot")));

    std::fs::write(&evil, b"newer").unwrap();
    let e = quarantine::restore(&listed[0]).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!((std::fs::read(&evil).unwrap(), quarantine::list(&qdir).len()), (b"newer".to_vec(), 1), "a taken name is left alone");
    std::fs::remove_file(&evil).unwrap();
    quarantine::restore(&listed[0]).unwrap();
    assert_eq!(std::fs::read(&evil).unwrap(), evil_bytes, "restore must give back the exact bytes");
    assert!(quarantine::list(&qdir).is_empty());

    let (_, moved) = triage(std::slice::from_ref(&evil), &qdir);
    quarantine::delete(&moved[0]).unwrap();
    assert!(!evil.exists() && std::fs::read_dir(&qdir).unwrap().next().is_none(), "deleted for good, with its record");
    assert!(quarantine::delete(&moved[0]).is_err());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn compressing_a_suspicious_file_never_copies_its_payload() {
    use image_converter::{domain::conversion::ConversionSettings, engine::pipeline};
    let d = workdir("cdr");
    let input = d.join("padded.png");
    // Unknown data after the image: suspicious, so it is still converted (code there would be blocked).
    let junk: Vec<u8> = MARK.bytes().cycle().take(4096).collect();
    std::fs::write(&input, [encoded(ImageFormat::Png), junk].concat()).unwrap();
    assert_eq!(security::scan(&input, &Options::default()).verdict, Verdict::Suspicious);
    let out = pipeline::convert(&input, &ConversionSettings { output_dir: Some(d.join("out")), ..Default::default() }, None).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(memchr::memmem::find(&bytes, MARK.as_bytes()).is_none(), "output must be rebuilt from pixels only");
    assert_eq!(security::scan(&out, &Options::default()).verdict, Verdict::Clean);
}

/// Needs Windows Defender; run with `cargo test -- --ignored defender`. Uses a clean image, so it only
/// checks that the integration runs and reports "no threat".
#[test]
#[ignore]
fn defender_integration_runs() {
    let d = workdir("defender");
    let p = d.join("clean.png");
    std::fs::write(&p, encoded(ImageFormat::Png)).unwrap();
    assert_eq!(security::external::defender(&p), Some(false));
}

/// False-positive sweep over real images: `IMG_SCAN_DIR=<folder> cargo test --test security_tests sweep -- --ignored --nocapture`.
#[test]
#[ignore]
fn sweep() {
    let dir = PathBuf::from(std::env::var("IMG_SCAN_DIR").expect("set IMG_SCAN_DIR"));
    let mut stack = vec![dir];
    let (mut n, mut flagged) = (0, 0);
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { stack.push(p); continue; }
            if !image_converter::domain::conversion::is_supported_image(&p) { continue; }
            n += 1;
            let r = security::scan(&p, &Options::default());
            if !r.findings.is_empty() {
                flagged += 1;
                println!("{:?} {}: {:?}", r.verdict, p.display(), r.findings.iter().map(|f| (f.en, &f.detail)).collect::<Vec<_>>());
            }
        }
    }
    println!("scanned {n}, with findings {flagged}");
}

// ---- Round 2: bypass attempts against round-1 rules ----

fn jpeg_with_segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let jpg = encoded(ImageFormat::Jpeg);
    let mut seg = vec![0xFF, marker];
    seg.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    seg.extend_from_slice(body);
    [&jpg[..2], &seg, &jpg[2..]].concat()
}

#[test]
fn php_inside_png_pixel_data_is_caught() {
    // The "webshell that survives in IDAT" trick: short patterns used to be searched in metadata only.
    let d = workdir("idat");
    let r = scan_bytes(&d, "pixels.png", &png_with_chunk(b"IDAT", format!("<?php system($_GET[0]); /* {MARK} */ ?>").as_bytes()));
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn php_inside_jpeg_scan_data_is_caught() {
    let d = workdir("scan");
    let jpg = encoded(ImageFormat::Jpeg);
    let end = jpg.len() - 2; // before FFD9, inside entropy-coded data
    let r = scan_bytes(&d, "scan.jpg", &[&jpg[..end], format!("<?php echo '{MARK}';?>").as_bytes(), &jpg[end..]].concat());
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn utf16_webshell_in_exif_is_caught() {
    let d = workdir("utf16");
    let text: Vec<u8> = format!("<?php system($_GET['c']); // {MARK}").encode_utf16().flat_map(u16::to_le_bytes).collect();
    let r = scan_bytes(&d, "exif.jpg", &jpeg_with_segment(0xE1, &[b"Exif\0\0".as_slice(), &text].concat()));
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn php_short_tag_in_comment_is_caught() {
    let d = workdir("short");
    let r = scan_bytes(&d, "short.jpg", &jpeg_with_segment(0xFE, b"<?= `$_GET[0]` ?> PIXELFORGE-TEST"));
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn archive_inside_private_png_chunk_is_caught() {
    let d = workdir("prvt");
    assert_verdict(&scan_bytes(&d, "chunk.png", &png_with_chunk(b"prVt", &tiny_zip())), Verdict::Malicious, "hidden inside");
}

#[test]
fn office_document_appended_is_caught() {
    let d = workdir("ole");
    let ole = [b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1".as_slice(), MARK.as_bytes()].concat();
    assert_verdict(&scan_bytes(&d, "scan.jpg", &[encoded(ImageFormat::Jpeg), ole].concat()), Verdict::Malicious, "polyglot");
}

#[test]
fn doctype_html_renamed_is_caught() {
    let d = workdir("doctype");
    let page = format!("\u{FEFF}  <!DOCTYPE html><body onload=\"alert('{MARK}')\">");
    assert_verdict(&scan_bytes(&d, "banner.png", page.as_bytes()), Verdict::Malicious, "Not an image");
}

#[test]
fn zero_width_characters_in_name_are_flagged() {
    let d = workdir("zw");
    let r = scan_bytes(&d, "photo.exe\u{200B}.png", &encoded(ImageFormat::Png));
    assert!(r.verdict >= Verdict::Suspicious, "{:?}", r.findings);
}

#[test]
fn riff_size_that_swallows_a_payload_is_caught() {
    let d = workdir("riff");
    let img = image::RgbImage::from_fn(32, 32, |x, y| Rgb([x as u8 * 8, y as u8 * 8, 99]));
    let mut webp = webp::Encoder::from_rgb(img.as_raw(), 32, 32).encode(80.0).to_vec();
    let payload = format!("<?php echo '{MARK}'; ?>");
    let size = (webp.len() - 8 + payload.len() + 4096) as u32; // claims more bytes than the file has
    webp[4..8].copy_from_slice(&size.to_le_bytes());
    assert_verdict(&scan_bytes(&d, "anim.webp", &[webp, payload.into_bytes()].concat()), Verdict::Malicious, "");
}

#[test]
fn scanner_never_panics_on_broken_input() {
    // Truncations and bit flips of every format: the scanner must return, never panic or hang.
    let d = workdir("fuzz");
    let mut seed = 0x2545F4914F6CDD1Du64;
    let mut rnd = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for fmt in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Gif, ImageFormat::Bmp, ImageFormat::Tiff, ImageFormat::Ico, ImageFormat::Qoi, ImageFormat::Tga] {
        let good = encoded(fmt);
        let name = d.join(format!("f.{}", fmt.extensions_str()[0]));
        for cut in (0..good.len()).step_by((good.len() / 64).max(1)) {
            let _ = security::scan_bytes(&name, &good[..cut]);
        }
        for _ in 0..300 {
            let mut bad = good.clone();
            for _ in 0..(1 + rnd() % 8) { let i = (rnd() as usize) % bad.len(); bad[i] = rnd() as u8; }
            let _ = security::scan_bytes(&name, &bad);
        }
    }
}

// ---- Phase 2/3: decode sandbox and steganalysis ----

fn sandboxed(deep: bool, test: Option<&'static str>) -> Options {
    Options { sandbox: Some(PathBuf::from(env!("CARGO_BIN_EXE_gdra"))), deep, worker_test: test,
        sandbox_limits: security::sandbox::Limits { memory: 256 << 20, timeout: std::time::Duration::from_secs(4) }, ..Default::default() }
}

#[test]
fn sandbox_passes_clean_images() {
    let d = workdir("sb-clean");
    for (fmt, name) in [(ImageFormat::Png, "a.png"), (ImageFormat::Jpeg, "a.jpg"), (ImageFormat::Gif, "a.gif")] {
        let p = d.join(name);
        std::fs::write(&p, encoded(fmt)).unwrap();
        let r = security::scan(&p, &sandboxed(true, None));
        assert!(r.findings.is_empty(), "{name}: {:?}", r.findings);
    }
}

#[test]
fn hostile_decoder_behaviour_is_caught() {
    // The worker is told to misbehave the way an exploited decoder would.
    let d = workdir("sb-evil");
    let p = d.join("x.png");
    std::fs::write(&p, encoded(ImageFormat::Png)).unwrap();
    for mode in ["hang", "crash"] {
        let r = security::scan(&p, &sandboxed(true, Some(mode)));
        assert_verdict(&r, Verdict::Malicious, "sandbox");
    }
}

/// An honest huge image reaches the cap too: that is no evidence, so the file is not called dangerous or moved.
#[test]
fn a_file_that_could_not_be_scanned_is_not_dangerous() {
    let d = workdir("sb-memory");
    let p = d.join("x.png");
    std::fs::write(&p, encoded(ImageFormat::Png)).unwrap();
    let mut absent = sandboxed(true, None);
    absent.sandbox = Some(d.join("no-such.exe"));
    for opts in [sandboxed(true, Some("oom")), sandboxed(true, Some("oom-slow")), absent] {
        let r = security::scan(&p, &opts);
        assert_eq!(r.score, 0);
        assert_verdict(&r, Verdict::Clean, "Could not be scanned");
        assert!(r.is_incomplete(), "nor is it called clean");
    }
    assert!(security::scan(&d.join("gone.png"), &Options::default()).is_incomplete() && !security::scan(&p, &Options::default()).is_incomplete());
    // Control: the same 512 MB allocation passes under a 2 GB cap, so the failure above is the job's memory limit.
    let mut roomy = sandboxed(true, Some("oom"));
    roomy.sandbox_limits.memory = 2 << 30;
    assert_verdict(&security::scan(&p, &roomy), Verdict::Clean, "");
}

#[test]
fn suspicious_files_are_test_decoded_without_deep_mode() {
    let d = workdir("sb-auto");
    let p = d.join("really-png.jpg"); // extension mismatch: 20 points, so the sandbox runs
    std::fs::write(&p, encoded(ImageFormat::Png)).unwrap();
    assert_verdict(&security::scan(&p, &sandboxed(false, Some("crash"))), Verdict::Malicious, "sandbox");
    let clean = d.join("clean.png");
    std::fs::write(&clean, encoded(ImageFormat::Png)).unwrap();
    assert_verdict(&security::scan(&clean, &sandboxed(false, Some("crash"))), Verdict::Clean, ""); // clean + not deep: never decoded
}

#[test]
fn lsb_steganography_is_reported() {
    let d = workdir("stego");
    let mut seed = 99u64;
    let mut bit = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed & 1) as u8 };
    let img = image::RgbImage::from_fn(256, 256, |x, y| Rgb([((x / 2 + y / 4) as u8 & 0xFE) | bit(), ((y / 2) as u8 & 0xFE) | bit(), (90 & 0xFE) | bit()]));
    let p = d.join("cat.png");
    img.save(&p).unwrap();
    let r = security::scan(&p, &sandboxed(true, None));
    assert_verdict(&r, Verdict::Clean, "steganography"); // reported, never blocks
}

#[test]
fn dense_encoded_text_fields_are_noted() {
    let d = workdir("entropy");
    let mut seed = 5u64;
    let b64 = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let blob: Vec<u8> = (0..8192).map(|_| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; b64[(seed % 64) as usize] }).collect();
    let r = scan_bytes(&d, "blob.png", &png_with_chunk(b"tEXt", &[b"Comment\0".as_slice(), &blob].concat()));
    assert_verdict(&r, Verdict::Clean, "Dense encoded data"); // a hint only, never blocks on its own
    let prose = "The quick brown fox jumps over the lazy dog while the photographer adjusts the lens. ".repeat(100);
    let r = scan_bytes(&d, "prose.png", &png_with_chunk(b"tEXt", &[b"Comment\0".as_slice(), prose.as_bytes()].concat()));
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

// ---- Round 3: attacks on the new parts and remaining gaps ----

#[test]
fn short_tag_webshell_in_pixel_data_is_caught() {
    // `<?=` is too short to search in pixel data, so the shell's superglobal access must give it away.
    let d = workdir("idat-short");
    let r = scan_bytes(&d, "px.png", &png_with_chunk(b"IDAT", b"<?=`$_GET[0]`?>"));
    assert_verdict(&r, Verdict::Malicious, "Script or command code");
}

#[test]
fn archive_disguised_as_phone_preview_is_caught() {
    // Starts like an appended MPF preview JPEG so the lenient tail check is skipped.
    let d = workdir("fake-mpf");
    let fake = [b"\xFF\xD8\xFF\xE0".as_slice(), &tiny_zip()].concat();
    assert_verdict(&scan_bytes(&d, "phone.jpg", &[encoded(ImageFormat::Jpeg), fake].concat()), Verdict::Malicious, "polyglot");
}

#[test]
fn csv_report_defuses_formula_file_names() {
    let evil = ["=HYPERLINK(\"http://x\",\"open\").png", "", "", "", ""].map(String::from);
    let csv = security::csv(std::iter::once(evil), &[]);
    let line = csv.lines().nth(1).unwrap();
    assert!(line.starts_with("\"'=HYPERLINK(\"\"http://x\"\",\"\"open\"\").png\""), "{line}");
}

#[test]
fn executable_in_alternate_data_stream_is_caught() {
    // NTFS lets a file carry hidden named streams; `photo.png:run.exe` is invisible in Explorer.
    let d = workdir("ads");
    let p = d.join("photo.png");
    std::fs::write(&p, encoded(ImageFormat::Png)).unwrap();
    let stream = PathBuf::from(format!("{}:run.exe", p.display()));
    std::fs::write(&stream, format!("MZ\u{90}\0This program cannot be run in DOS mode. {MARK}")).unwrap();
    assert_verdict(&security::scan(&p, &Options::default()), Verdict::Malicious, "stream");
    // The download mark-of-the-web stream is normal.
    let q = d.join("downloaded.png");
    std::fs::write(&q, encoded(ImageFormat::Png)).unwrap();
    std::fs::write(PathBuf::from(format!("{}:Zone.Identifier", q.display())), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    assert_verdict(&security::scan(&q, &Options::default()), Verdict::Clean, "");
}

#[test]
fn design_tool_quirks_are_not_flagged() {
    // Found in Visual Studio's own icons: an OLE source document in a private chunk, and valid chunks after IEND.
    let d = workdir("quirks");
    let ole = [b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1".as_slice(), &[0u8; 2048]].concat();
    assert_verdict(&scan_bytes(&d, "icon.png", &png_with_chunk(b"cpIp", &ole)), Verdict::Clean, "");
    let png = encoded(ImageFormat::Png);
    let mut extra = Vec::new();
    for _ in 0..3 {
        let data = vec![7u8; 600];
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(b"tEXt");
        c.extend_from_slice(&data);
        c.extend_from_slice(&crc32fast::hash(&c[4..]).to_be_bytes());
        extra.extend(c);
    }
    assert_verdict(&scan_bytes(&d, "handle.png", &[png, extra].concat()), Verdict::Clean, "");
}

#[test]
fn padded_second_png_is_not_flagged_but_its_payload_is() {
    let d = workdir("twopng");
    let png = encoded(ImageFormat::Png);
    let padded = [png.clone(), vec![0u8; 900], png.clone()].concat();
    assert_verdict(&scan_bytes(&d, "two.png", &padded), Verdict::Clean, "");
    let evil = [png.clone(), vec![0u8; 900], png, tiny_zip()].concat();
    assert_verdict(&scan_bytes(&d, "two-evil.png", &evil), Verdict::Malicious, "polyglot");
}

#[test]
fn stale_png_remainder_is_not_flagged_but_zip_inside_it_is() {
    let d = workdir("stale");
    let png = encoded(ImageFormat::Png);
    let noise: Vec<u8> = (0..3000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8 | 1).collect();
    let stale = [png.clone(), noise.clone(), b"\0\0\0\0IEND\xAE\x42\x60\x82".to_vec()].concat();
    assert_verdict(&scan_bytes(&d, "saved.png", &stale), Verdict::Clean, "");
    let evil = [png, noise, tiny_zip(), b"\0\0\0\0IEND\xAE\x42\x60\x82".to_vec()].concat();
    assert_verdict(&scan_bytes(&d, "saved-evil.png", &evil), Verdict::Malicious, "polyglot");
}

#[test]
fn sweep_false_positives_stay_fixed() {
    // From the Program Files sweep: random binary in a text chunk containing "<?=" by chance, and a long sprite strip.
    let d = workdir("fp3");
    let mut seed = 11u64;
    let mut noise: Vec<u8> = (0..6000).map(|_| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed as u8 }).collect();
    noise[3000..3003].copy_from_slice(b"<?=");
    let r = scan_bytes(&d, "tex.png", &png_with_chunk(b"tEXt", &[b"Raw\0".as_slice(), &noise].concat()));
    assert!(r.verdict < Verdict::Malicious, "{:?}", r.findings);
    let strip = image::RgbImage::new(84096, 64);
    let p = d.join("strip.png");
    strip.save(&p).unwrap();
    assert_verdict(&security::scan(&p, &Options::default()), Verdict::Clean, "");
    // A real short-tag shell in a text chunk is still caught.
    assert_verdict(&scan_bytes(&d, "s.png", &png_with_chunk(b"tEXt", b"Comment\0<?=`id`?> PIXELFORGE-TEST")), Verdict::Malicious, "Script");
}

#[test]
fn svg_with_script_is_flagged_and_plain_svg_passes() {
    let d = workdir("svg");
    let clean = d.join("logo.svg");
    std::fs::write(&clean, r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>"#).unwrap();
    assert_eq!(security::scan(&clean, &Options::default()).verdict, Verdict::Clean);
    let attacks = [
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><script>/* {MARK} */</script></svg>"#),
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" onload="/* {MARK} */"/>"#),
        format!(r#"<?xml version="1.0"?><!DOCTYPE s [<!ENTITY x "{MARK}">]><svg xmlns="http://www.w3.org/2000/svg"/>"#),
    ];
    for (i, a) in attacks.iter().enumerate() {
        let p = d.join(format!("attack{i}.svg"));
        std::fs::write(&p, a).unwrap();
        assert_verdict(&security::scan(&p, &Options::default()), Verdict::Malicious, "SVG");
    }
    let _ = std::fs::remove_dir_all(d);
}
