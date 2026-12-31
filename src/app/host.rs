//! Runs worker processes for the resident: starts one, feeds it, follows its answers, stops it when asked or when it
//! hangs, and goes on in a new one when a file brings it down. One thread per task drives this, so nothing here blocks
//! a window. Nothing a worker says is trusted.
use crate::{domain::{context::{FileKind, Item}, conversion::ConversionSettings, output::{remove_any, temp_prefix}, reason::Reason}, ipc::{self, Found, FromWorker, Task, ToWorker, Verdict, Work, MAX_ITEMS}, security::sandbox::job::{self, ram}, worker};
use std::{collections::{HashSet, VecDeque}, io::{self, BufReader, BufWriter, ErrorKind, Write}, os::windows::process::CommandExt, path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio}, sync::{Arc, atomic::{AtomicU32, Ordering::Relaxed}, mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender}}, thread::{self, JoinHandle}, time::{Duration, Instant}};

/// A cancelled worker may finish what it is doing for this long, then it is ended.
const GRACE: Duration = Duration::from_millis(800);
/// A batch that says nothing for this long hangs.
pub const SILENCE: Duration = Duration::from_secs(600);
/// File information; FFprobe itself gets 10 s.
const INFO_SILENCE: Duration = Duration::from_secs(12);
/// One encode of a preview, at the slowest settings of a large image.
const PREVIEW_SILENCE: Duration = Duration::from_secs(120);
const STACK: usize = 256 << 10;

enum Signal {
    Cancel,
    /// For the worker, which has its input already.
    Say(ToWorker),
    /// The worker has all its input. Dropping this pipe tells it to stop.
    Fed(ChildStdin),
    Frame(FromWorker),
    /// Its output ended; `bad` after something that is not a frame.
    Closed { bad: bool },
}

/// A running task.
pub struct Handle { signals: SyncSender<Signal>, thread: JoinHandle<()> }

impl Handle {
    pub fn cancel(&self) { let _ = self.signals.send(Signal::Cancel); }
    /// Cancels and waits until the worker is gone and its temp files are deleted (about a second at most).
    pub fn stop(self) { self.cancel(); let _ = self.thread.join(); }

    fn start(run: impl FnOnce(Line) + Send + 'static) -> io::Result<Self> {
        let (signals, rx) = sync_channel(256);
        let tx = signals.clone();
        let thread = thread::Builder::new().stack_size(STACK).spawn(move || run(Line { tx, rx, cancelled: false, grace: GRACE }))?;
        Ok(Self { signals, thread })
    }
}

/// How a worker process ended.
enum Exit { Finished, Crashed, BadFrame, Silent, NotStarted(String) }

/// The signals of one task, for all the workers it needs.
struct Line { tx: SyncSender<Signal>, rx: Receiver<Signal>, cancelled: bool, /** How long a cancelled worker may go on. */ grace: Duration }

impl Line {
    /// One worker from start to end; also returns its process id. `take` gets each answer and refuses impossible ones.
    fn session(&mut self, exe: &Path, silence: Option<Duration>, feed: impl FnOnce(&mut dyn Write) -> io::Result<()> + Send, mut take: impl FnMut(FromWorker) -> bool) -> (Exit, u32) {
        const FLAGS: u32 = 0x0800_0000 | 0x4000; // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
        let mut child = match Command::new(exe).arg(worker::ARG).creation_flags(FLAGS).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            Ok(c) => c,
            Err(e) => return (Exit::NotStarted(e.to_string()), 0),
        };
        let pid = child.id();
        // It waits for its input, so it is inside the job object before it touches a file.
        let job = job::confine(&child, (ram().0 / 2) as usize, 8);
        let (job, stdin, stdout) = match (job, child.stdin.take(), child.stdout.take()) {
            (Ok(j), Some(i), Some(o)) => (j, i, o),
            (job, ..) => { let _ = (child.kill(), child.wait()); return (Exit::NotStarted(job.err().unwrap_or_default()), pid); }
        };
        let tx = self.tx.clone();
        let exit = thread::scope(|s| {
            // Writing and reading block, so they have a thread; ending the worker unblocks it.
            let pipes = thread::Builder::new().stack_size(STACK).spawn_scoped(s, move || {
                let mut stdin = BufWriter::new(stdin);
                let fed = feed(&mut stdin).and_then(|()| stdin.flush());
                if let (Ok(()), Ok(stdin)) = (fed, stdin.into_inner()) { let _ = tx.send(Signal::Fed(stdin)); }
                let mut stdout = BufReader::new(stdout);
                let bad = loop {
                    match FromWorker::read(&mut stdout) {
                        Ok(Some(m)) => { let _ = tx.send(Signal::Frame(m)); }
                        Ok(None) => break false,
                        Err(e) => break e.kind() == ErrorKind::InvalidData,
                    }
                };
                let _ = tx.send(Signal::Closed { bad });
            });
            if let Err(e) = pipes { job.kill_all(); return Exit::NotStarted(e.to_string()); }
            self.follow(&job, silence, &mut take)
        });
        let _ = (child.kill(), child.wait());
        (exit, pid)
    }

    fn follow(&mut self, job: &job::Job, silence: Option<Duration>, take: &mut dyn FnMut(FromWorker) -> bool) -> Exit {
        let after = |d: Duration| Some(Instant::now() + d);
        let mut input = None;
        let mut deadline = if self.cancelled { after(self.grace) } else { silence.and_then(after) };
        let mut exit = None;
        loop {
            let signal = match deadline {
                Some(d) => self.rx.recv_timeout(d.saturating_duration_since(Instant::now())),
                None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match signal {
                Ok(Signal::Cancel) if self.cancelled => {}
                Ok(Signal::Cancel) => { self.cancelled = true; input = None; if exit.is_none() { deadline = after(self.grace); } }
                Ok(Signal::Say(m)) => if let Some(pipe) = &mut input {
                    // Never blocks: it is small, and the worker reads at once. One that has just ended is seen below.
                    let _ = m.write(pipe);
                    if exit.is_none() { deadline = silence.and_then(after); }
                },
                Ok(Signal::Fed(pipe)) => if !self.cancelled { input = Some(pipe); },
                Ok(Signal::Frame(_)) if matches!(exit, Some(Exit::Finished | Exit::BadFrame)) => {}
                Ok(Signal::Frame(FromWorker::End)) => { exit = Some(Exit::Finished); input = None; deadline = after(GRACE); }
                Ok(Signal::Frame(m)) => if !take(m) { exit = Some(Exit::BadFrame); job.kill_all(); }
                    else if !self.cancelled && exit.is_none() { deadline = silence.and_then(after); },
                Ok(Signal::Closed { bad }) => {
                    drop(input);
                    if bad { job.kill_all(); }
                    return exit.unwrap_or(if bad { Exit::BadFrame } else { Exit::Crashed });
                }
                Err(_) => { exit = exit.or(Some(Exit::Silent)); deadline = None; job.kill_all(); }
            }
        }
    }
}

/// How far a file got in a worker.
#[derive(Clone, Copy, PartialEq)]
enum State { Waiting, Started, Ended }

/// The result of one file: what was made, or the text of a `Reason`.
type Answer = Result<PathBuf, String>;

/// What a batch says about a file. `Made`: this folder was not there and was made for the result.
pub enum Told { Started, Made(PathBuf), /** So many percent are done. */ Part(u8), Ended(Answer) }

pub struct Batch { pub exe: PathBuf, pub work: Work, pub items: Vec<Item>, pub silence: Duration }

impl Batch {
    /// `report` hears when a file is started, and gets the result of every item once (of a zip: of the first), in any order; `done` runs last.
    pub fn start(self, mut report: impl FnMut(&Item, Told) + Send + 'static, done: impl FnOnce() + Send + 'static) -> io::Result<Handle> {
        Handle::start(move |mut line| { self.run(&mut line, &mut report); done(); })
    }

    fn run(&self, line: &mut Line, report: &mut dyn FnMut(&Item, Told)) {
        let total = if self.work.is_aggregate() { 1 } else { self.items.len() };
        // Copying and zipping are as slow as the disk and say nothing on the way; the user can cancel them.
        let quiet = matches!(self.work, Work::Op { op, .. } if op.is_file_action());
        let mut made: Vec<PathBuf> = Vec::new();
        let mut rounds = VecDeque::from([(0..total).collect::<Vec<usize>>()]);
        while let Some(round) = rounds.pop_front() {
            if round.is_empty() { continue; }
            let mut state = vec![State::Waiting; round.len()];
            // The last folder that was made for each file.
            let mut made_up = vec![u32::MAX; round.len()];
            let (mut results, known) = (Vec::new(), made.len());
            let feed = |w: &mut dyn Write| self.feed(&round, &made[..known], w);
            let exit = if line.cancelled { Exit::Crashed } else {
                let (exit, pid) = line.session(&self.exe, (!quiet).then_some(self.silence), feed, |m| {
                    let (n, answer) = match m {
                        FromWorker::Started(n) => {
                            let Some(s) = state.get_mut(n as usize).filter(|s| **s == State::Waiting) else { return false };
                            *s = State::Started;
                            report(&self.items[round[n as usize]], Told::Started);
                            return true;
                        }
                        FromWorker::Made { item: n, up } => {
                            // Each once, the highest first.
                            if state.get(n as usize) != Some(&State::Started) || up >= std::mem::replace(&mut made_up[n as usize], up) { return false; }
                            let item = &self.items[round[n as usize]];
                            let folder = self.work.folder(&item.path);
                            let Some(folder) = folder.as_ref().and_then(|f| f.ancestors().nth(up as usize)).filter(|f| f.file_name().is_some()) else { return false };
                            report(item, Told::Made(folder.into()));
                            return true;
                        }
                        FromWorker::Part { item: n, percent } => {
                            if state.get(n as usize) != Some(&State::Started) { return false; }
                            report(&self.items[round[n as usize]], Told::Part(percent));
                            return true;
                        }
                        FromWorker::Done { item, output } => (item as usize, Ok(output)),
                        FromWorker::Failed { item, reason, detail } => (item as usize, Err(reason.text(&detail))),
                        _ => return false,
                    };
                    let Some(s) = state.get_mut(n).filter(|s| **s == State::Started) else { return false };
                    let i = round[n];
                    if answer.as_ref().is_ok_and(|p| p.parent() != self.work.folder(&self.items[i].path).as_deref()) { return false; }
                    *s = State::Ended;
                    results.extend(answer.as_ref().ok().cloned());
                    report(&self.items[i], Told::Ended(answer));
                    true
                });
                if !matches!(exit, Exit::Finished) { self.clean(pid); }
                exit
            };
            made.append(&mut results);
            let with = |want: State| round.iter().zip(&state).filter(|(_, s)| **s == want).map(|(i, _)| *i).collect::<Vec<_>>();
            let (started, waiting) = (with(State::Started), with(State::Waiting));
            let mut fail = |items: &[usize], why: String| for i in items { report(&self.items[*i], Told::Ended(Err(why.clone()))); };
            if line.cancelled {
                fail(&started, Reason::Cancelled.key().into());
                fail(&waiting, Reason::Cancelled.key().into());
                continue;
            }
            let why = match exit {
                Exit::Silent => Reason::TookTooLong,
                Exit::Crashed => Reason::Crashed,
                Exit::BadFrame | Exit::Finished => Reason::Internal,
                Exit::NotStarted(e) => { fail(&waiting, Reason::Internal.text(&e)); continue; }
            };
            if started.is_empty() { fail(&waiting, why.key().into()); continue; } // no file to blame: the next worker would do the same
            // One that ran alone is to blame. Of several any may be, so each gets a worker of its own.
            if started.len() == 1 || why == Reason::TookTooLong { fail(&started, why.key().into()); } else { rounds.extend(started.into_iter().map(|i| vec![i])); }
            rounds.push_back(waiting);
        }
    }

    fn feed(&self, round: &[usize], made: &[PathBuf], w: &mut dyn Write) -> io::Result<()> {
        ToWorker::Task(Task::Batch(self.work.clone())).write(w)?;
        if matches!(self.work, Work::Images { replace: true, .. }) {
            // All inputs and the results so far, also those of earlier workers.
            for p in self.items.iter().map(|i| &i.path).chain(made) { ToWorker::Keep(p.clone()).write(w)?; }
        }
        let mut send = |i: &Item| ToWorker::Item(i.path.clone(), i.kind).write(w);
        if self.work.is_aggregate() { self.items.iter().try_for_each(&mut send)?; } else { round.iter().try_for_each(|i| send(&self.items[*i]))?; }
        ToWorker::Go.write(w)
    }

    /// Deletes what an ended worker left half written, only where this job writes.
    fn clean(&self, pid: u32) {
        let folders: HashSet<PathBuf> = self.items.iter().filter_map(|i| self.work.folder(&i.path)).collect();
        for entry in folders.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(&temp_prefix(pid)) { let _ = remove_any(&entry.path()); }
        }
    }
}

/// Scans files for hidden code. `silence`: see `SILENCE`.
pub struct Scan { pub exe: PathBuf, pub task: ipc::Scan, pub files: Arc<[Arc<Path>]>, pub silence: Duration }

impl Scan {
    /// `report` gets the number of a file and what was found, once for each file unless the scan is cancelled, in any order; `done` runs last.
    pub fn start(self, mut report: impl FnMut(usize, Found) + Send + 'static, done: impl FnOnce() + Send + 'static) -> io::Result<Handle> {
        Handle::start(move |mut line| { self.run(&mut line, &mut report); done(); })
    }

    fn run(&self, line: &mut Line, report: &mut dyn FnMut(usize, Found)) {
        let mut rounds = VecDeque::from([(0..self.files.len()).collect::<Vec<usize>>()]);
        while let Some(round) = rounds.pop_front() {
            if round.is_empty() || line.cancelled { continue; }
            let mut state = vec![State::Waiting; round.len()];
            let feed = |w: &mut dyn Write| {
                ToWorker::Task(Task::Scan(self.task.clone())).write(w)?;
                round.iter().try_for_each(|i| ToWorker::Item(self.files[*i].to_path_buf(), FileKind::Image).write(w))?;
                ToWorker::Go.write(w)
            };
            let (exit, _) = line.session(&self.exe, Some(self.silence), feed, |m| {
                let (n, from, to) = match &m { FromWorker::Started(n) => (*n, State::Waiting, State::Started), FromWorker::Scanned { item, .. } => (*item, State::Started, State::Ended), _ => return false };
                let Some(s) = state.get_mut(n as usize).filter(|s| **s == from) else { return false };
                *s = to;
                if let FromWorker::Scanned { found, .. } = m { report(round[n as usize], found); }
                true
            });
            if line.cancelled { continue; }
            let with = |want: State| round.iter().zip(&state).filter(|(_, s)| **s == want).map(|(i, _)| *i).collect::<Vec<_>>();
            let (started, waiting) = (with(State::Started), with(State::Waiting));
            // It says nothing about a file that the scanner broke down or ran out of memory on it.
            let mut give_up = |files: &[usize]| for i in files {
                let (en, vi) = Reason::NotScanned.label();
                report(*i, Found { verdict: Verdict::NotScanned, score: 0, sha256: String::new(), reasons: vec![(en.into(), vi.into(), String::new())], stored: None });
            };
            // As in a batch: several get a worker of their own to find the one to blame.
            if started.is_empty() { give_up(&waiting); continue; }
            if started.len() == 1 || matches!(exit, Exit::Silent) { give_up(&started); } else { rounds.extend(started.into_iter().map(|i| vec![i])); }
            rounds.push_back(waiting);
        }
    }
}

/// A worker that shows one file with the settings it is told.
pub struct Preview { handle: Handle, /** Answers it still may give. */ due: Arc<AtomicU32> }

impl Preview {
    /// `each` gets the original, then one picture or `Failed` for these settings, if there are any, and for each `ask`. The worker goes by itself after some idle seconds; `done` runs last.
    pub fn start(exe: PathBuf, path: PathBuf, area: (u32, u32), settings: Option<ConversionSettings>, mut each: impl FnMut(FromWorker) + Send + 'static, done: impl FnOnce(Result<(), Reason>) + Send + 'static) -> io::Result<Self> {
        let due = Arc::new(AtomicU32::new(1 + settings.is_some() as u32));
        let left = due.clone();
        let handle = Handle::start(move |mut line| {
            line.grace = Duration::ZERO; // it writes no file, and its result is of no use
            let feed = |w: &mut dyn Write| {
                ToWorker::Task(Task::Preview(path, area)).write(w)?;
                ToWorker::Go.write(w)?;
                settings.map_or(Ok(()), |s| ToWorker::Settings(s).write(w))
            };
            let (exit, _) = line.session(&exe, Some(PREVIEW_SILENCE), feed, |m| {
                let fits = match &m {
                    FromWorker::Picture(p) => p.pixels.width() <= area.0 && p.pixels.height() <= area.1,
                    FromWorker::Failed { .. } => true,
                    _ => false,
                };
                let fits = fits && left.try_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok();
                if fits { each(m); }
                fits
            });
            done(outcome(exit, line.cancelled));
        })?;
        Ok(Self { handle, due })
    }

    /// Only when the last answer is there.
    pub fn ask(&self, settings: ConversionSettings) {
        self.due.fetch_add(1, Relaxed);
        let _ = self.handle.signals.send(Signal::Say(ToWorker::Settings(settings)));
    }
    /// Ends the worker at once.
    pub fn cancel(&self) { self.handle.cancel(); }
}

fn outcome(exit: Exit, cancelled: bool) -> Result<(), Reason> {
    match exit {
        Exit::Finished => Ok(()),
        _ if cancelled => Err(Reason::Cancelled),
        Exit::Silent => Err(Reason::TookTooLong),
        Exit::Crashed => Err(Reason::Crashed),
        Exit::BadFrame | Exit::NotStarted(_) => Err(Reason::Internal),
    }
}

/// Runs any other task: `input` follows the task, `each` gets the answers as they come, `done` whether all came.
pub fn ask(exe: PathBuf, task: Task, input: Vec<ToWorker>, mut each: impl FnMut(FromWorker) + Send + 'static, done: impl FnOnce(Result<(), Reason>) + Send + 'static) -> io::Result<Handle> {
    Handle::start(move |mut line| {
        let silence = matches!(task, Task::Info(_)).then_some(INFO_SILENCE); // a dialog waits for the user, the others for the disk
        let mut left = MAX_ITEMS + 1;
        let feed = |w: &mut dyn Write| { ToWorker::Task(task.clone()).write(w)?; input.iter().try_for_each(|m| m.write(w))?; ToWorker::Go.write(w) };
        let (exit, _) = line.session(&exe, silence, feed, |m| {
            left -= 1;
            let fits = left > 0 && matches!((&m, &task), (FromWorker::Field(_), Task::Info(_)) | (FromWorker::Picked(_), Task::Pick(_))
                | (FromWorker::Done { .. } | FromWorker::Failed { .. }, Task::Clipboard(_) | Task::Undo)
                | (FromWorker::Step(_) | FromWorker::Failed { .. }, Task::Ffmpeg { install: true }) | (FromWorker::Ffmpeg { .. }, Task::Ffmpeg { .. }));
            if fits { each(m); }
            fits
        });
        done(outcome(exit, line.cancelled));
    })
}
