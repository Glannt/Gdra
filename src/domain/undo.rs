//! Undo (SPEC S13): only when the output is still exactly what we made. Created files go to the Recycle Bin
//! (recoverable); moves go back only if the original name is still free.
use super::exec::Undo;
use std::{path::Path, time::SystemTime};

fn same(path: &Path, size: u64, modified: Option<SystemTime>) -> bool {
    std::fs::metadata(path).is_ok_and(|m| (m.is_dir() || m.len() == size) && m.modified().ok() == modified)
}

pub fn apply(u: &Undo) -> Result<(), String> {
    match u {
        Undo::Created { path, size, modified } => {
            if !same(path, *size, *modified) { return Err(format!("{} changed or is gone; left as is", name(path))); }
            recycle(path)
        }
        Undo::Moved { from, to, size, modified } => {
            if !same(to, *size, *modified) { return Err(format!("{} changed or is gone; left as is", name(to))); }
            if from.exists() { return Err(format!("{} is taken again; not moved back", from.display())); }
            super::output::rename_no_replace(to, from).map_err(|e| e.to_string())
        }
    }
}

fn name(p: &Path) -> String { p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()) }

#[cfg(windows)]
pub fn recycle(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    // pFrom is a list of NUL-terminated paths ending with an extra NUL.
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
    let r = unsafe { SHFileOperationW(&mut op) };
    if r == 0 && op.fAnyOperationsAborted == 0 { Ok(()) } else { Err(format!("Recycle Bin refused {} (code {r})", name(path))) }
}

#[cfg(not(windows))]
pub fn recycle(path: &Path) -> Result<(), String> {
    // shortcut: no trash on other platforms yet; plain delete. Use the `trash` crate when non-Windows ships.
    if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }.map_err(|e| e.to_string())
}
