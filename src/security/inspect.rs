//! Byte-level checks. Every offset read goes through `get`, so hostile lengths can only end the walk early.
use super::Finding;
use memchr::memmem;
use std::path::Path;

fn hit(f: &mut Vec<Finding>, score: u32, en: &'static str, vi: &'static str, detail: impl Into<String>) {
    f.push(Finding { score, en, vi, detail: detail.into() });
}

const EXEC_EXT: &[&str] = &["exe", "scr", "bat", "cmd", "com", "pif", "js", "jse", "vbs", "vbe", "ps1", "hta", "lnk", "msi", "jar", "wsf", "dll", "sh"];
const DEVICES: &[&str] = &["con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
    "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9"];

fn is_bidi(c: char) -> bool { matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}') }
fn is_invisible(c: char) -> bool { matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' | '\u{00AD}') }

pub fn file_name(path: &Path, f: &mut Vec<Finding>) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.chars().any(is_bidi) {
        let shown: String = name.chars().map(|c| if is_bidi(c) { format!("<U+{:04X}>", c as u32) } else { c.to_string() }).collect();
        hit(f, 60, "File name hides its real extension (Unicode direction override)", "Tên file giấu đuôi thật (ký tự đảo chiều Unicode)", shown);
    }
    if name.chars().any(is_invisible) {
        let shown: String = name.chars().map(|c| if is_invisible(c) { format!("<U+{:04X}>", c as u32) } else { c.to_string() }).collect();
        hit(f, 20, "Invisible characters in the file name", "Tên file có ký tự vô hình", shown);
    }
    // Compare extensions as Explorer shows them: invisible characters and trailing dots/spaces removed.
    let lower: String = name.chars().filter(|c| !is_invisible(*c) && !is_bidi(*c)).collect::<String>().trim_end_matches(['.', ' ']).to_ascii_lowercase();
    let lower = lower.split('.').map(str::trim).collect::<Vec<_>>().join(".");
    let parts: Vec<&str> = lower.split('.').collect();
    if parts.len() > 1 && EXEC_EXT.contains(parts.last().unwrap()) {
        hit(f, 60, "Executable file extension", "Đuôi file thực thi", name.clone());
    } else if parts.len() > 2 && parts[1..parts.len() - 1].iter().any(|p| EXEC_EXT.contains(p)) {
        hit(f, 20, "Executable extension inside the file name", "Tên file chứa đuôi thực thi", name.clone());
    }
    if DEVICES.contains(&parts[0]) { hit(f, 20, "Reserved Windows device name", "Tên thiết bị dành riêng của Windows", name); }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind { Jpeg, Png, Gif, WebP, Avif, Bmp, Tiff, Ico, Qoi, Tga }

fn kind_of_ext(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" => Kind::Jpeg, "png" => Kind::Png, "gif" => Kind::Gif, "webp" => Kind::WebP, "avif" => Kind::Avif,
        "bmp" => Kind::Bmp, "tif" | "tiff" => Kind::Tiff, "ico" => Kind::Ico, "qoi" => Kind::Qoi, "tga" => Kind::Tga, _ => return None,
    })
}

fn kind_of_bytes(b: &[u8]) -> Option<Kind> {
    let at = |i: usize, s: &[u8]| b.get(i..i + s.len()) == Some(s);
    Some(if at(0, b"\xFF\xD8\xFF") { Kind::Jpeg }
        else if at(0, b"\x89PNG\r\n\x1a\n") { Kind::Png }
        else if at(0, b"GIF87a") || at(0, b"GIF89a") { Kind::Gif }
        else if at(0, b"RIFF") && at(8, b"WEBP") { Kind::WebP }
        else if at(4, b"ftyp") && b.get(8..32).is_some_and(|h| memmem::find(h, b"avif").is_some() || memmem::find(h, b"avis").is_some()) { Kind::Avif }
        else if at(0, b"BM") { Kind::Bmp }
        else if at(0, b"II*\0") || at(0, b"MM\0*") { Kind::Tiff }
        else if at(0, b"\0\0\x01\0") { Kind::Ico }
        else if at(0, b"qoif") { Kind::Qoi }
        else { return None })
}

/// Signatures of files that must never hide inside an image. Binary ones are matched as-is,
/// text ones lower-cased.
const EMBEDDED: &[(&[u8], &str)] = &[
    (b"PK\x03\x04", "ZIP / JAR / Office archive"), (b"Rar!\x1a\x07", "RAR archive"), (b"7z\xBC\xAF\x27\x1C", "7-Zip archive"),
    (b"%PDF-", "PDF document"), (b"\x7FELF", "Linux executable (ELF)"), (b"\xCA\xFE\xBA\xBE", "Java class / Mach-O"),
    (b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1", "Office / MSI document (OLE)"), (b"MSCF\0\0\0\0", "Windows cabinet (CAB)"),
    (b"L\0\0\0\x01\x14\x02\0", "Windows shortcut (LNK)"), (b"{\\rtf", "RTF document"),
];
const EMBEDDED_TEXT: &[(&str, &str)] = &[
    ("<?php", "PHP script"), ("<script", "HTML / JavaScript"), ("<html", "HTML page"), ("<svg", "SVG with possible script"),
    ("this program cannot be run in dos mode", "Windows executable (PE)"), ("#!/bin/", "Unix shell script"),
    ("<!doctype html", "HTML page"), ("<hta:", "HTML application (HTA)"), ("<?xml", "XML / SVG document"),
];

/// What kind of non-image file starts this buffer, if any.
fn starts_dangerous(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"MZ") { return Some("Windows executable (PE)"); }
    if b.starts_with(b"#!") { return Some("Script (shebang)"); }
    if let Some((_, what)) = EMBEDDED.iter().find(|(sig, _)| b.starts_with(sig)) { return Some(what); }
    let head: Vec<u8> = b.iter().skip_while(|c| c.is_ascii_whitespace() || **c == 0xEF || **c == 0xBB || **c == 0xBF)
        .take(40).map(u8::to_ascii_lowercase).collect();
    EMBEDDED_TEXT.iter().find(|(sig, _)| head.starts_with(sig.as_bytes())).map(|(_, what)| *what)
}

/// Stricter search for binary-heavy regions (EXIF thumbnails, ICC profiles, appended preview JPEGs):
/// only signatures long enough not to occur by chance (4-byte ones matched ~1 in 8000 phone photos).
fn hidden_file(b: &[u8]) -> Option<&'static str> {
    let zip = memmem::find_iter(b, b"PK\x03\x04").any(|i| b.get(i + 4).is_some_and(|v| *v <= 63) && b.get(i + 5) == Some(&0));
    if zip { return Some("ZIP / JAR / Office archive"); }
    if memmem::find(b, b"%PDF-1.").is_some() { return Some("PDF document"); }
    // OLE, CAB, LNK and RTF only open from offset 0, and design tools keep OLE sources in private PNG chunks: not counted here.
    if memmem::find(b, b"Rar!\x1a\x07").is_some() { return Some("RAR archive"); }
    if memmem::find(b, b"7z\xBC\xAF\x27\x1C").is_some() { return Some("7-Zip archive"); }
    memmem::find(&b.to_ascii_lowercase(), b"this program cannot be run in dos mode").map(|_| "Windows executable (PE)")
}

/// A file hidden anywhere inside `b` (used on bytes after the image's end).
pub(super) fn contains_dangerous(b: &[u8]) -> Option<&'static str> {
    if let Some(what) = starts_dangerous(b) { return Some(what); }
    if let Some((_, what)) = EMBEDDED.iter().find(|(sig, _)| memmem::find(b, sig).is_some()) { return Some(what); }
    let lower = b.to_ascii_lowercase();
    EMBEDDED_TEXT.iter().find(|(sig, _)| memmem::find(&lower, sig.as_bytes()).is_some()).map(|(_, what)| *what)
}

/// Code that has no business in image metadata. Patterns of 10+ chars are also searched in the whole file:
/// they are too long to appear in compressed pixel data by chance.
const CODE: &[&str] = &["<?php", "<?=", "eval(", "assert($_", "preg_replace(", "$_get[", "$_post[", "$_request[", "$_cookie[", "$_server[", "base64_decode(", "shell_exec(", "passthru(", "system($_", "<script", "wscript.shell",
    "document.cookie", "-encodedcommand", "#!/bin/", "this program cannot be run in dos mode", "fromcharcode(", "<iframe"];

/// Result of walking one format's structure.
#[derive(Default)]
struct Parsed<'a> {
    /// Where the image data ends (or where the walk had to stop).
    end: Option<usize>,
    dims: Option<(u64, u64)>,
    frames: u64,
    /// Non-pixel segments: metadata, comments, unknown chunks.
    meta: Vec<&'a [u8]>,
    /// Decompressed chunks; the flag marks text (zTXt/iTXt) as opposed to binary (iCCP).
    inflated: Vec<(Vec<u8>, bool)>,
    /// Fields that should hold human-readable text (comments, XMP, tEXt).
    texts: Vec<&'a [u8]>,
    damaged: Vec<String>,
    bomb: Option<String>,
}

pub fn content(path: &Path, b: &[u8], f: &mut Vec<Finding>) {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) && looks_like_svg(b) { return svg(b, f); }
    if let Some(what) = starts_dangerous(b) {
        hit(f, 100, "Not an image: the content is another file type", "Không phải ảnh: nội dung là loại file khác", what);
        return;
    }
    let ext = kind_of_ext(path);
    let Some(kind) = kind_of_bytes(b).or(ext.filter(|k| *k == Kind::Tga)) else {
        hit(f, 20, "Content is not a recognised image format", "Nội dung không phải định dạng ảnh nhận dạng được", format!("{} bytes", b.len()));
        code_patterns(&[b], b, f);
        return;
    };
    if ext.is_some_and(|e| e != kind) {
        hit(f, 20, "Extension does not match the real format", "Đuôi file không khớp định dạng thật", format!("{kind:?} saved as .{}",
            path.extension().map(|e| e.to_string_lossy()).unwrap_or_default()));
    }
    let mut p = Parsed::default();
    match kind {
        Kind::Jpeg => jpeg(b, &mut p),
        Kind::Png => png(b, &mut p),
        Kind::Gif => gif(b, &mut p),
        Kind::WebP => webp(b, &mut p),
        Kind::Avif => isobmff(b, &mut p),
        Kind::Bmp => bmp(b, &mut p),
        Kind::Tiff | Kind::Ico | Kind::Qoi | Kind::Tga => p.dims = header_dims(b, kind),
    }
    if !p.damaged.is_empty() {
        hit(f, 15, "Damaged or non-standard structure", "Cấu trúc hỏng hoặc không chuẩn", p.damaged.join("; "));
    }
    if let Some(what) = p.bomb.take() {
        hit(f, 60, "Decompression bomb", "Bom giải nén", what);
    }
    if let Some((w, h)) = p.dims {
        if w > 1_000_000 || h > 1_000_000 || w * h > 200_000_000 { // area is what costs memory; long sprite strips are normal
            hit(f, 60, "Image size is a decompression bomb risk", "Kích thước ảnh có nguy cơ bom giải nén", format!("{w} × {h} px"));
        }
    }
    if p.frames > 1_000 { hit(f, 60, "Too many animation frames", "Quá nhiều khung hình động", format!("{} frames", p.frames)); }

    // A walk that broke off (not just a CRC error) cannot tell image bytes from payload: the whole file is searched below.
    let broken = p.damaged.iter().any(|d| !d.starts_with("bad CRC"));
    let tail = p.end.map(|e| &b[e.min(b.len())..]).unwrap_or(&[]);
    // Phones append preview/depth JPEGs (MPF); some tools pad and append a second PNG. Binary, so strict search.
    let rest = &tail[tail.iter().take_while(|c| **c == 0).count()..];
    let mpf = rest.starts_with(b"\xFF\xD8\xFF") || rest.starts_with(b"\x89PNG\r\n\x1a\n");
    if !tail.is_empty() {
        if let Some(what) = if mpf { hidden_file(tail) } else { contains_dangerous(tail) } {
            hit(f, 100, "A hidden file or code follows the image data (polyglot)", "Có file hoặc mã ẩn nằm sau dữ liệu ảnh (polyglot)",
                format!("{what}, {} bytes", tail.len()));
        } else if !mpf && tail.iter().filter(|c| **c != 0 && **c != 0xFF).count() > 1024 && !(kind == Kind::Png && (png_chunks_only(tail) || tail.ends_with(b"IEND\xAE\x42\x60\x82"))) {
            // Padding (0x00/0xFF) does not count; small payloads are left to the code and hidden-file checks.
            // A PNG tail ending in IEND is what remains when an editor overwrites a larger file without truncating.
            hit(f, 20, "Unknown data after the end of the image", "Dữ liệu lạ sau điểm kết thúc ảnh", format!("{} bytes", tail.len()));
        }
    }
    let inside = p.meta.iter().copied().chain(p.inflated.iter().map(|(t, _)| t.as_slice())).chain(broken.then_some(b)).find_map(hidden_file);
    if let Some(what) = inside {
        hit(f, 100, "A file is hidden inside the image", "Có file ẩn nằm bên trong ảnh", what);
    }
    // Text fields should read like text (~4–5 bits/byte); long dense ones carry encoded or encrypted data.
    let dense = p.texts.iter().copied().chain(p.inflated.iter().filter(|(_, t)| *t).map(|(t, _)| t.as_slice()))
        .filter(|t| t.len() > 4096).map(|t| (t.len(), entropy(t))).find(|(_, e)| *e > 5.5);
    if let Some((len, e)) = dense {
        hit(f, 10, "Dense encoded data in a text field", "Trường văn bản chứa dữ liệu mã hoá dày đặc", format!("{len} bytes, {e:.1} bits/byte"));
    }
    let mut segments: Vec<&[u8]> = p.meta.clone();
    segments.extend(p.inflated.iter().map(|(t, _)| t.as_slice()));
    if !mpf { segments.push(tail); }
    if broken { segments.push(b); }
    code_patterns(&segments, b, f);
}

fn code_patterns(segments: &[&[u8]], whole: &[u8], f: &mut Vec<Finding>) {
    let mut found: Vec<&str> = Vec::new();
    for seg in segments.iter().filter(|s| !s.is_empty()) {
        let lower = seg.to_ascii_lowercase();
        // UTF-16 text (EXIF UserComment, XMP in UTF-16) hides ASCII patterns behind NUL bytes.
        let narrow: Vec<u8> = lower.iter().copied().filter(|c| *c != 0).collect();
        // Binary-looking segments (random bytes) contain short patterns by chance: treat them like pixel data.
        let short_ok = entropy(seg) < 7.0;
        found.extend(CODE.iter().filter(|p| (short_ok || p.len() >= 6) && (memmem::find(&lower, p.as_bytes()).is_some() || memmem::find(&narrow, p.as_bytes()).is_some())));
    }
    // Pixel data too: a web shell can survive inside IDAT or JPEG scan data. Only patterns long enough to be
    // meaningless by chance (6+ chars, or "<?php" followed by whitespace).
    let lower = whole.to_ascii_lowercase();
    found.extend(CODE.iter().filter(|p| p.len() >= 6 && memmem::find(&lower, p.as_bytes()).is_some()));
    if memmem::find_iter(&lower, b"<?php").any(|i| lower.get(i + 5).is_some_and(|c| c.is_ascii_whitespace())) { found.push("<?php"); }
    found.sort();
    found.dedup();
    if !found.is_empty() {
        hit(f, 60, "Script or command code hidden in the file", "Có mã script hoặc lệnh giấu trong file", found.join(", "));
    }
}

fn be16(b: &[u8], i: usize) -> Option<usize> { Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize) }
fn be32(b: &[u8], i: usize) -> Option<u32> { Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?)) }
fn le16(b: &[u8], i: usize) -> Option<u64> { Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as u64) }
fn le24(b: &[u8], i: usize) -> Option<u64> { Some(b.get(i..i + 3)?.iter().rev().fold(0u64, |a, c| a << 8 | *c as u64)) }
fn le32(b: &[u8], i: usize) -> Option<u64> { Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as u64) }

fn jpeg<'a>(b: &'a [u8], p: &mut Parsed<'a>) {
    let mut i = 2;
    loop {
        p.end = Some(i);
        match b.get(i) {
            None => { p.damaged.push("JPEG has no end-of-image marker".into()); return; }
            Some(0xFF) => {}
            Some(_) => { p.damaged.push("bytes outside any JPEG segment".into()); return; }
        }
        while b.get(i) == Some(&0xFF) { i += 1; }
        let Some(&m) = b.get(i) else { p.damaged.push("JPEG ends inside a marker".into()); return; };
        i += 1;
        match m {
            0xD9 => { p.end = Some(i); return; }
            0xD0..=0xD7 | 0x01 => continue,
            _ => {
                let Some(len) = be16(b, i).filter(|l| *l >= 2 && i + l <= b.len()) else {
                    p.damaged.push("JPEG segment length runs past the end".into()); p.end = Some(b.len()); return;
                };
                let seg = &b[i + 2..i + len];
                if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                    if let (Some(h), Some(w)) = (be16(seg, 1), be16(seg, 3)) { p.dims = Some((w as u64, h as u64)); }
                }
                if m != 0xDA { p.meta.push(seg); }
                if m == 0xFE || (m == 0xE1 && seg.starts_with(b"http://ns.adobe.com/xap/")) { p.texts.push(seg); }
                i += len;
                if m == 0xDA {
                    // Entropy-coded data ends at the first marker that is not a stuffed 0xFF00 or a restart marker.
                    while i + 1 < b.len() && !(b[i] == 0xFF && b[i + 1] != 0 && !(0xD0..=0xD7).contains(&b[i + 1])) { i += 1; }
                    if i + 1 >= b.len() { p.damaged.push("JPEG ends inside image data".into()); p.end = Some(b.len()); return; }
                }
            }
        }
    }
}

/// zlib text chunks are inflated with a 1 MB cap; more than that is treated as a bomb.
fn inflate(p: &mut Parsed<'_>, data: &[u8], what: &str) {
    match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, 1 << 20) {
        Ok(text) => p.inflated.push((text, what != "iCCP")),
        Err(e) if e.status == miniz_oxide::inflate::TINFLStatus::HasMoreOutput => p.bomb = Some(format!("{what} expands beyond 1 MB")),
        Err(_) => p.damaged.push(format!("{what} cannot be decompressed")),
    }
}

fn png<'a>(b: &'a [u8], p: &mut Parsed<'a>) {
    let mut i = 8;
    loop {
        p.end = Some(i);
        let (Some(len), Some(ty)) = (be32(b, i), b.get(i + 4..i + 8)) else { p.damaged.push("PNG has no IEND chunk".into()); return; };
        let len = len as usize;
        let (Some(data), Some(crc)) = (b.get(i + 8..i + 8 + len), be32(b, i + 8 + len)) else {
            p.damaged.push("PNG chunk length runs past the end".into()); p.end = Some(b.len()); return;
        };
        let name = String::from_utf8_lossy(ty).into_owned();
        if crc32fast::hash(&b[i + 4..i + 8 + len]) != crc { p.damaged.push(format!("bad CRC in {name} chunk")); }
        match ty {
            b"IHDR" => p.dims = be32(data, 0).zip(be32(data, 4)).map(|(w, h)| (w as u64, h as u64)),
            b"IDAT" | b"fdAT" => {}
            b"acTL" => p.frames = be32(data, 0).unwrap_or(0) as u64,
            b"tEXt" => { p.meta.push(data); p.texts.push(data); }
            b"zTXt" | b"iCCP" => {
                p.meta.push(data);
                // keyword \0 method compressed
                if let Some(z) = data.iter().position(|c| *c == 0) { if let Some(rest) = data.get(z + 2..) { inflate(p, rest, &name); } }
            }
            b"iTXt" => {
                p.meta.push(data);
                // keyword \0 flag method lang \0 translated \0 text
                let z = data.iter().position(|c| *c == 0).unwrap_or(data.len());
                if data.get(z + 1) == Some(&1) {
                    let rest = data.get(z + 3..).unwrap_or(&[]);
                    let skip = rest.iter().enumerate().filter(|(_, c)| **c == 0).nth(1).map(|(k, _)| k + 1);
                    if let Some(text) = skip.and_then(|k| rest.get(k..)) { inflate(p, text, &name); }
                }
            }
            _ => p.meta.push(data),
        }
        i += 12 + len;
        if ty == b"IEND" { p.end = Some(i); return; }
    }
}

fn gif_blocks(b: &[u8], i: &mut usize) -> Option<()> {
    loop {
        let n = *b.get(*i)? as usize;
        *i += 1;
        if n == 0 { return Some(()); }
        *i += n;
        if *i > b.len() { return None; }
    }
}

fn gif<'a>(b: &'a [u8], p: &mut Parsed<'a>) {
    p.dims = le16(b, 6).zip(le16(b, 8));
    let mut i = 13;
    if let Some(flags) = b.get(10) { if flags & 0x80 != 0 { i += 3 << ((flags & 7) + 1); } }
    loop {
        p.end = Some(i.min(b.len()));
        match b.get(i) {
            Some(0x3B) => { p.end = Some(i + 1); return; }
            Some(0x21) => {
                let start = i + 2;
                i = start;
                if gif_blocks(b, &mut i).is_none() { p.damaged.push("GIF extension runs past the end".into()); p.end = Some(b.len()); return; }
                p.meta.push(&b[start..i]);
                if b[start - 1] == 0xFE { p.texts.push(&b[start..i]); }
            }
            Some(0x2C) => {
                p.frames += 1;
                let Some(fl) = b.get(i + 9) else { p.damaged.push("GIF frame header cut off".into()); return; };
                i += 10;
                if fl & 0x80 != 0 { i += 3 << ((fl & 7) + 1); }
                i += 1; // LZW minimum code size
                if gif_blocks(b, &mut i).is_none() { p.damaged.push("GIF image data runs past the end".into()); p.end = Some(b.len()); return; }
            }
            None => { p.damaged.push("GIF has no trailer".into()); return; }
            Some(_) => { p.damaged.push("unexpected byte in GIF stream".into()); return; }
        }
    }
}

fn webp<'a>(b: &'a [u8], p: &mut Parsed<'a>) {
    let declared = le32(b, 4).unwrap_or(0) as usize + 8;
    if declared > b.len() { p.damaged.push("RIFF size is larger than the file".into()); }
    let end = declared.min(b.len());
    let mut i = 12;
    while i + 8 <= end {
        let ty = &b[i..i + 4];
        let n = le32(b, i + 4).unwrap_or(0) as usize;
        let Some(data) = b.get(i + 8..i + 8 + n) else { p.damaged.push("WebP chunk runs past the end".into()); break; };
        match ty {
            b"VP8X" => p.dims = le24(data, 4).zip(le24(data, 7)).map(|(w, h)| (w + 1, h + 1)),
            b"VP8L" => p.dims = le32(data, 1).map(|v| ((v & 0x3FFF) + 1, ((v >> 14) & 0x3FFF) + 1)),
            b"VP8 " => p.dims = le16(data, 6).zip(le16(data, 8)).map(|(w, h)| (w & 0x3FFF, h & 0x3FFF)),
            b"ANMF" => p.frames += 1,
            b"ALPH" => {}
            _ => p.meta.push(data),
        }
        i += 8 + n + (n & 1);
    }
    p.end = Some(end);
}

/// AVIF / HEIF boxes; everything but `mdat` is metadata. A box that does not fit ends the image.
fn isobmff<'a>(b: &'a [u8], p: &mut Parsed<'a>) {
    let mut i = 0;
    while let (Some(size), Some(ty)) = (be32(b, i), b.get(i + 4..i + 8)) {
        let (hdr, size) = match size {
            0 => (8, b.len() - i),
            1 => (16, b.get(i + 8..i + 16).map(|s| u64::from_be_bytes(s.try_into().unwrap()) as usize).unwrap_or(0)),
            n => (8, n as usize),
        };
        if size < hdr || size > b.len() - i || !ty.iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ') { break; }
        if ty != b"mdat" { p.meta.push(&b[i + hdr..i + size]); }
        i += size;
    }
    p.end = Some(i);
    p.dims = av1oxide::avif::parse_info(b).ok().map(|x| (x.width as u64, x.height as u64));
}

fn bmp<'a>(b: &'a [u8], p: &mut Parsed<'a>) {
    let declared = le32(b, 2).unwrap_or(0) as usize;
    if (26..=b.len()).contains(&declared) { p.end = Some(declared); } else { p.damaged.push("BMP size field is wrong".into()); }
    p.dims = le32(b, 18).zip(le32(b, 22)).map(|(w, h)| ((w as i32).unsigned_abs() as u64, (h as i32).unsigned_abs() as u64));
}

fn header_dims(b: &[u8], kind: Kind) -> Option<(u64, u64)> {
    let fmt = match kind { Kind::Tiff => image::ImageFormat::Tiff, Kind::Ico => image::ImageFormat::Ico, Kind::Qoi => image::ImageFormat::Qoi, _ => image::ImageFormat::Tga };
    let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(b), fmt).into_dimensions().ok()?;
    Some((w as u64, h as u64))
}

/// Shannon entropy in bits per byte (0 = constant, 8 = random).
fn entropy(b: &[u8]) -> f64 {
    let mut hist = [0usize; 256];
    for c in b { hist[*c as usize] += 1; }
    let n = b.len() as f64;
    hist.iter().filter(|c| **c > 0).map(|c| { let p = *c as f64 / n; -p * p.log2() }).sum()
}

/// True when bytes after IEND are themselves well-formed PNG chunks (some editors write extra chunks or a second
/// IEND there). Their content is still searched for code and hidden files like any other tail.
fn png_chunks_only(mut b: &[u8]) -> bool {
    while !b.is_empty() {
        let Some(len) = be32(b, 0).map(|l| l as usize) else { return false };
        let (Some(body), Some(crc)) = (b.get(4..8 + len), be32(b, 8 + len)) else { return false };
        if !body[..4].iter().all(u8::is_ascii_alphabetic) || crc32fast::hash(body) != crc { return false; }
        b = &b[12 + len..];
    }
    true
}

fn looks_like_svg(b: &[u8]) -> bool {
    let head: Vec<u8> = b.iter().skip_while(|c| c.is_ascii_whitespace() || **c == 0xEF || **c == 0xBB || **c == 0xBF).take(5).map(u8::to_ascii_lowercase).collect();
    head.starts_with(b"<svg") || head.starts_with(b"<?xml") || head.starts_with(b"<!--") || head.starts_with(b"<!doc")
}

/// SVG is text that a browser runs: what makes it dangerous is script, not pixels. Gdra itself only rasterises it
/// (no script runs, no external file is read), but the file is still flagged so it is not opened elsewhere.
fn svg(b: &[u8], f: &mut Vec<Finding>) {
    let t = b.to_ascii_lowercase();
    let has = |s: &str| memmem::find(&t, s.as_bytes()).is_some();
    if has("<script") { hit(f, 60, "SVG contains a script", "SVG có chứa script", "<script>"); }
    if has("javascript:") { hit(f, 60, "SVG contains a javascript: link", "SVG có liên kết javascript:", "javascript:"); }
    if let Some(h) = event_handler(&t) { hit(f, 60, "SVG has an event handler that runs code", "SVG có event handler chạy code", h); }
    if has("<!entity") { hit(f, 60, "SVG declares XML entities (entity bombs, file reads)", "SVG khai báo entity XML (bom entity, đọc file)", "<!ENTITY"); }
    if has("<foreignobject") { hit(f, 20, "SVG embeds HTML (foreignObject)", "SVG nhúng HTML (foreignObject)", "<foreignObject>"); }
    if has("href=\"http") || has("href='http") { hit(f, 20, "SVG loads content from the internet", "SVG tải nội dung từ internet", "href=http…"); }
    if let Some(what) = EMBEDDED.iter().find(|(sig, _)| memmem::find(b, sig).is_some()).map(|(_, w)| *w) {
        hit(f, 100, "A file is hidden inside the SVG", "Có file ẩn trong SVG", what);
    }
}

/// `on…=` attribute (onload, onclick, …) in lower-cased SVG text, e.g. ` onload=`.
fn event_handler(t: &[u8]) -> Option<String> {
    memmem::find_iter(t, b"on").find_map(|i| {
        if i == 0 || !t[i - 1].is_ascii_whitespace() { return None; }
        let name_end = i + 2 + t[i + 2..].iter().take_while(|c| c.is_ascii_lowercase()).count();
        if name_end - i < 5 { return None; } // "on" + at least 3 letters
        let eq = name_end + t[name_end..].iter().take_while(|c| c.is_ascii_whitespace()).count();
        (t.get(eq) == Some(&b'=')).then(|| String::from_utf8_lossy(&t[i..name_end]).into_owned())
    })
}
