//! P1 exit corpus (SPEC v0.2 §4 P1): awkward images built in code (no real photos), each run through the real
//! conversion. Every case checks the outcome and that the source file is byte-for-byte unchanged.
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use image_converter::engine::{decoder, pipeline};
use image_converter::domain::conversion::{ConversionSettings, OutputFormat};
use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gdra-corpus-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn png_bytes(img: &DynamicImage) -> Vec<u8> {
    let mut b = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut b), ImageFormat::Png).unwrap();
    b
}

/// A PNG chunk with its length and CRC.
fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut c = (data.len() as u32).to_be_bytes().to_vec();
    c.extend(kind);
    c.extend(data);
    let mut h = crc32fast::Hasher::new();
    h.update(kind);
    h.update(data);
    c.extend(h.finalize().to_be_bytes());
    c
}

/// Converts `input` to `format` in `out`, and checks the source did not change.
fn convert(input: &Path, format: OutputFormat, out: &Path) -> anyhow::Result<pipeline::Done> {
    let before = std::fs::read(input).unwrap();
    let r = pipeline::convert(input, &ConversionSettings { format, output_dir: Some(out.to_path_buf()), ..Default::default() }, None);
    assert_eq!(std::fs::read(input).unwrap(), before, "source unchanged");
    r
}

fn no_files_in(d: &Path) -> bool { !d.exists() || std::fs::read_dir(d).unwrap().next().is_none() }

#[test]
fn transparency_kept_where_the_format_has_it() {
    let d = dir("alpha");
    let src = d.join("a.png");
    let img = RgbaImage::from_fn(8, 8, |x, _| if x < 4 { Rgba([0, 0, 0, 0]) } else { Rgba([10, 200, 30, 255]) });
    img.save(&src).unwrap();
    for f in [OutputFormat::WebP, OutputFormat::Png, OutputFormat::Avif, OutputFormat::Tiff] {
        let r = convert(&src, f, &d.join("out")).unwrap();
        let back = decoder::decode(&r.output_path).unwrap().to_rgba8();
        assert!(back.get_pixel(1, 1)[3] < 20, "{f:?} keeps transparency");
    }
    let r = convert(&src, OutputFormat::Jpeg, &d.join("out")).unwrap();
    assert!(decoder::decode(&r.output_path).unwrap().to_rgb8().get_pixel(1, 1).0.iter().all(|c| *c > 230), "JPG: white, not black");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn broken_and_truncated_files_fail_cleanly() {
    let d = dir("broken");
    let good = png_bytes(&DynamicImage::new_rgb8(64, 64));
    let cases: [(&str, Vec<u8>); 3] = [
        ("truncated.png", good[..good.len() / 2].to_vec()),
        ("garbage.jpg", b"\xFF\xD8\xFF\xE0 PIXELFORGE-TEST not really a jpeg".to_vec()),
        ("empty.webp", Vec::new()),
    ];
    for (name, bytes) in cases {
        let p = d.join(name);
        std::fs::write(&p, bytes).unwrap();
        assert!(convert(&p, OutputFormat::Png, &d.join("out")).is_err(), "{name} is an error, not a panic");
    }
    assert!(no_files_in(&d.join("out")), "no partial outputs or temp files left");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn huge_dimensions_are_refused_without_allocating() {
    let d = dir("huge");
    // A valid PNG whose header claims 100 000 × 100 000 px (40 GB of pixels).
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(100_000u32.to_be_bytes());
    ihdr.extend(100_000u32.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    png.extend(chunk(b"IHDR", &ihdr));
    png.extend(chunk(b"IEND", &[]));
    let p = d.join("bomb.png");
    std::fs::write(&p, png).unwrap();
    let t = std::time::Instant::now();
    assert!(convert(&p, OutputFormat::WebP, &d.join("out")).is_err());
    assert!(t.elapsed().as_secs() < 5, "refused up front");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn corrupt_icc_profile_does_not_block_conversion() {
    let d = dir("icc");
    let good = png_bytes(&DynamicImage::new_rgb8(16, 16));
    // iCCP right after IHDR (offset 8 + 25): a profile name, compression 0, then bytes that are not zlib.
    let mut png = good[..33].to_vec();
    png.extend(chunk(b"iCCP", b"bogus\0\0PIXELFORGE-TEST"));
    png.extend(&good[33..]);
    let p = d.join("icc.png");
    std::fs::write(&p, png).unwrap();
    let r = convert(&p, OutputFormat::Jpeg, &d.join("out")).expect("pixels are fine; a bad colour profile is ignored");
    assert_eq!(decoder::dimensions(&r.output_path).unwrap(), (16, 16));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn animated_gif_uses_the_first_frame() {
    use image::{codecs::gif::GifEncoder, Delay, Frame};
    let d = dir("gif");
    let p = d.join("anim.gif");
    {
        let mut enc = GifEncoder::new(std::fs::File::create(&p).unwrap());
        for c in [[255u8, 0, 0, 255], [0, 0, 255, 255]] {
            enc.encode_frame(Frame::from_parts(RgbaImage::from_pixel(10, 6, Rgba(c)), 0, 0, Delay::from_numer_denom_ms(100, 1))).unwrap();
        }
    }
    let r = convert(&p, OutputFormat::Png, &d.join("out")).unwrap();
    let back = decoder::decode(&r.output_path).unwrap().to_rgba8();
    assert_eq!((back.width(), back.height()), (10, 6));
    assert!(back.get_pixel(3, 3)[0] > 200, "first frame (red)");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn sixteen_bit_and_grayscale_inputs_convert() {
    let d = dir("depth");
    let deep = d.join("deep.png");
    DynamicImage::ImageRgba16(image::ImageBuffer::from_pixel(8, 8, Rgba([65535u16, 0, 0, 65535]))).save(&deep).unwrap();
    let gray = d.join("gray.png");
    DynamicImage::ImageLuma8(image::GrayImage::from_pixel(8, 8, image::Luma([128]))).save(&gray).unwrap();
    for src in [&deep, &gray] {
        for f in [OutputFormat::Jpeg, OutputFormat::WebP, OutputFormat::Avif, OutputFormat::Bmp, OutputFormat::Ico, OutputFormat::Qoi] {
            convert(src, f, &d.join("out")).unwrap_or_else(|e| panic!("{} → {f:?}: {e:#}", src.display()));
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

/// By name an SVG counts as PNG, but its text must never end up in a `.png` because it is smaller than the pixels.
#[test]
fn svg_becomes_a_real_png() {
    let d = dir("svg");
    let p = d.join("icon.svg");
    std::fs::write(&p, r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="12"><circle cx="12" cy="6" r="5" fill="#ff0000"/></svg>"##).unwrap();
    let r = convert(&p, OutputFormat::Png, &d.join("out")).unwrap();
    assert_eq!(image::guess_format(&std::fs::read(&r.output_path).unwrap()).unwrap(), ImageFormat::Png);
    let _ = std::fs::remove_dir_all(d);
}
