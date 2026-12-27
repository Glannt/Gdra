//! Downloads the pinned LGPL FFmpeg build into `own_dir()` (ROADMAP decision C), only when the user asks.
//! The zip is checked by SHA-256, then only the tools, their DLLs and the licence are unpacked.
use super::ffmpeg::{self, Tools};
use crate::domain::reason::Reason;
use sha2::{Digest, Sha256};
use std::{ffi::OsString, fs, io, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, time::Duration};

pub struct Pinned { pub url: &'static str, pub sha256: &'static str, pub size: u64, pub version: &'static str, pub source: &'static str, pub licence: &'static str }

/// BtbN's LGPL shared build: `--enable-version3 --enable-libmp3lame`, no `--enable-gpl`. The exes need the DLLs beside them.
pub const BUILD: Pinned = Pinned {
    url: "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-12-18-12-47/ffmpeg-n9.1-55-g7b14643730-win64-lgpl-shared-9.1.zip",
    sha256: "df8dc661e5fcfe83ded255c2bd48114db3491e12c10553f54761ea18eebcbc6f",
    size: 82_626_756,
    version: "9.1",
    source: "https://github.com/BtbN/FFmpeg-Builds",
    licence: "LGPL-3.0-or-later",
};

/// How far an installation is; `Downloading` has the bytes that are there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step { Downloading(u64), Verifying, Extracting }

pub struct Progress { pub got: u64, pub total: u64, pub state: State }

#[derive(Debug, Clone, PartialEq)]
pub enum State { Downloading, Verifying, Extracting, Done(Tools), Failed(String), Cancelled }

/// Downloads and installs on its own thread; poll the returned progress each frame.
pub fn start(cancel: Arc<AtomicBool>) -> Arc<Mutex<Progress>> {
    let progress = Arc::new(Mutex::new(Progress { got: 0, total: BUILD.size, state: State::Downloading }));
    let p = progress.clone();
    std::thread::spawn(move || {
        let report = |step| set(&p, |p| match step {
            Step::Downloading(got) => p.got = got,
            Step::Verifying => p.state = State::Verifying,
            Step::Extracting => p.state = State::Extracting,
        });
        let state = match install(&report, &cancel) {
            Ok(t) => State::Done(t),
            Err(_) if cancel.load(Ordering::Relaxed) => State::Cancelled,
            Err(e) => State::Failed(e),
        };
        set(&p, |p| p.state = state);
    });
    progress
}

fn set(p: &Mutex<Progress>, f: impl FnOnce(&mut Progress)) { f(&mut p.lock().unwrap_or_else(|e| e.into_inner())) }

/// Deletes Gdra's own copy (not one on PATH).
pub fn remove() -> io::Result<()> {
    let r = match fs::remove_dir_all(ffmpeg::own_dir()) { Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()), r => r };
    ffmpeg::forget();
    r
}

/// Always the System32 copy: a `curl.exe` found on PATH or in the CWD could be planted (SPEC §7).
fn curl() -> Result<PathBuf, String> {
    let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir")).map(PathBuf::from).filter(|r| r.is_absolute());
    root.map(|r| r.join("System32").join("curl.exe")).filter(|c| c.is_file())
        .ok_or_else(|| "curl.exe not found (needs Windows 10 1803 or later)".into())
}

pub const DAMAGED: &str = "The download was damaged. Try again.";

/// curl's stderr (`curl: (28) Failed to connect to … after 20002 ms…`) as a short key the prompt translates.
/// Exit codes: https://curl.se/libcurl/c/libcurl-errors.html. "Cancelled" and Gdra's own messages stay as they are.
pub fn curl_reason(e: &str) -> String {
    let code = e.split_once("curl: (").and_then(|(_, r)| r.split_once(')')).and_then(|(n, _)| n.parse::<u32>().ok())
        .or_else(|| e.strip_prefix("exit code ").and_then(|n| n.trim().parse().ok()));
    match code {
        Some(6 | 7) => "No connection. Check the network and try again.".into(),
        Some(28) => "The connection timed out. Try again.".into(),
        Some(22) => "The server refused the download. Try again later.".into(),
        Some(35 | 60) => "A secure connection could not be made.".into(),
        Some(63) => "The file is larger than expected.".into(),
        Some(n) => format!("Download failed (code {n})."),
        None if e.starts_with("Timed out") => "The download took too long. Try again.".into(),
        None => e.into(),
    }
}

/// The zip and the folder it is unpacked to. Beside `own_dir()`, so the final rename stays on one volume.
fn partial() -> (PathBuf, PathBuf) { let own = ffmpeg::own_dir(); (own.with_file_name("ffmpeg-download.zip.partial"), own.with_extension("partial")) }

/// Deletes what an installation that was ended left behind.
pub fn clean() {
    let (zip, folder) = partial();
    let _ = fs::remove_file(zip);
    let _ = fs::remove_dir_all(folder);
}

/// Downloads, checks and unpacks. Any failure leaves nothing behind.
pub fn install(report: &(dyn Fn(Step) + Sync), cancel: &AtomicBool) -> Result<Tools, String> {
    let own = ffmpeg::own_dir();
    fs::create_dir_all(own.parent().ok_or("No folder for FFmpeg")?).map_err(|e| e.to_string())?;
    clean();
    let (zip, partial) = partial();
    let r = download(report, &zip, cancel).and_then(|sha256| {
        report(Step::Verifying);
        verify(&zip, &sha256)?;
        report(Step::Extracting);
        extract(&zip, &partial)
    });
    let _ = fs::remove_file(&zip);
    if r.is_err() || cancel.load(Ordering::Relaxed) { let _ = fs::remove_dir_all(&partial); }
    r?;
    if cancel.load(Ordering::Relaxed) { return Err(Reason::Cancelled.key().into()); }
    // An older or broken copy in `own` is replaced; `find` already rejected it or the user chose to download.
    let _ = fs::remove_dir_all(&own);
    if let Err(e) = fs::rename(&partial, &own) { let _ = fs::remove_dir_all(&partial); return Err(e.to_string()); }
    ffmpeg::forget();
    ffmpeg::find_in(&own, &[]).ok_or_else(|| "The downloaded FFmpeg does not run".into())
}

/// The answer is the hash the file must have.
fn download(report: &(dyn Fn(Step) + Sync), zip: &Path, cancel: &AtomicBool) -> Result<String, String> {
    #[cfg(debug_assertions)]
    if let Some(from) = std::env::var_os(TEST_ZIP) { return pretend(Path::new(&from), report, zip, cancel); }
    let curl = curl()?;
    let args = curl_args(zip);
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| while !done.load(Ordering::Relaxed) {
            let got = fs::metadata(zip).map(|m| m.len()).unwrap_or(0);
            report(Step::Downloading(got.min(BUILD.size)));
            std::thread::sleep(Duration::from_millis(200));
        });
        let r = ffmpeg::run(&curl, &args, Duration::from_secs(15 * 60), cancel);
        done.store(true, Ordering::Relaxed);
        r.map(|_| BUILD.sha256.into()).map_err(|e| curl_reason(&e))
    })
}

/// Tests and debug runs never use the network: this variable names a zip that is copied instead. Its hash is in the
/// file `<zip>.sha256`. Without the zip it is as without a network; one named `slow…` never ends.
#[cfg(debug_assertions)]
pub const TEST_ZIP: &str = "GDRA_TEST_FFMPEG";
#[cfg(debug_assertions)]
fn pretend(from: &Path, report: &(dyn Fn(Step) + Sync), zip: &Path, cancel: &AtomicBool) -> Result<String, String> {
    fs::copy(from, zip).map_err(|_| curl_reason("curl: (6)"))?;
    report(Step::Downloading(BUILD.size * 2 / 5));
    while from.file_name().is_some_and(|n| n.to_string_lossy().starts_with("slow")) {
        if cancel.load(Ordering::Relaxed) { return Err(Reason::Cancelled.key().into()); }
        std::thread::sleep(Duration::from_millis(20));
    }
    fs::read_to_string(from.with_added_extension("sha256")).map_err(|e| e.to_string())
}

/// HTTPS only, also on redirects; gives up on a dead link (20 s to connect) or a stalled one (under 1 KB/s for 60 s).
/// The size cap is the pinned size plus 1 MiB: a bigger file cannot match the hash anyway.
fn curl_args(zip: &Path) -> Vec<OsString> {
    let max = (BUILD.size + (1 << 20)).to_string();
    let mut args: Vec<OsString> = ["-L", "--fail", "--silent", "--show-error", "--proto", "=https", "--proto-redir", "=https",
        "--connect-timeout", "20", "--speed-limit", "1024", "--speed-time", "60", "--max-filesize", &max, "-o"].map(OsString::from).to_vec();
    args.extend([zip.as_os_str().to_owned(), BUILD.url.into()]);
    args
}

/// Checks `zip` against `sha256`, then unpacks it into `dest`. Any failure leaves no `dest`.
pub fn verify_and_extract(zip: &Path, sha256: &str, dest: &Path) -> Result<(), String> {
    verify(zip, sha256)?;
    extract(zip, dest).inspect_err(|_| { let _ = fs::remove_dir_all(dest); })
}

/// Streams the file through the hash: the 83 MB zip is never held in memory.
fn verify(zip: &Path, sha256: &str) -> Result<(), String> {
    let mut h = Sha256::new();
    io::copy(&mut fs::File::open(zip).map_err(|e| e.to_string())?, &mut h).map_err(|e| e.to_string())?;
    if format!("{:x}", h.finalize()).eq_ignore_ascii_case(sha256) { Ok(()) } else { Err(DAMAGED.into()) }
}

/// Strips the one top-level folder and keeps `bin/ffmpeg.exe`, `bin/ffprobe.exe`, `bin/*.dll` and `LICENSE.txt`.
fn extract(zip: &Path, dest: &Path) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(fs::File::open(zip).map_err(|e| e.to_string())?).map_err(|e| format!("Not a readable zip: {e}"))?;
    fs::create_dir(dest).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut entry = z.by_index(i).map_err(|e| e.to_string())?;
        // Zip-slip: every entry is checked, also the ones skipped below.
        let Some(path) = entry.enclosed_name() else { return Err(format!("Unsafe path in archive: {}", entry.name().unwrap_or_default())) };
        if entry.is_dir() || entry.is_symlink() { continue; }
        let rel: PathBuf = path.components().skip(1).collect();
        let name = rel.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let in_bin = rel.parent().is_some_and(|d| d == Path::new("bin"));
        let keep = rel == Path::new("LICENSE.txt") || in_bin && (name.ends_with(".dll") || name == "ffmpeg.exe" || name == "ffprobe.exe");
        if !keep { continue; }
        let out = dest.join(&rel);
        if let Some(d) = out.parent() { fs::create_dir_all(d).map_err(|e| e.to_string())?; }
        // Bounded by the download's own --max-filesize; the hash pins the content, so no extra size cap here.
        io::copy(&mut entry, &mut fs::File::create_new(&out).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{io::Write, path::PathBuf};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gdra-install-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    /// A zip at `dir/t.zip` with these entries (each holding its own name); returns its path and SHA-256.
    fn make_zip(dir: &Path, names: &[&str]) -> (PathBuf, String) {
        let path = dir.join("t.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for n in names {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(n.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        let sha = format!("{:x}", Sha256::digest(std::fs::read(&path).unwrap()));
        (path, sha)
    }
    fn files_under(root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() { stack.push(p) } else { out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")) }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn curl_errors_become_short_messages() {
        let raw = "curl: (28) Failed to connect to github.com port 443 after 20002 ms: Could not connect to server";
        assert_eq!(curl_reason(raw), "The connection timed out. Try again.");
        assert!(curl_reason("curl: (6) Could not resolve host: github.com").starts_with("No connection"));
        assert!(curl_reason("x\ncurl: (22) The requested URL returned error: 404").starts_with("The server refused"));
        assert_eq!(curl_reason("curl: (63) Maximum file size exceeded"), "The file is larger than expected.");
        assert_eq!(curl_reason("curl: (56) Recv failure"), "Download failed (code 56).");
        assert_eq!(curl_reason("exit code 7"), "No connection. Check the network and try again.");
        assert_eq!(curl_reason("Cancelled"), "Cancelled");
        assert!(!curl_reason(raw).contains("github.com"));
    }

    #[test]
    fn curl_is_https_only_bounded_and_capped_near_pinned_size() {
        let args: Vec<String> = curl_args(Path::new("z.zip")).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let after = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str());
        assert_eq!(after("--proto"), Some("=https"));
        assert_eq!(after("--proto-redir"), Some("=https"));
        assert_eq!(after("--connect-timeout"), Some("20"));
        assert_eq!((after("--speed-limit"), after("--speed-time")), (Some("1024"), Some("60")));
        let max: u64 = after("--max-filesize").unwrap().parse().unwrap();
        assert!(max > BUILD.size && max <= BUILD.size + (1 << 20));
        assert_eq!(args[args.len() - 2..], ["z.zip".to_string(), BUILD.url.to_string()]);
    }

    #[test]
    fn bad_hash_leaves_nothing() {
        let d = tmp("hash");
        let (zip, _) = make_zip(&d, &["ffmpeg-x/bin/ffmpeg.exe"]);
        let dest = d.join("out");
        assert!(verify_and_extract(&zip, &"0".repeat(64), &dest).is_err());
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn extracts_only_tools_and_licence() {
        let d = tmp("filter");
        let (zip, sha) = make_zip(&d, &["ffmpeg-x/bin/ffmpeg.exe", "ffmpeg-x/bin/ffprobe.exe", "ffmpeg-x/bin/ffplay.exe",
            "ffmpeg-x/bin/avcodec-63.dll", "ffmpeg-x/LICENSE.txt", "ffmpeg-x/doc/a.html", "ffmpeg-x/include/x.h"]);
        let dest = d.join("out");
        verify_and_extract(&zip, &sha, &dest).unwrap();
        assert_eq!(files_under(&dest), ["LICENSE.txt", "bin/avcodec-63.dll", "bin/ffmpeg.exe", "bin/ffprobe.exe"]);
        assert_eq!(std::fs::read(dest.join("bin/ffmpeg.exe")).unwrap(), b"ffmpeg-x/bin/ffmpeg.exe");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The real pinned zip, if one was downloaded by hand: `GDRA_FFMPEG_ZIP=<path> cargo test -- --ignored pinned_zip`.
    #[test]
    #[ignore]
    fn pinned_zip_installs_working_tools() {
        let Some(zip) = std::env::var_os("GDRA_FFMPEG_ZIP").map(PathBuf::from).filter(|p| p.is_file()) else { println!("skip: no GDRA_FFMPEG_ZIP"); return };
        let d = tmp("pinned");
        verify_and_extract(&zip, BUILD.sha256, &d.join("own")).unwrap();
        assert!(d.join("own/LICENSE.txt").is_file());
        let t = ffmpeg::find_in(&d.join("own"), &[]).expect("extracted tools run");
        assert_eq!(t.source, ffmpeg::Source::Gdra);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn zip_slip_rejected() {
        let d = tmp("slip");
        let (zip, sha) = make_zip(&d, &["ffmpeg-x/bin/ffmpeg.exe", "../evil.exe"]);
        let dest = d.join("out");
        assert!(verify_and_extract(&zip, &sha, &dest).is_err());
        assert!(!dest.exists() && !d.join("evil.exe").exists()); // where ../evil.exe from out/ would land
        let _ = std::fs::remove_dir_all(&d);
    }
}
