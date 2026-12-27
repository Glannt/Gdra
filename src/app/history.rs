//! Finished jobs in `jobs.tsv`, one line each, in the format of v0.4.0:
//! `finished (unix seconds) \t operation id \t status \t total \t items`, where the items are `input \x1f output` or
//! `input \x1f !error`, joined by `\x1e`. Windows paths cannot contain these characters.
//! Only the newest jobs are kept in memory, without their items: a job of 10,000 files is read when it is opened.
use super::store::write_atomic;
use crate::domain::jobs::{ItemResult, Status};
use std::{fs::{File, OpenOptions}, io::{self, Read, Seek, SeekFrom, Write}, path::PathBuf};

/// Jobs listed; older ones stay in the file until they are too old.
const SHOWN: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub finished: u64,
    /// Kept as text: a job from another version has an id this one may not know.
    pub op: String,
    pub status: Status,
    pub total: usize,
    /// Where the items are in the file.
    items: (u64, u64),
}

pub struct History { file: PathBuf, newest_first: Vec<Entry> }

impl History {
    /// Loads the list and drops jobs older than `days`, broken lines and a last line that was cut off.
    pub fn open(file: PathBuf, days: u32, now: u64) -> Self {
        let bytes = std::fs::read(&file).unwrap_or_default();
        let (mut kept, mut list) = (Vec::with_capacity(bytes.len()), Vec::new());
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            let Some(e) = parse(line, kept.len() as u64).filter(|e| now.saturating_sub(e.finished) <= days as u64 * 86_400) else { continue };
            kept.extend_from_slice(line);
            list.push(e);
        }
        // When the clean-up cannot be written, the file still has the old lines: read them as they are.
        if kept.len() != bytes.len() && write_atomic(&file, &kept).is_err() {
            let mut at = 0;
            list = bytes.split_inclusive(|b| *b == b'\n').filter_map(|line| { let e = parse(line, at); at += line.len() as u64; e }).collect();
        }
        list.reverse();
        list.truncate(SHOWN);
        Self { file, newest_first: list }
    }

    pub fn entries(&self) -> &[Entry] { &self.newest_first }

    pub fn append(&mut self, finished: u64, op: &str, status: Status, total: usize, items: &[ItemResult]) -> io::Result<()> {
        let items: Vec<String> = items.iter().map(|i| match &i.output {
            Ok(p) => format!("{}\x1f{}", i.input.display(), p.display()),
            Err(e) => format!("{}\x1f!{}", i.input.display(), e.replace(['\t', '\n', '\r', '\x1e', '\x1f'], " ")),
        }).collect();
        let line = format!("{finished}\t{op}\t{status:?}\t{total}\t{}\n", items.join("\x1e"));
        if let Some(dir) = self.file.parent() { std::fs::create_dir_all(dir)?; }
        let mut f = OpenOptions::new().create(true).append(true).open(&self.file)?;
        let at = f.seek(SeekFrom::End(0))?;
        if let Err(e) = f.write_all(line.as_bytes()) {
            let _ = f.set_len(at); // a half line would swallow the next one
            return Err(e);
        }
        if let Some(e) = parse(line.as_bytes(), at) { self.newest_first.insert(0, e); }
        self.newest_first.truncate(SHOWN);
        Ok(())
    }

    pub fn items(&self, e: &Entry) -> io::Result<Vec<ItemResult>> {
        let (at, len) = e.items;
        let mut bytes = Vec::new();
        let mut f = File::open(&self.file)?;
        f.seek(SeekFrom::Start(at))?;
        f.take(len).read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).split('\x1e').filter_map(|s| {
            let (input, out) = s.split_once('\x1f')?;
            Some(ItemResult { input: input.into(), output: match out.strip_prefix('!') { Some(e) => Err(e.to_string()), None => Ok(out.into()) } })
        }).collect())
    }

    pub fn clear(&mut self) -> io::Result<()> {
        write_atomic(&self.file, b"")?;
        self.newest_first.clear();
        Ok(())
    }
}

/// The job on `line`, which starts at byte `at` of the file.
fn parse(line: &[u8], at: u64) -> Option<Entry> {
    let line = line.strip_suffix(b"\n")?;
    let f: Vec<&[u8]> = line.split(|b| *b == b'\t').collect();
    let [finished, op, status, total, items] = f[..] else { return None };
    let text = |b| std::str::from_utf8(b).ok();
    let status = match status { b"Succeeded" => Status::Succeeded, b"Partial" => Status::Partial, b"Failed" => Status::Failed, _ => Status::Cancelled };
    Some(Entry { finished: text(finished)?.parse().ok()?, op: text(op)?.to_string(), status, total: text(total)?.parse().ok()?,
        items: (at + (line.len() - items.len()) as u64, items.len() as u64) })
}
