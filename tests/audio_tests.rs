//! Integration tests for `media::audio`. Need ffmpeg on PATH or in Gdra's folder; otherwise each test prints "skip: no ffmpeg".
use image_converter::{domain::conversion::AudioFormat, media::{audio, ffmpeg::{self, Tools}}};
use std::{ffi::OsString, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}, time::Duration};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gdra-audio-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A sine WAV with a title tag, made by the found ffmpeg (no binary fixtures in git).
fn tone(t: &Tools, dir: &Path, secs: u32) -> PathBuf {
    let wav = dir.join("tone.wav");
    let mut a: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"].map(OsString::from).to_vec();
    a.push(format!("sine=frequency=440:duration={secs}").into());
    a.extend(["-metadata", "title=Gdra", "-y"].map(OsString::from));
    a.push(format!("file:{}", wav.display()).into());
    ffmpeg::run(&t.ffmpeg, &a, Duration::from_secs(60), &AtomicBool::new(false)).unwrap();
    wav
}

fn temps(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect()
}

fn no() -> AtomicBool { AtomicBool::new(false) }

#[test]
fn wav_to_mp3_and_back() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = tmp("roundtrip");
    let wav = tone(&t, &d, 3);
    let mp3 = audio::convert(&t, &wav, &d, "tone", AudioFormat::Mp3, &no()).unwrap();
    assert_eq!(mp3.extension().unwrap(), "mp3");
    let p = ffmpeg::probe(&t, &mp3, &no()).unwrap();
    assert_eq!(p.audio().next().unwrap().codec, "mp3");
    assert!((p.duration_s.unwrap() - 3.0).abs() <= 0.5, "{:?}", p.duration_s);
    let back = audio::convert(&t, &mp3, &d, "back", AudioFormat::Wav, &no()).unwrap();
    assert_eq!(back.file_name().unwrap(), "back.wav");
    assert_eq!(ffmpeg::probe(&t, &back, &no()).unwrap().audio().next().unwrap().codec, "pcm_s16le");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn mp3_keeps_title_tag() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = tmp("tag");
    let mp3 = audio::convert(&t, &tone(&t, &d, 3), &d, "tone", AudioFormat::Mp3, &no()).unwrap();
    let p = ffmpeg::probe(&t, &mp3, &no()).unwrap();
    assert!(p.tags.contains(&("title".into(), "Gdra".into())), "{:?}", p.tags);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn collision_never_replaces() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = tmp("collide");
    let wav = tone(&t, &d, 3);
    let a = audio::convert(&t, &wav, &d, "tone", AudioFormat::Mp3, &no()).unwrap();
    let b = audio::convert(&t, &wav, &d, "tone", AudioFormat::Mp3, &no()).unwrap();
    assert_eq!(a.file_name().unwrap(), "tone.mp3");
    assert_eq!(b.file_name().unwrap(), "tone (2).mp3");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn truncated_input_fails_cleanly() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = tmp("trunc");
    let mp3 = audio::convert(&t, &tone(&t, &d, 3), &d, "tone", AudioFormat::Mp3, &no()).unwrap();
    let bad = d.join("bad.mp3");
    std::fs::write(&bad, &std::fs::read(&mp3).unwrap()[..200]).unwrap();
    let r = audio::convert(&t, &bad, &d, "bad-out", AudioFormat::Wav, &no());
    assert!(r.is_err(), "{r:?}");
    assert!(temps(&d).is_empty(), "{:?}", temps(&d));
    assert!(!d.join("bad-out.wav").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn cancel_leaves_no_temp() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = tmp("cancel");
    let wav = tone(&t, &d, 600);
    let cancel = AtomicBool::new(false);
    let r = std::thread::scope(|s| {
        s.spawn(|| { std::thread::sleep(Duration::from_millis(300)); cancel.store(true, Ordering::Relaxed); });
        audio::convert(&t, &wav, &d, "tone", AudioFormat::Mp3, &cancel)
    });
    assert_eq!(r, Err("Cancelled".into()));
    assert!(temps(&d).is_empty(), "{:?}", temps(&d));
    let _ = std::fs::remove_dir_all(&d);
}

/// 60 s of tone that goes silent after 5 s, encoded by `codec_args` into `dir/name`. The silence makes the
/// bitrate swing, so ffprobe's bitrate-based duration guess for raw streams is far off (54 s for MP3, 8 s for AAC).
fn sparse(t: &Tools, dir: &Path, name: &str, codec_args: &[&str]) -> PathBuf {
    let out = dir.join(name);
    let mut a: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=60", "-af", "volume=enable='gt(t,5)':volume=0"].map(OsString::from).to_vec();
    a.extend(codec_args.iter().map(OsString::from));
    a.push("-y".into());
    a.push(format!("file:{}", out.display()).into());
    ffmpeg::run(&t.ffmpeg, &a, Duration::from_secs(60), &no()).unwrap();
    out
}

#[test]
fn vbr_mp3_without_xing_converts() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = tmp("vbr");
    let mp3 = sparse(&t, &d, "vbr.mp3", &["-c:a", "libmp3lame", "-q:a", "4", "-write_xing", "0"]);
    let wav = audio::convert(&t, &mp3, &d, "vbr", AudioFormat::Wav, &no()).unwrap();
    let dur = ffmpeg::probe(&t, &wav, &no()).unwrap().duration_s.unwrap();
    assert!((dur - 60.0).abs() <= 0.5, "{dur}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn adts_aac_converts() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = tmp("adts");
    let aac = sparse(&t, &d, "tone.aac", &["-c:a", "aac", "-f", "adts"]);
    let mp3 = audio::convert(&t, &aac, &d, "tone", AudioFormat::Mp3, &no()).unwrap();
    let dur = ffmpeg::probe(&t, &mp3, &no()).unwrap().duration_s.unwrap();
    assert!((dur - 60.0).abs() <= 0.5, "{dur}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn short_output_fails_validation_cleanly() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = tmp("short");
    // A cut-off Matroska file: its header still says 10 s, ffmpeg decodes what is there (~2 s) and exits 0.
    let full = d.join("full.mka");
    let mut a: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "sine=d=10", "-c:a", "pcm_s16le", "-y"].map(OsString::from).to_vec();
    a.push(format!("file:{}", full.display()).into());
    ffmpeg::run(&t.ffmpeg, &a, Duration::from_secs(60), &no()).unwrap();
    let cut = d.join("cut.mka");
    std::fs::write(&cut, &std::fs::read(&full).unwrap()[..200_000]).unwrap();
    // It passes the first probe, so the failure below comes from validating the output.
    let p = ffmpeg::probe(&t, &cut, &no()).unwrap();
    assert!(p.audio().next().is_some() && p.duration_s.is_some_and(|s| (s - 10.0).abs() < 0.1), "{p:?}");
    let r = audio::convert(&t, &cut, &d, "cut-out", AudioFormat::Wav, &no());
    assert_eq!(r, Err("Output failed validation".into()));
    assert!(temps(&d).is_empty(), "{:?}", temps(&d));
    assert!(!d.join("cut-out.wav").exists());
    let _ = std::fs::remove_dir_all(&d);
}
