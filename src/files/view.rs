//! The bytes of a file without reading all of it: Windows brings in only the parts that are looked at.
use std::{fs::{File, OpenOptions}, io, os::windows::{fs::OpenOptionsExt, io::AsRawHandle}, path::Path};
use windows::Win32::{Foundation::{CloseHandle, HANDLE}, Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ},
    System::Memory::{CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile}};

/// Mapped into memory. The file stays open and is not shared for writing, so nobody changes the bytes meanwhile.
struct View { at: MEMORY_MAPPED_VIEW_ADDRESS, len: usize, _file: File }

impl View {
    fn of(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).open(path)?;
        let len = file.metadata()?.len() as usize;
        // SAFETY: `file` holds its handle open. The view needs the mapping no longer once it is there.
        unsafe {
            let mapping = CreateFileMappingW(HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, None)?;
            let at = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len);
            let _ = CloseHandle(mapping);
            if at.Value.is_null() { return Err(io::Error::last_os_error()); }
            Ok(Self { at, len, _file: file })
        }
    }
    // SAFETY: `len` bytes that live as long as `self`.
    fn bytes(&self) -> &[u8] { unsafe { std::slice::from_raw_parts(self.at.Value.cast(), self.len) } }
}
impl Drop for View {
    // SAFETY: mapped in `of`; no slice outlives `self`.
    fn drop(&mut self) { unsafe { let _ = UnmapViewOfFile(self.at); } }
}

/// Gives `f` the bytes of the file. One that Windows does not map (it is empty, or open for writing elsewhere) is read.
pub fn view<R>(path: &Path, f: impl FnOnce(&[u8]) -> R) -> io::Result<R> {
    match View::of(path) { Ok(v) => Ok(f(v.bytes())), Err(_) => Ok(f(&std::fs::read(path)?)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_seen_whole_whatever_state_it_is_in() {
        let d = crate::common::dir("view");
        let of = |n: &str| view(&d.join(n), <[u8]>::to_vec);
        std::fs::write(d.join("a"), [7; 10_000]).unwrap();
        std::fs::write(d.join("empty"), b"").unwrap();
        assert_eq!((of("a").unwrap(), of("empty").unwrap()), (vec![7; 10_000], Vec::new()));
        assert_eq!(of("gone").unwrap_err().kind(), io::ErrorKind::NotFound);
        let writer = OpenOptions::new().write(true).open(d.join("a")).unwrap();
        assert_eq!(of("a").unwrap().len(), 10_000);
        drop(writer);
        view(&d.join("a"), |_| assert!(OpenOptions::new().write(true).open(d.join("a")).is_err(), "nobody changes it meanwhile")).unwrap();
        std::fs::write(d.join("a"), b"x").unwrap(); // free again
    }
}
