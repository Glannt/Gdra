//! Whether something is on a disk, found out on a thread of its own: a network drive may take half a minute to say no.
use std::{path::{Path, PathBuf}, sync::{Arc, mpsc}};

/// What was asked, and when: the same path in another round is asked again.
type Question = (PathBuf, u64);

pub struct There {
    /// The last question, with its answer once that is there.
    asked: Option<(Question, Option<bool>)>,
    /// A thread is on its way, for this or an older question. There is only one, however many questions come meanwhile.
    busy: bool,
    pub(super) check: fn(&Path) -> bool,
    tx: mpsc::Sender<(Question, bool)>,
    rx: mpsc::Receiver<(Question, bool)>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl There {
    /// `check` answers for a path. `notify`: see `App::open`.
    pub fn new(check: fn(&Path) -> bool, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { asked: None, busy: false, check, tx, rx, notify }
    }

    /// The answer, `None` until it is known. Costs nothing when this was asked before.
    pub fn ask(&mut self, path: &Path, round: u64) -> Option<bool> {
        if self.asked.as_ref().is_none_or(|((p, r), _)| (&**p, *r) != (path, round)) {
            self.asked = Some(((path.into(), round), None));
            self.start();
        }
        self.answer()
    }
    pub fn answer(&self) -> Option<bool> { self.asked.as_ref()?.1 }
    pub fn is_waiting(&self) -> bool { self.asked.as_ref().is_some_and(|a| a.1.is_none()) }
    pub fn forget(&mut self) { self.asked = None; }

    fn start(&mut self) {
        let Some((question, None)) = self.asked.clone().filter(|_| !self.busy) else { return };
        let (tx, notify, check) = (self.tx.clone(), self.notify.clone(), self.check);
        let look = move || { let there = check(&question.0); let _ = tx.send((question, there)); notify(); };
        self.busy = std::thread::Builder::new().name("there".into()).spawn(look).is_ok();
        // Windows gave no thread.
        if !self.busy && let Some(a) = &mut self.asked { a.1 = Some(false); }
    }

    /// Takes in the answer; call after `notify`.
    pub fn poll(&mut self) {
        while let Ok((question, there)) = self.rx.try_recv() {
            self.busy = false;
            if let Some(a) = self.asked.as_mut().filter(|a| a.0 == question) { a.1 = Some(there); }
            self.start();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Mutex, time::{Duration, Instant}};

    /// Stands for a network that does not answer until this is given back.
    static HANGS: Mutex<()> = Mutex::new(());

    #[test]
    fn a_drive_that_does_not_answer_holds_nobody_up() {
        let mut t = There::new(|p| { let _wait = HANGS.lock(); p.ends_with("b") }, Arc::new(|| {}));
        let hang = HANGS.lock().unwrap();
        let start = Instant::now();
        for p in ["a", "a", "c", "b"] { assert_eq!(t.ask(Path::new(p), 0), None); }
        assert!(start.elapsed() < Duration::from_millis(500) && t.is_waiting());
        drop(hang);
        while t.answer().is_none() { t.poll(); assert!(start.elapsed() < Duration::from_secs(10)); std::thread::sleep(Duration::from_millis(1)); }
        assert_eq!((t.answer(), t.busy), (Some(true), false), "the last question; `c` was never looked for");
        assert_eq!(t.ask(Path::new("b"), 0), Some(true));
        assert_eq!(t.ask(Path::new("b"), 1), None, "a new round");
    }
}
