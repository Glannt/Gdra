//! Job queue (SPEC §5.4, S12): background execution, per-item results, cooperative cancel, undo records.
use super::{context::FileContext, exec::{self, Undo}, reason::Reason, registry::{Batch, Descriptor, Op}};
use rayon::prelude::*;
use std::{path::PathBuf, sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc}, time::{Duration, SystemTime}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status { Queued, Validating, Running, Succeeded, Partial, Failed, Cancelled }

impl Status {
    /// Not finished yet: waiting, checking its files or working.
    pub fn active(self) -> bool { matches!(self, Self::Queued | Self::Validating | Self::Running) }
}

/// One job runs at a time (SPEC §7: bounded resources); the others wait as `Queued`. Items inside a job still
/// run in parallel on the rayon pool.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Debug, Clone)]
pub struct ItemResult { pub input: PathBuf, pub output: Result<PathBuf, String> }

pub struct Job {
    pub id: u64,
    pub descriptor: Descriptor,
    pub status: Status,
    pub total: usize,
    pub items: Vec<ItemResult>,
    pub undo: Vec<Undo>,
    pub finished: Option<SystemTime>,
    /// Set once undo ran (a second undo is refused).
    pub undone: bool,
    /// Destination and name suffix the job ran with, kept for "retry failed"; `None` for jobs loaded from history.
    retry: Option<(Option<PathBuf>, String)>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn progress(&self) -> f32 { if self.total == 0 { 1.0 } else { self.items.len() as f32 / self.total as f32 } }
    pub fn cancel(&self) { self.cancel.store(true, Ordering::Relaxed); }
    /// Undo is offered for this long after the job ends (SPEC S13: short window).
    pub fn undo_open(&self, window: Duration) -> bool {
        !self.undone && !self.undo.is_empty() && self.finished.is_some_and(|f| f.elapsed().is_ok_and(|e| e < window))
    }
}

enum Event { Stage(u64, Status), Item(u64, ItemResult, Option<Undo>), Done(u64) }

pub struct Jobs {
    pub list: Vec<Job>,
    next: u64,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    /// Wakes the UI (egui repaint) when something changed; the domain does not know about egui.
    notify: Arc<dyn Fn() + Send + Sync>,
    /// Finished jobs are appended here (one line each); see `load_history`.
    history: Option<PathBuf>,
}

impl Jobs {
    pub fn new(notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { list: Vec::new(), next: 1, tx, rx, notify, history: None }
    }

    /// Starts the operation on a background thread; returns the job id.
    pub fn submit(&mut self, d: Descriptor, ctx: &FileContext, dest: Option<PathBuf>, suffix: String) -> u64 {
        let id = self.next;
        self.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let total = if d.batch == Batch::Aggregate { 1 } else { ctx.items.len() };
        self.list.push(Job { id, descriptor: d, status: Status::Queued, total, items: Vec::new(), undo: Vec::new(),
            finished: None, undone: false, retry: Some((dest.clone(), suffix.clone())), cancel: cancel.clone() });
        let (items, tx, notify) = (ctx.items.clone(), self.tx.clone(), self.notify.clone());
        std::thread::spawn(move || {
            let send = |r: ItemResult, u: Option<Undo>| { let _ = tx.send(Event::Item(id, r, u)); notify(); };
            let stage = |s: Status| { let _ = tx.send(Event::Stage(id, s)); notify(); };
            let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
            stage(Status::Validating);
            // Stale context (SPEC §6.1): a file deleted or replaced by another kind since it was picked is not touched.
            let check = d.batch != Batch::Aggregate; // a zip of a folder is judged as a whole
            let (items, stale): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| !check || i.path.exists() && (i.kind == super::context::FileKind::Folder || super::capability::detect(&i.path) == i.kind));
            for i in stale { send(ItemResult { input: i.path, output: Err(Reason::Changed.key().into()) }, None); }
            stage(Status::Running);
            if d.op == Op::Zip {
                let r = exec::zip(&items);
                let input = items.first().map(|i| i.path.clone()).unwrap_or_default();
                match r { Ok((out, u)) => send(ItemResult { input, output: Ok(out) }, Some(u)), Err(e) => send(ItemResult { input, output: Err(e) }, None) }
            } else {
                // Image and audio items run in parallel; rayon caps them at the core count. One bad file never stops the others.
                items.par_iter().for_each(|item| {
                    if cancel.load(Ordering::Relaxed) { return send(ItemResult { input: item.path.clone(), output: Err(Reason::Cancelled.key().into()) }, None); }
                    let r = std::panic::catch_unwind(|| exec::run(d.op, item, dest.as_deref(), &suffix, &cancel)).unwrap_or_else(|_| Err(Reason::Crashed.key().into()));
                    match r {
                        Ok((out, u)) => send(ItemResult { input: item.path.clone(), output: Ok(out) }, Some(u)),
                        Err(e) => send(ItemResult { input: item.path.clone(), output: Err(e) }, None),
                    }
                });
            }
            let _ = tx.send(Event::Done(id));
            notify();
        });
        id
    }

    /// Applies finished work; call once per frame. Returns ids of jobs that just ended.
    pub fn poll(&mut self) -> Vec<u64> {
        let mut ended = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Stage(id, s) => if let Some(j) = self.get_mut(id) && j.status.active() { j.status = s; },
                Event::Item(id, r, u) => if let Some(j) = self.get_mut(id) { j.items.push(r); j.undo.extend(u); },
                Event::Done(id) => if let Some(j) = self.list.iter_mut().find(|j| j.id == id) {
                    let ok = j.items.iter().filter(|i| i.output.is_ok()).count();
                    j.status = if j.cancel.load(Ordering::Relaxed) && ok < j.total { Status::Cancelled }
                        else if ok == j.total { Status::Succeeded } else if ok == 0 { Status::Failed } else { Status::Partial };
                    j.finished = Some(SystemTime::now());
                    ended.push(id);
                    if let Some(file) = &self.history { append(file, j); }
                },
            }
        }
        ended
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Job> { self.list.iter_mut().find(|j| j.id == id) }

    /// Inputs of the job that failed (not cancelled) and can run again: the job is over and kept its settings.
    pub fn retryable(&self, id: u64) -> Vec<PathBuf> {
        let Some(j) = self.list.iter().find(|j| j.id == id) else { return Vec::new() };
        if j.status.active() || j.retry.is_none() || j.descriptor.batch == Batch::Aggregate { return Vec::new(); }
        j.items.iter().filter(|i| i.output.as_ref().is_err_and(|e| e != Reason::Cancelled.key())).map(|i| i.input.clone()).collect()
    }

    /// Runs the failed items of job `id` again as a new job (SPEC S29: per-item retry). Returns the new id.
    pub fn retry(&mut self, id: u64) -> Option<u64> {
        let failed = self.retryable(id);
        let j = self.list.iter().find(|j| j.id == id)?;
        let (d, (dest, suffix)) = (j.descriptor, j.retry.clone()?);
        let ctx = FileContext::new(failed);
        (!ctx.is_empty()).then(|| self.submit(d, &ctx, dest, suffix))
    }

    /// Undoes every eligible output of the job; returns how many items were undone and what was refused.
    pub fn undo(&mut self, id: u64) -> Result<usize, String> {
        let job = self.get_mut(id).ok_or("No such job")?;
        if job.undone { return Err("Already undone".into()); }
        job.undone = true;
        let mut done = 0;
        let mut refused = Vec::new();
        for u in &job.undo {
            match super::undo::apply(u) { Ok(()) => done += 1, Err(e) => refused.push(e) }
        }
        if refused.is_empty() { Ok(done) } else { Err(refused.join("; ")) }
    }
}

// History file: one finished job per line, tab-separated:
// finished (unix seconds) \t operation id \t status \t total \t items
// items are "input\x1foutput" or "input\x1f!error", joined by \x1e. Windows paths cannot contain these control characters.
fn append(file: &std::path::Path, j: &Job) {
    use std::io::Write;
    let secs = j.finished.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let items: Vec<String> = j.items.iter().map(|i| match &i.output {
        Ok(p) => format!("{}\x1f{}", i.input.display(), p.display()),
        Err(e) => format!("{}\x1f!{}", i.input.display(), e.replace(['\t', '\n', '\r', '\x1e', '\x1f'], " ")),
    }).collect();
    let line = format!("{secs}\t{}\t{:?}\t{}\t{}\n", j.descriptor.id, j.status, j.total, items.join("\x1e"));
    if let Some(dir) = file.parent() { let _ = std::fs::create_dir_all(dir); }
    let _ = std::fs::OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| f.write_all(line.as_bytes()));
}

impl Jobs {
    /// Loads finished jobs younger than `days` from `file`, drops older lines (SPEC §12.4 retention), and
    /// appends new jobs there from now on. Loaded jobs have no undo (it only lasts seconds).
    pub fn load_history(&mut self, file: PathBuf, days: u64) {
        let now = SystemTime::now();
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let ops: Vec<_> = super::registry::all().collect();
        let mut kept = String::new();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let [secs, id, status, total, items] = f[..] else { continue };
            let Ok(secs) = secs.parse::<u64>() else { continue };
            let finished = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
            if now.duration_since(finished).is_ok_and(|age| age > Duration::from_secs(days * 86_400)) { continue; }
            let Some(d) = ops.iter().find(|d| d.id == id) else { continue };
            let status = match status { "Succeeded" => Status::Succeeded, "Partial" => Status::Partial, "Failed" => Status::Failed, _ => Status::Cancelled };
            let items = items.split('\x1e').filter(|s| !s.is_empty()).filter_map(|s| {
                let (input, out) = s.split_once('\x1f')?;
                Some(ItemResult { input: input.into(), output: match out.strip_prefix('!') { Some(e) => Err(e.to_string()), None => Ok(out.into()) } })
            }).collect();
            kept.push_str(line);
            kept.push('\n');
            self.list.push(Job { id: self.next, descriptor: *d, status, total: total.parse().unwrap_or(0), items, undo: Vec::new(),
                finished: Some(finished), undone: false, retry: None, cancel: Arc::new(AtomicBool::new(false)) });
            self.next += 1;
        }
        if kept.len() != text.len() { let _ = std::fs::write(&file, kept); }
        self.history = Some(file);
    }
}

impl Jobs {
    /// Forgets finished jobs here and in the history file. Running jobs stay.
    pub fn clear_history(&mut self) {
        self.list.retain(|j| j.status.active());
        if let Some(f) = &self.history { let _ = std::fs::write(f, ""); }
    }
}
