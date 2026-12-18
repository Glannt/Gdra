//! Quarantine: the file is moved (not deleted) into the app data folder under a name that cannot run,
//! with a small text record so it can be restored to where it came from.
use super::ScanReport;
use anyhow::{bail, Context, Result};
use std::{path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

#[derive(Debug, Clone)]
pub struct Entry {
    pub original: PathBuf,
    pub stored: PathBuf,
    pub when: u64,
    pub sha256: String,
    /// (English, Vietnamese, evidence) for each reason.
    pub reasons: Vec<(String, String, String)>,
}

impl Entry {
    fn record(&self) -> PathBuf { self.stored.with_extension("txt") }
}

pub fn quarantine(path: &Path, report: &ScanReport, dir: &Path) -> Result<Entry> {
    std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let when = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let id = format!("{}-{when}", report.sha256.get(..16).unwrap_or("unknown"));
    let entry = Entry {
        original: std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
        stored: dir.join(format!("{id}.quarantined")),
        when,
        sha256: report.sha256.clone(),
        reasons: report.findings.iter().filter(|f| f.score > 0).map(|f| (f.en.to_string(), f.vi.to_string(), f.detail.clone())).collect(),
    };
    move_file(path, &entry.stored)?;
    let mut text = format!("{}\n{}\n{}\n", entry.original.display(), when, entry.sha256);
    for (en, vi, detail) in &entry.reasons { text += &format!("{en}\t{vi}\t{}\n", detail.replace(['\t', '\n'], " ")); }
    std::fs::write(entry.record(), text).context("Cannot write quarantine record")?;
    Ok(entry)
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
    out.sort_by(|a, b| b.when.cmp(&a.when));
    out
}

/// Moves the file back to its original path. Refuses to overwrite a file that is there now.
pub fn restore(entry: &Entry) -> Result<()> {
    if entry.original.exists() { bail!("{} already exists", entry.original.display()); }
    if let Some(parent) = entry.original.parent() { std::fs::create_dir_all(parent)?; }
    move_file(&entry.stored, &entry.original)?;
    let _ = std::fs::remove_file(entry.record());
    Ok(())
}

/// `rename` fails across drives; then copy and remove the source.
fn move_file(from: &Path, to: &Path) -> Result<()> {
    if std::fs::rename(from, to).is_ok() { return Ok(()); }
    std::fs::copy(from, to).with_context(|| format!("Cannot move {}", from.display()))?;
    std::fs::remove_file(from).with_context(|| format!("Cannot remove {}", from.display()))
}
