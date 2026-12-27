//! Audio to MP3/WAV via FFmpeg (`convert.audio.mp3`, `convert.audio.wav`). Output goes to a temp file, is probed, then published.
use super::ffmpeg::{self, Tools};
use crate::domain::{output::Temp, reason::Reason};
use std::{ffi::OsString, path::{Path, PathBuf}, sync::atomic::AtomicBool, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat { Mp3, Wav }

impl AudioFormat {
    pub fn ext(self) -> &'static str { match self { Self::Mp3 => "mp3", Self::Wav => "wav" } }
    pub fn label(self) -> &'static str { match self { Self::Mp3 => "MP3", Self::Wav => "WAV" } }
    pub fn muxer(self) -> &'static str { self.ext() }
    /// The codec a valid output must carry.
    fn codec(self) -> &'static str { match self { Self::Mp3 => "mp3", Self::Wav => "pcm_s16le" } }
    pub fn of_path(p: &Path) -> Option<Self> {
        match p.extension()?.to_str()?.to_ascii_lowercase().as_str() { "mp3" => Some(Self::Mp3), "wav" => Some(Self::Wav), _ => None }
    }
}

/// `file:` + absolute path: a name like `- song.mp3` or `pipe:x` is never read as an option or protocol (SPEC §7).
fn file_arg(p: &Path) -> OsString {
    let mut a = OsString::from("file:");
    a.push(std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
    a
}

/// `stream` is the n-th audio stream (`0:a:n`). `-f` is required because the temp name ends in `.tmp`.
pub fn args(input: &Path, temp: &Path, f: AudioFormat, stream: u32) -> Vec<OsString> {
    // -nostats/-loglevel error: `run` keeps only the end of stderr, so keep the useful part small.
    let mut a: Vec<OsString> = ["-hide_banner", "-nostats", "-loglevel", "error", "-nostdin", "-y", "-i"].map(OsString::from).to_vec();
    a.push(file_arg(input));
    a.extend(["-map".into(), format!("0:a:{stream}").into()]);
    a.extend(["-vn", "-sn", "-dn", "-map_metadata", "0"].map(OsString::from));
    let codec: &[&str] = match f { AudioFormat::Mp3 => &["-c:a", "libmp3lame", "-q:a", "2", "-id3v2_version", "3"], AudioFormat::Wav => &["-c:a", "pcm_s16le"] };
    a.extend(codec.iter().map(OsString::from));
    a.extend(["-f".into(), f.muxer().into(), file_arg(temp)]);
    a
}

/// ffmpeg's stderr (the full path, demuxer addresses, English only) is not for users: a short key the UI translates.
/// "Cancelled" stays, so a cancelled job still reads as cancelled.
fn short(e: String, fallback: Reason) -> String {
    if e == Reason::Cancelled.key() { e } else if e.starts_with("Timed out") { Reason::TookTooLong.key().into() } else { fallback.key().into() }
}

/// Probe, convert the first audio stream into a temp file, validate it by probing, then publish under a free name.
/// Any early return drops `Temp`, which deletes the partial output.
pub fn convert(t: &Tools, input: &Path, dir: &Path, stem: &str, f: AudioFormat, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let src = ffmpeg::probe(t, input, cancel).map_err(|e| short(e, Reason::NotAudio))?;
    if src.audio().next().is_none() { return Err(Reason::NoAudioStream.key().into()); }
    let temp = Temp::new(dir).map_err(|e| e.to_string())?;
    let estimated = estimated_duration(&src.container);
    // shortcut: unknown source duration gets the 60 s floor, so a long file without a duration may time out; pass a size-based guess if that shows up.
    // A bitrate-estimated duration can be far below the decoded length (VBR MP3 without Xing, ADTS AAC), hence 8x there.
    let factor = if estimated { 8.0 } else { 4.0 };
    let timeout = Duration::from_secs_f64(src.duration_s.map_or(60.0, |d| (factor * d).max(60.0)));
    ffmpeg::run(&t.ffmpeg, &args(input, temp.path(), f, 0), timeout, cancel).map_err(|e| short(e, Reason::ConversionFailed))?;
    let invalid = || Reason::BadOutput.key().to_string();
    let out = ffmpeg::probe(t, temp.path(), cancel).map_err(|e| if e == Reason::Cancelled.key() { e } else { invalid() })?;
    let audio: Vec<_> = out.audio().collect();
    let one_ok = audio.len() == 1 && audio[0].codec == f.codec();
    let dur_ok = match (src.duration_s, out.duration_s) {
        // The source duration was only a guess from the bitrate; ffmpeg exit 0 already means it decoded to EOF.
        (_, Some(b)) if estimated => b > 0.0,
        (Some(a), Some(b)) => (a - b).abs() <= (0.02 * a).max(0.5),
        (None, b) => b.is_some(), // nothing to compare against; still require a readable duration
        (Some(_), None) => false,
    };
    if !(one_ok && dur_ok) { return Err(invalid()); }
    temp.publish(dir, stem, f.ext()).map_err(|e| e.to_string())
}

/// Raw and ADTS streams have no duration field, so ffprobe guesses it from the bitrate (wrong for VBR).
/// `container` is ffprobe's `format_name`, possibly a comma list.
fn estimated_duration(container: &str) -> bool {
    container.split(',').any(|c| matches!(c, "mp3" | "aac" | "ac3" | "eac3" | "mp2" | "dts" | "truehd" | "mlp" | "amr"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_become_short_keys() {
        let raw = r"file:C:\Users\x\bad.wav: Invalid data found when processing input".to_string();
        assert_eq!(short(raw, Reason::NotAudio), Reason::NotAudio.key());
        assert_eq!(short("[mp3 @ 0000025178fe6a40] boom".into(), Reason::ConversionFailed), Reason::ConversionFailed.key());
        assert_eq!(short("Timed out after 60 s".into(), Reason::ConversionFailed), Reason::TookTooLong.key());
        assert_eq!(short("Cancelled".into(), Reason::ConversionFailed), "Cancelled");
    }

    #[test]
    fn args_are_safe_for_odd_names() {
        let a = args(Path::new(r"C:\x\- Bài hát số 1.mp3"), Path::new(r"C:\x\.gdra-1-0.tmp"), AudioFormat::Mp3, 0);
        let i = a.iter().position(|s| s == "-i").unwrap();
        assert_eq!(a[i + 1], OsString::from(r"file:C:\x\- Bài hát số 1.mp3"));
        assert!(a.iter().all(|s| !s.to_string_lossy().contains(['"', '\''])));
        let n = a.len();
        assert_eq!((&a[n - 3], &a[n - 2], &a[n - 1]), (&"-f".into(), &"mp3".into(), &OsString::from(r"file:C:\x\.gdra-1-0.tmp")));
        assert!(a.iter().any(|s| s == "0:a:0") && a.iter().any(|s| s == "libmp3lame"));
    }

    #[test]
    fn estimated_containers() {
        assert!(estimated_duration("mp3") && estimated_duration("aac") && estimated_duration("eac3"));
        assert!(!estimated_duration("wav") && !estimated_duration("mov,mp4,m4a,3gp,3g2,mj2") && !estimated_duration("ogg"));
    }

    #[test]
    fn format_names() {
        assert_eq!((AudioFormat::Mp3.ext(), AudioFormat::Mp3.muxer(), AudioFormat::Wav.ext(), AudioFormat::Wav.muxer()), ("mp3", "mp3", "wav", "wav"));
        assert_eq!(AudioFormat::of_path(Path::new("a/B.WAV")), Some(AudioFormat::Wav));
        assert_eq!(AudioFormat::of_path(Path::new("a.mp3")), Some(AudioFormat::Mp3));
        assert_eq!(AudioFormat::of_path(Path::new("a.flac")), None);
    }
}
