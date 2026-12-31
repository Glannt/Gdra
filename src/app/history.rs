//! Finished jobs in `jobs.tsv`, one line each, in the format of v0.4.0:
//! `finished (unix seconds) \t operation id \t status \t total \t items`, where the items are `input \x1f output` or
//! `input \x1f !error`, joined by `\x1e`. Windows paths cannot contain these characters.
//! After an undo one more part follows the items: `undone`, or `undone partly` with the number of the first result that is
//! left, counted from 0, if there is one. It has no `\x1f`, so v0.4 passes over it and keeps the line.
//! Only the newest jobs are kept in memory, without their items: a job of 10,000 files is read when it is opened.
use super::{jobs::{ItemResult, Status, Taken}, store::write_atomic};
use std::{collections::HashMap, fs::{File, OpenOptions}, io::{self, Read, Seek, SeekFrom, Write}, path::PathBuf};

/// Jobs listed; older ones stay in the file until they are too old.
const SHOWN: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub finished: u64,
    /// Kept as text: a job from another version has an id this one may not know.
    pub op: String,
    pub status: Status,
    pub total: usize,
    /// Whether an undo took the results back. The first result in `summary` is then one that is left.
    pub taken: Taken,
    pub summary: Summary,
    /// Set for a job of this run: `Jobs::list` may still have it.
    pub job: Option<u64>,
    /// Where the items are in the file.
    items: (u64, u64),
}

/// What a list of jobs shows of the items.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary { /** The first result. */ pub first: Option<PathBuf>, pub done: usize, /** Without those that were cancelled. */ pub failed: usize, /** The first few that failed. */ pub errors: Vec<ItemResult> }

impl Summary {
    pub const ERRORS: usize = 3;

    pub fn of(items: impl Iterator<Item = ItemResult>) -> Self {
        let mut s = Self::default();
        for i in items {
            match &i.output {
                Ok(p) => { s.done += 1; if s.first.is_none() { s.first = Some(p.clone()); } }
                Err(_) if !i.failed() => {}
                Err(_) => { s.failed += 1; if s.errors.len() < Self::ERRORS { s.errors.push(i); } }
            }
        }
        s
    }
}

pub struct History { file: PathBuf, newest_first: Vec<Entry> }

impl History {
    /// Loads the list and drops jobs older than `days`, broken lines and a last line that was cut off.
    pub fn open(file: PathBuf, days: u32, now: u64) -> Self {
        let bytes = std::fs::read(&file).unwrap_or_default();
        let mut h = Self { file, newest_first: lines(&bytes).filter_map(|(at, line)| parse(line, at)).collect() };
        h.newest_first.reverse();
        h.prune(days, now);
        h.newest_first.truncate(SHOWN);
        h
    }

    /// Drops jobs older than `days` from the list and the file. When the file cannot be written, both stay as they are.
    pub fn prune(&mut self, days: u32, now: u64) {
        let bytes = std::fs::read(&self.file).unwrap_or_default();
        // By how much the items of each job that stays move to the front.
        let (mut kept, mut moved) = (Vec::with_capacity(bytes.len()), HashMap::new());
        for (at, line) in lines(&bytes) {
            let Some(e) = parse(line, at).filter(|e| now.saturating_sub(e.finished) <= days as u64 * 86_400) else { continue };
            moved.insert(e.items.0, at - kept.len() as u64);
            kept.extend_from_slice(line);
        }
        if kept.len() == bytes.len() || write_atomic(&self.file, &kept).is_err() { return; }
        self.newest_first.retain_mut(|e| moved.get(&e.items.0).map(|by| e.items.0 -= by).is_some());
    }

    pub fn entries(&self) -> &[Entry] { &self.newest_first }

    /// `job`: its id in `Jobs::list`.
    pub fn append(&mut self, job: u64, finished: u64, op: &str, status: Status, total: usize, items: &[ItemResult]) -> io::Result<()> {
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
        if let Some(e) = parse(line.as_bytes(), at) { self.newest_first.insert(0, Entry { job: Some(job), ..e }); }
        self.newest_first.truncate(SHOWN);
        Ok(())
    }

    /// An undo took back results of this job. `first_left`: the number of the first one that is still there.
    pub fn undone(&mut self, job: u64, taken: Taken, first_left: Option<usize>) -> io::Result<()> {
        let Some(e) = self.newest_first.iter_mut().find(|e| e.job == Some(job)) else { return Ok(()) };
        let bytes = std::fs::read(&self.file)?;
        let start = e.items.0;
        let same = |(at, line): &(u64, &[u8])| *at < start && start < at + line.len() as u64 && parse(line, *at).is_some_and(|l| (l.finished, &l.op, l.items) == (e.finished, &e.op, e.items));
        let (at, line) = lines(&bytes).find(same).ok_or(io::ErrorKind::InvalidData)?;
        let kept = line.strip_suffix(b"\n").unwrap_or(line);
        let kept = match read_mark(kept) { Some(_) => &kept[..kept.iter().rposition(|b| *b == b'\x1e').unwrap_or(kept.len())], None => kept };
        let mark = match (taken, first_left) { (Taken::All, _) => "undone".into(), (_, Some(n)) => format!("undone partly {n}"), _ => "undone partly".into() };
        let new = [kept, b"\x1e", mark.as_bytes(), b"\n"].concat();
        let end = at as usize + line.len();
        write_atomic(&self.file, &[&bytes[..at as usize], &new, &bytes[end..]].concat())?;
        if let Some(l) = parse(&new, at) { *e = Entry { job: e.job, ..l }; }
        for e in self.newest_first.iter_mut().filter(|e| e.items.0 >= end as u64) { e.items.0 = e.items.0 + new.len() as u64 - line.len() as u64; }
        Ok(())
    }

    pub fn items(&self, e: &Entry) -> io::Result<Vec<ItemResult>> {
        let (at, len) = e.items;
        let mut bytes = Vec::new();
        let mut f = File::open(&self.file)?;
        f.seek(SeekFrom::Start(at))?;
        f.take(len).read_to_end(&mut bytes)?;
        Ok(read_items(&bytes).collect())
    }

    pub fn clear(&mut self) -> io::Result<()> {
        write_atomic(&self.file, b"")?;
        self.newest_first.clear();
        Ok(())
    }
}

/// Each line with its end, and the byte it starts at.
fn lines(bytes: &[u8]) -> impl Iterator<Item = (u64, &[u8])> {
    let mut at = 0;
    bytes.split_inclusive(|b| *b == b'\n').map(move |line| { at += line.len() as u64; (at - line.len() as u64, line) })
}

fn read_items(bytes: &[u8]) -> impl Iterator<Item = ItemResult> {
    bytes.split(|b| *b == b'\x1e').filter_map(|item| {
        let item = String::from_utf8_lossy(item);
        let (input, out) = item.split_once('\x1f')?;
        Some(ItemResult { input: input.into(), output: match out.strip_prefix('!') { Some(e) => Err(e.to_string()), None => Ok(out.into()) } })
    })
}

/// What an undo left behind the items of a line, and the number of the first result that is still there.
fn read_mark(line: &[u8]) -> Option<(Taken, Option<usize>)> {
    let mark = std::str::from_utf8(line.rsplit(|b| *b == b'\x1e').next()?).ok()?;
    if mark == "undone" { return Some((Taken::All, None)); }
    mark.strip_prefix("undone partly").map(|n| (Taken::NotAll, n.trim().parse().ok()))
}

/// The job on `line`, which starts at byte `at` of the file.
fn parse(line: &[u8], at: u64) -> Option<Entry> {
    let line = line.strip_suffix(b"\n")?;
    let f: Vec<&[u8]> = line.split(|b| *b == b'\t').collect();
    let [finished, op, status, total, items] = f[..] else { return None };
    let text = |b| std::str::from_utf8(b).ok();
    let status = match status { b"Succeeded" => Status::Succeeded, b"Partial" => Status::Partial, b"Failed" => Status::Failed, _ => Status::Cancelled };
    let (mut summary, mut taken) = (Summary::of(read_items(items)), Taken::No);
    if let Some((t, left)) = read_mark(items) { (taken, summary.first) = (t, left.and_then(|n| read_items(items).nth(n)?.output.ok())); }
    Some(Entry { finished: text(finished)?.parse().ok()?, op: text(op)?.to_string(), status, total: text(total)?.parse().ok()?, taken, summary, job: None,
        items: (at + (line.len() - items.len()) as u64, items.len() as u64) })
}
