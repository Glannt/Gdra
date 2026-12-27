//! The native text box over a field while the user types: input methods, selection, clipboard and screen readers come
//! from Windows.
use super::canvas::Color;
use crate::win::system;
use windows::{Win32::{Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM}, Graphics::Gdi::*,
    UI::{Controls::{EM_SETMARGINS, EM_SETSEL}, Input::KeyboardAndMouse::{GetFocus, GetKeyState, SetFocus, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB}, Shell::{DefSubclassProc, SetWindowSubclass}, WindowsAndMessaging::*}}, core::{HSTRING, Result, w}};

/// To the window: the box closes. `wparam` is one of the constants below.
pub const WM_CLOSE_EDIT: u32 = WM_APP + 2;
pub const DROP: usize = 0;
pub const KEEP: usize = 1;
/// Keep the text and go on to the next or the previous control.
pub const NEXT: usize = 2;
pub const BACK: usize = 3;
/// Keep the text; a dialog may take it as its main button.
pub const ENTER: usize = 4;

/// Opens it with the focus and all text selected. `at`: pixels in the window.
pub fn open(parent: HWND, at: RECT, scale: f32, text: &str) -> Result<HWND> {
    // SAFETY: plain window calls; the font is deleted in `procedure` when the box is.
    unsafe {
        let font = CreateFontW(-(14.0 * scale).round() as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, if system::build() >= 22000 { w!("Segoe UI Variable Text") } else { w!("Segoe UI") });
        // One line high and in the middle: the box writes from its top.
        let height = (20.0 * scale).round() as i32;
        let top = at.top + (at.bottom - at.top - height) / 2;
        // Layered: it gets a bitmap of its own that Windows shows as solid. In the window's own bitmap GDI leaves alpha 0,
        // so on Mica the text and the caret would be holes.
        let edit = CreateWindowExW(WS_EX_LAYERED, w!("EDIT"), &HSTRING::from(text), WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32), at.left, top, at.right - at.left, height, Some(parent), None, None, None)?;
        SetLayeredWindowAttributes(edit, COLORREF(0), 255, LWA_ALPHA)?;
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
        SendMessageW(edit, EM_SETMARGINS, Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)), Some(LPARAM(0)));
        let _ = SetWindowSubclass(edit, Some(procedure), 0, font.0 as usize);
        let _ = ShowWindow(edit, SW_SHOWNOACTIVATE);
        let _ = SetFocus(Some(edit));
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        Ok(edit)
    }
}

/// Takes the text and removes the box.
pub fn close(edit: HWND) -> String {
    // SAFETY: `buf` has room for the length asked for, and `edit` is a window of this thread.
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(edit) as usize + 1];
        let n = GetWindowTextW(edit, &mut buf) as usize;
        // Or nothing would have the keyboard.
        if GetFocus() == edit { let _ = SetFocus(GetParent(edit).ok()); }
        let _ = DestroyWindow(edit);
        String::from_utf16_lossy(&buf[..n])
    }
}

/// Answer to `WM_CTLCOLOREDIT`.
pub fn colors(dc: HDC, text: Color, back: Color) -> LRESULT {
    // SAFETY: `dc` is the one Windows gave with the message; the stock brush needs no clean-up.
    unsafe {
        SetTextColor(dc, COLORREF(text.over(back)));
        SetBkColor(dc, COLORREF(back.over(back)));
        SetDCBrushColor(dc, COLORREF(back.over(back)));
        LRESULT(GetStockObject(DC_BRUSH).0 as isize)
    }
}

unsafe extern "system" fn procedure(edit: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, font: usize) -> LRESULT {
    // SAFETY: called by Windows for this box on its thread; `font` came from `open`.
    unsafe {
        // Only posted: the box must not be destroyed inside its own procedure.
        let end = |how| { if let Ok(p) = GetParent(edit) { let _ = PostMessageW(Some(p), WM_CLOSE_EDIT, WPARAM(how), LPARAM(edit.0 as isize)); } LRESULT(0) };
        let key = |k| w.0 as u16 == k;
        match m {
            WM_KEYDOWN if key(VK_RETURN.0) => return end(ENTER),
            WM_KEYDOWN if key(VK_ESCAPE.0) => return end(DROP),
            WM_KEYDOWN if key(VK_TAB.0) => return end(if GetKeyState(VK_SHIFT.0 as i32) < 0 { BACK } else { NEXT }),
            // Their characters would only beep.
            WM_CHAR if [VK_RETURN.0, VK_ESCAPE.0, VK_TAB.0].contains(&(w.0 as u16)) => return LRESULT(0),
            WM_KILLFOCUS => { end(KEEP); }
            WM_NCDESTROY => { let _ = DeleteObject(HGDIOBJ(font as _)); }
            _ => {}
        }
        DefSubclassProc(edit, m, w, l)
    }
}
