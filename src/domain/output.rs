//! Safe output (SPEC §6.4 BR-OUT-001..010): write to a temp file in the destination folder, validate,
//! then publish under a name that does not exist yet. Only `Replace` takes the place of an existing file, which goes
//! to the Recycle Bin.
use std::{collections::HashSet, io, path::{Path, PathBuf}, sync::{atomic::{AtomicU64, Ordering}, Mutex}};

/// Deletes the temp file unless it was published (failure, cancel or panic leave nothing behind).
pub struct Temp { path: PathBuf, keep: bool }

impl Temp {
    /// A fresh empty file `.gdra-<pid>-<n>.tmp` next to where the output will go (same volume: rename is atomic).
    pub fn new(dir: &Path) -> io::Result<Self> {
        static N: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = dir.join(format!(".gdra-{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(Self { path, keep: false }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
    pub fn path(&self) -> &Path { &self.path }

    /// Moves the temp file to the first free name of `candidates(stem, ext)` in `dir`.
    pub fn publish(mut self, dir: &Path, stem: &str, ext: &str) -> io::Result<PathBuf> {
        let target = publish_free(&self.path, dir, stem, ext)?;
        self.keep = true;
        Ok(target)
    }

    /// Like `publish`, but a file that already has the name goes to the Recycle Bin first, unless `replace` protects
    /// it or it cannot go there: then the next free name is used.
    pub fn publish_replacing(mut self, dir: &Path, stem: &str, ext: &str, replace: &Replace) -> io::Result<PathBuf> {
        let Ok(id) = file_id(&self.path) else { return self.publish(dir, stem, ext) };
        // Held until the result is protected, so two items of one job never replace each other's result.
        let mut keep = replace.keep.lock().unwrap_or_else(|e| e.into_inner());
        for n in 1..10_000 {
            let target = dir.join(candidate(stem, ext, n));
            let mut moved = rename_no_replace(&self.path, &target);
            if moved.as_ref().is_err_and(taken) && target.is_file() && file_id(&target).is_ok_and(|t| !keep.contains(&t))
                && super::undo::recycle(&target, false).is_ok() {
                moved = rename_no_replace(&self.path, &target);
            }
            match moved {
                Err(e) if taken(&e) => continue,
                done => done?,
            }
            self.keep = true;
            keep.insert(id);
            return Ok(target);
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free output name"))
    }
}

fn taken(e: &io::Error) -> bool { e.kind() == io::ErrorKind::AlreadyExists }

/// "Replace earlier results" for one job: every input, and each result the job made, stays.
pub struct Replace { keep: Mutex<HashSet<FileId>> }

impl Replace {
    /// `None` when an input cannot be told apart from other files: then nothing may be replaced.
    pub fn new(inputs: &[PathBuf]) -> Option<Self> {
        let mut keep = HashSet::new();
        for p in inputs {
            match file_id(p) {
                Ok(id) => { keep.insert(id); }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return None,
            }
        }
        Some(Self { keep: Mutex::new(keep) })
    }
}

/// Volume and file number: the same for every spelling of a path, short names, links and hard links.
type FileId = (u64, u64);

#[cfg(windows)]
fn file_id(path: &Path) -> io::Result<FileId> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS};
    // No access rights are asked for, so this works on files that another program holds open.
    let file = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut i) } == 0 { return Err(io::Error::last_os_error()); }
    Ok((i.dwVolumeSerialNumber as u64, (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64))
}

#[cfg(not(windows))]
fn file_id(path: &Path) -> io::Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map(|m| (m.dev(), m.ino()))
}

impl Drop for Temp {
    fn drop(&mut self) { if !self.keep { let _ = std::fs::remove_file(&self.path); } }
}

/// "photo.png", "photo (2).png", "photo (3).png", ... (`ext` empty = no extension, used for folders).
pub fn candidate(stem: &str, ext: &str, n: u32) -> String {
    let base = if n == 1 { stem.to_string() } else { format!("{stem} ({n})") };
    if ext.is_empty() { base } else { format!("{base}.{ext}") }
}

/// Renames `from` to the first name in `dir` that does not exist. The rename itself refuses to replace,
/// so a file created by someone else between check and rename is never overwritten (just skipped).
pub fn publish_free(from: &Path, dir: &Path, stem: &str, ext: &str) -> io::Result<PathBuf> {
    for n in 1..10_000 {
        let target = dir.join(candidate(stem, ext, n));
        match rename_no_replace(from, &target) {
            Ok(()) => return Ok(target),
            Err(e) if taken(&e) => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free output name"))
}

#[cfg(windows)]
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    // No MOVEFILE_REPLACE_EXISTING: fails with ERROR_ALREADY_EXISTS / ERROR_FILE_EXISTS (→ AlreadyExists).
    // COPY_ALLOWED lets "move to" cross volumes; temp files are always on the same volume.
    move_file(from, to, windows_sys::Win32::Storage::FileSystem::MOVEFILE_COPY_ALLOWED)
}

/// For Gdra's own data files: `to` is replaced in one step.
#[cfg(windows)]
pub fn rename_replacing(from: &Path, to: &Path) -> io::Result<()> { move_file(from, to, windows_sys::Win32::Storage::FileSystem::MOVEFILE_REPLACE_EXISTING) }

#[cfg(windows)]
fn move_file(from: &Path, to: &Path, flags: u32) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
    let w = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let ok = unsafe { MoveFileExW(w(from).as_ptr(), w(to).as_ptr(), MOVEFILE_WRITE_THROUGH | flags) };
    if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(not(windows))]
pub fn rename_replacing(from: &Path, to: &Path) -> io::Result<()> { std::fs::rename(from, to) }

#[cfg(not(windows))]
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::hard_link(from, to)?; // fails if `to` exists
    std::fs::remove_file(from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_overwrites_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!("gdra-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.png"), b"original").unwrap();
        std::fs::write(dir.join("a (2).png"), b"other").unwrap();
        let t = Temp::new(&dir).unwrap();
        std::fs::write(t.path(), b"new").unwrap();
        let out = t.publish(&dir, "a", "png").unwrap();
        assert_eq!(out, dir.join("a (3).png"));
        assert_eq!(std::fs::read(dir.join("a.png")).unwrap(), b"original");
        let dropped = Temp::new(&dir).unwrap();
        let p = dropped.path().to_path_buf();
        drop(dropped);
        assert!(!p.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
