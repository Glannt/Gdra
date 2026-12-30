//! The Images page without its looks: the list of files, the options, the job that works on the list and what became of
//! every file.
use super::{App, jobs::Job, preview::Preview, there::There};
use crate::{domain::{context::{FileContext, FileKind}, conversion::{Compression, ConversionSettings, OutputFormat, is_supported_image}, preset::{self, Preset}, settings::Settings, reason::Reason, undo::Undo}, ipc::{Found, MAX_ITEMS, Verdict, Work, item}};
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, sync::{Arc, mpsc}};

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Waiting,
    Scanning,
    Working,
    /** By this job. */ Done { bytes: u64, job: u64 },
    /// The text of a `Reason`.
    Failed(Box<str>),
    /// The job was cancelled before its turn.
    Skipped,
}

/// Small, because there may be many. A scan holds the same paths, not copies.
pub struct Row { pub path: Arc<Path>, pub bytes: u64, pub state: State, /** What the last scan said; a suspicious file is converted all the same. */ pub scan: Option<Verdict> }

/// What was not put on the list since the user last looked.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Refused { pub not_images: usize, pub known: usize, /** More than one job may have. */ pub too_many: usize }

/// The rows `first..first + total` are the files of this job, in this order.
struct Run { job: u64, first: usize, total: usize, /** Results taken in. */ seen: usize, good: usize, /** Row after the last result. */ next: usize, saved: i64 }

/// How the last job of this page went, without the results that were taken back.
#[derive(Debug, Clone, PartialEq)]
pub struct Ended { pub job: u64, pub good: usize, pub total: usize, /** Bytes; negative when the results are larger. */ pub saved: i64, /** Of the first result. */ pub folder: Option<PathBuf> }

/// Files that were found in what the user gave.
struct Added { files: Vec<(Arc<Path>, u64)>, refused: Refused, folders: bool, /** They are to be scanned. */ scan: bool }

pub struct Images {
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    /// What the scan had to say about files that are not simply clean.
    pub found: HashMap<Box<Path>, Found>,
    /// Largest width and height of the results, when they are limited.
    pub limit: Option<(u32, u32)>,
    /// Where the results go instead of `converted` beside each file.
    pub folder: Option<PathBuf>,
    /// Whether the folder of the results is there.
    output: There,
    pub preview: Preview,
    pub refused: Refused,
    pub ended: Option<Ended>,
    /// Files are being dragged over the window.
    pub dragged: bool,
    run: Option<Run>,
    /// Threads that look for files.
    adding: usize,
    tx: mpsc::Sender<Added>,
    rx: mpsc::Receiver<Added>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

/// Every file in `paths` and in the folders among them. Decodes and opens nothing.
fn collect(paths: Vec<PathBuf>, recursive: bool) -> Added {
    let mut a = Added { files: Vec::new(), refused: Refused::default(), folders: false, scan: false };
    let take = |a: &mut Added, path: PathBuf, bytes: u64| {
        if !is_supported_image(&path) { a.refused.not_images += 1; } else if a.files.len() == MAX_ITEMS { a.refused.too_many += 1; } else { a.files.push((path.into(), bytes)); }
    };
    let mut folders = Vec::new();
    for path in paths {
        match std::fs::metadata(&path) {
            Ok(m) if m.is_dir() => { a.folders = true; folders.push(path); }
            Ok(m) => take(&mut a, path, m.len()),
            Err(_) => a.refused.not_images += 1,
        }
        while let Some(folder) = folders.pop() {
            let mut inner = Vec::new();
            for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                // Links to folders are not followed, so there is no way round in a circle.
                match e.file_type() {
                    Ok(t) if t.is_dir() => if recursive { inner.push(e.path()); },
                    Ok(t) if t.is_file() => take(&mut a, e.path(), e.metadata().map_or(0, |m| m.len())),
                    _ => {}
                }
            }
            folders.extend(inner.into_iter().rev());
        }
    }
    a
}

/// Bytes a file will have, judged by one that went from `sample.0` to `sample.1`.
fn estimate(bytes: u64, sample: (u64, u64), compression: Compression) -> u64 {
    let out = (bytes as f64 * sample.1 as f64 / sample.0.max(1) as f64).round() as u64;
    match compression { Compression::TargetKb(kb) => out.min(kb as u64 * 1024), _ => out }
}

impl Images {
    /// `exe`, `notify`: see `App::open`.
    pub fn new(exe: PathBuf, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { rows: Vec::new(), selected: None, found: HashMap::new(), limit: None, folder: None, output: There::new(Path::is_dir, notify.clone()), preview: Preview::new(exe, notify.clone()), refused: Refused::default(), ended: None, dragged: false, run: None, adding: 0, tx, rx, notify }
    }

    /// Looks for images in these files and folders on another thread; `poll` puts them on the list. `scan`: they wait for
    /// a scan before they can be converted.
    pub fn add(&mut self, paths: Vec<PathBuf>, recursive: bool, scan: bool) {
        if paths.is_empty() { return; }
        let (tx, notify) = (self.tx.clone(), self.notify.clone());
        let look = move || { let _ = tx.send(Added { scan, ..collect(paths, recursive) }); notify(); };
        if std::thread::Builder::new().name("add".into()).spawn(look).is_ok() { self.adding += 1; }
    }
    pub fn is_adding(&self) -> bool { self.adding > 0 }

    /// Takes in found files and the news of the job; call after `notify`.
    pub fn poll(&mut self, jobs: &[Job]) {
        while let Ok(a) = self.rx.try_recv() { self.adding -= 1; self.merge(a); }
        self.follow(jobs);
        self.preview.poll();
        self.output.poll();
    }

    fn merge(&mut self, a: Added) {
        self.refused.not_images += a.refused.not_images;
        self.refused.too_many += a.refused.too_many;
        let before = self.rows.len();
        let mut known: HashSet<&Path> = HashSet::with_capacity(before + a.files.len());
        known.extend(self.rows.iter().map(|r| &*r.path));
        let new: Vec<bool> = a.files.iter().map(|f| known.insert(&f.0)).collect();
        drop(known);
        self.rows.reserve_exact(a.files.len().min(MAX_ITEMS - before));
        for ((path, bytes), new) in a.files.into_iter().zip(new) {
            if !new { self.refused.known += 1; continue; }
            if self.rows.len() == MAX_ITEMS { self.refused.too_many += 1; continue; }
            self.rows.push(Row { path, bytes, state: if a.scan { State::Scanning } else { State::Waiting }, scan: None });
        }
        let added = self.rows.len() - before;
        if added > 0 { self.ended = None; }
        // One image that was dropped is previewed at once; of many the user picks one.
        if added == 1 && !a.folders && self.selected.is_none() { self.selected = Some(before); }
    }

    /// The rows cannot be changed while a job works on them.
    pub fn is_running(&self) -> bool { self.run.is_some() }
    /// The job that works on the list.
    pub fn job(&self) -> Option<u64> { self.run.as_ref().map(|r| r.job) }

    pub fn is_scanning(&self) -> bool { self.rows.iter().any(|r| r.state == State::Scanning) }

    /// `at`: where the file was in the list when its scan began. A dangerous one leaves the list when it was moved.
    pub(super) fn scanned(&mut self, path: &Path, at: usize, found: Found) {
        // Rows above it may be gone meanwhile, so it is there or a little higher.
        let Some(i) = (0..self.rows.len().min(at + 1)).rev().find(|i| *self.rows[*i].path == *path) else { return };
        if found.stored.is_some() { return self.drop_row(i); }
        let r = &mut self.rows[i];
        r.scan = Some(found.verdict);
        r.state = match (found.verdict, found.reasons.first()) {
            (Verdict::Dangerous, why) => State::Failed(Reason::Blocked.text(why.map_or("", |w| w.0.as_str())).into()),
            _ => State::Waiting,
        };
        if found.reasons.is_empty() { self.found.remove(path); } else { self.found.insert(path.into(), found); }
    }
    /// The scan ended before it came to these files. The rows themselves are meant, not later ones with the same path.
    pub(super) fn not_scanned(&mut self, given_up: &[Arc<Path>]) {
        let these: HashSet<*const Path> = given_up.iter().map(Arc::as_ptr).collect();
        for r in self.rows.iter_mut().filter(|r| r.state == State::Scanning && these.contains(&Arc::as_ptr(&r.path))) { r.state = State::Waiting; }
    }

    pub fn remove(&mut self, i: usize) { if !self.is_running() && i < self.rows.len() { self.drop_row(i); } }

    /// Also while a job runs: a row that is scanned then was added later, so it is below those of the job.
    fn drop_row(&mut self, i: usize) {
        let row = self.rows.remove(i);
        self.found.remove(&*row.path);
        self.ended = None;
        self.selected = match self.selected {
            Some(s) if s == i => (!self.rows.is_empty()).then(|| i.min(self.rows.len() - 1)),
            Some(s) if s > i => Some(s - 1),
            s => s,
        };
        if self.selected.is_none() { self.preview.clear(); }
    }

    /// Empties the list; the files stay.
    pub fn clear(&mut self) {
        if self.is_running() { return; }
        (self.rows, self.selected, self.ended, self.refused, self.found) = (Vec::new(), None, None, Refused::default(), HashMap::new());
        self.preview.clear();
    }

    pub fn bytes(&self) -> u64 { self.rows.iter().map(|r| r.bytes).sum() }

    /// Bytes of all files now and, as far as the preview tells, after the job. `None` when no preview used these settings.
    pub fn estimate(&self, settings: &ConversionSettings) -> Option<(u64, u64)> {
        let sample = self.preview.sizes(&self.rows.get(self.selected?)?.path, settings)?;
        Some(self.rows.iter().fold((0, 0), |sum, r| (sum.0 + r.bytes, sum.1 + estimate(r.bytes, sample, settings.compression))))
    }

    /// `only`: this row, else all.
    fn files(&self, only: Option<usize>) -> (usize, FileContext) {
        let first = only.unwrap_or(0);
        let rows = if only.is_some() { self.rows.get(first..=first) } else { self.rows.get(..) }.unwrap_or_default();
        (first, FileContext { items: rows.iter().map(|r| item(r.path.to_path_buf(), FileKind::Image)).collect() })
    }

    /// This job works on these rows now.
    pub fn began(&mut self, job: u64, first: usize, total: usize) {
        for r in &mut self.rows[first..first + total] { r.state = State::Waiting; }
        self.ended = None;
        self.run = Some(Run { job, first, total, seen: 0, good: 0, next: first, saved: 0 });
    }

    fn follow(&mut self, jobs: &[Job]) {
        let Some(run) = &mut self.run else { return };
        let Some(job) = jobs.iter().find(|j| j.id == run.job) else { self.run = None; return };
        let rows = &mut self.rows[run.first..run.first + run.total];
        for i in &job.items[run.seen..] {
            run.seen += 1;
            // Results come nearly in the order of the rows, so the search is short.
            let start = run.next - run.first;
            let Some(at) = (start..run.total).chain(0..start).find(|n| *rows[*n].path == *i.input) else { continue };
            run.next = run.first + (at + 1) % run.total;
            rows[at].state = match &i.output {
                Ok(_) => {
                    let bytes = match job.undo.get(run.good) { Some(Undo::Created { size, .. } | Undo::Moved { size, .. }) => *size, None => 0 };
                    run.good += 1;
                    run.saved += rows[at].bytes as i64 - bytes as i64;
                    State::Done { bytes, job: job.id }
                }
                Err(_) if !i.failed() => State::Skipped,
                Err(e) => State::Failed(e.as_str().into()),
            };
        }
        // They are started in order.
        for r in rows.iter_mut().take(job.started).filter(|r| r.state == State::Waiting) { r.state = State::Working; }
        if job.status.active() { return; }
        let folder = job.items.iter().find_map(|i| i.output.as_ref().ok()?.parent().map(Path::to_path_buf));
        self.ended = Some(Ended { job: job.id, good: run.good, total: run.total, saved: run.saved, folder });
        self.run = None;
    }

    /// An undo of this job ended: the rows of results that are gone are as before the job.
    pub(super) fn undone(&mut self, job: &Job) {
        self.output.forget(); // its folder may be gone, too
        let gone: HashSet<&Path> = job.items.iter().filter(|i| i.output.as_ref().is_ok_and(|o| job.gone.contains(o))).map(|i| &*i.input).collect();
        let mut ended = self.ended.as_mut().filter(|e| e.job == job.id);
        for r in &mut self.rows {
            let State::Done { bytes, job: by } = r.state else { continue };
            if by != job.id || !gone.contains(&*r.path) { continue; }
            r.state = State::Waiting;
            if let Some(e) = &mut ended { (e.good, e.total, e.saved) = (e.good - 1, e.total - 1, e.saved - (r.bytes as i64 - bytes as i64)); }
        }
        if let Some(e) = &mut ended { e.folder = job.first_left.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf); }
        if ended.is_some_and(|e| e.good == 0) { self.ended = None; }
    }
}

/// The saved options of the page, without what lasts only until Gdra ends.
fn saved(s: &Settings) -> ConversionSettings {
    let format = if s.flag("keep_format") { OutputFormat::Same } else { OutputFormat::ALL.into_iter().find(|f| f.extension() == s.get("convert_format")).unwrap_or(OutputFormat::WebP) };
    ConversionSettings { format, quality: s.int("quality") as u8, avif_speed: s.int("avif_speed") as u8, compression: Compression::from_code(s.get("compression")).unwrap_or(Compression::Balanced), ..Default::default() }
}

impl App {
    pub fn image_settings(&self) -> ConversionSettings {
        let limit = self.images.limit;
        ConversionSettings { output_dir: self.images.folder.clone(), max_width: limit.map(|l| l.0), max_height: limit.map(|l| l.1), ..saved(self.store.settings()) }
    }

    /// Changes an option of the page.
    pub fn set_image(&mut self, name: &str, value: &str) {
        self.store.set(name, value);
        self.images.ended = None; // the bar shows the estimate again
    }

    /// Where the results of the selected image go, else of the first, and whether that folder is there as far as is known.
    /// Asked anew only for another folder and after a job.
    pub fn output(&mut self) -> Option<(PathBuf, bool)> {
        let i = &self.images;
        let input = i.rows.get(i.selected.unwrap_or(0)).map(|r| &*r.path);
        let folder = i.folder.clone().or_else(|| Some(self.image_settings().folder(input?)))?;
        let there = self.images.output.ask(&folder, self.images.ended.is_some() as u64) == Some(true);
        Some((folder, there))
    }

    /// `None`: a folder beside each image.
    pub fn set_output(&mut self, folder: Option<PathBuf>) { (self.images.folder, self.images.ended) = (folder, None); }

    pub fn add_images(&mut self, paths: Vec<PathBuf>) { self.images.add(paths, self.store.settings().flag("recursive"), self.scans()); }

    /// Files came over the window or left it.
    pub fn drag_images(&mut self, on: bool) { self.images.dragged = on && self.module_on("images"); }
    /// Files were dropped on the window or came from the command line.
    pub fn drop_images(&mut self, paths: Vec<PathBuf>) {
        self.images.dragged = false;
        self.store.set("page", "images");
        if self.module_on("images") { self.add_images(paths); }
    }

    pub fn presets(&self) -> Vec<Preset> { preset::load(self.store.settings().get("presets")) }

    /// The options as a preset has them.
    fn as_preset(&self, name: String) -> Preset {
        let s = saved(self.store.settings());
        Preset { name, compression: s.compression, quality: s.quality, resize: self.images.limit }
    }
    /// The preset that says what the options say.
    pub fn preset(&self, all: &[Preset]) -> Option<usize> { all.iter().position(|p| *p == self.as_preset(p.name.clone())) }

    pub fn use_preset(&mut self, p: &Preset) {
        self.set_image("compression", &p.compression.code());
        self.set_image("quality", &p.quality.to_string());
        self.images.limit = p.resize;
    }
    /// Saves the options under this name, in the place of one that has it.
    pub fn save_preset(&mut self, name: &str) {
        let new = self.as_preset(Preset::clean_name(name));
        if new.name.is_empty() { return; }
        let mut all = self.presets();
        match all.iter_mut().find(|p| p.name == new.name) { Some(p) => *p = new, None => all.push(new) }
        self.store.set("presets", &preset::save(&all));
    }
    pub fn delete_preset(&mut self, i: usize) {
        let mut all = self.presets();
        if i < all.len() { all.remove(i); }
        self.store.set("presets", &preset::save(&all));
    }

    /// Starts the job for the whole list or only the selected row; the answer is its number.
    pub fn convert_images(&mut self, only_selected: bool) -> Option<u64> {
        if self.images.is_running() || self.images.is_scanning() || only_selected && self.images.selected.is_none() { return None; }
        let (first, files) = self.images.files(self.images.selected.filter(|_| only_selected));
        let total = files.items.len();
        let work = Work::Images { settings: self.image_settings(), replace: self.store.settings().flag("replace_results") };
        let id = self.jobs.submit(work, files)?;
        self.images.began(id, first, total);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::jobs::{ItemResult, Status};

    fn dir(name: &str) -> crate::common::Dir { crate::common::dir(&format!("images-{name}")) }

    fn list(names: &[&str]) -> Images {
        let mut i = Images::new(PathBuf::new(), Arc::new(|| {}));
        i.merge(found(names, true));
        i
    }
    fn found(names: &[&str], folders: bool) -> Added { Added { files: names.iter().map(|n| (Path::new(n).into(), 1000)).collect(), refused: Refused::default(), folders, scan: false } }
    fn names(i: &Images) -> Vec<String> { i.rows.iter().map(|r| r.path.display().to_string()).collect() }

    #[test]
    fn folders_are_searched_and_the_rest_is_counted() {
        let d = dir("collect");
        std::fs::create_dir_all(d.join("in/deep")).unwrap();
        for f in ["a.PNG", "b.txt", "in/c.jpg", "in/deep/d.svg", "in/deep/e.exe"] { std::fs::write(d.join(f), b"12345").unwrap(); }
        let got = |paths: &[&str], deep| {
            let a = collect(paths.iter().map(|p| d.join(p)).collect(), deep);
            (a.files.iter().map(|f| (f.0.strip_prefix(&d).unwrap().to_string_lossy().replace('\\', "/"), f.1)).collect::<Vec<_>>(), a.refused.not_images, a.folders)
        };
        let is = |names: &[&str]| names.iter().map(|n| (n.to_string(), 5)).collect::<Vec<_>>();
        assert_eq!(got(&["a.PNG", "b.txt", "gone.png"], true), (is(&["a.PNG"]), 2, false));
        assert_eq!(got(&["in", "a.PNG"], true), (is(&["in/c.jpg", "in/deep/d.svg", "a.PNG"]), 1, true));
        assert_eq!(got(&["in"], false), (is(&["in/c.jpg"]), 0, true));
    }

    #[test]
    fn a_file_is_listed_once_and_one_alone_is_selected() {
        let mut i = list(&[]);
        i.merge(found(&["a.png"], false));
        assert_eq!(i.selected, Some(0), "one file");
        i.merge(found(&["b.png", "a.png", "b.png"], false));
        assert_eq!((names(&i), i.refused.known, i.selected), (vec!["a.png".into(), "b.png".into()], 2, Some(0)));
        assert_eq!(list(&["a.png"]).selected, None, "from a folder");
        let mut i = list(&[]);
        i.merge(found(&["a.png", "b.png"], false));
        assert_eq!(i.selected, None, "of two the user picks one");
    }

    #[test]
    fn the_selection_stays_on_its_file() {
        let mut i = list(&["a", "b", "c", "d"]);
        i.selected = Some(2);
        i.remove(0);
        assert_eq!(i.selected, Some(1));
        i.remove(2);
        assert_eq!(i.selected, Some(1));
        i.remove(1);
        assert_eq!((i.selected, names(&i)), (Some(0), vec!["b".to_string()]), "the one that took its place, so Delete can be pressed again");
        i.remove(5);
        i.remove(0);
        assert_eq!((i.selected, i.rows.len()), (None, 0));
    }

    #[test]
    fn ten_thousand_files_are_small_and_quick() {
        let many: Vec<String> = (0..10_000).map(|n| format!(r"D:\Pictures\2026\Holiday at the lake\DSC_{n:05}.png")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let t = std::time::Instant::now();
        let mut i = list(&many);
        i.merge(found(&many, true));
        assert!(t.elapsed().as_millis() < 200, "{:?}", t.elapsed());
        assert_eq!((i.rows.len(), i.refused.known), (10_000, 10_000));
        assert!(size_of::<Row>() <= 56);
    }

    #[test]
    fn the_estimate_goes_by_the_sample_and_never_over_the_target() {
        assert_eq!([1000, 3000].map(|b| estimate(b, (100, 40), Compression::Balanced)), [400, 1200]);
        assert_eq!([1000, 3000].map(|b| estimate(b, (100, 40), Compression::TargetKb(1))), [400, 1024]);
        assert_eq!(estimate(0, (0, 40), Compression::Balanced), 0);
    }

    fn job(id: u64, started: usize, results: &[(&str, Result<u64, &str>)], total: usize, status: Status) -> Job {
        let mut j = Job::new(id, Work::Images { settings: Default::default(), replace: false }, total);
        j.items = results.iter().map(|(n, r)| ItemResult { input: n.into(), output: r.map(|_| Path::new(r"D:\out").join(n)).map_err(String::from) }).collect();
        j.undo = results.iter().filter_map(|(n, r)| Some(Undo::Created { path: n.into(), size: r.ok()?, modified: None })).collect();
        (j.started, j.status) = (started, status);
        j
    }

    #[test]
    fn every_row_follows_its_file_through_the_job() {
        let mut i = list(&["a", "b", "c", "d", "e"]);
        i.began(7, 0, 5);
        i.merge(found(&["f"], false)); // added while it runs
        i.follow(&[job(7, 3, &[("b", Ok(100))], 5, Status::Running)]);
        use State::*;
        let states = |i: &Images| i.rows.iter().map(|r| r.state.clone()).collect::<Vec<_>>();
        assert_eq!(states(&i), [Working, Done { bytes: 100, job: 7 }, Working, Waiting, Waiting, Waiting]);
        i.remove(0);
        i.clear();
        assert_eq!((i.rows.len(), i.job()), (6, Some(7)), "nothing is removed meanwhile");
        let end = [("b", Ok(100)), ("a", Err("Output failed validation")), ("c", Ok(1500)), ("d", Err("Cancelled")), ("e", Err("Cancelled"))];
        i.follow(&[job(7, 4, &end, 5, Status::Cancelled)]);
        assert_eq!(states(&i), [Failed("Output failed validation".into()), Done { bytes: 100, job: 7 }, Done { bytes: 1500, job: 7 }, Skipped, Skipped, Waiting]);
        assert_eq!((i.ended.clone(), i.is_running()), (Some(Ended { job: 7, good: 2, total: 5, saved: 400, folder: Some(r"D:\out".into()) }), false));
        i.follow(&[]);
        i.merge(found(&["g"], false));
        assert_eq!(i.ended, None, "a new list");
    }

    fn found_in(verdict: Verdict, stored: bool) -> Found {
        let reasons = if verdict == Verdict::Clean { Vec::new() } else { vec![("Odd".into(), "Lạ".into(), "x".into())] };
        Found { verdict, score: 0, sha256: String::new(), reasons, stored: stored.then(|| "q".into()) }
    }

    #[test]
    fn a_scan_changes_the_rows_and_takes_dangerous_ones_away() {
        let mut i = list(&["a"]);
        i.merge(Added { scan: true, ..found(&["b", "c", "d", "e"], true) });
        assert!(i.is_scanning() && i.rows[0].state == State::Waiting);
        i.selected = Some(4);
        i.remove(0); // meanwhile
        for (path, at, f) in [("d", 3, found_in(Verdict::Suspicious, false)), ("b", 1, found_in(Verdict::Dangerous, true)), ("c", 2, found_in(Verdict::Clean, false)), ("gone", 9, found_in(Verdict::Clean, false))] { i.scanned(Path::new(path), at, f); }
        assert_eq!((names(&i), i.selected), (vec!["c".into(), "d".into(), "e".into()], Some(2)));
        assert_eq!(i.rows.iter().map(|r| (r.state.clone(), r.scan)).collect::<Vec<_>>(), [(State::Waiting, Some(Verdict::Clean)), (State::Waiting, Some(Verdict::Suspicious)), (State::Scanning, None)]);
        assert_eq!(i.found.len(), 1, "with its reasons");
        i.scanned(Path::new("e"), 4, found_in(Verdict::Dangerous, false));
        assert_eq!((&i.rows[2].state, i.is_scanning()), (&State::Failed("Blocked: Odd".into()), false), "could not be moved: it stays and says why");
        i.began(1, 0, 3);
        i.follow(&[job(1, 1, &[("d", Ok(5))], 3, Status::Cancelled)]);
        assert_eq!(i.rows[1].scan, Some(Verdict::Suspicious), "a job does not forget it");
        i.clear();
        assert!(i.found.is_empty());
    }

    #[test]
    fn a_job_for_one_row_changes_only_that() {
        let mut i = list(&["a", "b", "c"]);
        i.rows[0].state = State::Done { bytes: 5, job: 0 };
        assert_eq!(i.files(Some(1)).1.items.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["b"]);
        i.began(1, 1, 1);
        i.follow(&[job(1, 1, &[("b", Ok(10))], 1, Status::Succeeded)]);
        assert_eq!(i.rows.iter().map(|r| r.state.clone()).collect::<Vec<_>>(), [State::Done { bytes: 5, job: 0 }, State::Done { bytes: 10, job: 1 }, State::Waiting]);
        i.began(2, 0, 3);
        i.follow(&[]);
        assert!(!i.is_running(), "a job that is gone does not hold the list");
    }

    #[test]
    fn an_undo_resets_only_the_rows_of_its_job() {
        let mut i = list(&["a", "b", "c"]);
        i.began(1, 0, 3);
        let mut first = job(1, 3, &[("a", Ok(100)), ("b", Ok(200)), ("c", Err("Internal error"))], 3, Status::Partial);
        i.follow(std::slice::from_ref(&first));
        i.began(2, 0, 1); // only "a", again
        let mut second = job(2, 1, &[("a", Ok(300))], 1, Status::Succeeded);
        i.follow(std::slice::from_ref(&second));
        let ended = i.ended.clone();
        let take_all = |j: &mut Job| j.gone = j.items.iter().filter_map(|r| r.output.clone().ok()).collect();
        take_all(&mut first);
        i.undone(&first);
        let failed = State::Failed("Internal error".into());
        assert_eq!(i.rows.iter().map(|r| r.state.clone()).collect::<Vec<_>>(), [State::Done { bytes: 300, job: 2 }, State::Waiting, failed]);
        assert!(ended.is_some() && i.ended == ended, "the bar tells of the second job");
        take_all(&mut second);
        i.undone(&second);
        assert_eq!((&i.rows[0].state, &i.ended), (&State::Waiting, &None));
    }

    #[test]
    fn the_page_does_not_wait_for_the_disk_of_the_results() {
        static HANGS: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let d = dir("output");
        let mut a = App::open(&d, PathBuf::new(), Arc::new(|| {}));
        a.images.output.check = |p| { let _wait = HANGS.lock(); p.is_dir() };
        assert_eq!(a.output(), None, "no image and no folder");
        a.images.merge(found(&[d.join("a.png").to_str().unwrap()], false));
        let (hang, t) = (HANGS.lock().unwrap(), std::time::Instant::now());
        assert_eq!(a.output(), Some((d.join("converted"), false)));
        a.set_output(Some(d.to_path_buf()));
        assert_eq!(a.output(), Some((d.to_path_buf(), false)));
        assert!(t.elapsed().as_millis() < 500);
        drop(hang);
        while a.output() != Some((d.to_path_buf(), true)) { a.poll(); assert!(t.elapsed().as_secs() < 10); std::thread::yield_now(); }
    }

    #[test]
    fn presets_are_applied_saved_replaced_and_deleted() {
        let d = dir("presets");
        let mut a = App::open(&d, PathBuf::new(), Arc::new(|| {}));
        let all = a.presets();
        assert_eq!(a.preset(&all), None, "quality 85 is none of them");
        a.use_preset(&all[1]);
        let s = a.image_settings();
        assert_eq!((s.compression, s.quality, s.max_width, s.max_height, a.preset(&all)), (Compression::TargetKb(300), 75, Some(1280), Some(1280), Some(1)));
        a.set_image("quality", "70");
        assert_eq!(a.preset(&all), None);
        a.save_preset(" Email ");
        assert_eq!((a.presets().len(), a.presets()[1].quality, a.preset(&a.presets())), (3, 70, Some(1)), "the same name is replaced");
        a.save_preset(" | ");
        a.save_preset("");
        a.delete_preset(1);
        a.delete_preset(9);
        assert_eq!(a.presets().iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Web", "Archive"]);
    }

    #[test]
    fn the_format_comes_from_the_settings() {
        let d = dir("format");
        let mut a = App::open(&d, PathBuf::new(), Arc::new(|| {}));
        assert_eq!(a.image_settings(), ConversionSettings::default());
        a.set_image("keep_format", "0");
        a.set_image("convert_format", "avif");
        assert_eq!(a.image_settings().format, OutputFormat::Avif);
        assert_eq!(a.convert_images(false), None, "nothing to do");
        assert_eq!(a.convert_images(true), None);
    }
}
