//! The resident application: settings, jobs and history, and the commands that windows, wheel and menu give. No window code.
pub mod ffmpeg;
pub mod history;
pub mod host;
pub mod images;
pub mod import_ron;
pub mod jobs;
pub mod preview;
pub mod scan;
pub mod store;
mod there;
pub mod watch;

use crate::{domain::{context::FileContext, registry::{self, Descriptor, Op}}, ipc::Work, win::keys::{Combo, Shortcut}};
use ffmpeg::Ffmpeg;
use history::History;
use images::Images;
use jobs::{Jobs, News};
use scan::Scan;
use std::{path::{Path, PathBuf}, sync::Arc, time::{SystemTime, UNIX_EPOCH}};
use store::Store;

/// Something a page cannot do itself, because it reaches Windows or all windows. The resident does it after the pass.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Theme, language or transparency changed.
    Look,
    /// A module went on or off.
    Modules,
    StartWithWindows(bool),
    Open(PathBuf),
    Licences,
    /// `None`: the wheel key of a drag.
    EditShortcut(Option<Shortcut>),
    /// Asks before the history is cleared.
    ClearHistory,
    /// Opens a file dialog for the Images page.
    Choose(Choose),
    /// Starts the job of the Images page, for the whole list or only the selected row.
    Convert { only_selected: bool },
    /// Asks for the name of a preset.
    SavePreset,
    /// Asks before the file stored here leaves the quarantine.
    TakeOut { stored: PathBuf, delete: bool },
    /// Shows what is known about a file of the Images page.
    Info(PathBuf),
    Guide,
    /// Another Gdra was started with these files.
    Files(Vec<PathBuf>),
    /// The shortcuts or the wheel key changed, or their dialog was opened or closed.
    Keys,
    /// The user chose this in a notice or a dialog.
    Do(Act),
    /// The user chose this on the wheel. The files of a drag may still have to be looked at, then there are none.
    Picked(Descriptor, Option<FileContext>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choose { Images, Folder, /** Where the results go. */ Output, /** Where the table of the scan goes. */ Report }

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Undo(u64),
    Cancel(u64),
    /// Runs the failed files again.
    Retry(u64),
    ClearHistory,
    Reveal(PathBuf),
    /// Shows the page Activity.
    Details,
    /// Shows the page Audio.
    Audio,
    Copy(String),
    /// Starts an operation with settings of its own.
    Start(Op, FileContext),
    /// The user agreed to move these files.
    Move { files: FileContext, to: PathBuf },
    StopAndExit,
    /// Shows the question about files that went to quarantine.
    Review,
    /// The user agreed: the file stored here goes back to its folder, or is deleted for good.
    Restore(PathBuf),
    Delete(PathBuf),
}

/// Seconds since 1970.
pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// What Windows is set to, as far as pages show it.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Windows { pub starts_gdra: bool, pub transparency: bool }

pub struct App {
    pub store: Store,
    pub jobs: Jobs,
    pub images: Images,
    pub scan: Scan,
    pub ffmpeg: Ffmpeg,
    /// The data folder.
    pub dir: PathBuf,
    pub windows: Windows,
    /// Keys pressed for the shortcut dialog, until it takes them.
    pub recorded: Option<Combo>,
    /// The text that was put on the clipboard last.
    pub copied: Option<String>,
    /// Why the Explorer menu could not be written.
    pub menu_error: Option<String>,
    exe: PathBuf,
    commands: Vec<Command>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl App {
    /// `dir`: the data folder. `exe`: started for the workers. `notify`: called, also on
    /// other threads, when `take_commands` or `jobs.poll` has something.
    pub fn open(dir: &Path, exe: PathBuf, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let store = Store::open(dir);
        let history = History::open(dir.join("jobs.tsv"), store.settings().int("history_days"), now());
        Self { store, images: Images::new(exe.clone(), notify.clone()), scan: Scan::new(dir, exe.clone(), notify.clone()), ffmpeg: Ffmpeg::new(exe.clone(), notify.clone()), jobs: Jobs::new(exe.clone(), history, notify.clone()), dir: dir.into(), windows: Windows::default(), recorded: None, copied: None, menu_error: None, exe, commands: Vec::new(), notify }
    }

    /// Takes in what other threads and processes did; call after `notify`.
    pub fn poll(&mut self) -> Vec<News> {
        let news = self.jobs.poll();
        self.images.poll(&self.jobs.list);
        for n in &news { if let News::Undone(u) = n && let Some(j) = self.jobs.list.iter().find(|j| j.id == u.job) { self.images.undone(j); } }
        self.poll_scan();
        self.poll_ffmpeg();
        news
    }

    /// Lets the resident look for work that waits, such as a question for the user.
    pub fn wake(&self) { (self.notify)(); }
    pub fn later(&mut self, c: Command) { self.commands.push(c); (self.notify)(); }
    pub fn take_commands(&mut self) -> Vec<Command> { std::mem::take(&mut self.commands) }

    /// Saves a setting that changes how everything looks.
    pub fn set_look(&mut self, name: &str, value: &str) { self.store.set(name, value); self.later(Command::Look); }
    pub fn set_flag(&mut self, name: &str, on: bool) { self.store.set(name, if on { "1" } else { "0" }); }
    pub fn module_on(&self, id: &str) -> bool { self.store.settings().module_on(id) }
    pub fn set_module(&mut self, id: &str, on: bool) { self.set_flag(&format!("module.{id}"), on); self.later(Command::Modules); }

    /// Keeps the history for so many days from now on. Anything that is no such number changes nothing.
    pub fn set_history_days(&mut self, days: &str) {
        self.store.set("history_days", days.trim());
        self.jobs.history.prune(self.store.settings().int("history_days"), now());
    }

    /// Starts an operation of the wheel or the Explorer menu that runs as a job. `dest`: the folder for Copy to and Move
    /// to. `vietnamese`: the UI language, for the names of the results. The error says why it does not fit these files.
    pub fn run(&mut self, d: &Descriptor, files: FileContext, dest: Option<PathBuf>, vietnamese: bool) -> Result<u64, &'static str> {
        registry::can_apply(d, &files)?;
        let (en, vi) = registry::suffix(d.op);
        let suffix = if vietnamese && !self.store.settings().flag("english_suffix") { vi } else { en }.to_string();
        self.submit(Work::Op { op: d.op, dest, suffix }, files).ok_or("Too many files")
    }
}
