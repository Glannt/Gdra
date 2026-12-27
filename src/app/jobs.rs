//! The job queue: one job at a time, in order, each in worker processes (see `host`). Finished jobs go to the history;
//! the newest stay here in full, for undo and retry.
use super::{history::History, host::{self, Batch, Handle}};
use crate::{domain::{context::{FileContext, Item}, reason::Reason, undo::{self, Undo}}, ipc::{Work, MAX_ITEMS}};
use std::{collections::VecDeque, path::PathBuf, sync::{Arc, mpsc}, time::{Duration, SystemTime}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status { Queued, Validating, Running, Succeeded, Partial, Failed, Cancelled }

impl Status {
    /// Not finished yet: waiting, checking its files or working.
    pub fn active(self) -> bool { matches!(self, Self::Queued | Self::Validating | Self::Running) }
}

/// What became of one input: the new file, or the text of a `Reason`.
#[derive(Debug, Clone)]
pub struct ItemResult { pub input: PathBuf, pub output: Result<PathBuf, String> }

/// Finished jobs kept with their files; a job of 10,000 files takes some MB.
const KEPT: usize = 20;

pub struct Job {
    pub id: u64,
    pub work: Work,
    pub status: Status,
    /// Results to expect: one for each file, one in all for a zip.
    pub total: usize,
    pub items: Vec<ItemResult>,
    pub undo: Vec<Undo>,
    pub finished: Option<SystemTime>,
    /// Set once undo ran (a second undo is refused).
    pub undone: bool,
    cancelled: bool,
}

impl Job {
    pub fn progress(&self) -> f32 { if self.total == 0 { 1.0 } else { self.items.len() as f32 / self.total as f32 } }
    /// Undo is offered for this long after the job ends (SPEC S13: short window).
    pub fn undo_open(&self, window: Duration) -> bool {
        !self.undone && !self.undo.is_empty() && self.finished.is_some_and(|f| f.elapsed().is_ok_and(|e| e < window))
    }
}

enum Event { Item(ItemResult, Option<Undo>), Ended }

pub struct Jobs {
    pub list: Vec<Job>,
    /// Newest first; also has the jobs of earlier runs.
    pub history: History,
    /// The last finished job could not be written to the history.
    pub not_saved: bool,
    /// See `host::SILENCE`; tests shorten it.
    pub silence: Duration,
    exe: PathBuf,
    next: u64,
    /// Files of the jobs that wait, in the order of the jobs.
    waiting: VecDeque<(u64, FileContext)>,
    running: Option<(u64, Handle)>,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    /// Called on other threads when `poll` has something to do.
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Jobs {
    /// `exe`: the program that is started with `--worker`.
    pub fn new(exe: PathBuf, history: History, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { list: Vec::new(), history, not_saved: false, silence: host::SILENCE, exe, next: 1, waiting: VecDeque::new(), running: None, tx, rx, notify }
    }

    /// Adds a job behind the others; returns its id. `None`: no files, or more than one job may have.
    pub fn submit(&mut self, work: Work, files: FileContext) -> Option<u64> {
        if files.is_empty() || files.items.len() > MAX_ITEMS { return None; }
        let id = self.next;
        self.next += 1;
        let total = if work.is_aggregate() { 1 } else { files.items.len() };
        self.list.push(Job { id, work, status: Status::Queued, total, items: Vec::new(), undo: Vec::new(), finished: None, undone: false, cancelled: false });
        self.waiting.push_back((id, files));
        self.start_next();
        Some(id)
    }

    fn start_next(&mut self) {
        while self.running.is_none() && let Some((id, files)) = self.waiting.pop_front() {
            let Some(job) = self.list.iter_mut().find(|j| j.id == id) else { continue };
            job.status = Status::Running;
            let batch = Batch { exe: self.exe.clone(), work: job.work.clone(), items: files.items, silence: self.silence };
            let op = match job.work { Work::Op { op, .. } => Some(op), Work::Images { .. } => None };
            let (tx, notify) = (self.tx.clone(), self.notify.clone());
            let (ended, wake) = (tx.clone(), notify.clone());
            let report = move |input: &Item, output: Result<PathBuf, String>| {
                let undo = output.as_ref().ok().map(|o| Undo::after(op, &input.path, o));
                let _ = tx.send(Event::Item(ItemResult { input: input.path.clone(), output }, undo));
                notify();
            };
            match batch.start(report, move || { let _ = ended.send(Event::Ended); wake(); }) {
                Ok(handle) => self.running = Some((id, handle)),
                Err(_) => self.finish(id), // Windows gave no thread
            }
        }
    }

    /// Takes in finished work and starts the next job; call after `notify`. Returns the jobs that just ended.
    pub fn poll(&mut self) -> Vec<u64> {
        let mut over = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            let Some(id) = self.running.as_ref().map(|r| r.0) else { continue };
            match event {
                Event::Item(result, undo) => if let Some(j) = self.list.iter_mut().find(|j| j.id == id) { j.items.push(result); j.undo.extend(undo); },
                Event::Ended => { self.running = None; self.finish(id); over.push(id); self.start_next(); }
            }
        }
        over
    }

    fn finish(&mut self, id: u64) {
        let Some(j) = self.list.iter_mut().find(|j| j.id == id) else { return };
        let ok = j.items.iter().filter(|i| i.output.is_ok()).count();
        j.status = if j.cancelled && ok < j.total { Status::Cancelled }
            else if ok == j.total { Status::Succeeded } else if ok == 0 { Status::Failed } else { Status::Partial };
        let now = SystemTime::now();
        j.finished = Some(now);
        let secs = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.not_saved = self.history.append(secs, j.work.id(), j.status, j.total, &j.items).is_err();
        let mut old = self.list.iter().filter(|j| !j.status.active()).count().saturating_sub(KEPT);
        self.list.retain(|j| j.status.active() || { let drop = old > 0; old = old.saturating_sub(1); !drop });
    }

    /// A running job ends within about a second and keeps what it made; a waiting one never starts.
    pub fn cancel(&mut self, id: u64) {
        let Some(job) = self.list.iter_mut().find(|j| j.id == id && j.status.active()) else { return };
        job.cancelled = true;
        if let Some((_, handle)) = self.running.as_ref().filter(|r| r.0 == id) { return handle.cancel(); }
        self.waiting.retain(|w| w.0 != id);
        self.finish(id);
    }

    /// Ends everything, for the exit of the program: waits until the worker is gone and its temp files are deleted.
    pub fn stop(&mut self) {
        for (id, _) in std::mem::take(&mut self.waiting) { if let Some(j) = self.list.iter_mut().find(|j| j.id == id) { j.cancelled = true; } self.finish(id); }
        if let Some((id, handle)) = self.running.take() {
            if let Some(j) = self.list.iter_mut().find(|j| j.id == id) { j.cancelled = true; }
            handle.stop();
            for event in self.rx.try_iter() {
                if let (Event::Item(result, undo), Some(j)) = (event, self.list.iter_mut().find(|j| j.id == id)) { j.items.push(result); j.undo.extend(undo); }
            }
            self.finish(id);
        }
    }

    /// Inputs of a finished job that failed (not cancelled) and can run again.
    pub fn retryable(&self, id: u64) -> Vec<PathBuf> {
        let Some(j) = self.list.iter().find(|j| j.id == id && !j.status.active() && !j.work.is_aggregate()) else { return Vec::new() };
        j.items.iter().filter(|i| i.output.as_ref().is_err_and(|e| Reason::parse(e).0 != Reason::Cancelled)).map(|i| i.input.clone()).collect()
    }

    /// Runs the failed files of a job again, with the same settings, as a new job.
    pub fn retry(&mut self, id: u64) -> Option<u64> {
        let files = FileContext::new(self.retryable(id));
        let work = self.list.iter().find(|j| j.id == id)?.work.clone();
        self.submit(work, files)
    }

    /// Undoes every result of the job that is still as it was made; returns how many, or what was refused.
    pub fn undo(&mut self, id: u64) -> Result<usize, String> {
        let job = self.list.iter_mut().find(|j| j.id == id && !j.status.active()).ok_or("No such job")?;
        if std::mem::replace(&mut job.undone, true) { return Err("Already undone".into()); }
        let refused: Vec<String> = job.undo.iter().filter_map(|u| undo::apply(u).err()).collect();
        if refused.is_empty() { Ok(job.undo.len()) } else { Err(refused.join("; ")) }
    }

    /// Forgets finished jobs here and in the history file. Running jobs stay.
    pub fn clear(&mut self) -> std::io::Result<()> {
        self.history.clear()?;
        self.list.retain(|j| j.status.active());
        Ok(())
    }
}
