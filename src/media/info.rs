//! File information (SPEC S11): file-system facts and, for images, size and the main EXIF fields.
//! File-system timestamps and embedded metadata are kept in separate sections, as the SPEC asks.
use super::{ffmpeg, probe::{Stream, StreamKind}};
use crate::{domain::{capability::detect, context::FileKind}, win::system::local};
use std::{path::Path, sync::atomic::AtomicBool};

/// (section, field, value). Sections: "General", "File system", "Image", "Embedded metadata".
pub type Field = (&'static str, &'static str, String);

pub fn read(path: &Path) -> Vec<Field> {
    let mut out: Vec<Field> = Vec::new();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    out.push(("General", "Name", name));
    out.push(("General", "Type", path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_else(|| "—".into())));
    out.push(("General", "Path", path.display().to_string()));
    if let Ok(m) = std::fs::metadata(path) {
        out.push(("General", "Size", if m.is_dir() { "—".into() } else { format!("{} ({} bytes)", size(m.len()), m.len()) }));
        let when = |t: std::io::Result<std::time::SystemTime>| t.ok().map(stamp).unwrap_or_else(|| "—".into());
        out.push(("File system", "Created", when(m.created())));
        out.push(("File system", "Modified", when(m.modified())));
        out.push(("File system", "Accessed", when(m.accessed())));
        out.push(("File system", "Read-only", if m.permissions().readonly() { "Yes" } else { "No" }.into()));
    }
    if detect(path) == FileKind::Image {
        if let Ok((w, h, _)) = crate::engine::decoder::header(path) { out.push(("Image", "Dimensions", format!("{w} × {h} px"))); }
        match exif(path) {
            Some(raw) => {
                let e = parse_exif(&raw);
                for (k, v) in [("Camera make", e.make), ("Camera model", e.model), ("Taken", e.taken), ("Author", e.artist)] {
                    if let Some(v) = v { out.push(("Embedded metadata", k, v)); }
                }
                out.push(("Embedded metadata", "Location (GPS)", if e.gps { "Present" } else { "None" }.into()));
                out.push(("Embedded metadata", "EXIF block", format!("{} bytes", raw.len())));
            }
            None => out.push(("Embedded metadata", "EXIF block", "None".into())),
        }
    }
    out
}

fn size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let n = bytes as f64;
    if n >= KB * KB * KB { format!("{:.2} GB", n / (KB * KB * KB)) }
    else if n >= KB * KB { format!("{:.2} MB", n / (KB * KB)) }
    else if n >= KB { format!("{:.1} KB", n / KB) }
    else { format!("{bytes} B") }
}

/// True for files whose streams File info should probe (content-based, not the extension).
pub fn is_media(path: &Path) -> bool { matches!(detect(path), FileKind::Audio | FileKind::Video) }

/// The value of "Streams" when they cannot be read without FFmpeg.
pub const NEEDS_FFMPEG: &str = "FFmpeg is needed";

/// Container and streams via ffprobe. Slow, so callers run it off the UI thread; `cancel` kills the probe.
/// A missing FFmpeg or a failed probe is shown as a field, never fatal.
pub fn media(path: &Path, cancel: &AtomicBool) -> Vec<Field> {
    let mut out: Vec<Field> = Vec::new();
    let Some(t) = ffmpeg::cached() else {
        out.push(("Media", "Streams", NEEDS_FFMPEG.into()));
        return out;
    };
    match ffmpeg::probe_within(&t, path, std::time::Duration::from_secs(10), cancel) {
        Err(e) => out.push(("Media", "Error", probe_error(&e).into())),
        Ok(p) => {
            out.push(("Media", "Container", container_name(&p.container)));
            if let Some(d) = p.duration_s { out.push(("Media", "Duration", duration(d))); }
            if let Some(b) = p.bit_rate { out.push(("Media", "Bit rate", kbps(b))); }
            for (key, field) in [("title", "Title"), ("artist", "Artist"), ("album", "Album")] {
                if let Some((_, v)) = p.tags.iter().find(|(k, _)| k == key) { out.push(("Media", field, v.clone())); }
            }
            for s in &p.streams {
                let kind = match s.kind {
                    _ if s.attached_pic => "Cover art",
                    StreamKind::Audio => "Audio", StreamKind::Video => "Video", StreamKind::Subtitle => "Subtitle", StreamKind::Data => "Data", StreamKind::Attachment => "Attachment",
                };
                out.push(("Streams", kind, stream_line(s)));
            }
        }
    }
    out
}

/// ffprobe's stderr (demuxer addresses, the full path, English only) is not for users: a short key the UI translates.
fn probe_error(e: &str) -> &'static str {
    if e.starts_with("Timed out") { "Took too long to read" } else { "Not a readable media file" }
}

/// ffprobe's demuxer list (`mov,mp4,m4a,3gp,3g2,mj2`) as a name people know; unknown ones: the first item, uppercased.
fn container_name(raw: &str) -> String {
    let known = match raw {
        "mov,mp4,m4a,3gp,3g2,mj2" => "MP4/M4A", "matroska,webm" => "Matroska/WebM", "ogg" => "Ogg", "asf" => "ASF (WMA/WMV)",
        "aac" => "AAC (ADTS)", "flac" => "FLAC", "wav" => "WAV", "mp3" => "MP3", "avi" => "AVI", "aiff" => "AIFF",
        _ => return raw.split(',').next().unwrap_or(raw).to_uppercase(),
    };
    known.into()
}

/// `pcm_s16le` -> `PCM 16-bit`; other codec ids stay as ffprobe names them.
fn codec_name(c: &str) -> String {
    match c {
        "pcm_u8" => "PCM 8-bit", "pcm_s16le" | "pcm_s16be" => "PCM 16-bit", "pcm_s24le" | "pcm_s24be" => "PCM 24-bit",
        "pcm_s32le" | "pcm_s32be" => "PCM 32-bit", "pcm_f32le" | "pcm_f32be" => "PCM 32-bit float", "pcm_f64le" | "pcm_f64be" => "PCM 64-bit float",
        c => c,
    }.into()
}

/// Common ISO 639-2 stream languages by their own name (same in every UI language); others stay as the code.
fn language(code: &str) -> &str {
    match code {
        "vie" => "Tiếng Việt", "eng" => "English", "fra" | "fre" => "Français", "deu" | "ger" => "Deutsch", "spa" => "Español",
        "ita" => "Italiano", "por" => "Português", c => c,
    }
}

/// `m:ss`, or `h:mm:ss` from one hour.
fn duration(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn kbps(b: u64) -> String { format!("{} kb/s", (b as f64 / 1000.0).round()) }

/// `#0 mp3 · 44.1 kHz · stereo · 192 kb/s · Tiếng Việt`; parts that ffprobe did not report, and language `und`, are skipped.
fn stream_line(s: &Stream) -> String {
    let mut parts = vec![format!("#{} {}", s.index, codec_name(&s.codec))];
    if let Some(r) = s.sample_rate {
        let k = r as f64 / 1000.0;
        parts.push(if r % 1000 == 0 { format!("{} kHz", r / 1000) } else { format!("{k:.1} kHz") });
    }
    match (s.channels, &s.channel_layout) {
        (Some(1), _) => parts.push("mono".into()),
        (Some(2), _) => parts.push("stereo".into()),
        (_, Some(l)) => parts.push(l.clone()),
        (Some(n), None) => parts.push(format!("{n} ch")),
        _ => {}
    }
    if let (Some(w), Some(h)) = (s.width, s.height) { parts.push(format!("{w}×{h}")); }
    if let Some(b) = s.bit_rate { parts.push(kbps(b)); }
    if let Some(l) = s.language.as_deref().filter(|l| *l != "und") { parts.push(language(l).into()); }
    parts.join(" · ")
}

fn exif(path: &Path) -> Option<Vec<u8>> {
    use image::ImageDecoder;
    let mut d = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    d.exif_metadata().ok().flatten()
}

/// On the clock of this PC.
fn stamp(t: std::time::SystemTime) -> String {
    let t = local(t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute)
}

#[derive(Default, Debug, PartialEq)]
pub struct Exif { pub make: Option<String>, pub model: Option<String>, pub taken: Option<String>, pub artist: Option<String>, pub gps: bool }

/// Reads IFD0 of a TIFF-structured EXIF block. Bounds-checked: a corrupt block yields fewer fields, never a panic.
pub fn parse_exif(b: &[u8]) -> Exif {
    let mut e = Exif::default();
    let b = b.strip_prefix(b"Exif\0\0").unwrap_or(b);
    let le = match b.get(..2) { Some(b"II") => true, Some(b"MM") => false, _ => return e };
    let u16_at = |o: usize| b.get(o..o + 2).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) });
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| { let a = [s[0], s[1], s[2], s[3]]; if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) } });
    let Some(ifd) = u32_at(4).map(|v| v as usize) else { return e };
    let Some(n) = u16_at(ifd) else { return e };
    for k in 0..n.min(512) as usize {
        let at = ifd + 2 + k * 12;
        let (Some(tag), Some(kind), Some(count), Some(value)) = (u16_at(at), u16_at(at + 2), u32_at(at + 4), u32_at(at + 8)) else { break };
        let text = || -> Option<String> {
            if kind != 2 { return None; }
            let count = count as usize;
            let start = if count <= 4 { at + 8 } else { value as usize };
            let s = b.get(start..start.checked_add(count)?)?;
            let s = String::from_utf8_lossy(s).trim_end_matches('\0').trim().to_string();
            (!s.is_empty()).then_some(s)
        };
        match tag {
            0x010F => e.make = text(),
            0x0110 => e.model = text(),
            0x0132 => e.taken = text(),
            0x013B => e.artist = text(),
            0x8825 => e.gps = true,
            _ => {}
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes() { assert_eq!([512, 1024, 5 << 20, 3 << 30].map(size), ["512 B", "1.0 KB", "5.00 MB", "3.00 GB"]); }

    #[test]
    fn exif_fields_and_gps() {
        // Little-endian TIFF: IFD0 at 8 with Make "Gdra" (inline), Model "TestCam1" (offset 50), GPS pointer.
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        b.extend_from_slice(&3u16.to_le_bytes());
        b.extend_from_slice(&[0x0F, 0x01, 2, 0, 4, 0, 0, 0]); b.extend_from_slice(b"Gdra");
        b.extend_from_slice(&[0x10, 0x01, 2, 0, 9, 0, 0, 0]); b.extend_from_slice(&50u32.to_le_bytes());
        b.extend_from_slice(&[0x25, 0x88, 4, 0, 1, 0, 0, 0]); b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(50, 0);
        b.extend_from_slice(b"TestCam1\0");
        let e = parse_exif(&b);
        assert_eq!(e.make.as_deref(), Some("Gdra"));
        assert_eq!(e.model.as_deref(), Some("TestCam1"));
        assert!(e.gps);
        // Truncated / garbage input never panics.
        for cut in 0..b.len() { let _ = parse_exif(&b[..cut]); }
        assert_eq!(parse_exif(b"garbage"), Exif::default());
    }

    /// The old dialog of the queue showed them for every format that Gdra opens.
    #[test]
    fn every_image_format_has_dimensions() {
        let d = std::env::temp_dir().join(format!("gdra-info-size-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let img = image::DynamicImage::new_rgb8(40, 30);
        img.save(d.join("a.png")).unwrap();
        img.save(d.join("a.avif")).unwrap();
        std::fs::write(d.join("a.webp"), &*webp::Encoder::from_image(&img).unwrap().encode(80.0)).unwrap();
        std::fs::write(d.join("a.svg"), "<svg xmlns='http://www.w3.org/2000/svg' width='2000' height='1500'/>").unwrap();
        let of = |name: &str| read(&d.join(name)).into_iter().find(|f| f.1 == "Dimensions").map(|f| f.2);
        for name in ["a.png", "a.avif", "a.webp"] { assert_eq!(of(name).as_deref(), Some("40 × 30 px"), "{name}"); }
        assert_eq!(of("a.svg").as_deref(), Some("2000 × 1500 px"));
        // What the file is, not what it is called.
        for (from, to) in [("a.png", "photo"), ("a.avif", "photo.dat"), ("a.webp", "photo.txt"), ("a.svg", "drawing")] {
            std::fs::copy(d.join(from), d.join(to)).unwrap();
            assert_eq!(of(to), of(from), "{to}");
        }
        std::fs::write(d.join("b.jpg"), "%PDF-1.7\n").unwrap();
        assert!(read(&d.join("b.jpg")).iter().all(|f| f.0 != "Image" && f.0 != "Embedded metadata"), "a PDF");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn times_are_those_of_this_pc() {
        let t = local(1_700_000_000);
        assert_eq!(stamp(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)), format!("2023-11-{} {:02}:{:02}", t.day, t.hour, t.minute));
    }

    fn mp3_stream() -> Stream {
        Stream { index: 0, kind: StreamKind::Audio, codec: "mp3".into(), profile: None, sample_rate: Some(44100), channels: Some(2), channel_layout: Some("stereo".into()), bit_rate: Some(192_000), language: None, width: None, height: None, attached_pic: false }
    }

    #[test]
    fn stream_line_format() {
        assert_eq!(stream_line(&mp3_stream()), "#0 mp3 · 44.1 kHz · stereo · 192 kb/s");
        let s = Stream { sample_rate: Some(48000), channels: Some(1), language: Some("vie".into()), ..mp3_stream() };
        assert_eq!(stream_line(&s), "#0 mp3 · 48 kHz · mono · 192 kb/s · Tiếng Việt");
        let s = Stream { channels: Some(6), channel_layout: Some("5.1".into()), ..mp3_stream() };
        assert!(stream_line(&s).contains("· 5.1 ·"));
        let s = Stream { channels: Some(3), channel_layout: None, ..mp3_stream() };
        assert!(stream_line(&s).contains("· 3 ch ·"));
        let v = Stream { index: 1, kind: StreamKind::Video, codec: "mjpeg".into(), sample_rate: None, channels: None, channel_layout: None, bit_rate: None, width: Some(500), height: Some(300), attached_pic: true, ..mp3_stream() };
        assert_eq!(stream_line(&v), "#1 mjpeg · 500×300");
    }

    #[test]
    fn friendly_names_and_und() {
        assert_eq!(container_name("mov,mp4,m4a,3gp,3g2,mj2"), "MP4/M4A");
        assert_eq!(container_name("matroska,webm"), "Matroska/WebM");
        assert_eq!(container_name("mp3"), "MP3");
        assert_eq!(container_name("foo,bar"), "FOO");
        assert_eq!(codec_name("pcm_s16le"), "PCM 16-bit");
        assert_eq!(codec_name("aac"), "aac");
        let s = Stream { language: Some("und".into()), codec: "pcm_s16le".into(), ..mp3_stream() };
        assert_eq!(stream_line(&s), "#0 PCM 16-bit · 44.1 kHz · stereo · 192 kb/s");
    }

    #[test]
    fn probe_errors_are_short_keys() {
        let raw = "[mp3 @ 0000025178fe6a40] Failed to find two consecutive MPEG audio frames.\nfile:C:\\x\\fake.mp3: Invalid data found when processing input";
        assert_eq!(probe_error(raw), "Not a readable media file");
        assert_eq!(probe_error("Timed out after 10 s"), "Took too long to read");
    }

    #[test]
    fn duration_format() {
        assert_eq!(duration(185.234), "3:05");
        assert_eq!(duration(3725.0), "1:02:05");
        assert_eq!(duration(0.4), "0:00");
    }

    /// Needs ffmpeg on PATH; skipped otherwise. Generates a short mp3 and reads it through `read`.
    #[test]
    fn read_media_fields_for_mp3() {
        let Some(t) = ffmpeg::cached() else { println!("skip: no ffmpeg"); return };
        let d = std::env::temp_dir().join(format!("gdra-info-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("t.mp3");
        let args: Vec<std::ffi::OsString> = ["-f", "lavfi", "-i", "sine=d=2", "-y", "-b:a", "128k"].map(Into::into).to_vec();
        let mut args = args;
        args.push(format!("file:{}", f.display()).into());
        ffmpeg::run(&t.ffmpeg, &args, std::time::Duration::from_secs(20), &AtomicBool::new(false)).unwrap();
        let fields = media(&f, &AtomicBool::new(false));
        let _ = std::fs::remove_dir_all(&d);
        let get = |s: &str, k: &str| fields.iter().find(|x| x.0 == s && x.1 == k).map(|x| x.2.clone());
        assert_eq!(get("Media", "Container").as_deref(), Some("MP3"));
        assert_eq!(get("Media", "Duration").as_deref(), Some("0:02"));
        assert!(get("Streams", "Audio").is_some_and(|v| v.starts_with("#0 mp3 · ")), "{fields:?}");
    }
}
