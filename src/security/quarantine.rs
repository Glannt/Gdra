//! Quarantine: the file is moved (not deleted) into the app data folder under a name that cannot run,
//! with a small text record so it can be restored to where it came from.
use super::ScanReport;
use crate::domain::output::rename_no_replace;
use anyhow::{bail, Context, Error, Result};
use std::{io::{ErrorKind, Write}, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

/// One reason: English, Vietnamese, evidence.
pub type Why = (String, String, String);

#[derive(Debug, Clone)]
pub struct Entry {
    pub original: PathBuf,
    pub stored: PathBuf,
    pub when: u64,
    pub sha256: String,
    pub reasons: Vec<Why>,
}

impl Entry {
    fn record(&self) -> PathBuf { self.stored.with_extension("txt") }
}

pub fn quarantine(path: &Path, report: &ScanReport, dir: &Path) -> Result<Entry> {
    std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let when = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let base = format!("{}-{when}", report.sha256.get(..16).unwrap_or("unknown"));
    let mut entry = Entry {
        original: std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
        stored: PathBuf::new(),
        when,
        sha256: report.sha256.clone(),
        reasons: report.findings.iter().filter(|f| f.score > 0).map(|f| (f.en.to_string(), f.vi.to_string(), f.detail.clone())).collect(),
    };
    let mut text = format!("{}\n{}\n{}\n", entry.original.display(), when, entry.sha256);
    for (en, vi, detail) in &entry.reasons { text += &format!("{en}\t{vi}\t{}\n", detail.replace(['\t', '\n'], " ")); }
    // Files with the same content in the same second need different names. The record comes first: creating it takes
    // the name, and a file in quarantine always has one.
    for n in 1..10_000 {
        entry.stored = dir.join(if n == 1 { format!("{base}.quarantined") } else { format!("{base}-{n}.quarantined") });
        let mut record = match std::fs::OpenOptions::new().write(true).create_new(true).open(entry.record()) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).context("Cannot write quarantine record"),
        };
        let moved = record.write_all(text.as_bytes()).and_then(|()| rename_no_replace(path, &entry.stored));
        drop(record);
        let Err(e) = moved else { return Ok(entry) };
        let _ = std::fs::remove_file(entry.record());
        if e.kind() != ErrorKind::AlreadyExists { return Err(e).with_context(|| format!("Cannot move {}", path.display())); }
    }
    bail!("No free name in {}", dir.display())
}

/// Newest first.
pub fn list(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else { return vec![]; };
    let mut out: Vec<Entry> = read.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "txt")).filter_map(|record| {
        let text = std::fs::read_to_string(&record).ok()?;
        let mut lines = text.lines();
        let original = PathBuf::from(lines.next()?);
        let when = lines.next()?.parse().ok()?;
        let sha256 = lines.next()?.to_string();
        let reasons = lines.filter_map(|l| { let mut c = l.splitn(3, '\t'); Some((c.next()?.into(), c.next()?.into(), c.next().unwrap_or("").into())) }).collect();
        let stored = record.with_extension("quarantined");
        stored.exists().then_some(Entry { original, stored, when, sha256, reasons })
    }).collect();
    out.sort_by_key(|e| std::cmp::Reverse(e.when));
    out
}

/// Moves the file back to its original path. Refuses to overwrite a file that is there now; then the cause is an
/// `io::Error` of the kind `AlreadyExists`.
pub fn restore(entry: &Entry) -> Result<()> {
    if let Some(parent) = entry.original.parent() { std::fs::create_dir_all(parent)?; }
    rename_no_replace(&entry.stored, &entry.original).map_err(|e| {
        let text = if e.kind() == ErrorKind::AlreadyExists { format!("{} already exists", entry.original.display()) } else { format!("Cannot move {}: {e}", entry.original.display()) };
        Error::from(e).context(text)
    })?;
    let _ = std::fs::remove_file(entry.record());
    Ok(())
}

/// Deletes the file for good; it does not go to the Recycle Bin, where it could be opened again.
pub fn delete(entry: &Entry) -> std::io::Result<()> {
    std::fs::remove_file(&entry.stored)?;
    let _ = std::fs::remove_file(entry.record());
    Ok(())
}
