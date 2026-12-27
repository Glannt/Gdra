//! Image threat scan, phase 1 (docs/image-threat-scan.md): file name, real type, structure walk,
//! payloads hidden in metadata or after the image, size bombs, hash blocklist, optional Defender/ClamAV.
//! Only reads bytes; pixels are never decoded here.
pub mod external;
mod inspect;
pub mod quarantine;
pub mod sandbox;
mod stego;

use crate::domain::reason::Reason;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::{Path, PathBuf}, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict { Clean, Suspicious, Malicious }

/// Score thresholds (docs §4).
pub const SUSPICIOUS: u32 = 20;
pub const MALICIOUS: u32 = 60;

/// One reason for the verdict; `en`/`vi` are the UI texts, `detail` is the evidence.
#[derive(Debug, Clone)]
pub struct Finding { pub score: u32, pub en: &'static str, pub vi: &'static str, pub detail: String }

#[derive(Debug, Clone)]
pub struct ScanReport { pub verdict: Verdict, pub score: u32, pub findings: Vec<Finding>, pub sha256: String }

impl ScanReport {
    /// Nothing was found, but not everything could be looked at: neither clean nor dangerous.
    pub fn is_incomplete(&self) -> bool { self.verdict == Verdict::Clean && self.findings.iter().any(|f| f.en == Reason::NotScanned.key() || f.en == UNREAD) }
}

const UNREAD: &str = "File could not be read";

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Lower-case SHA-256 hex digests of known-bad files.
    pub blocklist: Arc<HashSet<String>>,
    pub defender: bool,
    pub clamav: bool,
    /// App executable used as the decode sandbox; None disables test-decoding.
    pub sandbox: Option<PathBuf>,
    /// Test-decode every file, not only the ones static checks found odd.
    pub deep: bool,
    pub sandbox_limits: sandbox::Limits,
    /// Debug builds: make the worker hang/crash/oom to test the parent (see `sandbox::worker_main`).
    #[doc(hidden)]
    pub worker_test: Option<&'static str>,
}

/// Files are read whole; larger ones are refused so they cannot exhaust the memory.
pub const MAX_BYTES: u64 = 1 << 30;

/// Name, contents and hidden streams of a file whose bytes are already in memory: no hash, antivirus or sandbox.
pub fn scan_loaded(path: &Path, bytes: &[u8]) -> ScanReport {
    let mut f = Vec::new();
    inspect::file_name(path, &mut f);
    f.extend(scan_bytes(path, bytes).findings);
    alternate_streams(path, &mut f);
    finish(f, String::new())
}

pub fn scan(path: &Path, opts: &Options) -> ScanReport {
    let unread = |finding: Finding| {
        let mut f = Vec::new();
        inspect::file_name(path, &mut f);
        f.push(finding);
        finish(f, String::new())
    };
    if let Ok(m) = std::fs::metadata(path) && m.len() > MAX_BYTES {
        return unread(Finding { score: 20, en: "File too large to scan", vi: "File quá lớn để quét", detail: format!("{} MB", m.len() >> 20) });
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return unread(Finding { score: 0, en: UNREAD, vi: "Không đọc được file", detail: e.to_string() }),
    };
    let sha = format!("{:x}", Sha256::digest(&bytes));
    let mut f = scan_loaded(path, &bytes).findings;
    if opts.blocklist.contains(&sha) {
        f.push(Finding { score: 100, en: "File hash is on the blocklist", vi: "Hash của file nằm trong danh sách chặn", detail: sha.clone() });
    }
    if let Some(exe) = &opts.sandbox {
        let score: u32 = f.iter().map(|x| x.score).sum();
        // Files already judged malicious are never decoded; clean ones only in deep mode.
        if score < MALICIOUS && (opts.deep || score > 0) {
            match sandbox::check(exe, path, &opts.sandbox_limits, opts.worker_test) {
                sandbox::Outcome::Abnormal(why) => f.push(Finding { score: 100, en: "Decoding crashed or broke the sandbox limits",
                    vi: "Giải mã bị crash hoặc vượt giới hạn sandbox", detail: why }),
                sandbox::Outcome::Panicked => f.push(Finding { score: 15, en: "The decoder failed unexpectedly", vi: "Bộ giải mã lỗi bất thường", detail: "panic".into() }),
                sandbox::Outcome::Rejected(why) => f.push(Finding { score: 0, en: "The image cannot be decoded", vi: "Không giải mã được ảnh", detail: why }),
                sandbox::Outcome::Decoded { stego: Some(p) } if p > 0.99 => f.push(Finding { score: 5,
                    en: "Pixel data may carry a hidden message (LSB steganography)", vi: "Dữ liệu pixel có thể giấu tin (LSB)", detail: format!("p = {p:.3}") }),
                sandbox::Outcome::NoMemory => f.push(not_scanned("memory".into())),
                sandbox::Outcome::Unavailable(why) => f.push(not_scanned(why)),
                sandbox::Outcome::Decoded { .. } => {}
            }
        }
    }
    if opts.defender && external::defender(path) == Some(true) {
        f.push(Finding { score: 100, en: "Windows Defender reported a threat", vi: "Windows Defender báo có mối đe doạ", detail: "MpCmdRun".into() });
    }
    if opts.clamav && external::clamav(path) == Some(true) {
        f.push(Finding { score: 100, en: "ClamAV reported a threat", vi: "ClamAV báo có mối đe doạ", detail: "clamscan".into() });
    }
    finish(f, sha)
}

fn not_scanned(detail: String) -> Finding {
    let (en, vi) = Reason::NotScanned.label();
    Finding { score: 0, en, vi, detail }
}

/// Content checks only (no file name, hash or antivirus): `path` just supplies the expected extension.
pub fn scan_bytes(path: &Path, bytes: &[u8]) -> ScanReport {
    let mut f = Vec::new();
    inspect::content(path, bytes, &mut f);
    finish(f, String::new())
}

fn finish(findings: Vec<Finding>, sha256: String) -> ScanReport {
    let score: u32 = findings.iter().map(|f| f.score).sum();
    let verdict = if score >= MALICIOUS { Verdict::Malicious } else if score >= SUSPICIOUS { Verdict::Suspicious } else { Verdict::Clean };
    ScanReport { verdict, score, findings, sha256 }
}

/// Scans files in parallel. Malicious ones are moved to quarantine and returned as entries; the others come back
/// with their report, in order, and so does a malicious file that could not be moved.
pub fn triage(files: Vec<PathBuf>, opts: &Options, quarantine_dir: &Path) -> (Vec<(PathBuf, ScanReport)>, Vec<quarantine::Entry>) {
    let reports: Vec<ScanReport> = files.par_iter().map(|f| scan(f, opts)).collect();
    let (mut kept, mut moved) = (Vec::new(), Vec::new());
    for (file, report) in files.into_iter().zip(reports) {
        if report.verdict == Verdict::Malicious && let Ok(entry) = quarantine::quarantine(&file, &report, quarantine_dir) { moved.push(entry); continue; }
        kept.push((file, report));
    }
    (kept, moved)
}

/// `blocklist.txt` next to the quarantine folder: one SHA-256 per line, `#` starts a comment.
pub fn load_blocklist(path: &Path) -> HashSet<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines()
        .map(|l| l.split('#').next().unwrap_or("").trim().to_ascii_lowercase())
        .filter(|l| l.len() == 64).collect()
}

/// Per-user data folder, `%APPDATA%\Gdra\data`. Windows is asked, not the environment, as v0.4.0 did.
pub fn data_dir() -> PathBuf {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY}};
    use std::os::windows::ffi::OsStringExt;
    // SAFETY: on success Windows returns a string that ends in 0 and is ours to free.
    let roaming = unsafe {
        SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DONT_VERIFY, None).map(|p| {
            let path = PathBuf::from(std::ffi::OsString::from_wide(p.as_wide()));
            CoTaskMemFree(Some(p.as_ptr().cast()));
            path
        })
    };
    roaming.map_or_else(|_| PathBuf::from(".gdra"), |p| p.join("Gdra").join("data"))
}

/// One CSV report for the queue and the quarantine (UTF-8 with BOM so Excel reads Vietnamese).
/// Rows: file, status, score, sha256, reasons.
pub fn report_csv(queue: &[(PathBuf, Option<ScanReport>)], quarantined: &[quarantine::Entry]) -> String {
    csv(queue.iter().map(|(path, r)| {
        let path = path.display().to_string();
        match r {
            None => [path, "not scanned".into(), String::new(), String::new(), String::new()],
            Some(r) => [path, format!("{:?}", r.verdict).to_lowercase(), r.score.to_string(), r.sha256.clone(), said(r.findings.iter().map(|f| (f.en, f.detail.as_str())))],
        }
    }), quarantined)
}

/// The same from the cells of each file in the list.
pub fn csv(queue: impl Iterator<Item = [String; 5]>, quarantined: &[quarantine::Entry]) -> String {
    let mut out = String::from("\u{FEFF}file,status,score,sha256,reasons\r\n");
    let moved = quarantined.iter().map(|e| [e.original.display().to_string(), "quarantined".into(), String::new(), e.sha256.clone(), said(e.reasons.iter().map(|(en, _, d)| (en.as_str(), d.as_str())))]);
    for cells in queue.chain(moved) { out += &cells.map(|c| csv_cell(&c)).join(","); out += "\r\n"; }
    out
}

/// Reasons in one cell.
pub fn said<'a>(reasons: impl Iterator<Item = (&'a str, &'a str)>) -> String { reasons.map(|(en, detail)| format!("{en} ({detail})")).collect::<Vec<_>>().join("; ") }

/// Quotes a cell and defuses spreadsheet formulas: file names are attacker-controlled (`=HYPERLINK(...)`).
fn csv_cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// NTFS alternate data streams (`file.png:run.exe`): invisible in Explorer, kept when the file is copied on NTFS.
/// Mark-of-the-web and sync-tool streams are normal; any other is noted, one holding a program is malicious.
#[cfg(windows)]
fn alternate_streams(path: &Path, f: &mut Vec<Finding>) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, Storage::FileSystem::{FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard, WIN32_FIND_STREAM_DATA}};
    const NORMAL: &[&str] = &["Zone.Identifier", "SmartScreen", "AFP_AfpInfo", "AFP_Resource", "encryptable"];
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut names = Vec::new();
    unsafe {
        let mut data: WIN32_FIND_STREAM_DATA = std::mem::zeroed();
        let h = FindFirstStreamW(wide.as_ptr(), FindStreamInfoStandard, &mut data as *mut _ as *mut _, 0);
        if h == INVALID_HANDLE_VALUE { return; }
        loop {
            let len = data.cStreamName.iter().position(|c| *c == 0).unwrap_or(data.cStreamName.len());
            names.push(String::from_utf16_lossy(&data.cStreamName[..len])); // ":name:$DATA"
            if FindNextStreamW(h, &mut data as *mut _ as *mut _) == 0 { break; }
        }
        FindClose(h);
    }
    for full in names {
        let name = full.strip_suffix(":$DATA").unwrap_or(&full).trim_start_matches(':'); // "::$DATA" is the main stream
        if name.is_empty() || NORMAL.contains(&name) || name.starts_with("com.dropbox") { continue; }
        let content = std::fs::read(format!("{}:{name}", path.display())).unwrap_or_default();
        match inspect::contains_dangerous(&content) {
            Some(what) => f.push(Finding { score: 100, en: "A program is hidden in an NTFS data stream", vi: "Có chương trình ẩn trong NTFS data stream",
                detail: format!(":{name} — {what}") }),
            None => f.push(Finding { score: 20, en: "Hidden NTFS data stream attached", vi: "File có NTFS data stream ẩn",
                detail: format!(":{name}, {} bytes", content.len()) }),
        }
    }
}
#[cfg(not(windows))]
fn alternate_streams(_: &Path, _: &mut Vec<Finding>) {}
