//! The icon beside the clock.
use super::{WM_TRAY, menu::Spot, system::Monitor};
use windows::{Win32::{Foundation::{HWND, RECT}, System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::{NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW},
        WindowsAndMessaging::{DestroyIcon, GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXSMICON, SM_CYSMICON}}}, core::PCWSTR};

const ID: u32 = 1;

/// Its clicks come to `window` as `WM_TRAY`. Gone when dropped.
pub struct Tray { window: HWND, icon: HICON, tip: String }

impl Tray {
    pub fn new(window: HWND, tip: &str) -> Self {
        // SAFETY: icon 1 is in the resources of the program (build.rs). Without it Windows shows an empty place.
        let icon = unsafe {
            GetModuleHandleW(None).and_then(|exe| LoadImageW(Some(exe.into()), PCWSTR(1 as _), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_DEFAULTCOLOR)).map_or(HICON::default(), |h| HICON(h.0))
        };
        let tray = Self { window, icon, tip: tip.into() };
        tray.show();
        tray
    }

    /// Also for when Explorer was restarted and forgot all icons. While there is no taskbar yet nothing happens; Windows
    /// tells every window when it comes.
    pub fn show(&self) {
        let mut d = self.data();
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: `d` is a whole structure that says its own size.
        unsafe { if Shell_NotifyIconW(NIM_ADD, &d).as_bool() { let _ = Shell_NotifyIconW(NIM_SETVERSION, &d); } }
    }

    pub fn set_tip(&mut self, tip: &str) {
        if self.tip == tip { return; }
        self.tip = tip.into();
        // SAFETY: as in `show`.
        unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data()); }
    }

    /// Where the icon is on screen; `None` when Windows does not know it.
    pub fn place(&self) -> Option<RECT> {
        let id = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: self.window, uID: ID, ..Default::default() };
        // SAFETY: `id` says its own size.
        unsafe { Shell_NotifyIconGetRect(&id).ok() }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.window, uID: ID, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP, uCallbackMessage: WM_TRAY, hIcon: self.icon, ..Default::default() };
        // The last place stays 0.
        for (to, c) in d.szTip[..127].iter_mut().zip(self.tip.encode_utf16()) { *to = c; }
        d
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: the icon handle is ours and not used after this.
        unsafe { let _ = Shell_NotifyIconW(NIM_DELETE, &self.data()); let _ = DestroyIcon(self.icon); }
    }
}

/// Where the menu goes for an icon at `icon`: next to the taskbar, wherever that is, and never over the icon.
pub fn menu_spot(icon: RECT, monitors: &[Monitor]) -> Spot {
    let (x, y) = ((icon.left + icon.right) / 2, (icon.top + icon.bottom) / 2);
    let Some(m) = monitors.iter().find(|m| (m.whole.left..m.whole.right).contains(&x) && (m.whole.top..m.whole.bottom).contains(&y)) else { return Spot { clear: icon, vertical: true } };
    let (work, mut clear) = (m.work, icon);
    // In the bar: keep the whole depth of the bar free. In the overflow box, or with a bar that hides itself, only the icon.
    if y >= work.bottom { clear.top = clear.top.min(work.bottom); }
    if y < work.top { clear.bottom = clear.bottom.max(work.top); }
    if x < work.left { clear.right = clear.right.max(work.left); }
    if x >= work.right { clear.left = clear.left.min(work.right); }
    Spot { clear, vertical: (work.left..work.right).contains(&x) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real taskbar: the icon is there for a moment.
    #[test]
    #[ignore = "shows an icon beside the clock"]
    fn the_icon_comes_and_goes() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};
        // SAFETY: a window without a place on screen, of this thread.
        let window = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap() };
        let mut tray = Tray::new(window, "Gdra test");
        tray.set_tip("Gdra test, wheel paused");
        assert!(tray.place().is_some_and(|r| r.right > r.left), "it has a place");
        let twin = Tray { window, icon: HICON::default(), tip: String::new() };
        drop(tray);
        assert!(twin.place().is_none(), "and none after that");
        unsafe { let _ = DestroyWindow(window); }
    }

    #[test]
    fn the_menu_opens_beside_the_bar_and_leaves_the_icon_free() {
        let whole = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let icon = |x, y| RECT { left: x, top: y, right: x + 24, bottom: y + 24 };
        let spot = |work, icon| menu_spot(icon, &[Monitor { whole, work, scale: 1.0, primary: true }]);
        // Bar at the bottom, top, left and right.
        assert_eq!(spot(RECT { bottom: 1032, ..whole }, icon(1700, 1044)), Spot { clear: RECT { top: 1032, ..icon(1700, 1044) }, vertical: true });
        assert_eq!(spot(RECT { top: 48, ..whole }, icon(1700, 12)), Spot { clear: RECT { bottom: 48, ..icon(1700, 12) }, vertical: true });
        assert_eq!(spot(RECT { left: 62, ..whole }, icon(19, 900)), Spot { clear: RECT { right: 62, ..icon(19, 900) }, vertical: false });
        assert_eq!(spot(RECT { right: 1858, ..whole }, icon(1877, 900)), Spot { clear: RECT { left: 1858, ..icon(1877, 900) }, vertical: false });
        // The bar hides itself, or the icon is in the overflow box above it.
        assert_eq!(spot(whole, icon(1700, 1050)), Spot { clear: icon(1700, 1050), vertical: true });
        assert_eq!(menu_spot(icon(5000, 10), &[]), Spot { clear: icon(5000, 10), vertical: true });
    }
}
