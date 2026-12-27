//! One Gdra per signed-in user: the second one hands over to the first and ends.
use super::{WM_SHOW, wide};
use std::{ffi::OsString, os::windows::ffi::{OsStrExt, OsStringExt}, path::PathBuf, thread::sleep, time::Duration};
use windows::{Win32::{Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM}, System::{DataExchange::COPYDATASTRUCT, Threading::CreateMutexW},
    UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA}}, core::PCWSTR};

/// The name v0.4.0 uses too, and the installer looks for.
pub const MUTEX: &str = "Local\\Gdra.SingleInstance";

/// True for the first process that asks for `name`. The answer holds until this process ends.
pub fn is_first(name: &str) -> bool {
    // SAFETY: `name` ends in 0 and outlives the call. The handle is left open on purpose.
    unsafe { CreateMutexW(None, false, PCWSTR(wide(name).as_ptr())).is_ok() && GetLastError() != ERROR_ALREADY_EXISTS }
}

/// Marks a `WM_COPYDATA` as a list of files.
const FILES: usize = 0x4764_7261;
/// More than a command line can hold.
const MOST: usize = 256 << 10;

/// Asks the first Gdra, whose hidden window has this class, to show its main window and to add `files`. It may still be
/// starting, so this waits up to two seconds for it.
pub fn show_first(class: &str, files: &[PathBuf]) -> bool {
    let class = wide(class);
    for _ in 0..40 {
        // SAFETY: plain calls; `class` ends in 0 and outlives them.
        unsafe {
            if let Ok(window) = FindWindowW(PCWSTR(class.as_ptr()), None) {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                let _ = AllowSetForegroundWindow(process); // the user started this one, so the first may come to the front
                if !files.is_empty() {
                    let list = pack(files);
                    let data = COPYDATASTRUCT { dwData: FILES, cbData: size_of_val(&list[..]) as u32, lpData: list.as_ptr() as _ };
                    // Fails when the first runs as administrator and this one does not. Then only the window shows.
                    SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), LPARAM((&raw const data) as isize), SMTO_ABORTIFHUNG, 5000, None);
                }
                return PostMessageW(Some(window), WM_SHOW, WPARAM(0), LPARAM(0)).is_ok();
            }
        }
        sleep(Duration::from_millis(50));
    }
    false
}

/// Every path followed by a 0.
fn pack(files: &[PathBuf]) -> Vec<u16> { files.iter().flat_map(|f| f.as_os_str().encode_wide().chain([0])).collect() }
fn unpack(list: &[u16]) -> Vec<PathBuf> { list.split(|c| *c == 0).filter(|p| !p.is_empty()).map(|p| OsString::from_wide(p).into()).collect() }

/// The files another Gdra sent. Any program can send this message, so nothing in it is trusted.
///
/// # Safety
/// `l` must be the `lparam` of a `WM_COPYDATA` that is being answered.
pub unsafe fn files(l: LPARAM) -> Vec<PathBuf> {
    // SAFETY: Windows copied the structure and the `cbData` bytes it points to into this process.
    unsafe {
        let Some(data) = (l.0 as *const COPYDATASTRUCT).as_ref() else { return Vec::new() };
        let bytes = data.cbData as usize;
        if data.dwData != FILES || data.lpData.is_null() || bytes > MOST { return Vec::new(); }
        let units: Vec<u16> = std::slice::from_raw_parts(data.lpData.cast::<u8>(), bytes).as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        unpack(&units)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_reach_the_first_gdra() {
        let list = [PathBuf::from("D:\\ảnh\\a.png"), "b c.jpg".into()];
        let packed = pack(&list);
        let read = |kind, bytes| { let data = COPYDATASTRUCT { dwData: kind, cbData: bytes, lpData: packed.as_ptr() as _ }; unsafe { files(LPARAM((&raw const data) as isize)) } };
        assert_eq!(read(FILES, packed.len() as u32 * 2), list);
        assert_eq!(read(FILES, 13), [PathBuf::from("D:\\ảnh")], "cut off in the middle of a letter");
        assert_eq!((read(1, 4), read(FILES, u32::MAX), read(FILES, 0)), (vec![], vec![], vec![]));
        assert!(unsafe { files(LPARAM(0)) }.is_empty());
    }

    #[test]
    fn only_the_first_gets_the_name() {
        let name = format!("Local\\Gdra.Test.{}", std::process::id());
        assert!(is_first(&name));
        assert!(!is_first(&name));
        assert!(is_first(&format!("{name}.other")));
    }
}
