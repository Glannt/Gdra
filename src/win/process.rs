//! One Gdra per signed-in user: the second one hands over to the first and ends.
use super::{WM_SHOW, verb::{self, Call}, wide};
use std::{ffi::OsString, os::windows::ffi::{OsStrExt, OsStringExt}, path::PathBuf, thread::sleep, time::Duration};
use windows::{Win32::{Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WPARAM}, System::{DataExchange::COPYDATASTRUCT, Threading::CreateMutexW},
    UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA}}, core::PCWSTR};

/// The name v0.4.0 uses too, and the installer looks for.
pub const MUTEX: &str = "Local\\Gdra.SingleInstance";

/// True for the first process that asks for `name`. The answer holds until this process ends.
pub fn is_first(name: &str) -> bool {
    // SAFETY: `name` ends in 0 and outlives the call.
    unsafe {
        let Ok(mutex) = CreateMutexW(None, false, PCWSTR(wide(name).as_ptr())) else { return false };
        let first = GetLastError() != ERROR_ALREADY_EXISTS;
        // The first keeps it open; a second must not, or the name stays taken when only the first ends.
        if !first { let _ = CloseHandle(mutex); }
        first
    }
}

/// Marks a `WM_COPYDATA` as a list of files, or as a choice in the Explorer menu.
const FILES: usize = 0x4764_7261;
const CALL: usize = FILES + 1;
/// Bytes; more than a command line or a hundred long paths need.
const MOST: usize = 8 << 20;

/// Asks the first Gdra, whose hidden window has this class, to show its main window and to add `files`.
pub fn show_first(class: &str, files: &[PathBuf]) -> bool {
    let Some(window) = first(class) else { return false };
    // Fails when the first runs as administrator and this one does not. Then only the window shows.
    if !files.is_empty() { send(window, FILES, &pack(files)); }
    // SAFETY: only posts.
    unsafe { PostMessageW(Some(window), WM_SHOW, WPARAM(0), LPARAM(0)).is_ok() }
}

/// Gives a choice in the Explorer menu to the first Gdra. False when it did not take it: Windows lets nothing through to
/// one that runs as administrator.
pub fn pass_on(class: &str, call: &Call) -> bool {
    let head = [call.verb.clone().into(), format!("{},{}", call.at.0, call.at.1).into()];
    first(class).is_some_and(|w| send(w, CALL, &pack(&[&head, &call.paths[..]].concat())))
}

/// It may still be starting, so this waits up to two seconds for it.
fn first(class: &str) -> Option<HWND> {
    let class = wide(class);
    for _ in 0..40 {
        // SAFETY: plain calls; `class` ends in 0 and outlives them.
        unsafe {
            if let Ok(window) = FindWindowW(PCWSTR(class.as_ptr()), None) {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                let _ = AllowSetForegroundWindow(process); // the user started this one, so the first may come to the front
                return Some(window);
            }
        }
        sleep(Duration::from_millis(50));
    }
    None
}

/// True when the window took it.
fn send(window: HWND, kind: usize, list: &[u16]) -> bool {
    let data = COPYDATASTRUCT { dwData: kind, cbData: size_of_val(list) as u32, lpData: list.as_ptr() as _ };
    let mut answer = 0;
    // SAFETY: Windows copies the list during the call.
    unsafe { SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), LPARAM((&raw const data) as isize), SMTO_ABORTIFHUNG, 5000, Some(&mut answer)).0 != 0 && answer == 1 }
}

/// Every path followed by a 0.
fn pack(files: &[PathBuf]) -> Vec<u16> { files.iter().flat_map(|f| f.as_os_str().encode_wide().chain([0])).collect() }
fn unpack(list: &[u16]) -> Vec<PathBuf> { list.split(|c| *c == 0).filter(|p| !p.is_empty()).map(|p| OsString::from_wide(p).into()).collect() }

/// What another Gdra sent.
#[derive(Debug, PartialEq)]
pub enum Sent { Files(Vec<PathBuf>), Call(Call) }

/// `None` when it makes no sense. Any program can send this message, so nothing in it is trusted.
///
/// # Safety
/// `l` must be the `lparam` of a `WM_COPYDATA` that is being answered.
pub unsafe fn sent(l: LPARAM) -> Option<Sent> {
    // SAFETY: Windows copied the structure and the `cbData` bytes it points to into this process.
    unsafe {
        let data = (l.0 as *const COPYDATASTRUCT).as_ref()?;
        let bytes = data.cbData as usize;
        if data.lpData.is_null() || bytes > MOST { return None; }
        let units: Vec<u16> = std::slice::from_raw_parts(data.lpData.cast::<u8>(), bytes).as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        let mut list = unpack(&units);
        match data.dwData {
            FILES if !list.is_empty() => Some(Sent::Files(list)),
            CALL if (2..=2 + verb::MOST).contains(&list.len()) => {
                let paths = list.split_off(2);
                let (x, y) = list[1].to_str()?.split_once(',')?;
                Some(Sent::Call(Call { verb: list[0].to_str()?.into(), at: (x.parse().ok()?, y.parse().ok()?), paths }))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_reach_the_first_gdra() {
        let list = [PathBuf::from("D:\\ảnh\\a.png"), "b c.jpg".into()];
        let packed = pack(&list);
        let read = |kind, bytes| read(kind, &packed, bytes);
        assert_eq!(read(FILES, packed.len() as u32 * 2), Some(Sent::Files(list.to_vec())));
        assert_eq!(read(FILES, 13), Some(Sent::Files(vec!["D:\\ảnh".into()])), "cut off in the middle of a letter");
        assert_eq!((read(1, 4), read(FILES, u32::MAX), read(FILES, 0)), (None, None, None));
        assert_eq!(unsafe { sent(LPARAM(0)) }, None);
    }

    fn read(kind: usize, list: &[u16], bytes: u32) -> Option<Sent> { let data = COPYDATASTRUCT { dwData: kind, cbData: bytes, lpData: list.as_ptr() as _ }; unsafe { sent(LPARAM((&raw const data) as isize)) } }

    #[test]
    fn a_choice_in_the_menu_reaches_the_first_gdra() {
        let read = |list: &[&str]| { let list = pack(&list.iter().map(PathBuf::from).collect::<Vec<_>>()); read(CALL, &list, size_of_val(&list[..]) as u32) };
        assert_eq!(read(&["10.wheel", "-3,1200", "D:\\ảnh\\a.png"]), Some(Sent::Call(Call { verb: "10.wheel".into(), at: (-3, 1200), paths: vec!["D:\\ảnh\\a.png".into()] })));
        for bad in [&["10.wheel"][..], &["10.wheel", "3"], &["10.wheel", "3,x", "a"], &["x"; verb::MOST + 3]] { assert_eq!(read(bad), None); }
    }

    #[test]
    fn only_the_first_gets_the_name() {
        let name = format!("Local\\Gdra.Test.{}", std::process::id());
        assert!(is_first(&name));
        assert!(!is_first(&name));
        assert!(is_first(&format!("{name}.other")));
    }
}
