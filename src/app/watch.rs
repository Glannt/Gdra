//! A worker that answers one window: what a file is, or how it looks. It ends when the window forgets it.
use super::{App, host};
use crate::{domain::reason::Reason, ipc::{FromWorker, Task}};
use std::{path::PathBuf, sync::{Arc, mpsc}};

enum Event { Answer(FromWorker), Ended(Result<(), Reason>) }

pub struct Watch { cancel: Box<dyn Fn()>, rx: mpsc::Receiver<Event>, /** Nothing more comes, and why. */ pub ended: Option<Result<(), Reason>> }

impl Watch {
    /// File information, as `FromWorker::Field`.
    pub fn info(app: &App, path: PathBuf) -> Option<Self> {
        Self::start(app, |each, done| host::ask(app.exe.clone(), Task::Info(path), Vec::new(), each, done).map(|h| Box::new(move || h.cancel()) as _))
    }

    /// One picture that fits in `area`, or `Failed`.
    pub fn picture(app: &App, path: PathBuf, area: (u32, u32)) -> Option<Self> {
        Self::start(app, |each, done| host::Preview::start(app.exe.clone(), path, area, None, each, done).map(|p| Box::new(move || p.cancel()) as _))
    }

    fn start(app: &App, ask: impl FnOnce(Box<dyn FnMut(FromWorker) + Send>, Box<dyn FnOnce(Result<(), Reason>) + Send>) -> std::io::Result<Box<dyn Fn()>>) -> Option<Self> {
        if app.exe.as_os_str().is_empty() { return None; } // drawn into a file, where the answers are given
        let (tx, rx) = mpsc::channel();
        let notify = app.notify.clone();
        let tell = Arc::new(move |e| { let _ = tx.send(e); notify(); });
        let end = tell.clone();
        let cancel = ask(Box::new(move |m| tell(Event::Answer(m))), Box::new(move |r| end(Event::Ended(r)))).ok()?;
        Some(Self { cancel, rx, ended: None })
    }

    /// The next answer that is there; call after `notify`.
    pub fn answer(&mut self) -> Option<FromWorker> {
        match self.rx.try_recv().ok()? { Event::Answer(m) => Some(m), Event::Ended(r) => { self.ended = Some(r); None } }
    }
}

impl Drop for Watch { fn drop(&mut self) { (self.cancel)(); } }
