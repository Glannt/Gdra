use crate::ui::i18n::tr;
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, sync::mpsc::TryRecvError};
use crate::{security::{self, quarantine, Verdict}, engine::worker::{self, ConversionTask, WorkerEvent}, domain::{conversion::{Compression, ConversionSettings, OutputFormat}, preset::{self, Preset}}};

use super::image_file::{FileStatus, ImageFile};

pub struct AppState {
    pub files: Vec<ImageFile>, pub settings: ConversionSettings,
    pub output_dir_text: String, pub is_running: bool, pub completed: usize,
    pub failed: usize, pub skipped: usize, pub job_total: usize,
    pub selected_index: Option<usize>, pub message: String,
    pub recursive_scan: bool,
    /// "Replace earlier results": a result with the same name goes to the Recycle Bin. Inputs are never replaced.
    pub replace_results: bool,
    pub resize_enabled: bool, pub resize_w: u32, pub resize_h: u32, pub target_kb: u32,
    /// Format picked on the Convert tab; restored when switching back to it.
    pub convert_format: OutputFormat,
    /// Scan every added image for hidden payloads before it reaches the queue.
    pub auto_scan: bool,
    pub scan_opts: security::Options,
    pub quarantine_dir: PathBuf,
    /// Files quarantined by the latest scans that the user has not decided about yet.
    pub quarantine_prompt: Vec<quarantine::Entry>,
    task: Option<ConversionTask>,
    /// Saved compression presets (Settings panel chips); the built-in ones until the user saves their own.
    pub presets: Vec<Preset>,
    /// Name being typed for a new preset; `None` while the name field is closed.
    pub preset_draft: Option<String>,
    scans: Vec<std::sync::mpsc::Receiver<ScanResult>>,
}
impl Default for AppState {
    fn default() -> Self { Self { files: vec![], settings: ConversionSettings::default(), output_dir_text: String::new(),
        is_running: false, completed: 0, failed: 0, skipped: 0, job_total: 0, selected_index: None,
        message: tr("Add images to begin", "Thêm ảnh để bắt đầu").into(), recursive_scan: true, replace_results: false,
        resize_enabled: false, resize_w: 1920, resize_h: 1080, target_kb: 200, convert_format: OutputFormat::WebP, task: None, scans: vec![],
        auto_scan: true, scan_opts: security::Options { blocklist: std::sync::Arc::new(security::load_blocklist(&security::data_dir().join("blocklist.txt"))),
            sandbox: std::env::current_exe().ok(), ..Default::default() },
        quarantine_dir: security::data_dir().join("quarantine"), quarantine_prompt: vec![], presets: preset::defaults(), preset_draft: None } }
}
impl AppState {
    /// Expected total output for the whole queue, from one sample the preview really encoded (`sample_in` → `sample_out`
    /// bytes): the sample's ratio applied to every file, capped by the size limit when one is set. `None` without a sample.
    pub fn estimate_output(&self, sample_in: u64, sample_out: u64) -> Option<u64> {
        if sample_in == 0 || self.files.is_empty() { return None; }
        let ratio = sample_out as f64 / sample_in as f64;
        Some(self.files.iter().map(|f| {
            let guess = (f.size_bytes as f64 * ratio) as u64;
            match self.settings.compression { Compression::TargetKb(kb) => guess.min(kb as u64 * 1024), _ => guess }
        }).sum())
    }

    /// Accepts any mix of files and folders; folders are scanned on a background thread, non-images are ignored.
    /// Only file metadata is read (no decoding) so large folders import quickly.
    pub fn add_paths(&mut self, paths: impl IntoIterator<Item=PathBuf>) {
        let paths: Vec<PathBuf> = paths.into_iter().collect();
        let recursive = self.recursive_scan;
        let scan = self.auto_scan.then(|| (self.scan_opts.clone(), self.quarantine_dir.clone()));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut found, mut folders) = (Vec::new(), 0);
            for path in paths {
                if path.is_dir() { folders += 1; collect_dir(&path, recursive, &mut found); } else { found.push(path); }
            }
            let total = found.len();
            let files: Vec<ImageFile> = found.into_iter().filter_map(ImageFile::from_path).collect();
            let ignored = total - files.len();
            let (files, quarantined) = match &scan {
                Some((opts, dir)) => {
                    let (kept, moved) = security::triage(files.into_iter().map(|f| f.path).collect(), opts, dir);
                    (kept.into_iter().filter_map(|(path, report)| Some(ImageFile { scan: Some(report), ..ImageFile::from_path(path)? })).collect(), moved)
                }
                None => (files, vec![]),
            };
            let _ = tx.send(ScanResult { ignored, files, folders, quarantined, reports: vec![] });
        });
        self.scans.push(rx);
        self.message = tr("Scanning…", "Đang quét…").into();
    }
    pub fn is_scanning(&self) -> bool { !self.scans.is_empty() }
    fn merge_scans(&mut self) {
        let mut done = Vec::new();
        self.scans.retain(|rx| match rx.try_recv() {
            Ok(r) => { done.push(r); false }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        for r in done {
            let rescan = !r.reports.is_empty();
            let mut reports: HashMap<PathBuf, _> = r.reports.into_iter().collect();
            for f in &mut self.files { if let Some(report) = reports.remove(&f.path) { f.scan = Some(report); } }
            if !r.quarantined.is_empty() {
                let gone: HashSet<&PathBuf> = r.quarantined.iter().map(|q| &q.original).collect();
                self.files.retain(|f| !gone.contains(&f.path));
                self.selected_index = None; // indices shifted
            }
            let mut known: HashSet<PathBuf> = self.files.iter().map(|f| f.path.clone()).collect();
            let mut added = 0;
            for file in r.files { if known.insert(file.path.clone()) { self.files.push(file); added += 1; } }
            // A single dropped image is previewed right away; a batch waits for the user to pick one.
            if added == 1 && r.folders == 0 && self.selected_index.is_none() { self.selected_index = Some(self.files.len() - 1); }
            let mut msg = format!("{} {added} {}", tr("Added", "Đã thêm"), tr("image(s)", "ảnh"));
            if r.folders > 0 { msg += &format!(" {} {} {}", tr("from", "từ"), r.folders, tr("folder(s)", "thư mục")); }
            if r.ignored > 0 { msg += &format!(", {} {} {}", tr("ignored", "bỏ qua"), r.ignored, tr("non-image file(s)", "file không phải ảnh")); }
            if !r.quarantined.is_empty() { msg += &format!(" · {} {} {}", tr("quarantined", "đã cách ly"), r.quarantined.len(), tr("dangerous file(s)", "file nguy hiểm")); }
            if !rescan || !r.quarantined.is_empty() { self.message = msg; } else { self.message = tr("Scan finished", "Quét xong").into(); }
            self.quarantine_prompt.extend(r.quarantined);
        }
    }
    pub fn remove_file(&mut self, index: usize) {
        if self.is_running || index >= self.files.len() { return; }
        self.files.remove(index);
        self.selected_index = match self.selected_index {
            Some(s) if s == index => None,
            Some(s) if s > index => Some(s - 1),
            other => other,
        };
    }
    pub fn clear(&mut self) { if !self.is_running { self.files.clear(); self.selected_index = None; self.message = tr("Queue cleared", "Đã xoá hàng chờ").into(); } }
    pub fn selected(&self) -> Option<&ImageFile> { self.selected_index.and_then(|i| self.files.get(i)) }
    pub fn total_input_bytes(&self) -> u64 { self.files.iter().map(|f| f.size_bytes).sum() }
    pub fn total_output_bytes(&self) -> u64 { self.files.iter().filter_map(|f| f.output_size).sum() }
    /// Settings exactly as a conversion job will use them (output folder and resize applied).
    pub fn effective_settings(&self) -> ConversionSettings {
        let mut s = self.settings.clone();
        let dir = self.output_dir_text.trim();
        s.output_dir = (!dir.is_empty()).then(|| PathBuf::from(dir));
        (s.max_width, s.max_height) = if self.resize_enabled { (Some(self.resize_w), Some(self.resize_h)) } else { (None, None) };
        s
    }
    pub fn start(&mut self) { let paths = self.files.iter().filter(|f| !is_blocked(f)).map(|f| f.path.clone()).collect(); self.start_paths(paths); }
    pub fn start_selected(&mut self) { if let Some(f) = self.selected().filter(|f| !is_blocked(f)) { let p = vec![f.path.clone()]; self.start_paths(p); } }
    fn start_paths(&mut self, paths: Vec<PathBuf>) {
        if self.is_running || paths.is_empty() { return; }
        self.completed=0; self.failed=0; self.skipped=0; self.job_total=paths.len();
        let chosen: HashSet<&PathBuf> = paths.iter().collect();
        for f in self.files.iter_mut().filter(|f| chosen.contains(&f.path)) { f.status=FileStatus::Queued; f.output_size=None; f.output_path=None; }
        let workers=std::thread::available_parallelism().map(|n| n.get().min(8)).unwrap_or(4);
        self.task=Some(worker::start(paths,self.effective_settings(),self.replace_results,workers));
        self.is_running=true; self.message=tr("Compression started", "Bắt đầu nén").into();
    }
    pub fn progress(&self) -> f32 { (self.completed + self.failed + self.skipped) as f32 / self.job_total.max(1) as f32 }
    /// Folder of the most relevant finished output: the selected file's, else any.
    pub fn output_folder(&self) -> Option<PathBuf> {
        self.selected().and_then(|f| f.output_path.as_ref())
            .or_else(|| self.files.iter().find_map(|f| f.output_path.as_ref()))
            .and_then(|p| p.parent().map(Path::to_path_buf))
    }
    pub fn cancel(&mut self) { if let Some(task)=&self.task { task.cancel.store(true,std::sync::atomic::Ordering::Relaxed); } self.message=tr("Cancellation requested", "Đang huỷ").into(); }
    pub fn poll(&mut self) {
        self.merge_scans();
        let mut events = Vec::new();
        if let Some(task) = &self.task {
            loop {
                match task.receiver.try_recv() {
                    Ok(event) => events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
        } else {
            return;
        }

        if events.is_empty() { return; }
        let rows: HashMap<PathBuf, usize> = self.files.iter().enumerate().map(|(i, f)| (f.path.clone(), i)).collect();
        let mut done = false;
        for event in events {
            match event {
                WorkerEvent::Started(path) => {
                    if let Some(file) = rows.get(&path).map(|i| &mut self.files[*i]) {
                        file.status = FileStatus::Processing;
                    }
                }
                WorkerEvent::Skipped(path) => {
                    if let Some(file) = rows.get(&path).map(|i| &mut self.files[*i]) {
                        file.status = FileStatus::Skipped(tr("Cancelled", "Đã huỷ").into());
                        self.skipped += 1;
                    }
                }
                WorkerEvent::Finished { input, result } => {
                    if let Some(file) = rows.get(&input).map(|i| &mut self.files[*i]) {
                        match result {
                            Ok(result) => {
                                file.status = FileStatus::Completed;
                                file.output_size = Some(result.output_bytes);
                                file.output_path = Some(result.output_path);
                                self.completed += 1;
                            }
                            Err(error) => {
                                file.status = FileStatus::Failed(error);
                                self.failed += 1;
                            }
                        }
                    }
                }
                WorkerEvent::AllDone => done = true,
            }
        }

        if done {
            self.is_running = false;
            self.task = None;
            self.message = format!(
                "{}: {} {}, {} {}, {} {}", tr("Finished", "Hoàn tất"), self.completed, tr("succeeded", "thành công"),
                self.failed, tr("failed", "lỗi"), self.skipped, tr("skipped", "bỏ qua")
            );
        }
    }
    pub fn set_format(&mut self, format: OutputFormat) { self.settings.format=format; if format!=OutputFormat::Same { self.convert_format=format; } }
}

struct ScanResult { files: Vec<ImageFile>, folders: usize, ignored: usize, quarantined: Vec<quarantine::Entry>, reports: Vec<(PathBuf, security::ScanReport)> }

fn collect_dir(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return; };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue; };
        if kind.is_dir() && recursive { collect_dir(&path, recursive, out); }
        else if kind.is_file() { out.push(path); }
    }
}

fn is_blocked(f: &ImageFile) -> bool { f.scan.as_ref().is_some_and(|s| s.verdict == Verdict::Malicious) }

impl AppState {
    /// Re-scans the whole queue in the background (e.g. after turning auto-scan or an antivirus on).
    pub fn rescan(&mut self) {
        if self.is_running || self.files.is_empty() { return; }
        let paths = self.files.iter().map(|f| f.path.clone()).collect();
        let (opts, dir) = (self.scan_opts.clone(), self.quarantine_dir.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (reports, quarantined) = security::triage(paths, &opts, &dir);
            let _ = tx.send(ScanResult { files: vec![], folders: 0, ignored: 0, quarantined, reports });
        });
        self.scans.push(rx);
        self.message = tr("Scanning…", "Đang quét…").into();
    }
    pub fn preset_from_settings(&self, name: &str) -> Preset {
        Preset { name: Preset::clean_name(name), compression: self.settings.compression, quality: self.settings.quality,
            resize: self.resize_enabled.then_some((self.resize_w, self.resize_h)) }
    }

    pub fn apply_preset(&mut self, p: &Preset) {
        self.settings.compression = p.compression;
        if let Compression::TargetKb(kb) = p.compression { self.target_kb = kb; }
        self.settings.quality = p.quality;
        self.resize_enabled = p.resize.is_some();
        if let Some((w, h)) = p.resize { (self.resize_w, self.resize_h) = (w, h); }
    }

    pub fn restore(&mut self, entry: &quarantine::Entry) -> anyhow::Result<()> {
        quarantine::restore(entry)?;
        self.message = format!("{} {}", tr("Restored", "Đã khôi phục"), entry.original.display());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_scales_the_sample_and_respects_the_limit() {
        let mut s = AppState::default();
        assert_eq!(s.estimate_output(100, 40), None, "empty queue");
        let file = |n: u64| ImageFile { path: "a.png".into(), name: "a.png".into(), size_bytes: n, width: None, height: None,
            format: "PNG".into(), output_size: None, output_path: None, status: FileStatus::Queued, scan: None };
        s.files = vec![file(1000), file(3000)];
        assert_eq!(s.estimate_output(100, 40), Some(1600));
        s.settings.compression = Compression::TargetKb(1); // 1024 bytes each at most
        assert_eq!(s.estimate_output(100, 40), Some(400 + 1024));
        assert_eq!(s.estimate_output(0, 40), None);
    }

    /// Comparing every new file with every old one took 50 million comparisons.
    #[test]
    fn adding_many_files_is_quick() {
        let mut s = AppState::default();
        let file = |i: usize| ImageFile { path: format!("C:/a folder with a long name/picture {i}.png").into(), name: String::new(), size_bytes: 1, width: None, height: None,
            format: "PNG".into(), output_size: None, output_path: None, status: FileStatus::Queued, scan: None };
        for _ in 0..2 {
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(ScanResult { files: (0..10_000).map(file).collect(), folders: 1, ignored: 0, quarantined: vec![], reports: vec![] }).unwrap();
            s.scans.push(rx);
            let t = std::time::Instant::now();
            s.poll();
            assert!(t.elapsed() < std::time::Duration::from_millis(200), "{:?}", t.elapsed());
            assert_eq!(s.files.len(), 10_000);
        }
    }

    #[test]
    fn capture_then_apply() {
        let mut s = AppState::default();
        s.apply_preset(&preset::defaults()[1]);
        let p = s.preset_from_settings("a|b");
        assert_eq!((p.name.as_str(), p.compression, p.resize), ("a b", Compression::TargetKb(300), Some((1280, 1280))));
        assert_eq!(s.preset_from_settings("Email"), preset::defaults()[1]);
    }
}
