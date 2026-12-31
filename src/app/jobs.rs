//! The job queue: one job at a time, in order, each in worker processes (see `host`). Finished jobs go to the history;
//! the newest stay here in full, for undo and retry.
use super::{history::History, host::{self, Batch, Handle, Told}};
use crate::{domain::{context::{FileContext, Item}, reason::Reason, registry::Op, undo::Undo}, ipc::{FromWorker, Task, ToWorker, Work, MAX_ITEMS}};
use std::{collections::{HashMap, HashSet, VecDeque}, path::{Path, PathBuf}, sync::{Arc, mpsc}, time::{Duration, SystemTime}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status { Queued, Running, Succeeded, Partial, Failed, Cancelled }

impl Status {
    /// Not finished yet: waiting or working.
    pub fn active(self) -> bool { matches!(self, Self::Queued | Self::Running) }
}

/// What became of one input: the new file, or the text of a `Reason`.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemResult { pub input: PathBuf, pub output: Result<PathBuf, String> }

impl ItemResult {
    /// It went wrong; a cancelled file did not.
    pub fn failed(&self) -> bool { self.output.as_ref().is_err_and(|e| Reason::parse(e).0 != Reason::Cancelled) }
}

/// Whether the results of a job were taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken { No, Running, All, NotAll }

/// Finished jobs kept with their files; a job of 10,000 files takes some MB.
const KEPT: usize = 20;

pub struct Job {
    pub id: u64,
    pub work: Work,
    pub status: Status,
    /// Results to expect: one for each file, one in all for a zip.
    pub total: usize,
    pub items: Vec<ItemResult>,
    /// The file that was started last.
    pub current: Option<PathBuf>,
    /// Files that were started; one that is tried again counts again.
    pub started: usize,
    /// The percent that are done of files without a result, if they say so.
    pub parts: HashMap<PathBuf, u8>,
    /// What can still be taken back.
    pub undo: Vec<Undo>,
    /// Folders that were made for the results. An undo, also of another job with results there, removes those that are empty then.
    /// shortcut: known by path, so an empty folder that the user made in place of a deleted one goes, too; keep the file id if that matters.
    pub made: HashSet<PathBuf>,
    pub finished: Option<SystemTime>,
    pub undone: Taken,
    /// Results that an undo took back or did not find any more.
    pub gone: HashSet<PathBuf>,
    /// The first result that is not `gone`; set by an undo.
    pub first_left: Option<PathBuf>,
    /// It cannot start before FFmpeg is there.
    pub needs_ffmpeg: bool,
    cancelled: bool,
}

pub fn is_audio(work: &Work) -> bool { matches!(work, Work::Op { op: Op::Audio(_), .. }) }

/// What undo did to the results of a job.
#[derive(Debug, Clone, PartialEq)]
pub struct Undone { pub job: u64, /** Taken back. */ pub count: usize, /** Not taken back. */ pub kept: usize, /** The first of these, and the text of a `Reason`. */ pub refused: Option<(PathBuf, String)> }

/// What `Jobs::poll` found.
#[derive(Debug, Clone, PartialEq)]
pub enum News { /** It waited or was just added; now it runs. */ Began(u64), Ended(u64), Undone(Undone) }

impl Job {
    /// One that waits.
    pub fn new(id: u64, work: Work, total: usize) -> Self {
        Self { id, work, status: Status::Queued, total, items: Vec::new(), current: None, started: 0, parts: HashMap::new(), undo: Vec::new(), made: HashSet::new(), finished: None, undone: Taken::No, gone: HashSet::new(), first_left: None, needs_ffmpeg: false, cancelled: false }
    }
    pub fn progress(&self) -> f32 { if self.total == 0 { 1.0 } else { (self.items.len() as f32 + self.parts.values().map(|p| *p as f32 / 100.0).sum::<f32>()) / self.total as f32 } }
    /// The files take long and say how far they are, so a count of them is not enough.
    pub fn says_percent(&self) -> bool { is_audio(&self.work) && !(self.parts.is_empty() && self.items.is_empty()) }
    fn can_undo(&self) -> bool { !self.status.active() && matches!(self.undone, Taken::No | Taken::NotAll) && !self.undo.is_empty() }
    /// Undo is offered for this long after the job ends (SPEC S13: short window).
    pub fn undo_open(&self, window: Duration) -> bool {
        self.can_undo() && self.finished.is_some_and(|f| f.elapsed().is_ok_and(|e| e < window))
    }
}

enum Event { Tell(News), Started(PathBuf), Made(PathBuf), Part(PathBuf, u8), Item(ItemResult, Option<Undo>), Ended, /** An answer for the undo of this job; `None` = there are no more. */ Undo(u64, Option<FromWorker>) }

/// An undo that runs. `left`: results without an answer yet. `gone`: those that are not there any more.
/// `again`: another try may help. `before`: the state of the job.
struct Undoing { /** `None` when Gdra ends. */ handle: Option<Handle>, result: Undone, left: Vec<Option<PathBuf>>, gone: Vec<bool>, again: bool, before: Taken, /** The folders to remove. */ made: HashSet<PathBuf> }

/// The folders of these results and those above them.
fn above<'a>(results: impl IntoIterator<Item = &'a Undo>) -> HashSet<&'a Path> {
    let folders: HashSet<_> = results.into_iter().filter_map(|u| u.output().parent()).collect();
    folders.into_iter().flat_map(Path::ancestors).collect()
}

pub struct Jobs {
    pub list: Vec<Job>,
    /// Newest first; also has the jobs of earlier runs.
    pub history: History,
    /// The last change of the history could not be written.
    pub not_saved: bool,
    /// See `host::SILENCE`; tests shorten it.
    pub silence: Duration,
    exe: PathBuf,
    next: u64,
    /// Files of the jobs that wait, in the order of the jobs.
    waiting: VecDeque<(u64, FileContext)>,
    /// Audio jobs wait and let the others pass.
    hold_audio: bool,
    running: Option<(u64, Handle)>,
    undoing: Vec<Undoing>,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    /// Called on other threads when `poll` has something to do.
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Jobs {
    /// `exe`: the program that is started with `--worker`.
    pub fn new(exe: PathBuf, history: History, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { list: Vec::new(), history, not_saved: false, silence: host::SILENCE, exe, next: 1, waiting: VecDeque::new(), hold_audio: false, running: None, undoing: Vec::new(), tx, rx, notify }
    }

    /// Adds a job behind the others; returns its id. `None`: no files, or more than one job may have.
    pub fn submit(&mut self, work: Work, files: FileContext) -> Option<u64> {
        if files.is_empty() || files.items.len() > MAX_ITEMS { return None; }
        let id = self.next;
        self.next += 1;
        let total = if work.is_aggregate() { 1 } else { files.items.len() };
        let needs_ffmpeg = self.hold_audio && is_audio(&work);
        self.list.push(Job { needs_ffmpeg, ..Job::new(id, work, total) });
        self.waiting.push_back((id, files));
        self.start_next();
        Some(id)
    }

    /// Audio jobs that come from now on wait until this is false again.
    pub(super) fn hold(&mut self, on: bool) {
        self.hold_audio = on;
        if on { return; }
        for j in &mut self.list { j.needs_ffmpeg = false; }
        self.start_next();
    }

    fn start_next(&mut self) {
        let next = |s: &mut Self| { let at = s.waiting.iter().position(|w| !s.list.iter().any(|j| j.id == w.0 && j.needs_ffmpeg))?; s.waiting.remove(at) };
        while self.running.is_none() && let Some((id, files)) = next(self) {
            let Some(job) = self.list.iter_mut().find(|j| j.id == id) else { continue };
            job.status = Status::Running;
            let _ = self.tx.send(Event::Tell(News::Began(id))); // the news of its first file wakes whoever polls
            let batch = Batch { exe: self.exe.clone(), work: job.work.clone(), items: files.items, silence: self.silence };
            let op = match job.work { Work::Op { op, .. } => Some(op), Work::Images { .. } => None };
            let (tx, notify) = (self.tx.clone(), self.notify.clone());
            let (ended, wake) = (tx.clone(), notify.clone());
            let report = move |input: &Item, told: Told| {
                let _ = tx.send(match told {
                    Told::Started => Event::Started(input.path.clone()),
                    Told::Made(folder) => Event::Made(folder),
                    Told::Part(percent) => Event::Part(input.path.clone(), percent),
                    Told::Ended(output) => {
                        let undo = output.as_ref().ok().map(|o| Undo::after(op, &input.path, o));
                        Event::Item(ItemResult { input: input.path.clone(), output }, undo)
                    }
                });
                notify();
            };
            match batch.start(report, move || { let _ = ended.send(Event::Ended); wake(); }) {
                Ok(handle) => self.running = Some((id, handle)),
                Err(_) => self.finish(id), // Windows gave no thread
            }
        }
    }

    /// Takes in finished work and starts the next job; call after `notify`.
    pub fn poll(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            let running = self.running.as_ref().map(|r| r.0);
            let job = self.list.iter_mut().find(|j| Some(j.id) == running);
            match (event, job, running) {
                (Event::Started(file), Some(j), _) => (j.current, j.started) = (Some(file), j.started + 1),
                (Event::Made(folder), Some(j), _) => { j.made.insert(folder); }
                (Event::Part(file, percent), Some(j), _) => { j.parts.insert(file, percent); }
                (Event::Item(result, undo), Some(j), _) => { j.parts.remove(&result.input); j.items.push(result); j.undo.extend(undo); }
                (Event::Ended, _, Some(id)) => { self.running = None; self.finish(id); news.push(News::Ended(id)); self.start_next(); }
                (Event::Tell(n), ..) => news.push(n),
                (Event::Undo(id, answer), ..) => news.extend(self.undo_answer(id, answer).map(News::Undone)),
                _ => {}
            }
        }
        news
    }

    fn finish(&mut self, id: u64) {
        let Some(j) = self.list.iter_mut().find(|j| j.id == id) else { return };
        let ok = j.items.iter().filter(|i| i.output.is_ok()).count();
        j.status = if j.cancelled && ok < j.total { Status::Cancelled }
            else if ok == j.total { Status::Succeeded } else if ok == 0 { Status::Failed } else { Status::Partial };
        let now = SystemTime::now();
        (j.finished, j.needs_ffmpeg) = (Some(now), false);
        let secs = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.not_saved = self.history.append(j.id, secs, j.work.id(), j.status, j.total, &j.items).is_err();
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
        let _ = self.tx.send(Event::Tell(News::Ended(id)));
        (self.notify)();
    }

    /// Ends everything, for the exit of the program: waits until the worker is gone and its temp files are deleted.
    pub fn stop(&mut self) {
        for h in self.undoing.iter_mut().filter_map(|u| u.handle.take()) { h.stop(); }
        for (id, _) in std::mem::take(&mut self.waiting) { if let Some(j) = self.list.iter_mut().find(|j| j.id == id) { j.cancelled = true; } self.finish(id); }
        let running = self.running.take().map(|(id, handle)| {
            if let Some(j) = self.list.iter_mut().find(|j| j.id == id) { j.cancelled = true; }
            handle.stop();
            id
        });
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Item(result, undo) => if let Some(j) = self.list.iter_mut().find(|j| Some(j.id) == running) { j.items.push(result); j.undo.extend(undo); },
                Event::Undo(id, answer) => { self.undo_answer(id, answer); }
                _ => {}
            }
        }
        if let Some(id) = running { self.finish(id); }
    }

    /// The failed files of a finished job and what was to be done with them, for a new job. Cancelled files did not fail.
    pub fn again(&self, id: u64) -> Option<(Work, Vec<PathBuf>)> {
        let j = self.list.iter().find(|j| j.id == id && !j.status.active() && !j.work.is_aggregate())?;
        let files: Vec<PathBuf> = j.items.iter().filter(|i| i.failed()).map(|i| i.input.clone()).collect();
        (!files.is_empty()).then(|| (j.work.clone(), files))
    }

    /// Takes back every result of the job that is still as it was made, and the folders Gdra made for them, whichever job did; `poll` tells how it went. False when there is no
    /// such job or nothing is left to take back. A worker does it: the code of the Recycle Bin keeps 2 MB in the process that
    /// used it.
    pub fn undo(&mut self, id: u64) -> bool {
        let Some(job) = self.list.iter().find(|j| j.id == id && j.can_undo()) else { return false };
        let folders = above(&job.undo);
        let others = self.list.iter().filter(|j| !j.status.active()).flat_map(|j| &j.made).filter(|f| folders.contains(f.as_path()));
        let made: HashSet<PathBuf> = job.made.iter().chain(others).cloned().collect();
        let (tx, notify) = (self.tx.clone(), self.notify.clone());
        let tell = Arc::new(move |answer| { let _ = tx.send(Event::Undo(id, answer)); notify(); });
        let end = tell.clone();
        let list = job.undo.iter().cloned().map(ToWorker::Undo).chain(made.iter().cloned().map(ToWorker::Made)).collect();
        let Ok(handle) = host::ask(self.exe.clone(), Task::Undo, list, move |m| tell(Some(m)), move |_| end(None)) else { return false };
        let left = job.undo.iter().map(|u| Some(u.output().into())).collect();
        self.undoing.push(Undoing { handle: Some(handle), result: Undone { job: id, count: 0, kept: 0, refused: None }, left, gone: vec![false; job.undo.len()], again: false, before: job.undone, made });
        if let Some(job) = self.list.iter_mut().find(|j| j.id == id) { job.undone = Taken::Running; }
        true
    }

    /// The whole result when this was the last answer.
    fn undo_answer(&mut self, id: u64, answer: Option<FromWorker>) -> Option<Undone> {
        let at = self.undoing.iter().position(|u| u.result.job == id)?;
        let Undoing { result, left, gone, again, .. } = &mut self.undoing[at];
        let mut answered = |item: u32| left.get_mut(item as usize).and_then(Option::take);
        match answer {
            Some(FromWorker::Done { item, .. }) => if answered(item).is_some() { result.count += 1; gone[item as usize] = true; },
            Some(FromWorker::Failed { item, reason, detail }) => if let Some(path) = answered(item) {
                *again |= !matches!(reason, Reason::Changed | Reason::Gone);
                gone[item as usize] = reason == Reason::Gone;
                if result.refused.is_none() { result.refused = Some((path, reason.text(&detail))); }
            },
            Some(_) => {}
            None => {
                let mut u = self.undoing.swap_remove(at);
                u.result.kept = u.left.len() - u.result.count;
                // The worker did not start or broke down.
                let missing = u.left.into_iter().flatten().next();
                u.again |= missing.is_some();
                if u.result.refused.is_none() { u.result.refused = missing.map(|p| (p, Reason::Internal.key().into())); }
                if let Some(j) = self.list.iter_mut().find(|j| j.id == id) {
                    for (undo, gone) in std::mem::take(&mut j.undo).into_iter().zip(u.gone) {
                        if gone { j.gone.insert(undo.output().into()); } else if u.again { j.undo.push(undo); }
                    }
                    j.first_left = j.items.iter().filter_map(|i| i.output.as_ref().ok()).find(|o| !j.gone.contains(*o)).cloned();
                    j.undone = if u.result.refused.is_none() { Taken::All } else if u.result.count > 0 { Taken::NotAll } else { u.before };
                    if j.undone != Taken::No {
                        let first = j.first_left.as_ref().and_then(|p| j.items.iter().position(|i| i.output.as_ref() == Ok(p)));
                        self.not_saved |= self.history.undone(id, j.undone, first).is_err();
                    }
                }
                self.forget_folders(u.made);
                return Some(u.result);
            }
        }
        None
    }

    /// Of these, a folder without a result that can be taken back is removed or no longer only Gdra's: if one of that name is there
    /// later, it is the user's.
    fn forget_folders(&mut self, mut made: HashSet<PathBuf>) {
        if made.is_empty() { return; }
        for folder in above(self.list.iter().flat_map(|j| &j.undo)) { made.remove(folder); }
        for j in self.list.iter_mut().filter(|j| !j.status.active()) { j.made.retain(|f| !made.contains(f)); }
    }

    /// Forgets finished jobs here and in the history file. Running jobs stay.
    pub fn clear(&mut self) {
        self.not_saved = self.history.clear().is_err();
        if !self.not_saved { self.list.retain(|j| j.status.active()); }
    }
}
