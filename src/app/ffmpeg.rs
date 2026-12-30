//! FFmpeg as the pages see it: whether it is there, its download when the user asks for one, and its removal. Workers do
//! all of it. Audio jobs wait in the queue until it works.
use super::{App, host::{self, Handle}, jobs::{Jobs, is_audio}};
use crate::{domain::{context::FileContext, reason::Reason}, ipc::{FromWorker, Task, Work}, media::install::{self, Step}};
use std::{path::PathBuf, sync::{Arc, mpsc}};

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Nobody looked since the main window was closed.
    Unknown,
    Looking,
    Missing,
    Getting(Step),
    /// Gdra downloaded it to this folder.
    Own(PathBuf),
    /// It was on the PC already, in this folder.
    OnPath(PathBuf),
}

enum Event { Answer(FromWorker), Ended(Result<(), Reason>), Removed(Option<String>) }

pub struct Ffmpeg {
    pub state: State,
    /// Why the last download failed, in English.
    pub error: Option<String>,
    /// Why the copy could not be removed.
    pub not_removed: Option<String>,
    /// Only one worker at a time, and none while a copy is removed.
    run: Option<Handle>,
    removing: bool,
    exe: PathBuf,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Ffmpeg {
    /// `exe`, `notify`: see `App::open`.
    pub fn new(exe: PathBuf, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { state: State::Unknown, error: None, not_removed: None, run: None, removing: false, exe, tx, rx, notify }
    }

    fn start(&mut self, install: bool) {
        if self.run.is_some() || self.removing || self.exe.as_os_str().is_empty() { return; } // without an exe it is drawn into a file
        let (tx, notify) = (self.tx.clone(), self.notify.clone());
        let tell = Arc::new(move |e| { let _ = tx.send(e); notify(); });
        let end = tell.clone();
        let done = move |r: Result<(), Reason>| {
            // One that was ended could not do it itself.
            if install && r.is_err() { install::clean(); }
            end(Event::Ended(r));
        };
        match host::ask(self.exe.clone(), Task::Ffmpeg { install }, Vec::new(), move |m| tell(Event::Answer(m)), done) {
            Ok(h) => (self.run, self.state) = (Some(h), if install { State::Getting(Step::Downloading(0)) } else { State::Looking }),
            Err(e) => (self.state, self.error) = (State::Missing, install.then(|| e.to_string())),
        }
    }

    /// Finds out whether it is there.
    pub fn look(&mut self) { self.start(false); }
    /// Goes to the network, so only when the user asks for it.
    pub fn download(&mut self) {
        (self.error, self.not_removed) = (None, None);
        self.start(true);
    }
    pub fn is_getting(&self) -> bool { matches!(self.state, State::Getting(_)) }
    /// Ends a download; `poll` hears when its files are gone.
    pub fn cancel(&mut self) { if self.is_getting() && let Some(h) = &self.run { h.cancel(); } }
    /// For the exit of the program: waits until the worker is gone and its files are deleted.
    pub fn stop(&mut self) { if let Some(h) = self.run.take() { h.stop(); } }

    /// Where it is, when it still is there.
    pub fn folder(&self) -> Option<&PathBuf> {
        let (State::Own(f) | State::OnPath(f)) = &self.state else { return None };
        ["ffmpeg.exe", "ffprobe.exe"].iter().all(|n| f.join(n).is_file()).then_some(f)
    }

    /// The next one who needs to know looks again, for it may come or go while nobody watches.
    pub fn forget(&mut self) { if self.run.is_none() && !self.removing { (self.state, self.error, self.not_removed) = (State::Unknown, None, None); } }

    fn remove(&mut self) {
        if self.run.is_some() || self.removing { return; }
        let (tx, notify) = (self.tx.clone(), self.notify.clone());
        let work = move || { let _ = tx.send(Event::Removed(install::remove().err().map(|e| e.to_string()))); notify(); };
        self.removing = std::thread::Builder::new().name("remove".into()).spawn(work).is_ok();
    }

    fn poll(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Answer(FromWorker::Step(s)) => self.state = State::Getting(s),
                Event::Answer(FromWorker::Ffmpeg { own, folder }) => self.state = if own { State::Own(folder) } else { State::OnPath(folder) },
                Event::Answer(FromWorker::Failed { detail, .. }) => self.error = Some(detail),
                Event::Answer(_) => {}
                Event::Ended(r) => {
                    self.run = None;
                    if matches!(self.state, State::Own(_) | State::OnPath(_)) { continue; }
                    let was_download = self.is_getting();
                    self.state = State::Missing;
                    match r {
                        Err(Reason::Cancelled) => self.error = None,
                        Err(why) if was_download => self.error = Some(why.key().into()),
                        _ => {}
                    }
                }
                Event::Removed(why) => {
                    (self.removing, self.not_removed, self.state) = (false, why, State::Unknown);
                    self.look();
                }
            }
        }
    }
}

impl App {
    /// Adds a job. One that needs FFmpeg waits until it is there; see `needs_ffmpeg`.
    pub fn submit(&mut self, work: Work, files: FileContext) -> Option<u64> {
        if is_audio(&work) && self.ffmpeg.folder().is_none() {
            self.jobs.hold(true);
            if !self.ffmpeg.is_getting() { self.ffmpeg.look(); }
        }
        self.jobs.submit(work, files)
    }

    pub(super) fn poll_ffmpeg(&mut self) {
        self.ffmpeg.poll();
        if self.ffmpeg.folder().is_some() { self.jobs.hold(false); }
    }

    /// Jobs wait for FFmpeg, and only the user can help.
    pub fn needs_ffmpeg(&self) -> bool { matches!(self.ffmpeg.state, State::Missing | State::Getting(_)) && self.jobs.held().next().is_some() }

    /// The user does not want FFmpeg now, so the jobs that wait for it are cancelled.
    pub fn give_up_ffmpeg(&mut self) {
        if self.ffmpeg.folder().is_some() { return; }
        for id in self.jobs.held().collect::<Vec<_>>() { self.jobs.cancel(id); }
    }

    /// Gdra's own copy can go: no job may need it.
    pub fn can_remove_ffmpeg(&self) -> bool { !self.ffmpeg.removing && !self.jobs.list.iter().any(|j| j.status.active()) }
    pub fn remove_ffmpeg(&mut self) { if self.can_remove_ffmpeg() && matches!(self.ffmpeg.state, State::Own(_)) { self.ffmpeg.remove(); } }
}

impl Jobs {
    /// The jobs that wait for FFmpeg.
    fn held(&self) -> impl Iterator<Item = u64> { self.list.iter().filter(|j| j.needs_ffmpeg).map(|j| j.id) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::{history::History, jobs::Status}, domain::{conversion::AudioFormat, registry::Op}};

    #[test]
    fn only_audio_jobs_wait() {
        let dir = std::env::temp_dir().join(format!("gdra-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.wav"), b"RIFF\0\0\0\0WAVEfmt ").unwrap();
        // Without a program a job that starts only fails.
        let mut jobs = Jobs::new(PathBuf::new(), History::open(dir.join("jobs.tsv"), 30, 0), Arc::new(|| {}));
        let files = || FileContext::new([dir.join("a.wav")]);
        let work = |op| Work::Op { op, dest: None, suffix: String::new() };
        jobs.hold(true);
        let [mp3, wav] = [AudioFormat::Mp3, AudioFormat::Wav].map(|f| jobs.submit(work(Op::Audio(f)), files()).unwrap());
        let other = jobs.submit(work(Op::Zip), files()).unwrap();
        let status = |jobs: &Jobs, id| jobs.list.iter().find(|j| j.id == id).unwrap().status;
        assert_eq!([mp3, wav, other].map(|id| status(&jobs, id)), [Status::Queued, Status::Queued, Status::Running]);
        jobs.cancel(mp3);
        assert_eq!((status(&jobs, mp3), jobs.held().collect::<Vec<_>>()), (Status::Cancelled, vec![wav]));
        jobs.hold(false);
        assert_eq!(jobs.held().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
