//! The settings file in the data folder: written whole or not at all, never lost when it is damaged, comes from a newer
//! version or cannot be written.
use super::import_ron;
use crate::domain::{output::{publish_free, rename_replacing}, settings::{Parsed, Settings}};
use std::{fs::File, io::{self, Read, Write}, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

/// What the user must be told; the window shows it as an info bar.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// Defaults are used; the unreadable file is kept here.
    Damaged(PathBuf),
    /// Changes are not saved, so nothing the newer version wrote is lost.
    Newer,
    /// Changes last until Gdra exits.
    NotSaved,
}

pub struct Store {
    file: PathBuf,
    settings: Settings,
    /// The file holds something that must not be written over.
    frozen: bool,
    pub notice: Option<Notice>,
}

impl Store {
    /// Reads `settings.txt` in `dir`, or takes over the `app.ron` of v0.4.0 when there is none yet.
    pub fn open(dir: &Path) -> Self {
        let mut s = Self { file: dir.join("settings.txt"), settings: Settings::default(), frozen: false, notice: None };
        match read(&s.file, 1 << 20) {
            Ok(text) => match text.as_deref().map(Settings::parse) {
                Some(Parsed::Current(v)) => s.settings = v,
                Some(Parsed::Newer(v)) => (s.settings, s.frozen, s.notice) = (v, true, Some(Notice::Newer)),
                Some(Parsed::Damaged) | None => s.set_aside(dir),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => s.import(&dir.join("app.ron")),
            Err(_) => (s.frozen, s.notice) = (true, Some(Notice::NotSaved)),
        }
        s
    }

    pub fn settings(&self) -> &Settings { &self.settings }

    /// Changes one setting and writes the file, if the value is new.
    pub fn set(&mut self, name: &str, value: &str) { if self.settings.set(name, value) { self.save(); } }

    fn save(&mut self) {
        if self.frozen { return; }
        if write_atomic(&self.file, self.settings.print().as_bytes()).is_err() { self.notice = Some(Notice::NotSaved); }
    }

    fn set_aside(&mut self, dir: &Path) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        match publish_free(&self.file, dir, &format!("settings.bad-{now}"), "txt") {
            Ok(kept) => {
                self.save(); // or the next start would find no file and import `app.ron` again
                self.notice = Some(Notice::Damaged(kept));
            }
            Err(_) => (self.frozen, self.notice) = (true, Some(Notice::NotSaved)),
        }
    }

    /// `app.ron` itself is never changed, so v0.4.0 still starts with it.
    fn import(&mut self, ron: &Path) {
        match read(ron, 16 << 20) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Ok(Some(text)) if let Some(v) = import_ron::import(&text) => { self.settings = v; self.save(); }
            _ => self.notice = Some(Notice::Damaged(ron.to_path_buf())),
        }
    }
}

/// The text of a file, `None` when it is longer than `max` bytes or not UTF-8.
fn read(path: &Path, max: u64) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    Ok(String::from_utf8(bytes).ok().filter(|t| t.len() as u64 <= max))
}

/// Replaces `path` in one step: after a crash or power cut it holds the old or the new bytes, never a part.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let write = || {
        let mut f = File::create(&temp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        rename_replacing(&temp, path)
    };
    write().inspect_err(|_| { let _ = std::fs::remove_file(&temp); })
}
