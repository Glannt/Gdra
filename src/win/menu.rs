//! Native popup menus: keyboard, screen readers and placement come from Windows.
use super::system;
use windows::{Win32::{Foundation::{HWND, LPARAM, RECT, WPARAM}, System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MENU_ITEM_FLAGS, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW, SetForegroundWindow, SetMenuDefaultItem, TPM_LEFTALIGN,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_VERTICAL, TPMPARAMS, TrackPopupMenuEx, WM_NULL}}, core::{HSTRING, PCSTR, w}};

#[derive(Default)]
pub struct Item { pub text: String, pub off: bool, pub checked: bool, /** What a click on the icon does; bold. */ pub main: bool }

impl Item {
    pub fn new(text: impl Into<String>) -> Self { Self { text: text.into(), ..Self::default() } }
}

/// Where a menu opens: it goes beside `clear` (screen pixels) and never covers it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot { pub clear: RECT, /** Above or below it; otherwise to its left or right. */ pub vertical: bool }

/// Shows the menu and waits for the choice; an item without text is a line. Runs a message loop of its own, so nothing
/// may be borrowed. The owner is given the focus, or the menu would not close when the user clicks elsewhere.
pub fn popup(owner: HWND, items: &[Item], at: Spot) -> Option<usize> {
    // SAFETY: the menu lives until `DestroyMenu` below; the strings and `clear` outlive the calls that read them.
    unsafe {
        let menu: HMENU = CreatePopupMenu().ok()?;
        for (i, item) in items.iter().enumerate() {
            let flag = |on, f| if on { f } else { MENU_ITEM_FLAGS(0) };
            let kind = if item.text.is_empty() { MF_SEPARATOR } else { MF_STRING };
            // An "&" would underline the letter after it.
            let _ = AppendMenuW(menu, kind | flag(item.off, MF_GRAYED) | flag(item.checked, MF_CHECKED), i + 1, &HSTRING::from(item.text.replace('&', "&&")));
            if item.main { let _ = SetMenuDefaultItem(menu, i as u32, 1); }
        }
        let _ = SetForegroundWindow(owner);
        let params = TPMPARAMS { cbSize: size_of::<TPMPARAMS>() as u32, rcExclude: at.clear };
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_LEFTALIGN | if at.vertical { TPM_VERTICAL } else { Default::default() };
        let (x, y) = if at.vertical { (at.clear.left, at.clear.bottom) } else { (at.clear.right, at.clear.top) };
        let chosen = TrackPopupMenuEx(menu, flags.0, x, y, owner, Some(&params));
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0)); // documented: or the next menu closes at once
        let _ = DestroyMenu(menu);
        (chosen.0 as usize).checked_sub(1)
    }
}

/// Makes the native menus of this program dark or light. Windows has this only by number in uxtheme.dll, since build
/// 18362; before that menus stay light.
pub fn set_dark(dark: bool) {
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn();
    const FORCE_DARK: i32 = 2;
    const FORCE_LIGHT: i32 = 3;
    if system::build() < 18362 { return; }
    // SAFETY: on these builds the two numbers are the functions named here, with these signatures.
    unsafe {
        let Ok(dll) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        let (Some(set), Some(flush)) = (GetProcAddress(dll, PCSTR(135 as _)), GetProcAddress(dll, PCSTR(136 as _))) else { return };
        std::mem::transmute::<unsafe extern "system" fn() -> isize, SetPreferredAppMode>(set)(if dark { FORCE_DARK } else { FORCE_LIGHT });
        std::mem::transmute::<unsafe extern "system" fn() -> isize, FlushMenuThemes>(flush)();
    }
}
