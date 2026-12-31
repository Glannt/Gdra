//! Find and run FFmpeg (ROADMAP decision C). Gdra's own copy in `%LOCALAPPDATA%\Gdra\ffmpeg\bin` wins over
//! one on `PATH`. Every run is an argument vector in a Job Object (SPEC §7), so cancel or a hang kills the child.
use super::probe::{self, Probe};
use std::{ffi::OsString, io::{BufRead, BufReader, Read}, os::windows::process::CommandExt, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Arc, atomic::{AtomicBool, AtomicU64, Ordering}}, time::{Duration, Instant}};

#[derive(Debug, Clone, PartialEq)]
pub struct Tools { pub ffmpeg: PathBuf, pub ffprobe: PathBuf, pub source: Source }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source { Gdra, Path }

/// Per-user, never next to the exe.
pub fn own_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Gdra").join("ffmpeg")
}

pub fn find() -> Option<Tools> { find_in(&own_dir(), &path_dirs()) }

/// `find` once in the life of a worker: it costs ~100-200 ms, too much per item of a batch.
pub fn cached() -> Option<Tools> {
    static FOUND: std::sync::OnceLock<Option<Tools>> = std::sync::OnceLock::new();
    FOUND.get_or_init(find).clone()
}

fn path_dirs() -> Vec<PathBuf> { std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default() }

fn exe(name: &str) -> String { format!("{name}{}", std::env::consts::EXE_SUFFIX) }

/// The testable core of `find`: `own\bin` first, then each PATH dir that has both tools and a working ffmpeg.
pub fn find_in(own: &Path, path_dirs: &[PathBuf]) -> Option<Tools> {
    let own = std::iter::once((own.join("bin"), Source::Gdra));
    // Only absolute dirs: an empty or relative PATH entry resolves against the CWD, a binary-planting hole (SPEC §7).
    own.chain(path_dirs.iter().map(|d| (d.clone(), Source::Path))).filter(|(d, _)| d.is_absolute()).find_map(|(dir, source)| {
        let t = Tools { ffmpeg: dir.join(exe("ffmpeg")), ffprobe: dir.join(exe("ffprobe")), source };
        let works = t.ffmpeg.is_file() && t.ffprobe.is_file()
            && run(&t.ffmpeg, &["-version".into()], Duration::from_secs(5), &AtomicBool::new(false))
                .is_ok_and(|out| out.lines().next().is_some_and(|l| l.starts_with("ffmpeg version")));
        works.then_some(t)
    })
}

/// Runs `exe` and returns its stdout. Both pipes drain on threads so a chatty child cannot block on a full pipe.
pub fn run(exe: &Path, args: &[OsString], timeout: Duration, cancel: &AtomicBool) -> Result<String, String> {
    run_reading(exe, args, timeout, cancel, |p| read_bounded(p, STDOUT_CAP, false), &|| ())
}

/// `run` for an FFmpeg with `-progress pipe:1`: `at` hears again and again how many microseconds of the result are there.
pub fn run_told(exe: &Path, args: &[OsString], timeout: Duration, cancel: &AtomicBool, at: &dyn Fn(u64)) -> Result<(), String> {
    let now = Arc::new(AtomicU64::new(0));
    let set = now.clone();
    let read = move |p| {
        // It is a few lines each half second, for hours: nothing of it is kept.
        for line in BufReader::new(p).split(b'\n').map_while(Result::ok) {
            if let Some(us) = std::str::from_utf8(&line).ok().and_then(|l| l.strip_prefix("out_time_us=")?.trim().parse().ok()) { set.store(us, Ordering::Relaxed); }
        }
        (Vec::new(), false)
    };
    run_reading(exe, args, timeout, cancel, read, &|| at(now.load(Ordering::Relaxed))).map(|_| ())
}

type Pipe = Box<dyn Read + Send>;

/// `read_out` gets the stdout to its end, `tick` is called while `exe` runs.
fn run_reading(exe: &Path, args: &[OsString], timeout: Duration, cancel: &AtomicBool, read_out: impl FnOnce(Pipe) -> (Vec<u8>, bool) + Send + 'static, tick: &dyn Fn()) -> Result<String, String> {
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn().map_err(|e| format!("Cannot start {}: {e}", exe.display()))?;
    // 2 processes: Scoop/Chocolatey put a shim exe on PATH that spawns the real ffmpeg.
    // shortcut: the child runs briefly before it joins the job, so a shim that spawns at once may leave the real binary outside it; add a suspended start if that matters.
    let job = match crate::security::sandbox::job::confine(&child, 1 << 30, 2) {
        Ok(j) => j,
        Err(e) => { let _ = child.kill(); let _ = child.wait(); return Err(e); }
    };
    fn drain(p: Option<impl Read + Send + 'static>, read: impl FnOnce(Pipe) -> (Vec<u8>, bool) + Send + 'static) -> std::thread::JoinHandle<(String, bool)> {
        std::thread::spawn(move || {
            let (buf, over) = p.map_or((Vec::new(), false), |p| read(Box::new(p)));
            (String::from_utf8_lossy(&buf).into_owned(), over)
        })
    }
    let out = drain(child.stdout.take(), read_out);
    let err = drain(child.stderr.take(), |p| read_bounded(p, STDERR_KEEP, true));
    let start = Instant::now();
    let status = loop {
        let stop = if cancel.load(Ordering::Relaxed) { Some(crate::domain::reason::Reason::Cancelled.key().to_string()) }
            else if start.elapsed() > timeout { Some(format!("Timed out after {} s", timeout.as_secs_f64())) }
            else { None };
        if let Some(why) = stop {
            job.kill_all();
            let _ = child.kill(); let _ = child.wait(); return Err(why);
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => { tick(); std::thread::sleep(Duration::from_millis(50)); }
            Err(e) => { let _ = child.kill(); return Err(e.to_string()); }
        }
    };
    let ((out, too_big), (err, _)) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if !status.success() { Err(tail(&err, status.code().unwrap_or(-1))) }
    else if too_big { Err("Output too large".into()) }
    else { Ok(out) }
}

/// Stdout carries ffprobe's report (a few KB) or `-version`; more than this is not something Gdra asked for.
const STDOUT_CAP: usize = 8 << 20;
/// Stderr is only read for its tail; a corrupt long file can log hundreds of KB.
const STDERR_KEEP: usize = 64 << 10;

/// Reads `r` to EOF (so the child never blocks on a full pipe) but stores at most `cap` bytes:
/// the last ones if `keep_end`, else the first. The flag says whether bytes were dropped.
fn read_bounded(mut r: impl Read, cap: usize, keep_end: bool) -> (Vec<u8>, bool) {
    let (mut buf, mut chunk, mut over) = (Vec::new(), [0u8; 8192], false);
    loop {
        let n = match r.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if keep_end {
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > cap { over = true; buf.drain(..buf.len() - cap); }
        } else {
            let room = cap - buf.len();
            buf.extend_from_slice(&chunk[..n.min(room)]);
            over |= n > room;
        }
    }
    (buf, over)
}

/// The last 5 non-empty stderr lines, at most their last 300 chars: enough to name the problem, small enough for a toast.
fn tail(stderr: &str, code: i32) -> String {
    let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() { return format!("exit code {code}"); }
    let s = lines[lines.len().saturating_sub(5)..].join("\n");
    s.chars().skip(s.chars().count().saturating_sub(300)).collect()
}

/// Streams and container of `input`. The `file:` prefix stops a name like `-x` or `pipe:` being read as an option or protocol.
pub fn probe(t: &Tools, input: &Path, cancel: &AtomicBool) -> Result<Probe, String> { probe_within(t, input, Duration::from_secs(30), cancel) }

/// `probe` with a caller-chosen timeout (File info must not hang its window for 30 s).
pub fn probe_within(t: &Tools, input: &Path, timeout: Duration, cancel: &AtomicBool) -> Result<Probe, String> {
    let mut file = OsString::from("file:");
    file.push(std::path::absolute(input).map_err(|e| e.to_string())?);
    let mut args: Vec<OsString> = ["-v", "error", "-show_format", "-show_streams", "-of", "flat", "-i"].map(OsString::from).to_vec();
    args.push(file);
    probe::parse_flat(&run(&t.ffprobe, &args, timeout, cancel)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, path::PathBuf, sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant}};

    /// The PATH dir that holds a working ffmpeg, found the same way `find` does (no env overrides).
    fn path_tools() -> Option<Tools> {
        let t = find_in(&std::env::temp_dir().join("gdra-no-such-dir"), &path_dirs());
        if t.is_none() { println!("skip: no ffmpeg"); }
        t
    }
    fn tmp(name: &str) -> crate::common::Dir { crate::common::dir(&format!("ffmpeg-test-{name}")) }
    /// `-re` paces input in real time; without it ffmpeg renders 600 s of sine into null in well under 500 ms.
    fn sine() -> Vec<OsString> { ["-re", "-f", "lavfi", "-i", "sine=d=600", "-f", "null", "-"].map(OsString::from).to_vec() }

    #[test]
    fn find_prefers_own_copy() {
        let Some(t) = path_tools() else { return };
        // Under target/ (cargo runs tests in the crate root), so the same working copy also has a relative path.
        let rel = PathBuf::from(format!("target/gdra-ffmpeg-own-{}", std::process::id()));
        let own = std::path::absolute(&rel).unwrap();
        let _ = std::fs::remove_dir_all(&own);
        let bin = own.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for e in std::fs::read_dir(t.ffmpeg.parent().unwrap()).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_file() { std::fs::copy(e.path(), bin.join(e.file_name())).unwrap(); }
        }
        // A Chocolatey/Scoop shim (CI) does not work once copied away from its real binary: nothing to test then.
        if find_in(&own, &[]).is_none() { eprintln!("skip: PATH ffmpeg is a shim"); let _ = std::fs::remove_dir_all(&own); return; }
        let found = find_in(&own, &[t.ffmpeg.parent().unwrap().to_path_buf()]).expect("found");
        assert_eq!(found.source, Source::Gdra);
        assert!(found.ffmpeg.starts_with(&own) && found.ffmpeg.is_absolute() && found.ffprobe.is_absolute());
        // Relative or empty dirs resolve against the CWD (binary planting), so working tools there still do not count.
        let nowhere = std::env::temp_dir().join("gdra-no-such-dir");
        assert!(find_in(&rel, &[]).is_none());
        assert!(find_in(&nowhere, &[rel.join("bin"), PathBuf::new()]).is_none());
        let _ = std::fs::remove_dir_all(&own);
    }

    #[test]
    fn broken_tool_is_not_found() {
        let d = tmp("broken");
        let bin = d.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(exe("ffmpeg")), b"").unwrap();
        std::fs::write(bin.join(exe("ffprobe")), b"").unwrap();
        assert!(find_in(&d, &[]).is_none());
        assert!(find_in(&std::env::temp_dir().join("gdra-no-such-dir"), &[bin]).is_none());
    }

    #[test]
    fn cancel_kills_child() {
        let Some(t) = path_tools() else { return };
        let cancel = AtomicBool::new(false);
        let start = Instant::now();
        let r = std::thread::scope(|s| {
            s.spawn(|| { std::thread::sleep(Duration::from_millis(300)); cancel.store(true, Ordering::Relaxed); });
            run(&t.ffmpeg, &sine(), Duration::from_secs(60), &cancel)
        });
        assert_eq!(r, Err("Cancelled".into()));
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    }

    /// Like a Chocolatey/Scoop shim: `cmd` starts the program that really holds the output file. Right after a cancel
    /// that file must be free to delete, or `output::Temp` leaves a `.gdra-*.tmp` behind (seen on CI).
    #[test]
    fn cancel_frees_the_file_a_shims_child_holds() {
        let d = tmp("shim");
        let cmd = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        let one = |name: String| {
            let out = d.join(name);
            let cancel = AtomicBool::new(false);
            let args: Vec<OsString> = ["/d", "/c", "ping", "-n", "30", "127.0.0.1", ">"].map(OsString::from).into_iter().chain([out.clone().into()]).collect();
            let r = std::thread::scope(|s| {
                s.spawn(|| { while std::fs::metadata(&out).map_or(true, |m| m.len() == 0) { std::thread::sleep(Duration::from_millis(5)); } cancel.store(true, Ordering::Relaxed); });
                run(&cmd, &args, Duration::from_secs(20), &cancel)
            });
            assert_eq!(r, Err("Cancelled".into()));
            std::fs::remove_file(&out).map_err(|e| e.to_string())
        };
        let one = &one;
        let failed: Vec<String> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..8).map(|t| s.spawn(move || (0..10).filter_map(|i| one(format!("{t}-{i}.txt")).err()).collect::<Vec<_>>())).collect();
            threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
        });
        assert!(failed.is_empty(), "{} of 80 files still held: {:?}", failed.len(), failed.first());
    }

    #[test]
    fn timeout_kills_child() {
        let Some(t) = path_tools() else { return };
        let r = run(&t.ffmpeg, &sine(), Duration::from_millis(500), &AtomicBool::new(false));
        assert!(r.as_ref().is_err_and(|e| e.starts_with("Timed out")), "{r:?}");
    }

    #[test]
    fn failure_returns_stderr_tail() {
        let Some(t) = path_tools() else { return };
        let r = run(&t.ffmpeg, &["-i".into(), "file:Z:/gdra/none.wav".into()], Duration::from_secs(10), &AtomicBool::new(false));
        let e = r.unwrap_err();
        assert!(!e.is_empty() && e.len() <= 300 && e.lines().count() <= 5, "{e}");
    }

    #[test]
    fn probe_reads_odd_name() {
        let Some(t) = path_tools() else { return };
        let d = tmp("probe");
        let wav = d.join("- Bài hát số 1.wav");
        let mut make: Vec<OsString> = ["-f", "lavfi", "-i", "sine=d=1", "-y"].map(OsString::from).to_vec();
        make.push(OsString::from(format!("file:{}", wav.display())));
        run(&t.ffmpeg, &make, Duration::from_secs(20), &AtomicBool::new(false)).unwrap();
        let p = probe(&t, &wav, &AtomicBool::new(false)).unwrap();
        assert_eq!(p.container, "wav");
        assert_eq!(p.streams[0].kind, crate::media::probe::StreamKind::Audio);
    }

    #[test]
    fn tail_keeps_last_five_lines() {
        assert_eq!(tail("a\n\nb\nc\nd\ne\nf\n", 9), "b\nc\nd\ne\nf");
        assert_eq!(tail("", 2), "exit code 2");
        assert_eq!(tail(&"x".repeat(500), 1).chars().count(), 300);
        let long = format!("{}ồ end", "a".repeat(400));
        let t = tail(&long, 1);
        assert!(t.chars().count() == 300 && t.ends_with("ồ end"), "{t}");
    }

    #[test]
    fn read_bounded_keeps_the_end_or_the_start() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let (end, over) = read_bounded(&data[..], STDERR_KEEP, true);
        assert!(over && end.len() == STDERR_KEEP && end[..] == data[data.len() - STDERR_KEEP..]);
        let (start, over) = read_bounded(&data[..], 1000, false);
        assert!(over && start[..] == data[..1000]);
        assert_eq!(read_bounded(&b"small"[..], 1000, false), (b"small".to_vec(), false));
    }
}
