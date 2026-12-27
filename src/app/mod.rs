//! The resident application: settings, jobs and history, and the commands that windows, wheel and menu give. No window code.
pub mod history;
pub mod host;
pub mod import_ron;
pub mod jobs;
pub mod store;

use crate::{domain::{context::FileContext, registry::{self, Descriptor}}, ipc::Work};
use history::History;
use jobs::Jobs;
use std::{path::{Path, PathBuf}, sync::Arc, time::{SystemTime, UNIX_EPOCH}};
use store::Store;

pub struct App { pub store: Store, pub jobs: Jobs }

impl App {
    /// `dir`: the data folder. `exe`: started for the workers. `notify`: called on other threads when `jobs.poll` has work.
    pub fn open(dir: &Path, exe: PathBuf, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let store = Store::open(dir);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let history = History::open(dir.join("jobs.tsv"), store.settings().int("history_days"), now);
        Self { store, jobs: Jobs::new(exe, history, notify) }
    }

    /// Starts an operation of the wheel or the Explorer menu that runs as a job. `dest`: the folder for Copy to and Move
    /// to. `vietnamese`: the UI language, for the names of the results. The error says why it does not fit these files.
    pub fn run(&mut self, d: &Descriptor, files: FileContext, dest: Option<PathBuf>, vietnamese: bool) -> Result<u64, &'static str> {
        registry::can_apply(d, &files)?;
        let (en, vi) = registry::suffix(d.op);
        let suffix = if vietnamese && !self.store.settings().flag("english_suffix") { vi } else { en }.to_string();
        self.jobs.submit(Work::Op { op: d.op, dest, suffix }, files).ok_or("Too many files")
    }
}
