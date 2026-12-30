//! Image threat scan, phase 1 (docs/image-threat-scan.md): file name, real type, structure walk,
//! payloads hidden in metadata or after the image, size bombs, hash blocklist, optional Defender/ClamAV.
//! Only reads bytes; pixels are never decoded here.
pub mod external;
mod inspect;
pub mod quarantine;
pub mod sandbox;
mod stego;

use crate::domain::{reason::Reason, registry::Text};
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

impl Finding {
    fn new(score: u32, (en, vi): Text, detail: impl Into<String>) -> Self { Self { score, en, vi, detail: detail.into() } }
}

/// All that a scan can say. The history file keeps the English text, so a window looks up the other one here.
pub const TEXTS: &[Text] = &[
    ("File name hides its real extension (Unicode direction override)", "Tên file giấu đuôi thật (ký tự đảo chiều Unicode)"),
    ("Invisible characters in the file name", "Tên file có ký tự vô hình"),
    ("Executable file extension", "Đuôi file thực thi"),
    ("Executable extension inside the file name", "Tên file chứa đuôi thực thi"),
    ("Reserved Windows device name", "Tên thiết bị dành riêng của Windows"),
    ("Not an image: the content is another file type", "Không phải ảnh: nội dung là loại file khác"),
    ("Content is not a recognised image format", "Nội dung không phải định dạng ảnh nhận dạng được"),
    ("Extension does not match the real format", "Đuôi file không khớp định dạng thật"),
    ("Damaged or non-standard structure", "Cấu trúc hỏng hoặc không chuẩn"),
    ("Decompression bomb", "Bom giải nén"),
    ("Image size is a decompression bomb risk", "Kích thước ảnh có nguy cơ bom giải nén"),
    ("Too many animation frames", "Quá nhiều khung hình động"),
    ("A hidden file or code follows the image data (polyglot)", "Có file hoặc mã ẩn nằm sau dữ liệu ảnh (polyglot)"),
    ("Unknown data after the end of the image", "Dữ liệu lạ sau điểm kết thúc ảnh"),
    ("A file is hidden inside the image", "Có file ẩn nằm bên trong ảnh"),
    ("Dense encoded data in a text field", "Trường văn bản chứa dữ liệu mã hoá dày đặc"),
    ("Script or command code hidden in the file", "Có mã script hoặc lệnh giấu trong file"),
    ("SVG contains a script", "SVG có chứa script"),
    ("SVG contains a javascript: link", "SVG có liên kết javascript:"),
    ("SVG has an event handler that runs code", "SVG có event handler chạy code"),
    ("SVG declares XML entities (entity bombs, file reads)", "SVG khai báo entity XML (bom entity, đọc file)"),
    ("SVG embeds HTML (foreignObject)", "SVG nhúng HTML (foreignObject)"),
    ("SVG loads content from the internet", "SVG tải nội dung từ internet"),
    ("A file is hidden inside the SVG", "Có file ẩn trong SVG"),
    ("File too large to scan", "File quá lớn để quét"),
    (UNREAD, "Không đọc được file"),
    ("File hash is on the blocklist", "Hash của file nằm trong danh sách chặn"),
    ("Decoding crashed or broke the sandbox limits", "Giải mã bị crash hoặc vượt giới hạn sandbox"),
    ("The decoder failed unexpectedly", "Bộ giải mã lỗi bất thường"),
    ("The image cannot be decoded", "Không giải mã được ảnh"),
    ("Pixel data may carry a hidden message (LSB steganography)", "Dữ liệu pixel có thể giấu tin (LSB)"),
    ("Windows Defender reported a threat", "Windows Defender báo có mối đe doạ"),
    ("ClamAV reported a threat", "ClamAV báo có mối đe doạ"),
    ("A program is hidden in an NTFS data stream", "Có chương trình ẩn trong NTFS data stream"),
    ("Hidden NTFS data stream attached", "File có NTFS data stream ẩn"),
];

/// From `TEXTS`. Used only in `const`, so a text that is not there does not compile.
const fn text(en: &str) -> Text {
    let mut i = 0;
    while i < TEXTS.len() {
        let (a, b) = (TEXTS[i].0.as_bytes(), en.as_bytes());
        let mut n = 0;
        while n < a.len() && n < b.len() && a[n] == b[n] { n += 1; }
        if n == a.len() && n == b.len() { return TEXTS[i]; }
        i += 1;
    }
    panic!("not in TEXTS")
}

/// The detail of these is a message of a library or of Gdra for its developers, not evidence: only the CSV has it.
pub const NO_EVIDENCE: &[&str] = &["Damaged or non-standard structure", "Decoding crashed or broke the sandbox limits", "The decoder failed unexpectedly", "The image cannot be decoded", Reason::NotScanned.key()];

/// The evidence of these is the name of the file.
pub const NAMED: &[&str] = &["File name hides its real extension (Unicode direction override)", "Invisible characters in the file name", "Executable file extension", "Executable extension inside the file name", "Reserved Windows device name"];

/// The words in all other evidence that are not names, numbers or code. What is missing here reads the same in both languages.
pub const EVIDENCE: &[Text] = &[
    (" bytes", " byte"), (" bits/byte", " bit/byte"), (" frames", " khung hình"), (" saved as ", " lưu với đuôi "), (" expands beyond ", " bung ra hơn "),
    ("ZIP / JAR / Office archive", "Tệp nén ZIP / JAR / Office"), ("RAR archive", "Tệp nén RAR"), ("7-Zip archive", "Tệp nén 7-Zip"), ("Windows cabinet (CAB)", "Tệp nén Windows (CAB)"),
    ("PDF document", "Tài liệu PDF"), ("RTF document", "Tài liệu RTF"), ("Office / MSI document (OLE)", "Tài liệu Office / MSI (OLE)"), ("XML / SVG document", "Tài liệu XML / SVG"),
    ("Windows executable (PE)", "Tệp thực thi Windows (PE)"), ("Linux executable (ELF)", "Tệp thực thi Linux (ELF)"), ("Windows shortcut (LNK)", "Lối tắt Windows (LNK)"),
    ("PHP script", "Script PHP"), ("Unix shell script", "Script shell Unix"), ("SVG with possible script", "SVG có thể chứa script"), ("HTML page", "Trang HTML"), ("HTML application (HTA)", "Ứng dụng HTML (HTA)"),
];

/// The detail is an `io::Error`.
pub const UNREAD: &str = "File could not be read";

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
        return unread(Finding::new(20, const { text("File too large to scan") }, format!("{} MB", m.len() >> 20)));
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return unread(Finding::new(0, const { text(UNREAD) }, e.to_string())),
    };
    let sha = format!("{:x}", Sha256::digest(&bytes));
    let mut f = scan_loaded(path, &bytes).findings;
    if opts.blocklist.contains(&sha) {
        f.push(Finding::new(100, const { text("File hash is on the blocklist") }, sha.clone()));
    }
    if let Some(exe) = &opts.sandbox {
        let score: u32 = f.iter().map(|x| x.score).sum();
        // Files already judged malicious are never decoded; clean ones only in deep mode.
        if score < MALICIOUS && (opts.deep || score > 0) {
            match sandbox::check(exe, path, &opts.sandbox_limits, opts.worker_test) {
                sandbox::Outcome::Abnormal(why) => f.push(Finding::new(100, const { text("Decoding crashed or broke the sandbox limits") }, why)),
                sandbox::Outcome::Panicked => f.push(Finding::new(15, const { text("The decoder failed unexpectedly") }, "panic")),
                sandbox::Outcome::Rejected(why) => f.push(Finding::new(0, const { text("The image cannot be decoded") }, why)),
                sandbox::Outcome::Decoded { stego: Some(p) } if p > 0.99 => f.push(Finding::new(5, const { text("Pixel data may carry a hidden message (LSB steganography)") }, format!("p = {p:.3}"))),
                sandbox::Outcome::NoMemory => f.push(not_scanned("memory".into())),
                sandbox::Outcome::Unavailable(why) => f.push(not_scanned(why)),
                sandbox::Outcome::Decoded { .. } => {}
            }
        }
    }
    if opts.defender && external::defender(path) == Some(true) {
        f.push(Finding::new(100, const { text("Windows Defender reported a threat") }, "MpCmdRun"));
    }
    if opts.clamav && external::clamav(path) == Some(true) {
        f.push(Finding::new(100, const { text("ClamAV reported a threat") }, "clamscan"));
    }
    finish(f, sha)
}

fn not_scanned(detail: String) -> Finding { Finding::new(0, Reason::NotScanned.label(), detail) }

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

/// One CSV report for the images of the page (their cells) and the quarantine, UTF-8 with BOM so Excel reads Vietnamese.
/// Columns: file, status, score, sha256, reasons.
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
fn alternate_streams(path: &Path, f: &mut Vec<Finding>) {
    use windows::{Win32::Storage::FileSystem::{FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard, WIN32_FIND_STREAM_DATA}, core::HSTRING};
    const NORMAL: &[&str] = &["Zone.Identifier", "SmartScreen", "AFP_AfpInfo", "AFP_Resource", "encryptable"];
    let mut names = Vec::new();
    let mut data = WIN32_FIND_STREAM_DATA::default();
    // SAFETY: `data` is the struct that both calls fill.
    unsafe {
        let Ok(h) = FindFirstStreamW(&HSTRING::from(path), FindStreamInfoStandard, (&raw mut data).cast(), None) else { return };
        loop {
            let len = data.cStreamName.iter().position(|c| *c == 0).unwrap_or(data.cStreamName.len());
            names.push(String::from_utf16_lossy(&data.cStreamName[..len])); // ":name:$DATA"
            if FindNextStreamW(h, (&raw mut data).cast()).is_err() { break; }
        }
        let _ = FindClose(h);
    }
    for full in names {
        let name = full.strip_suffix(":$DATA").unwrap_or(&full).trim_start_matches(':'); // "::$DATA" is the main stream
        if name.is_empty() || NORMAL.contains(&name) || name.starts_with("com.dropbox") { continue; }
        let content = std::fs::read(format!("{}:{name}", path.display())).unwrap_or_default();
        match inspect::contains_dangerous(&content) {
            Some(what) => f.push(Finding::new(100, const { text("A program is hidden in an NTFS data stream") }, format!(":{name} — {what}"))),
            None => f.push(Finding::new(20, const { text("Hidden NTFS data stream attached") }, format!(":{name}, {} bytes", content.len()))),
        }
    }
}
