//! The bytes of a file without reading all of it, for what is found in its header.
use std::{fs::{File, OpenOptions}, io::{self, Read}, os::windows::{fs::OpenOptionsExt, io::AsRawHandle}, path::Path};
use windows::Win32::{Foundation::{CloseHandle, HANDLE}, Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ},
    System::Memory::{CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile}};

/// Mapped into memory: Windows brings in only the parts that are looked at. The file stays open and is not shared for writing, so nobody changes the bytes meanwhile.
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

/// Nearly every header is in this part of a file.
const HEAD: u64 = 256 << 10;
/// Most that is read of a file that another program has open for writing, which Windows does not map.
const MOST: u64 = 64 << 20;

/// The first `f` that succeeds: with the start of the file, then with all of it. The start is read without holding up a
/// program that writes to the file; while all of it is mapped, nobody can.
pub fn view<R, E>(path: &Path, f: impl Fn(&[u8]) -> Result<R, E>) -> io::Result<Result<R, E>> {
    let mut start = Vec::new();
    let mut file = File::open(path)?;
    Read::by_ref(&mut file).take(HEAD).read_to_end(&mut start)?;
    let first = f(&start);
    if first.is_ok() || (start.len() as u64) < HEAD { return Ok(first); }
    if let Ok(v) = View::of(path) { return Ok(f(v.bytes())); }
    // shortcut: a larger TIFF with its header at the end has no size until the other program closes it.
    file.take(MOST - HEAD).read_to_end(&mut start)?;
    Ok(f(&start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_costs_only_what_is_looked_at_whatever_state_it_is_in() {
        let d = crate::common::dir("view");
        let seen = std::cell::RefCell::new(Vec::new());
        let of = |n: &str, enough: usize| { seen.take(); view(&d.join(n), |b| { seen.borrow_mut().push(b.len()); if b.len() >= enough { Ok(b[b.len() - 1]) } else { Err(()) } }) };
        let (head, most, all) = (HEAD as usize, MOST as usize, MOST as usize + 5);
        std::fs::write(d.join("small"), [7; 10_000]).unwrap();
        std::fs::write(d.join("empty"), b"").unwrap();
        File::create(d.join("large")).unwrap().set_len(all as u64).unwrap(); // zeros that take no time
        assert_eq!((of("small", 1).unwrap(), seen.take()), (Ok(7), vec![10_000]));
        assert_eq!((of("empty", 1).unwrap(), seen.take()), (Err(()), vec![0]));
        assert_eq!(of("gone", 1).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!((of("large", 1).unwrap(), seen.take()), (Ok(0), vec![head]));
        assert_eq!((of("large", head + 1).unwrap(), seen.take()), (Ok(0), vec![head, all]));
        // Another program has it open, and can open it while its start is looked at.
        let write = || OpenOptions::new().write(true).open(d.join("large"));
        let writer = write().unwrap();
        assert_eq!((of("large", all).unwrap(), seen.take()), (Err(()), vec![head, most]));
        drop(writer);
        view(&d.join("large"), |_| { assert!(write().is_ok()); Ok::<_, ()>(()) }).unwrap().unwrap();
    }
}
