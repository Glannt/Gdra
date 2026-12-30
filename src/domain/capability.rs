//! File capability detection (SPEC §5.2, REQ-CAP-01): what a file really is, from its first bytes. The extension
//! only decides when the bytes are not recognised (plain text formats, TGA) or to tell ZIP-based Office files from
//! plain archives. A PDF renamed `.jpg` is a PDF: image operations are not offered for it.
use super::context::FileKind;
use std::path::Path;

/// Extensions of the audio files that get audio operations.
pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "wav", "wma", "flac", "ogg", "opus"];

/// Bytes read from the start of each file. Enough for every signature below; cheap even for thousands of files.
const HEAD: usize = 64;

/// Kind of the file at `path` (not a folder). Unreadable files fall back to the extension.
pub fn detect(path: &Path) -> FileKind {
    use std::io::Read;
    let mut head = [0u8; HEAD];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    from_bytes(&head[..n]).map(|k| refine(k, path)).unwrap_or_else(|| by_extension(path))
}

/// Kind from the first bytes, `None` when nothing matches.
pub fn from_bytes(b: &[u8]) -> Option<FileKind> {
    let at = |o: usize, s: &[u8]| b.get(o..o + s.len()) == Some(s);
    if image::guess_format(b).is_ok_and(|f| f != image::ImageFormat::Tga) { return Some(FileKind::Image); }
    if at(4, b"ftyp") {
        // ISO media: the brand tells photo (AVIF/HEIC), audio (M4A) and video (MP4/MOV) apart.
        let brand = b.get(8..12).unwrap_or_default();
        return Some(match brand {
            b"avif" | b"avis" | b"heic" | b"heix" | b"mif1" | b"msf1" => FileKind::Image,
            b"M4A " | b"M4B " | b"M4P " => FileKind::Audio,
            _ => FileKind::Video,
        });
    }
    if at(0, b"RIFF") {
        return match b.get(8..12) { Some(b"WAVE") => Some(FileKind::Audio), Some(b"AVI ") => Some(FileKind::Video), _ => None };
    }
    Some(match () {
        _ if at(0, b"%PDF-") => FileKind::Pdf,
        _ if at(0, b"PK\x03\x04") || at(0, b"PK\x05\x06") || at(0, b"Rar!\x1a\x07") || at(0, b"7z\xBC\xAF\x27\x1C") || at(0, b"\x1F\x8B") || at(257, b"ustar") => FileKind::Archive,
        _ if at(0, b"\x1A\x45\xDF\xA3") || at(0, b"\x30\x26\xB2\x75") => FileKind::Video, // Matroska/WebM, ASF/WMV
        _ if at(0, b"ID3") || at(0, b"fLaC") || at(0, b"OggS") || (b.len() > 1 && b[0] == 0xFF && b[1] & 0xE0 == 0xE0) => FileKind::Audio,
        _ if at(0, b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") || at(0, b"{\\rtf") => FileKind::Document,
        _ if is_svg(b) => FileKind::Image,
        _ => return None,
    })
}

/// After a byte order mark and blanks an SVG begins with its element. One that begins with a comment is known by its extension.
pub fn is_svg(b: &[u8]) -> bool {
    let text: Vec<u8> = b.iter().skip_while(|c| c.is_ascii_whitespace() || **c == 0xEF || **c == 0xBB || **c == 0xBF).take(4).map(u8::to_ascii_lowercase).collect();
    text == b"<svg"
}

/// ZIP is also the container of DOCX/XLSX/PPTX/ODT, and OLE of MSI: the extension picks among those.
fn refine(kind: FileKind, path: &Path) -> FileKind {
    let office = matches!(ext(path).as_str(), "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "doc" | "xls" | "ppt");
    if matches!(kind, FileKind::Archive | FileKind::Document) && office { return FileKind::Document; }
    // M4A files often carry the generic brand mp42/isom, which from_bytes calls Video.
    // ASF holds both WMA and WMV; from_bytes calls it Video.
    if kind == FileKind::Video && matches!(ext(path).as_str(), "m4a" | "m4b" | "wma") { return FileKind::Audio; }
    kind
}

fn ext(path: &Path) -> String { path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase() }

/// Fallback for formats without a signature (TGA, plain text, SVG starting with a comment) or unreadable files.
pub fn by_extension(path: &Path) -> FileKind {
    match ext(path).as_str() {
        _ if crate::domain::conversion::is_supported_image(path) => FileKind::Image,
        "pdf" => FileKind::Pdf,
        "zip" | "tar" | "gz" | "tgz" | "7z" | "rar" => FileKind::Archive,
        "mp4" | "mkv" | "wmv" | "mov" | "avi" | "webm" => FileKind::Video,
        e if AUDIO_EXTENSIONS.contains(&e) => FileKind::Audio,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "txt" | "rtf" => FileKind::Document,
        _ => FileKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures() {
        let cases: [(&[u8], FileKind); 12] = [
            (b"\x89PNG\r\n\x1a\n....", FileKind::Image),
            (b"\0\0\0\x1cftypavif\0\0", FileKind::Image),
            (b"\0\0\0\x18ftypisom\0\0", FileKind::Video),
            (b"\0\0\0\x18ftypM4A \0\0", FileKind::Audio),
            (b"RIFF\0\0\0\0WAVEfmt ", FileKind::Audio),
            (b"RIFF\0\0\0\0WEBPVP8 ", FileKind::Image),
            (b"%PDF-1.7\n", FileKind::Pdf),
            (b"PK\x03\x04\x14\0", FileKind::Archive),
            (b"\x1A\x45\xDF\xA3\x01", FileKind::Video),
            (b"ID3\x04\0\0", FileKind::Audio),
            (b"\xEF\xBB\xBF <svg xmlns=", FileKind::Image),
            (b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1", FileKind::Document),
        ];
        for (b, k) in cases { assert_eq!(from_bytes(b), Some(k), "{:?}", String::from_utf8_lossy(b)); }
        assert_eq!(from_bytes(b"hello"), None);
    }

    #[test]
    fn m4a_with_generic_brand_is_audio() {
        let d = std::env::temp_dir().join(format!("gdra-m4a-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let bytes = b"\0\0\0\x18ftypmp42\0\0\0\0";
        std::fs::write(d.join("song.m4a"), bytes).unwrap();
        std::fs::write(d.join("clip.mp4"), bytes).unwrap();
        assert_eq!(detect(&d.join("song.m4a")), FileKind::Audio);
        assert_eq!(detect(&d.join("clip.mp4")), FileKind::Video);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn asf_is_audio_only_as_wma() {
        let d = std::env::temp_dir().join(format!("gdra-asf-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let bytes = b"\x30\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\x00\xAA\x00\x62\xCE\x6C";
        std::fs::write(d.join("song.wma"), bytes).unwrap();
        std::fs::write(d.join("clip.wmv"), bytes).unwrap();
        assert_eq!(detect(&d.join("song.wma")), FileKind::Audio);
        assert_eq!(detect(&d.join("clip.wmv")), FileKind::Video);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn contents_beat_the_extension() {
        let d = std::env::temp_dir().join(format!("gdra-cap-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let fake = d.join("holiday.jpg");
        std::fs::write(&fake, b"%PDF-1.4 PIXELFORGE-TEST").unwrap();
        assert_eq!(detect(&fake), FileKind::Pdf);
        let docx = d.join("report.docx");
        std::fs::write(&docx, b"PK\x03\x04 PIXELFORGE-TEST").unwrap();
        assert_eq!(detect(&docx), FileKind::Document);
        let zip = d.join("photos.zip");
        std::fs::write(&zip, b"PK\x03\x04 PIXELFORGE-TEST").unwrap();
        assert_eq!(detect(&zip), FileKind::Archive);
        let notes = d.join("notes.txt");
        std::fs::write(&notes, b"plain text").unwrap();
        assert_eq!(detect(&notes), FileKind::Document, "no signature: extension decides");
        let _ = std::fs::remove_dir_all(d);
    }
}
