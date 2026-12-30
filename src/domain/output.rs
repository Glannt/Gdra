//! Safe output (SPEC §6.4 BR-OUT-001..010): write to a temp file in the destination folder, validate,
//! then publish under a name that does not exist yet. Only `Replace` takes the place of an existing file, which goes
//! to the Recycle Bin.
use super::reason::Reason;
use std::{collections::HashSet, ffi::OsStr, io, os::windows::ffi::OsStrExt, path::{Path, PathBuf}, sync::{atomic::{AtomicU64, Ordering}, Mutex}};
use windows::{Win32::{Foundation::{ERROR_FILENAME_EXCED_RANGE, ERROR_INVALID_NAME, ERROR_NOT_SAME_DEVICE, ERROR_PATH_NOT_FOUND, HANDLE, MAX_PATH, WIN32_ERROR}, Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW}}, core::HSTRING};

/// What the names of the temp files of process `pid` start with. A killed worker cannot delete them, so `host` does.
pub fn temp_prefix(pid: u32) -> String { format!(".gdra-{pid}-") }

/// Deletes the temp file or folder unless it was published (failure, cancel or panic leave nothing behind).
pub struct Temp { path: PathBuf, keep: bool }

impl Temp {
    /// A fresh empty file `.gdra-<pid>-<n>.tmp` next to where the output will go (same volume: rename is atomic).
    pub fn new(dir: &Path) -> io::Result<Self> { Self::make(dir, |p| std::fs::File::create_new(p).map(drop)) }
    /// The same as an empty folder.
    pub fn folder(dir: &Path) -> io::Result<Self> { Self::make(dir, |p| std::fs::create_dir(p)) }

    fn make(dir: &Path, mut create: impl FnMut(&Path) -> io::Result<()>) -> io::Result<Self> {
        static N: AtomicU64 = AtomicU64::new(0);
        for _ in 1..10_000 {
            let path = dir.join(format!("{}{}.tmp", temp_prefix(std::process::id()), N.fetch_add(1, Ordering::Relaxed)));
            match create(&path) {
                Ok(()) => return Ok(Self { path, keep: false }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        // Not `AlreadyExists`: `publish_free` would try all this again for its next name.
        Err(io::Error::other(Reason::NoFreeName.key()))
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
                done => done.map_err(|e| explain(e, &target))?,
            }
            self.keep = true;
            keep.insert(id);
            return Ok(target);
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, Reason::NoFreeName.key()))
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

fn file_id(path: &Path) -> io::Result<FileId> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    // No access rights are asked for, so this works on files that another program holds open.
    let file = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path)?;
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open as long as `file`.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut i) }.map_err(os_error)?;
    Ok((i.dwVolumeSerialNumber as u64, (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64))
}

impl Drop for Temp {
    fn drop(&mut self) { if !self.keep { let _ = remove_any(&self.path); } }
}

pub fn remove_any(p: &Path) -> io::Result<()> { if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) } }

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
            Err(e) => return Err(explain(e, &target)),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, Reason::NoFreeName.key()))
}

/// For a new name Windows has several errors, which mean other things elsewhere, when it or its path is too long.
pub fn explain(e: io::Error, target: &Path) -> io::Error {
    let units = |s: &OsStr| s.encode_wide().count();
    let long = target.file_name().is_some_and(|n| units(n) > 255) || units(target.as_os_str()) >= MAX_PATH as usize;
    if long && matches!(e.raw_os_error().map(|n| WIN32_ERROR(n as u32)), Some(ERROR_PATH_NOT_FOUND | ERROR_INVALID_NAME | ERROR_FILENAME_EXCED_RANGE)) { io::Error::new(e.kind(), Reason::NameTooLong.text(&e.to_string())) } else { e }
}

/// Fails with `AlreadyExists` when `to` is taken. A file (not a folder) may also go to another drive.
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    match move_file(from, to, MOVE_FILE_FLAGS(0)) {
        Err(e) if e.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE.0 as i32) && from.is_file() => move_to_other_drive(from, to),
        done => done,
    }
}

/// Copies to a temp name first and deletes the source last: whenever this is interrupted the source is whole, and
/// `to` holds the whole file or nothing.
fn move_to_other_drive(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() { return Err(io::ErrorKind::AlreadyExists.into()); } // or every taken name would cost a copy
    let mut temp = Temp::new(to.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    std::fs::copy(from, temp.path())?;
    match std::fs::OpenOptions::new().write(true).open(temp.path()) {
        Ok(copy) => copy.sync_all()?,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {} // a read-only file cannot be flushed
        Err(e) => return Err(e),
    }
    move_file(temp.path(), to, MOVE_FILE_FLAGS(0))?;
    temp.keep = true;
    std::fs::remove_file(from).inspect_err(|_| { let _ = std::fs::remove_file(to); })
}

/// For Gdra's own data files: `to` is replaced in one step.
pub fn rename_replacing(from: &Path, to: &Path) -> io::Result<()> {
    // Windows refuses while another program reads `to`; the POSIX rename of `std` does not.
    move_file(from, to, MOVEFILE_REPLACE_EXISTING).or_else(|_| std::fs::rename(from, to))
}

fn move_file(from: &Path, to: &Path, flags: MOVE_FILE_FLAGS) -> io::Result<()> {
    // SAFETY: both texts outlive the call.
    unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVEFILE_WRITE_THROUGH | flags) }.map_err(os_error)
}

/// With the code of Windows itself, from which `std` knows what kind of error it is.
fn os_error(e: windows::core::Error) -> io::Error { io::Error::from_raw_os_error(e.code().0 & 0xFFFF) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_overwrites_and_cleans_up() {
        let dir = crate::common::dir("out");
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
    }

    #[test]
    fn when_every_name_is_taken_the_error_says_so() {
        let dir = crate::common::dir("full");
        std::fs::write(dir.join("taken"), b"theirs").unwrap();
        // With this for an extension every name is another way to write "taken", which spares 9,999 files.
        let e = Temp::new(&dir).unwrap().publish(&dir, "a", r"\..\taken").unwrap_err();
        assert_eq!(Reason::parse(&e.to_string()), (Reason::NoFreeName, ""));
        assert_eq!(std::fs::read(dir.join("taken")).unwrap(), b"theirs");
        // Windows can say this of every name in a folder behind a junction.
        let mut tries = 0;
        let e = Temp::make(&dir, |_| { tries += 1; if tries > 100_000 { Err(io::ErrorKind::Other.into()) } else { Err(io::ErrorKind::AlreadyExists.into()) } }).err().unwrap();
        assert_eq!(Reason::parse(&e.to_string()), (Reason::NoFreeName, ""));
        assert!(!taken(&e), "a move to another drive would begin again with each of its names");
    }

    /// The last name appears only when the file is whole. Tests two drives where TEMP and `target` are on different ones.
    #[test]
    fn a_move_to_another_drive_is_never_seen_half_done() {
        let temp = crate::common::dir("move");
        let from = temp.join("a.bin");
        let dir = std::path::absolute(format!("target/gdra-move-{}", std::process::id())).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("moved.bin");
        let bytes: Vec<u8> = (0..32u32 << 20).map(|i| (i >> 7) as u8).collect();
        std::fs::write(&from, &bytes).unwrap();
        std::fs::write(&to, b"theirs").unwrap();
        assert_eq!(rename_no_replace(&from, &to).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        std::fs::remove_file(&to).unwrap();
        std::thread::scope(|s| {
            let mover = s.spawn(|| rename_no_replace(&from, &to));
            while !mover.is_finished() { if let Ok(m) = std::fs::metadata(&to) { assert_eq!(m.len(), bytes.len() as u64); } }
            mover.join().unwrap().unwrap();
        });
        assert!(!from.exists() && std::fs::read(&to).unwrap() == bytes);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp file");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A source that cannot be deleted stays, and so there is no second copy.
    #[test]
    fn a_locked_file_is_not_moved() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = crate::common::dir("locked");
        let from = temp.join("a.txt");
        let to = std::path::absolute(format!("target/gdra-locked-{}.txt", std::process::id())).unwrap();
        std::fs::write(&from, b"mine").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&from).unwrap();
        assert!(rename_no_replace(&from, &to).is_err());
        drop(held);
        assert!(!to.exists() && std::fs::read(&from).unwrap() == b"mine");
    }
}
