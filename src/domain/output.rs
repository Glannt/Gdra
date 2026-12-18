//! Safe output (SPEC §6.4 BR-OUT-001..010): write to a temp file in the destination folder, validate,
//! then publish under a name that does not exist yet. Never replaces an existing file.
use std::{io, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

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
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free output name"))
}

#[cfg(windows)]
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH};
    let w = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    // No MOVEFILE_REPLACE_EXISTING: fails with ERROR_ALREADY_EXISTS / ERROR_FILE_EXISTS (→ AlreadyExists).
    // COPY_ALLOWED lets "move to" cross volumes; temp files are always on the same volume.
    let ok = unsafe { MoveFileExW(w(from).as_ptr(), w(to).as_ptr(), MOVEFILE_WRITE_THROUGH | MOVEFILE_COPY_ALLOWED) };
    if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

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
