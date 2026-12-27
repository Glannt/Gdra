//! One Gdra per signed-in user: the second one hands over to the first and ends.
use super::{WM_SHOW, wide};
use std::{thread::sleep, time::Duration};
use windows::{Win32::{Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM}, System::Threading::CreateMutexW,
    UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW}}, core::PCWSTR};

/// The name v0.4.0 uses too, and the installer looks for.
pub const MUTEX: &str = "Local\\Gdra.SingleInstance";

/// True for the first process that asks for `name`. The answer holds until this process ends.
pub fn is_first(name: &str) -> bool {
    // SAFETY: `name` ends in 0 and outlives the call. The handle is left open on purpose.
    unsafe { CreateMutexW(None, false, PCWSTR(wide(name).as_ptr())).is_ok() && GetLastError() != ERROR_ALREADY_EXISTS }
}

/// Asks the first Gdra, whose hidden window has this class, to show its main window. It may still be starting, so this
/// waits up to two seconds for it.
pub fn show_first(class: &str) -> bool {
    let class = wide(class);
    for _ in 0..40 {
        // SAFETY: plain calls; `class` ends in 0 and outlives them.
        unsafe {
            if let Ok(window) = FindWindowW(PCWSTR(class.as_ptr()), None) {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                let _ = AllowSetForegroundWindow(process); // the user started this one, so the first may come to the front
                return PostMessageW(Some(window), WM_SHOW, WPARAM(0), LPARAM(0)).is_ok();
            }
        }
        sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_gets_the_name() {
        let name = format!("Local\\Gdra.Test.{}", std::process::id());
        assert!(is_first(&name));
        assert!(!is_first(&name));
        assert!(is_first(&format!("{name}.other")));
    }
}
