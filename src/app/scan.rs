//! The image scan: finds out about the images of the list in a worker, and knows what is in quarantine.
use super::{App, host::{self, Handle}, images::State};
use crate::{ipc::{self, Found, Verdict}, security::{self, external, quarantine::{self, Entry}}};
use std::{collections::HashSet, io, path::{Path, PathBuf}, sync::{Arc, mpsc}};

/// `rows`: where the files were in the list when it began. `given_up`: set when it was cancelled, to the paths of all rows
/// that waited for a scan then.
struct Run { handle: Handle, files: Arc<[Arc<Path>]>, rows: Vec<usize>, given_up: Option<Vec<Arc<Path>>> }

enum Event {
    Found(usize, Found),
    Ended,
    Listed(Vec<Entry>),
    /// Whether Defender and ClamAV are on this PC.
    Tools([bool; 2]),
    /// The file stored here could not be restored or deleted.
    Refused(PathBuf, Trouble),
}

/// Why a file is still in quarantine.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble { NameTaken, NotRestored(String), NotDeleted(String) }

pub struct Scan {
    /// What is in quarantine, newest first.
    pub entries: Vec<Entry>,
    /// Where those are that the user has not seen yet.
    pub fresh: Vec<PathBuf>,
    /// The user knows from a notice that there are some.
    pub told: bool,
    pub trouble: Option<(PathBuf, Trouble)>,
    /// Defender and ClamAV are there; `None` = not known yet.
    pub tools: Option<[bool; 2]>,
    /// Files done since the scan began to run.
    done: usize,
    run: Option<Run>,
    listed: bool,
    dir: PathBuf,
    exe: PathBuf,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Scan {
    /// `dir`, `exe`, `notify`: see `App::open`.
    pub fn new(dir: &Path, exe: PathBuf, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { entries: Vec::new(), fresh: Vec::new(), told: false, trouble: None, tools: None, done: 0, run: None, listed: false, dir: dir.into(), exe, tx, rx, notify }
    }

    pub fn quarantine_dir(&self) -> PathBuf { self.dir.join("quarantine") }

    /// Runs `f` on a thread, because disks and other programs may be slow.
    fn aside(&self, f: impl FnOnce(&mpsc::Sender<Event>) + Send + 'static) {
        let (tx, notify) = (self.tx.clone(), self.notify.clone());
        let _ = std::thread::Builder::new().name("quarantine".into()).spawn(move || { f(&tx); notify(); });
    }

    fn refresh(&mut self) {
        self.listed = true;
        let dir = self.quarantine_dir();
        self.aside(move |tx| { let _ = tx.send(Event::Listed(quarantine::list(&dir))); });
    }

    /// The page is shown: finds out what it needs, once.
    pub fn show(&mut self) {
        if self.listed || self.exe.as_os_str().is_empty() { return; } // drawn into a file, where all is given
        self.refresh();
        self.aside(|tx| { let _ = tx.send(Event::Tools([external::defender_exe().is_some(), external::clamav_exe().is_some()])); });
    }
    /// The page is gone.
    pub fn hide(&mut self) { (self.entries, self.listed, self.trouble) = (Vec::new(), false, None); }

    /// Puts the file that is stored here back, or deletes it for good.
    pub fn take_out(&mut self, stored: &Path, delete: bool) {
        let Some(entry) = self.entries.iter().find(|e| e.stored == stored).cloned() else { return };
        self.trouble = None;
        let dir = self.quarantine_dir();
        self.aside(move |tx| {
            let trouble = if delete { quarantine::delete(&entry).err().map(|e| Trouble::NotDeleted(e.to_string())) } else {
                quarantine::restore(&entry).err().map(|e| if e.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::AlreadyExists) { Trouble::NameTaken } else { Trouble::NotRestored(e.to_string()) })
            };
            if let Some(t) = trouble { let _ = tx.send(Event::Refused(entry.stored, t)); }
            let _ = tx.send(Event::Listed(quarantine::list(&dir)));
        });
    }

    /// Dangerous files the user must hear of. Only when the scan is over, so that there is one question for all.
    pub fn news(&self) -> Vec<&Entry> {
        if self.is_running() { return Vec::new(); }
        let fresh: HashSet<&PathBuf> = self.fresh.iter().collect();
        self.entries.iter().filter(|e| fresh.contains(&e.stored)).collect()
    }
    pub fn seen(&mut self) { (self.fresh, self.told) = (Vec::new(), false); }

    pub fn is_running(&self) -> bool { self.run.is_some() }
    /// For the exit of the program.
    pub fn stop(&mut self) { if let Some(r) = self.run.take() { r.handle.stop(); } }
}

impl App {
    /// Images are scanned when they are added.
    pub fn scans(&self) -> bool { self.module_on("scan") && self.store.settings().flag("auto_scan") }

    /// Scans the whole list again.
    pub fn scan_images(&mut self) {
        if self.images.is_running() || self.images.is_scanning() { return; }
        for r in &mut self.images.rows { (r.state, r.scan) = (State::Scanning, None); }
        self.images.ended = None;
        self.start_scan();
    }

    /// Images that are added from now on are scanned all the same, once this scan has ended.
    pub fn cancel_scan(&mut self) {
        let Some(r) = &mut self.scan.run else { return };
        r.given_up.get_or_insert_default().extend(self.images.rows.iter().filter(|r| r.state == State::Scanning).map(|r| r.path.clone()));
        r.handle.cancel();
    }

    /// Finished files and all, while a scan runs.
    pub fn scanning(&self) -> Option<(usize, usize)> {
        let left = self.images.rows.iter().filter(|r| r.state == State::Scanning).count();
        (left > 0).then_some((self.scan.done, self.scan.done + left))
    }

    fn start_scan(&mut self) {
        if self.scan.is_running() {
            if !self.images.is_scanning() { self.cancel_scan(); } // the list was cleared
            return;
        }
        let rows: Vec<usize> = (0..self.images.rows.len()).filter(|i| self.images.rows[*i].state == State::Scanning).take(ipc::MAX_ITEMS).collect();
        if rows.is_empty() { self.scan.done = 0; return; }
        let files: Arc<[Arc<Path>]> = rows.iter().map(|i| self.images.rows[*i].path.clone()).collect();
        let s = self.store.settings();
        let task = ipc::Scan { dir: self.scan.dir.clone(), defender: s.flag("defender"), clamav: s.flag("clamav"), deep: s.flag("deep_scan") };
        let (tx, notify) = (self.scan.tx.clone(), self.scan.notify.clone());
        let (end, wake) = (tx.clone(), notify.clone());
        let started = host::Scan { exe: self.scan.exe.clone(), task, files: files.clone(), silence: host::SILENCE }
            .start(move |i, found| { let _ = tx.send(Event::Found(i, found)); notify(); }, move || { let _ = end.send(Event::Ended); wake(); });
        match started {
            Ok(handle) => self.scan.run = Some(Run { handle, files, rows, given_up: None }),
            Err(_) => self.images.not_scanned(&files), // Windows gave no thread
        }
    }

    /// Takes in what the scan found and starts it for new images.
    pub(super) fn poll_scan(&mut self) {
        while let Ok(e) = self.scan.rx.try_recv() {
            match e {
                Event::Found(i, found) => {
                    let Some(run) = &self.scan.run else { continue };
                    self.scan.done += 1;
                    if let Some(stored) = &found.stored { self.scan.fresh.push(stored.clone()); self.scan.told = false; }
                    self.images.scanned(&run.files[i], run.rows[i], found);
                }
                Event::Ended => {
                    if let Some(rows) = self.scan.run.take().and_then(|r| r.given_up) { self.images.not_scanned(&rows); }
                    // The page or the question shows them.
                    if !self.scan.fresh.is_empty() { self.scan.refresh(); }
                }
                Event::Listed(entries) => self.scan.entries = entries,
                Event::Tools(t) => self.scan.tools = Some(t),
                Event::Refused(stored, t) => self.scan.trouble = Some((stored, t)),
            }
        }
        self.start_scan();
    }

    /// The images and the quarantine as a table for Excel.
    pub fn scan_report(&self) -> String {
        let row = |r: &super::images::Row| {
            let found = self.images.found.get(&*r.path);
            let status = match r.scan { None | Some(Verdict::NotScanned) => "not scanned", Some(Verdict::Clean) => "clean", Some(Verdict::Suspicious) => "suspicious", Some(Verdict::Dangerous) => "malicious" };
            let score = match (found, r.scan) { (Some(f), _) => f.score.to_string(), (None, Some(_)) => "0".into(), _ => String::new() };
            [r.path.display().to_string(), status.into(), score, found.map(|f| f.sha256.clone()).unwrap_or_default(), found.map(|f| security::said(f.reasons.iter().map(|(en, _, d)| (en.as_str(), d.as_str())))).unwrap_or_default()]
        };
        security::csv(self.images.rows.iter().map(row), &self.scan.entries)
    }
}
