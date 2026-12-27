//! What the Images page shows of the selected file: asks a worker for pictures, one encode at a time, and stops work whose
//! result nobody wants any more.
use super::host;
use crate::{domain::{conversion::ConversionSettings, reason::Reason}, ipc::{FromWorker, Picture}};
use std::{path::{Path, PathBuf}, sync::{Arc, mpsc}};

#[derive(Debug, Clone, PartialEq)]
pub struct Request { pub path: PathBuf, pub settings: ConversionSettings, /** Pixels the page has for it. */ pub area: (u32, u32) }

/// The pictures there are; they stay until better ones come.
pub struct Shown { pub path: PathBuf, pub original: Picture, pub result: Option<(ConversionSettings, Picture)> }

/// A worker and what it was asked last. `busy`: it still owes the answer.
struct Run { number: u32, worker: host::Preview, request: Request, busy: bool }

enum Event { Answer(FromWorker), Ended(Result<(), Reason>) }

pub struct Preview {
    pub shown: Option<Shown>,
    /// Goes up when `shown` may be another picture.
    pub version: u32,
    /// The text of a `Reason`, when the last request failed.
    pub error: Option<String>,
    wanted: Option<Request>,
    run: Option<Run>,
    /// Workers started so far; answers of all but the last are stale.
    number: u32,
    /// The request already got a second worker.
    again: bool,
    exe: PathBuf,
    tx: mpsc::Sender<(u32, Event)>,
    rx: mpsc::Receiver<(u32, Event)>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

/// Pictures for `old` still look right in `new`, so a window that changes its size does not start a worker at every step.
fn is_near(old: (u32, u32), new: (u32, u32)) -> bool {
    let near = |o: u32, n: u32| n <= o && n >= o - o / 4;
    near(old.0, new.0) && near(old.1, new.1)
}

impl Preview {
    /// `notify`: see `App::open`.
    pub fn new(exe: PathBuf, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { shown: None, version: 0, error: None, wanted: None, run: None, number: 0, again: false, exe, tx, rx, notify }
    }

    /// Makes the page show this. Costs nothing when it does already.
    pub fn show(&mut self, mut r: Request) {
        if self.exe.as_os_str().is_empty() { return; } // drawn into a file, where the pictures are given
        r.settings.output_dir = None; // changes nothing in the picture
        if let Some(w) = self.wanted.as_ref().filter(|w| w.path == r.path && is_near(w.area, r.area)) { r.area = w.area; }
        if self.wanted.as_ref() == Some(&r) { return; }
        (self.wanted, self.error, self.again) = (Some(r.clone()), None, false);
        match self.run.as_mut().filter(|w| !w.busy && w.request.path == r.path && w.request.area == r.area) {
            Some(run) => {
                run.worker.ask(r.settings.clone());
                (run.request, run.busy) = (r, true);
            }
            None => self.start(r),
        }
    }

    /// Shows nothing and frees the pictures.
    pub fn clear(&mut self) {
        if let Some(run) = self.run.take() { run.worker.cancel(); }
        (self.wanted, self.shown, self.error) = (None, None, None);
    }

    fn start(&mut self, r: Request) {
        if let Some(run) = self.run.take() { run.worker.cancel(); }
        self.number += 1;
        let number = self.number;
        let (tx, notify) = (self.tx.clone(), self.notify.clone());
        let tell = Arc::new(move |e| { let _ = tx.send((number, e)); notify(); });
        let end = tell.clone();
        match host::Preview::start(self.exe.clone(), r.path.clone(), r.area, Some(r.settings.clone()), move |m| tell(Event::Answer(m)), move |e| end(Event::Ended(e))) {
            Ok(worker) => self.run = Some(Run { number, worker, request: r, busy: true }),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Takes in the answers; call after `notify`.
    pub fn poll(&mut self) {
        while let Ok((number, event)) = self.rx.try_recv() {
            let Some(run) = self.run.as_mut().filter(|r| r.number == number) else { continue };
            self.version = self.version.wrapping_add(1);
            match event {
                Event::Answer(FromWorker::Picture(p)) if p.result => {
                    run.busy = false;
                    if let Some(s) = &mut self.shown { s.result = Some((run.request.settings.clone(), p)); }
                }
                Event::Answer(FromWorker::Picture(p)) => {
                    let path = run.request.path.clone();
                    let result = self.shown.take().filter(|s| s.path == path).and_then(|s| s.result);
                    self.shown = Some(Shown { path, original: p, result });
                }
                Event::Answer(FromWorker::Failed { reason, detail, .. }) => {
                    run.busy = false;
                    self.fail(reason.text(&detail));
                }
                Event::Answer(_) => {}
                Event::Ended(how) => {
                    let Some(run) = self.run.take().filter(|r| r.busy) else { continue };
                    match how {
                        // It left at the moment it was asked.
                        Ok(()) if !std::mem::replace(&mut self.again, true) => self.start(run.request),
                        Ok(()) => self.fail(Reason::Internal.key().into()),
                        Err(why) => self.fail(why.key().into()),
                    }
                }
            }
        }
    }

    fn fail(&mut self, why: String) {
        self.error = Some(why);
        // A picture of other settings, or of another file, would look like the answer.
        match (&mut self.shown, &self.wanted) {
            (Some(s), Some(w)) if s.path == w.path => s.result = None,
            _ => self.shown = None,
        }
    }

    /// Something is on its way.
    pub fn is_busy(&self) -> bool { self.run.as_ref().is_some_and(|r| r.busy) }

    /// Bytes of the file before and after, when they belong to these settings.
    pub fn sizes(&self, path: &Path, settings: &ConversionSettings) -> Option<(u64, u64)> {
        let s = self.shown.as_ref().filter(|s| s.path == path)?;
        let (used, result) = s.result.as_ref()?;
        (*used == ConversionSettings { output_dir: None, ..settings.clone() }).then_some((s.original.bytes, result.bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_used_again_when_the_area_shrinks_a_little() {
        assert!(is_near((400, 200), (400, 200)) && is_near((400, 200), (300, 150)));
        assert!(!is_near((400, 200), (401, 200)) && !is_near((400, 200), (299, 200)) && !is_near((400, 200), (400, 149)));
    }
}
