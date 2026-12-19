//! ffprobe `-of flat` text -> typed probe. The UI never parses FFmpeg output (SPEC §7).
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind { Audio, Video, Subtitle, Data, Attachment }

#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub index: u32,
    pub kind: StreamKind,
    pub codec: String,
    pub profile: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub channel_layout: Option<String>,
    pub bit_rate: Option<u64>,
    pub language: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub attached_pic: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub container: String,
    pub duration_s: Option<f64>,
    pub bit_rate: Option<u64>,
    /// `format.tags.*`, keys lowercased (ffprobe's case varies by container).
    pub tags: Vec<(String, String)>,
    pub streams: Vec<Stream>,
}

impl Probe {
    pub fn audio(&self) -> impl Iterator<Item = &Stream> {
        self.streams.iter().filter(|s| s.kind == StreamKind::Audio)
    }
}

fn new_stream(index: u32) -> Stream {
    Stream { index, kind: StreamKind::Data, codec: String::new(), profile: None, sample_rate: None, channels: None, channel_layout: None, bit_rate: None, language: None, width: None, height: None, attached_pic: false }
}

/// Strips exactly one surrounding `"` pair, then undoes ffprobe's flat escapes (`\"` `\\` `\n`).
fn unquote(raw: &str) -> String {
    let r = raw.trim();
    let r = r.strip_prefix('"').unwrap_or(r);
    let r = r.strip_suffix('"').unwrap_or(r);
    let mut out = String::with_capacity(r.len());
    let mut it = r.chars();
    while let Some(c) = it.next() {
        if c != '\\' { out.push(c); continue; }
        match it.next() { Some('n') => out.push('\n'), Some(e @ ('"' | '\\')) => out.push(e), Some(o) => { out.push('\\'); out.push(o); } None => out.push('\\') }
    }
    out
}

pub fn parse_flat(text: &str) -> Result<Probe, String> {
    let mut p = Probe { container: String::new(), duration_s: None, bit_rate: None, tags: vec![], streams: vec![] };
    let mut streams: BTreeMap<u32, Stream> = BTreeMap::new();
    for line in text.lines() {
        let Some((key, raw)) = line.split_once('=') else { continue };
        let v = unquote(raw);
        let v = v.as_str();
        let val = (v != "N/A" && !v.is_empty()).then_some(v);
        if let Some(rest) = key.strip_prefix("streams.stream.") {
            let Some((i, k)) = rest.split_once('.') else { continue };
            let Ok(i) = i.parse::<u32>() else { continue };
            let s = streams.entry(i).or_insert_with(|| new_stream(i));
            match k {
                "index" => s.index = val.and_then(|v| v.parse().ok()).unwrap_or(i),
                "codec_name" => s.codec = val.unwrap_or_default().to_string(),
                "codec_type" => s.kind = match val { Some("audio") => StreamKind::Audio, Some("video") => StreamKind::Video, Some("subtitle") => StreamKind::Subtitle, Some("attachment") => StreamKind::Attachment, _ => StreamKind::Data },
                "profile" => s.profile = val.map(Into::into),
                "sample_rate" => s.sample_rate = val.and_then(|v| v.parse().ok()),
                "channels" => s.channels = val.and_then(|v| v.parse().ok()),
                "channel_layout" => s.channel_layout = val.map(Into::into),
                "bit_rate" => s.bit_rate = val.and_then(|v| v.parse().ok()),
                "width" => s.width = val.and_then(|v| v.parse().ok()),
                "height" => s.height = val.and_then(|v| v.parse().ok()),
                "tags.language" => s.language = val.map(Into::into),
                "disposition.attached_pic" => s.attached_pic = val == Some("1"),
                _ => {}
            }
        } else if let Some(k) = key.strip_prefix("format.") {
            match k {
                "format_name" => p.container = val.unwrap_or_default().to_string(),
                "duration" => p.duration_s = val.and_then(|v| v.parse::<f64>().ok()).filter(|d| d.is_finite()),
                "bit_rate" => p.bit_rate = val.and_then(|v| v.parse().ok()),
                _ => if let (Some(t), Some(v)) = (k.strip_prefix("tags."), val) { p.tags.push((t.to_lowercase(), v.to_string())) },
            }
        }
    }
    if p.container.is_empty() { return Err("ffprobe output has no format.format_name".into()); }
    p.streams = streams.into_values().collect();
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MP3: &str = r#"streams.stream.0.index=0
streams.stream.0.codec_name="mp3"
streams.stream.0.codec_type="audio"
streams.stream.0.sample_rate="44100"
streams.stream.0.channels=2
streams.stream.0.channel_layout="stereo"
streams.stream.0.bit_rate="192000"
streams.stream.1.index=1
streams.stream.1.codec_name="mjpeg"
streams.stream.1.codec_type="video"
streams.stream.1.disposition.attached_pic=1
streams.stream.1.tags.comment="Cover (front)"
format.format_name="mp3"
format.duration="185.234000"
format.bit_rate="193000"
"#;

    #[test]
    fn parses_mp3_with_cover() {
        let p = parse_flat(MP3).unwrap();
        assert_eq!(p.container, "mp3");
        assert_eq!(p.duration_s, Some(185.234));
        assert_eq!(p.streams.len(), 2);
        let a = &p.streams[0];
        assert_eq!((a.kind, a.codec.as_str(), a.sample_rate, a.channels), (StreamKind::Audio, "mp3", Some(44100), Some(2)));
        assert!(p.streams[1].attached_pic);
        assert_eq!(p.audio().count(), 1);
    }

    #[test]
    fn na_values_are_none() {
        let p = parse_flat("streams.stream.0.codec_name=\"aac\"\nstreams.stream.0.codec_type=\"audio\"\nstreams.stream.0.bit_rate=\"N/A\"\nstreams.stream.0.sample_rate=\"N/A\"\nformat.format_name=\"mov,mp4,m4a\"\nformat.duration=\"N/A\"\nformat.bit_rate=\"N/A\"\n").unwrap();
        assert_eq!((p.duration_s, p.bit_rate), (None, None));
        assert_eq!((p.streams[0].bit_rate, p.streams[0].sample_rate), (None, None));
    }

    #[test]
    fn language_tag() {
        let p = parse_flat("streams.stream.0.codec_type=\"audio\"\nstreams.stream.0.tags.language=\"vie\"\nformat.format_name=\"matroska,webm\"\nformat.tags.TITLE=\"Bài hát\"\n").unwrap();
        assert_eq!(p.streams[0].language.as_deref(), Some("vie"));
        assert_eq!(p.tags, vec![("title".to_string(), "Bài hát".to_string())]);
    }

    #[test]
    fn quotes_and_escapes_in_values() {
        let p = parse_flat(r#"format.format_name="mp3"
format.tags.title="Song \"Remix\""
format.tags.album="a\\b\nc"
"#).unwrap();
        assert_eq!(p.tags[0].1, "Song \"Remix\"");
        assert_eq!(p.tags[1].1, "a\\b\nc");
    }

    #[test]
    fn non_finite_duration_is_none() {
        for d in ["inf", "nan", "-inf"] {
            let p = parse_flat(&format!("format.format_name=\"x\"\nformat.duration=\"{d}\"\n")).unwrap();
            assert_eq!(p.duration_s, None, "{d}");
        }
    }

    #[test]
    fn unknown_kind_is_data() {
        let p = parse_flat("streams.stream.0.codec_type=\"weird\"\nformat.format_name=\"x\"\n").unwrap();
        assert_eq!(p.streams[0].kind, StreamKind::Data);
    }

    #[test]
    fn empty_or_garbage_is_error() {
        assert!(parse_flat("").is_err());
        assert!(parse_flat("hello").is_err());
    }
}
