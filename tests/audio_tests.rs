//! Integration tests for `media::audio`. Need ffmpeg on PATH or in Gdra's folder; otherwise each test prints "skip: no ffmpeg".
use image_converter::{domain::conversion::AudioFormat, media::{audio, ffmpeg::{self, Tools}}};
use std::{ffi::OsString, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}, time::Duration};

mod common;
use common::dir;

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
    let d = dir("roundtrip");
    let wav = tone(&t, &d, 3);
    let mp3 = audio::convert(&t, &wav, &d, "tone", AudioFormat::Mp3, &no(), &|_| ()).unwrap();
    assert_eq!(mp3.extension().unwrap(), "mp3");
    let p = ffmpeg::probe(&t, &mp3, &no()).unwrap();
    assert_eq!(p.audio().next().unwrap().codec, "mp3");
    assert!((p.duration_s.unwrap() - 3.0).abs() <= 0.5, "{:?}", p.duration_s);
    let back = audio::convert(&t, &mp3, &d, "back", AudioFormat::Wav, &no(), &|_| ()).unwrap();
    assert_eq!(back.file_name().unwrap(), "back.wav");
    assert_eq!(ffmpeg::probe(&t, &back, &no()).unwrap().audio().next().unwrap().codec, "pcm_s16le");
}

#[test]
fn mp3_keeps_title_tag() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = dir("tag");
    let mp3 = audio::convert(&t, &tone(&t, &d, 3), &d, "tone", AudioFormat::Mp3, &no(), &|_| ()).unwrap();
    let p = ffmpeg::probe(&t, &mp3, &no()).unwrap();
    assert!(p.tags.contains(&("title".into(), "Gdra".into())), "{:?}", p.tags);
}

#[test]
fn collision_never_replaces() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = dir("collide");
    let wav = tone(&t, &d, 3);
    let a = audio::convert(&t, &wav, &d, "tone", AudioFormat::Mp3, &no(), &|_| ()).unwrap();
    let b = audio::convert(&t, &wav, &d, "tone", AudioFormat::Mp3, &no(), &|_| ()).unwrap();
    assert_eq!(a.file_name().unwrap(), "tone.mp3");
    assert_eq!(b.file_name().unwrap(), "tone (2).mp3");
}

#[test]
fn truncated_input_fails_cleanly() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = dir("trunc");
    let mp3 = audio::convert(&t, &tone(&t, &d, 3), &d, "tone", AudioFormat::Mp3, &no(), &|_| ()).unwrap();
    let bad = d.join("bad.mp3");
    std::fs::write(&bad, &std::fs::read(&mp3).unwrap()[..200]).unwrap();
    let r = audio::convert(&t, &bad, &d, "bad-out", AudioFormat::Wav, &no(), &|_| ());
    assert!(r.is_err(), "{r:?}");
    assert!(temps(&d).is_empty(), "{:?}", temps(&d));
    assert!(!d.join("bad-out.wav").exists());
}

#[test]
fn cancel_leaves_no_temp() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = dir("cancel");
    let wav = tone(&t, &d, 600);
    let cancel = AtomicBool::new(false);
    let r = std::thread::scope(|s| {
        s.spawn(|| { std::thread::sleep(Duration::from_millis(300)); cancel.store(true, Ordering::Relaxed); });
        audio::convert(&t, &wav, &d, "tone", AudioFormat::Mp3, &cancel, &|_| ())
    });
    assert_eq!(r, Err("Cancelled".into()));
    assert!(temps(&d).is_empty(), "{:?}", temps(&d));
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
    let d = dir("vbr");
    let mp3 = sparse(&t, &d, "vbr.mp3", &["-c:a", "libmp3lame", "-q:a", "4", "-write_xing", "0"]);
    let wav = audio::convert(&t, &mp3, &d, "vbr", AudioFormat::Wav, &no(), &|_| ()).unwrap();
    let dur = ffmpeg::probe(&t, &wav, &no()).unwrap().duration_s.unwrap();
    assert!((dur - 60.0).abs() <= 0.5, "{dur}");
}

#[test]
fn adts_aac_converts() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = dir("adts");
    let aac = sparse(&t, &d, "tone.aac", &["-c:a", "aac", "-f", "adts"]);
    let mp3 = audio::convert(&t, &aac, &d, "tone", AudioFormat::Mp3, &no(), &|_| ()).unwrap();
    let dur = ffmpeg::probe(&t, &mp3, &no()).unwrap().duration_s.unwrap();
    assert!((dur - 60.0).abs() <= 0.5, "{dur}");
}

#[test]
fn short_output_fails_validation_cleanly() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = dir("short");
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
    let r = audio::convert(&t, &cut, &d, "cut-out", AudioFormat::Wav, &no(), &|_| ());
    assert_eq!(r, Err("Output failed validation".into()));
    assert!(temps(&d).is_empty(), "{:?}", temps(&d));
    assert!(!d.join("cut-out.wav").exists());
}

/// The fake FFmpeg stops at 32.5 of 65 seconds.
#[test]
fn a_long_conversion_tells_how_far_it_is() {
    let d = dir("part");
    let fake = |name: &str| { let to = d.join(name); std::fs::copy(Path::new(env!("CARGO_BIN_EXE_gdra")).with_file_name("examples").join("fake_ffmpeg.exe"), &to).unwrap(); to };
    let t = Tools { ffmpeg: fake("ffmpeg.exe"), ffprobe: fake("ffprobe.exe"), source: ffmpeg::Source::Gdra };
    let song = d.join("half.wav");
    std::fs::write(&song, "x").unwrap();
    let told = std::sync::Mutex::new(Vec::new());
    audio::convert(&t, &song, &d, "half", AudioFormat::Mp3, &no(), &|p| told.lock().unwrap().push(p)).unwrap();
    let mut told = told.into_inner().unwrap();
    told.dedup();
    assert!(told.contains(&50) && told.iter().all(|p| *p <= 99), "{told:?}");
}

/// Hours of progress lines are no "too much output", and the real FFmpeg says where it is.
#[test]
fn a_real_conversion_moves_on_to_its_end() {
    let Some(t) = ffmpeg::find() else { eprintln!("skip: no ffmpeg"); return };
    let d = dir("moves");
    let told = std::sync::Mutex::new(Vec::new());
    audio::convert(&t, &tone(&t, &d, 1800), &d, "tone", AudioFormat::Mp3, &no(), &|p| told.lock().unwrap().push(p)).unwrap();
    let mut told = told.into_inner().unwrap();
    told.dedup();
    assert!(told.len() > 2 && told.is_sorted(), "{told:?}");
}
