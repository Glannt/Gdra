//! Windows adapter (SPEC §10.5): the only place with Win32 types. Signals go to the UI over a channel.
//!
//! Drag detection (FZ-01) without touching other processes: a low-level mouse hook runs in *our* process and
//! only notes "left button went down on Explorer/Desktop". A sampler thread then reads Shift/Escape state
//! while that button stays down (active-session-only sampling, SPEC R-02). Nothing is polled when idle.
use std::{path::PathBuf, sync::{atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering}, mpsc::Sender, Arc, Mutex, OnceLock}, time::Duration};

#[derive(Debug)]
pub enum Signal {
    /// Open the wheel at this physical screen point. `files` is empty in drag mode (they come with the drop).
    Open { x: i32, y: i32, drag: bool, files: Vec<PathBuf> },
    Cycle,
    Cancel,
    DragEnded,
    ShowWorkspace,
    TogglePause,
    Exit,
    /// Show the Workspace on this sidebar page (tray "Settings", "Job history").
    ShowPage(usize),
    /// Clipboard shortcut (S18): save the clipboard image or text as a file in the Explorer folder in front.
    PasteClipboard(Option<PathBuf>),
    /// Tray icon right-clicked at this physical point: show the menu.
    Menu { x: i32, y: i32 },
}

pub type Notify = Arc<dyn Fn() + Send + Sync>;

struct Shared { tx: Mutex<Sender<Signal>>, notify: Notify, paused: Arc<AtomicBool>, armed: AtomicBool, down: (AtomicI32, AtomicI32) }
static SHARED: OnceLock<Shared> = OnceLock::new();
/// True while a wheel is on screen; the sampler keeps watching Escape/Shift until it closes.
pub static WHEEL_OPEN: AtomicBool = AtomicBool::new(false);
/// Global shortcuts: wheel for selection, save clipboard, pause/resume, open settings. Each is Win32 MOD_* flags and virtual-key code; vk 0 = turned off.
pub static HOTKEYS: [(AtomicU32, AtomicU32); SHORTCUTS] = [const { (AtomicU32::new(0), AtomicU32::new(0)) }; SHORTCUTS];
/// Key that opens the wheel (and switches its mode) while files are dragged. Default Shift.
pub static TRIGGER_VK: AtomicU32 = AtomicU32::new(0x10);
/// What the keyboard hook records for the Settings dialog: 0 = nothing, 1 = a combination (modifiers + one key),
/// 2 = any single key (the drag trigger).
pub static RECORDING: AtomicU32 = AtomicU32::new(0);
/// Last recorded key, packed as `(mods << 16 | vk) + 1`; 0 = none yet.
static RECORDED: AtomicU32 = AtomicU32::new(0);

/// Starts (mode 1 or 2) or stops (0) recording keys for the shortcut dialog. While recording, the keys pressed go to
/// the dialog only, and no Gdra shortcut fires.
pub fn record(mode: u32) { RECORDED.store(0, Ordering::Relaxed); RECORDING.store(mode, Ordering::Relaxed); }
/// The key or combination pressed since the last call, as (MOD_* flags, virtual key).
pub fn take_recorded() -> Option<(u32, u32)> {
    let v = RECORDED.swap(0, Ordering::Relaxed);
    (v != 0).then(|| ((v - 1) >> 16, (v - 1) & 0xFFFF))
}

/// A run beside the real instance: debug demos (any `GDRA_DEMO_*` variable) or `--isolated` (used to measure memory on a
/// release build). No single-instance check, no input hooks, no job history, nothing saved.
pub fn isolated() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let demo = || std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("GDRA_DEMO_"));
    *ON.get_or_init(|| (cfg!(debug_assertions) && demo()) || std::env::args().any(|a| a == "--isolated"))
}

pub const SHORTCUTS: usize = 4;
static INPUT_THREAD: AtomicU32 = AtomicU32::new(0);

fn send(s: Signal) {
    if let Some(sh) = SHARED.get() { let _ = sh.tx.lock().map(|t| t.send(s)); (sh.notify)(); }
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        System::{Threading::GetCurrentThreadId, DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard}, LibraryLoader::GetModuleHandleW, Ole::CF_HDROP, Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE}},
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON},
            Shell::{DragQueryFileW, HDROP},
            WindowsAndMessaging::*,
        },
    };


    /// SPEC FR-GEN-002. The named mutex lives until the process exits.
    /// A second launch signals the first one to show its window, then exits.
    pub fn first_instance() -> bool {
        let name: Vec<u16> = "Local\\Gdra.SingleInstance\0".encode_utf16().collect();
        let first = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()); GetLastError() != ERROR_ALREADY_EXISTS };
        if !first {
            unsafe {
                AllowSetForegroundWindow(ASFW_ANY); // let the first instance bring its window to the front
                let ev = OpenEventW(EVENT_MODIFY_STATE, 0, SHOW_EVENT.as_ptr());
                if !ev.is_null() { SetEvent(ev); CloseHandle(ev); }
            }
        }
        first
    }

    const SHOW_EVENT: &[u16] = &[0x47, 0x64, 0x72, 0x61, 0x2E, 0x53, 0x68, 0x6F, 0x77, 0]; // "Gdra.Show"

    /// Waits for a second launch (see `first_instance`).
    fn listen_for_second_launch() {
        std::thread::spawn(|| unsafe {
            let ev = CreateEventW(std::ptr::null(), 0, 0, SHOW_EVENT.as_ptr());
            if ev.is_null() { return; }
            while WaitForSingleObject(ev, INFINITE) == WAIT_OBJECT_0 { send(Signal::ShowWorkspace); }
        });
    }

    pub fn start(tx: Sender<Signal>, notify: Notify, paused: Arc<AtomicBool>) {
        let _ = SHARED.set(Shared { tx: Mutex::new(tx), notify, paused, armed: AtomicBool::new(false), down: (AtomicI32::new(0), AtomicI32::new(0)) });
        listen_for_second_launch();
        std::thread::Builder::new().name("gdra-input".into()).spawn(|| unsafe {
            let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), GetModuleHandleW(std::ptr::null()), 0);
            let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), GetModuleHandleW(std::ptr::null()), 0);
            INPUT_THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
            let _tray = tray(); // must live on a thread with a message loop
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                // The keyboard hook only posts which shortcut fired; the slow work (COM, clipboard) runs here.
                if msg.message == WM_APP_SHORTCUT && msg.wParam == 1 { send(Signal::PasteClipboard(explorer_folder())); }
                if msg.message == WM_APP_SHORTCUT && msg.wParam == 2 { send(Signal::TogglePause); }
                if msg.message == WM_APP_SHORTCUT && msg.wParam == 3 { send(Signal::ShowPage(4)); }
                if msg.message == WM_APP_SHORTCUT && msg.wParam == 0 && !paused_now() {
                    let (x, y) = cursor();
                    let files = explorer_selection().unwrap_or_else(clipboard_files);
                    WHEEL_OPEN.store(true, Ordering::Relaxed);
                    send(Signal::Open { x, y, drag: false, files });
                    watch_session(false);
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if !hook.is_null() { UnhookWindowsHookEx(hook); }
            if !keys.is_null() { UnhookWindowsHookEx(keys); }
        }).expect("input thread");
    }

    const WM_APP_SHORTCUT: u32 = WM_APP + 2;
    /// Virtual key of the shortcut key being held, so auto-repeat fires nothing and its release is swallowed too.
    static HELD: AtomicU32 = AtomicU32::new(0);

    /// Stores the shortcuts (MOD_* flags, virtual key; vk 0 = off). The keyboard hook reads them on every key.
    pub fn set_hotkeys(keys: &[(u32, u32); SHORTCUTS]) {
        for (s, (m, k)) in HOTKEYS.iter().zip(keys) { s.0.store(*m, Ordering::Relaxed); s.1.store(*k, Ordering::Relaxed); }
    }

    /// Left/right variants as the generic key, so a shortcut recorded with either Ctrl matches both.
    fn generic(vk: u32) -> u32 {
        match vk { 0xA0 | 0xA1 => 0x10, 0xA2 | 0xA3 => 0x11, 0xA4 | 0xA5 => 0x12, 0x5C => 0x5B, v => v }
    }
    fn is_modifier(vk: u32) -> bool { matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B) }
    /// MOD_ALT 1, MOD_CONTROL 2, MOD_SHIFT 4, MOD_WIN 8, from the keys held right now.
    fn held_mods() -> u32 {
        (down(0x12) as u32) | (down(0x11) as u32) << 1 | (down(0x10) as u32) << 2 | ((down(0x5B) || down(0x5C)) as u32) << 3
    }

    /// Like PowerToys: after swallowing Win+key or Alt+key, send an unassigned key (0xE8) so releasing Win does not
    /// open Start and releasing Alt does not focus the menu bar.
    fn mask_modifier_release(mods: u32) {
        if mods & 0x9 == 0 { return; }
        let key = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0xE8, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
        let inputs = [key(0), key(KEYEVENTF_KEYUP)];
        unsafe { SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    }

    /// WH_KEYBOARD_LL, as PowerToys Keyboard Manager: any combination works, even ones another app registered.
    /// Only compares each key with Gdra's shortcuts; nothing is stored or logged. Must stay fast: Windows removes
    /// a slow low-level hook.
    unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let k = unsafe { &*(lp as *const KBDLLHOOKSTRUCT) };
            let vk = generic(k.vkCode);
            let pressed = matches!(wp as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if k.flags & LLKHF_INJECTED == 0 && vk != VK_ESCAPE as u32 {
                if pressed {
                    let mods = held_mods();
                    match RECORDING.load(Ordering::Relaxed) {
                        2 => { RECORDED.store(vk + 1, Ordering::Relaxed); return 1; }
                        1 if !is_modifier(vk) => {
                            RECORDED.store((mods << 16 | vk) + 1, Ordering::Relaxed);
                            mask_modifier_release(mods);
                            return 1;
                        }
                        0 if !is_modifier(vk) => {
                            let hit = HOTKEYS.iter().position(|(m, v)| v.load(Ordering::Relaxed) == vk && m.load(Ordering::Relaxed) == mods);
                            if let Some(i) = hit.filter(|&i| i != 0 || !paused_now()) {
                                if HELD.swap(vk, Ordering::Relaxed) != vk {
                                    let t = INPUT_THREAD.load(Ordering::Relaxed);
                                    unsafe { PostThreadMessageW(t, WM_APP_SHORTCUT, i, 0) };
                                    mask_modifier_release(mods);
                                }
                                return 1;
                            }
                        }
                        _ => {}
                    }
                } else if vk == HELD.load(Ordering::Relaxed) {
                    HELD.store(0, Ordering::Relaxed);
                    return 1;
                }
            }
        }
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wp, lp) }
    }

    fn paused_now() -> bool { SHARED.get().is_some_and(|s| s.paused.load(Ordering::Relaxed)) }

    unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // Keep this short: Windows drops slow low-level hooks. Never block, never swallow the event.
        if code == HC_ACTION as i32 && let Some(sh) = SHARED.get() {
            let info = unsafe { &*(lp as *const MSLLHOOKSTRUCT) };
            if wp as u32 == WM_LBUTTONDOWN && !sh.paused.load(Ordering::Relaxed) && is_shell_window(info.pt) && !sh.armed.swap(true, Ordering::Relaxed) {
                sh.down.0.store(info.pt.x, Ordering::Relaxed);
                sh.down.1.store(info.pt.y, Ordering::Relaxed);
                watch_session(true);
            }
        }
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wp, lp) }
    }

    /// Explorer windows and the desktop only (SPEC S15 "Explorer-only drag scope").
    fn is_shell_window(pt: POINT) -> bool {
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(GetAncestor(WindowFromPoint(pt), GA_ROOT), buf.as_mut_ptr(), buf.len() as i32) };
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        matches!(class.as_str(), "CabinetWClass" | "ExploreWClass" | "Progman" | "WorkerW")
    }

    fn down(vk: u16) -> bool { (unsafe { GetAsyncKeyState(vk as i32) }) < 0 }

    pub fn cursor() -> (i32, i32) {
        let mut p = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut p) };
        (p.x, p.y)
    }

    /// Samples Shift/Escape for one session on its own thread. Drag mode: while the left button is down.
    /// Click mode: while the wheel is open.
    fn watch_session(drag: bool) {
        std::thread::spawn(move || {
            let Some(sh) = SHARED.get() else { return };
            let (dx, dy) = (sh.down.0.load(Ordering::Relaxed), sh.down.1.load(Ordering::Relaxed));
            let trigger = || down(TRIGGER_VK.load(Ordering::Relaxed) as u16);
            let (mut shift, mut opened, mut moved) = (trigger(), !drag, false);
            loop {
                std::thread::sleep(Duration::from_millis(15));
                if drag && !down(VK_LBUTTON) { break; }
                if !drag && !WHEEL_OPEN.load(Ordering::Relaxed) { break; }
                let (x, y) = cursor();
                // A drag starts after the pointer moves a few pixels with the button held (SM_CXDRAG is 4 by default).
                moved |= (x - dx).abs() > 4 || (y - dy).abs() > 4;
                let now = trigger();
                if !shift && now && (moved || !drag) {
                    // React on the press, not the release: the wheel appears as soon as Shift goes down.
                    if opened { send(Signal::Cycle) } else { opened = true; WHEEL_OPEN.store(true, Ordering::Relaxed); send(Signal::Open { x, y, drag: true, files: Vec::new() }) }
                }
                shift = now;
                if opened && down(VK_ESCAPE) { send(Signal::Cancel); if !drag { break; } }
            }
            if drag {
                sh.armed.store(false, Ordering::Relaxed);
                if opened { send(Signal::DragEnded); }
            }
        });
    }

    /// Files copied in Explorer (CF_HDROP), read only on the explicit hotkey (SPEC SEC-012).
    fn clipboard_files() -> Vec<PathBuf> {
        let mut out = Vec::new();
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 { return out; }
            let h = GetClipboardData(CF_HDROP as u32) as HDROP;
            if !h.is_null() {
                let n = DragQueryFileW(h, u32::MAX, std::ptr::null_mut(), 0);
                for i in 0..n.min(500) {
                    let len = DragQueryFileW(h, i, std::ptr::null_mut(), 0) as usize;
                    let mut buf = vec![0u16; len + 1];
                    DragQueryFileW(h, i, buf.as_mut_ptr(), buf.len() as u32);
                    out.push(PathBuf::from(String::from_utf16_lossy(&buf[..len])));
                }
            }
            CloseClipboard();
        }
        out
    }

    fn find(title: &str) -> HWND {
        let w: Vec<u16> = title.encode_utf16().chain([0]).collect();
        unsafe { FindWindowW(std::ptr::null(), w.as_ptr()) }
    }

    /// Centers the window titled `title` on a physical point and keeps it topmost without activating it.
    /// Done in physical pixels so mixed-DPI monitors place it right (SPEC FZ-05). Returns pixels per point.
    pub fn place(title: &str, cx: i32, cy: i32, size_points: f32) -> Option<f32> {
        let hwnd = find(title);
        if hwnd.is_null() { return None; }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(hwnd, &mut r) };
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        // Near a screen edge or the taskbar the wheel moves inward so all of it stays on the work area.
        let (x, y) = match monitor_at(cx, cy) { Some((_, wa)) => wa.fit(cx - w / 2, cy - h / 2, w, h), None => (cx - w / 2, cy - h / 2) };
        if (r.left, r.top) != (x, y) {
            frameless(hwnd);
            unsafe { SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        }
        Some(w as f32 / size_points)
    }

    /// Windows 11 draws a 1 px border and rounds the corners of every top-level window; the wheel and the menu
    /// paint their own shape, so turn both off.
    fn frameless(hwnd: HWND) {
        use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND};
        const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
        unsafe {
            DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR as u32, (&DWMWA_COLOR_NONE as *const u32).cast(), 4);
            DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&DWMWCP_DONOTROUND as *const i32).cast(), 4);
        }
    }

    /// Monitor rectangle and work area (monitor minus taskbar) of the monitor under a physical point.
    fn monitor_at(x: i32, y: i32) -> Option<(Rect, Rect)> {
        use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
        unsafe {
            let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(m, &mut info) == 0 { return None; }
            let r = |r: RECT| Rect { l: r.left, t: r.top, r: r.right, b: r.bottom };
            Some((r(info.rcMonitor), r(info.rcWork)))
        }
    }

    /// Opens the tray menu next to the taskbar, wherever it is docked, without covering the tray icon.
    pub fn place_menu(title: &str, x: i32, y: i32, width_points: f32) -> Option<f32> {
        let hwnd = find(title);
        if hwnd.is_null() { return None; }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(hwnd, &mut r) };
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let (mon, work) = monitor_at(x, y)?;
        let (nx, ny) = menu_origin(mon, work, (x, y), (w, h));
        if (r.left, r.top) != (nx, ny) {
            frameless(hwnd);
            unsafe { SetWindowPos(hwnd, HWND_TOPMOST, nx, ny, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW) };
        }
        Some(w as f32 / width_points)
    }

    /// A mouse button is down outside the window titled `title` (closes popups when the user clicks away).
    pub fn clicked_outside(title: &str) -> bool {
        let hwnd = find(title);
        if hwnd.is_null() || !(down(VK_LBUTTON) || down(VK_RBUTTON)) { return false; }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(hwnd, &mut r) };
        let (x, y) = cursor();
        x < r.left || x >= r.right || y < r.top || y >= r.bottom
    }

    /// Cursor position inside the window titled `title`, in physical pixels from its top-left.
    pub fn cursor_in(title: &str) -> Option<(f32, f32)> {
        let hwnd = find(title);
        if hwnd.is_null() { return None; }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(hwnd, &mut r) };
        let (x, y) = cursor();
        Some(((x - r.left) as f32, (y - r.top) as f32))
    }

    /// No native menu: a right-click opens the app's own themed menu (see `ui::tray_menu`). Left click shows the Workspace.
    fn tray() -> Option<tray_icon::TrayIcon> {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
        TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
            if let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, .. } = e {
                match button {
                    MouseButton::Left => send(Signal::ShowWorkspace),
                    MouseButton::Right => { let (x, y) = cursor(); send(Signal::Menu { x, y }) }
                    _ => {}
                }
            }
        }));
        tray_icon::TrayIconBuilder::new().with_tooltip("Gdra").with_icon(icon()?).build().ok()
    }

    /// The app icon (the Gdra mark on a white tile), 32 px.
    fn icon() -> Option<tray_icon::Icon> {
        tray_icon::Icon::from_rgba(crate::ui::icons::app_icon_rgba(32)?, 32, 32).ok()
    }
}

#[cfg(not(windows))]
mod other {
    use super::*;
    // shortcut: the wheel needs Windows shell integration; other platforms get the Workspace window only.
    pub fn first_instance() -> bool { true }
    pub fn start(_: Sender<Signal>, _: Notify, _: Arc<AtomicBool>) {}
    pub fn place(_: &str, _: i32, _: i32, _: f32) -> Option<f32> { None }
    pub fn cursor_in(_: &str) -> Option<(f32, f32)> { None }
    pub fn place_menu(_: &str, _: i32, _: i32, _: f32) -> Option<f32> { None }
    pub fn clicked_outside(_: &str) -> bool { false }
    pub fn set_hotkeys(_: &[(u32, u32); SHORTCUTS]) {}
}
#[cfg(not(windows))]
pub use other::*;

/// Folder shown in the foreground Explorer window, or the desktop folder when Explorer is not in front.
#[cfg(windows)]
fn explorer_folder() -> Option<PathBuf> {
    use windows::{core::Interface, Win32::{System::{Com::*, Variant::VARIANT}, UI::Shell::*}};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let fg = windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize;
        let shell: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let folder = |disp: IDispatch| -> Option<PathBuf> {
            let sp: IServiceProvider = disp.cast().ok()?;
            let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser).ok()?;
            let view: IFolderView = browser.QueryActiveShellView().ok()?.cast().ok()?;
            let item: IShellItem = view.GetFolder().ok()?;
            let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = PathBuf::from(name.to_string().unwrap_or_default());
            CoTaskMemFree(Some(name.0 as *const _));
            path.is_dir().then_some(path)
        };
        for i in 0..shell.Count().ok()? {
            let Ok(disp) = shell.Item(&VARIANT::from(i)) else { continue };
            let Ok(app) = disp.cast::<IWebBrowserApp>() else { continue };
            if app.HWND().ok().map(|h| h.0 as isize) == Some(fg) { return folder(disp); }
        }
        let mut hwnd = 0i32;
        let desk = shell.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &VARIANT::default(), SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH).ok()?;
        folder(desk)
    }
}
#[cfg(not(windows))]
#[allow(dead_code)]
fn explorer_folder() -> Option<PathBuf> { None }

/// Paths selected in the foreground Explorer window or on the desktop (documented Shell automation:
/// IShellWindows → IShellBrowser → IFolderView). None when the foreground is not Explorer.
#[cfg(windows)]
fn explorer_selection() -> Option<Vec<PathBuf>> {
    use windows::{core::Interface, Win32::{System::{Com::*, Variant::VARIANT}, UI::Shell::*}};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); // once per thread; repeat calls are harmless
        let fg = windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize;
        let shell: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let from = |disp: windows::Win32::System::Com::IDispatch| -> Option<Vec<PathBuf>> {
            let sp: IServiceProvider = disp.cast().ok()?;
            let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser).ok()?;
            let view: IFolderView = browser.QueryActiveShellView().ok()?.cast().ok()?;
            let items: IShellItemArray = view.Items(SVGIO_SELECTION).ok()?;
            let mut out = Vec::new();
            for i in 0..items.GetCount().ok()? {
                let name = items.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                out.push(PathBuf::from(name.to_string().unwrap_or_default()));
                CoTaskMemFree(Some(name.0 as *const _));
            }
            (!out.is_empty()).then_some(out)
        };
        for i in 0..shell.Count().ok()? {
            let Ok(disp) = shell.Item(&VARIANT::from(i)) else { continue };
            let Ok(app) = disp.cast::<IWebBrowserApp>() else { continue };
            if app.HWND().ok().map(|h| h.0 as isize) == Some(fg) { return from(disp); }
        }
        // Desktop icons: the desktop is a shell window of its own.
        let mut hwnd = 0i32;
        let desk = shell.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &VARIANT::default(), SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH).ok()?;
        from(desk)
    }
}
#[cfg(not(windows))]
#[allow(dead_code)]
fn explorer_selection() -> Option<Vec<PathBuf>> { None }

/// Physical-pixel rectangle (left, top, right, bottom).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect { pub l: i32, pub t: i32, pub r: i32, pub b: i32 }

impl Rect {
    /// Moves a `w`×`h` box at (`x`, `y`) inside this rectangle (top-left wins when it does not fit).
    pub fn fit(self, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
        (x.min(self.r - w).max(self.l), y.min(self.b - h).max(self.t))
    }
}

/// Where a `size` menu opened from the tray at `cursor` goes. It never covers the tray icon: with a horizontal taskbar
/// (top, bottom, or auto-hidden) the menu ends `CLEAR` px left of the pointer (right of it if there is no room), next
/// to the bar; with a vertical bar it sits beside the bar, below the pointer (above if no room).
pub fn menu_origin(monitor: Rect, work: Rect, cursor: (i32, i32), size: (i32, i32)) -> (i32, i32) {
    const GAP: i32 = 12;
    /// Half a tray icon plus a margin: the whole icon stays visible.
    const CLEAR: i32 = 20;
    let (cx, cy) = cursor;
    let (w, h) = size;
    let inner = Rect { l: work.l + GAP, t: work.t + GAP, r: work.r - GAP, b: work.b - GAP };
    let beside_x = || if cx - CLEAR - w >= inner.l { cx - CLEAR - w } else { cx + CLEAR };
    let beside_y = || if cy + CLEAR + h <= inner.b { cy + CLEAR } else { cy - CLEAR - h };
    let (x, y) = if work.b < monitor.b { (beside_x(), inner.b - h) }
        else if work.t > monitor.t { (beside_x(), inner.t) }
        else if work.l > monitor.l { (inner.l, beside_y()) }
        else if work.r < monitor.r { (inner.r - w, beside_y()) }
        else if cy > (monitor.t + monitor.b) / 2 { (beside_x(), inner.b - h) }
        else { (beside_x(), inner.t) };
    inner.fit(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MON: Rect = Rect { l: 0, t: 0, r: 1920, b: 1080 };

    #[test]
    fn menu_never_covers_the_tray_icon() {
        let size = (200, 120);
        let icon_free = |(x, y): (i32, i32), (cx, cy): (i32, i32)| x + 200 <= cx - 12 || x >= cx + 12 || y + 120 <= cy - 12 || y >= cy + 12;
        let cases = [
            (Rect { b: 1032, ..MON }, (1800, 1056)), // bottom
            (Rect { t: 48, ..MON }, (1800, 20)),      // top
            (Rect { l: 48, ..MON }, (20, 900)),       // left
            (Rect { r: 1872, ..MON }, (1900, 1070)),  // right, icon low
            (MON, (1800, 1075)),                      // auto-hide bottom
            (Rect { t: 48, ..MON }, (100, 20)),       // top, icon at the far left: menu goes right of it
        ];
        for (work, c) in cases {
            let o = menu_origin(MON, work, c, size);
            assert!(icon_free(o, c), "{work:?} {c:?} -> {o:?}");
            assert!(o.0 >= work.l && o.1 >= work.t && o.0 + 200 <= work.r && o.1 + 120 <= work.b, "on the work area: {o:?}");
        }
        assert_eq!(menu_origin(MON, Rect { t: 48, ..MON }, (1800, 20), size), (1580, 60));
    }

    #[test]
    fn wheel_fits_on_screen() {
        let work = Rect { b: 1032, ..MON };
        assert_eq!(work.fit(1800, 900, 400, 400), (1520, 632));
        assert_eq!(work.fit(-50, -50, 400, 400), (0, 0));
    }
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Gdra";

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// Gdra is in the user's sign-in Run list (HKCU, no admin rights).
#[cfg(windows)]
pub fn autostart() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let mut len = 0u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut len) == 0 }
}

/// Adds or removes the Run entry: the current exe with `--minimized`.
#[cfg(windows)]
pub fn set_autostart(on: bool) {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let cmd = wide(&format!("\"{}\" --minimized", exe.display()));
            RegSetKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr(), REG_SZ, cmd.as_ptr().cast(), (cmd.len() * 2) as u32);
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr());
        }
    }
}
#[cfg(not(windows))]
pub fn autostart() -> bool { false }
#[cfg(not(windows))]
pub fn set_autostart(_: bool) {}

/// What the clipboard holds that can become a file (S18).
pub enum Clip { Image(image::RgbaImage), Text(String) }

/// Bitmap (CF_DIBV5 / CF_DIB) or Unicode text on the clipboard. Read only on the explicit shortcut.
#[cfg(windows)]
pub fn clipboard_content() -> Option<Clip> {
    use windows_sys::Win32::System::{DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard}, Memory::{GlobalLock, GlobalSize, GlobalUnlock}};
    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 { return None; }
        let read = |fmt: u32| -> Option<Vec<u8>> {
            let h = GetClipboardData(fmt);
            if h.is_null() { return None; }
            let p = GlobalLock(h) as *const u8;
            if p.is_null() { return None; }
            let bytes = std::slice::from_raw_parts(p, GlobalSize(h)).to_vec();
            GlobalUnlock(h);
            Some(bytes)
        };
        let out = read(CF_DIBV5).or_else(|| read(CF_DIB)).and_then(|b| dib_to_rgba(&b)).map(Clip::Image).or_else(|| {
            let b = read(CF_UNICODETEXT)?;
            let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            let s = String::from_utf16_lossy(&w);
            (!s.trim().is_empty()).then_some(Clip::Text(s))
        });
        CloseClipboard();
        out
    }
}
#[cfg(not(windows))]
pub fn clipboard_content() -> Option<Clip> { None }

/// Device-independent bitmap (header + pixels, as on the clipboard) to RGBA. 24- and 32-bit only; bounds-checked.
pub fn dib_to_rgba(b: &[u8]) -> Option<image::RgbaImage> {
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let header = u32_at(0)? as usize;
    let width = u32_at(4)? as i32;
    let height = u32_at(8)? as i32;
    let bits = u16::from_le_bytes([*b.get(14)?, *b.get(15)?]);
    let compression = u32_at(16)?;
    if width <= 0 || height == 0 || !(bits == 24 || bits == 32) || !(compression == 0 || compression == 3) { return None; }
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    if w > 30_000 || h > 30_000 { return None; }
    // BI_BITFIELDS with the 40-byte header puts three masks after it; bigger headers hold them inside.
    let start = header + if compression == 3 && header == 40 { 12 } else { 0 };
    let stride = (w * bits as usize / 8).div_ceil(4) * 4;
    let px = b.get(start..start.checked_add(stride.checked_mul(h)?)?)?;
    let bpp = bits as usize / 8;
    let mut img = image::RgbaImage::new(w as u32, h as u32);
    let mut any_alpha = false;
    for y in 0..h {
        let row = &px[y * stride..];
        let ty = if height > 0 { h - 1 - y } else { y }; // positive height = bottom-up
        for x in 0..w {
            let p = &row[x * bpp..x * bpp + bpp];
            let a = if bpp == 4 { p[3] } else { 255 };
            any_alpha |= bpp == 4 && a != 0;
            img.put_pixel(x as u32, ty as u32, image::Rgba([p[2], p[1], p[0], a]));
        }
    }
    // Many apps leave the alpha byte at 0 for opaque 32-bit bitmaps.
    if bpp == 4 && !any_alpha { for p in img.pixels_mut() { p.0[3] = 255; } }
    Some(img)
}

#[cfg(test)]
mod clip_tests {
    #[test]
    fn dib_bottom_up_24bit() {
        // 2×2, 24-bit, bottom-up: rows padded to 8 bytes. Bottom row first: blue, green; top row: red, white.
        let mut b = vec![0u8; 40];
        b[0] = 40; b[4] = 2; b[8] = 2; b[12] = 1; b[14] = 24;
        b.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
        b.extend_from_slice(&[0, 0, 255, 255, 255, 255, 0, 0]);
        let img = super::dib_to_rgba(&b).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [255, 255, 255, 255]);
        assert_eq!(img.get_pixel(0, 1).0, [0, 0, 255, 255]);
        assert_eq!(img.get_pixel(1, 1).0, [0, 255, 0, 255]);
        for cut in 0..b.len() { assert!(super::dib_to_rgba(&b[..cut]).is_none()); }
    }
}

/// Turns the Windows 11 Acrylic backdrop (DWMSBT_TRANSIENTWINDOW) of the main window on or off. DWM blurs what is
/// behind the window itself, so the app keeps no copy of the screen. False when Windows refuses (Windows 10,
/// Windows 11 before 22H2).
#[cfg(windows)]
pub fn set_backdrop(frame: &eframe::Frame, on: bool, dark: bool) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
    let Ok(h) = frame.window_handle() else { return false };
    let RawWindowHandle::Win32(w) = h.as_raw() else { return false };
    let hwnd = w.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    let dark = dark as i32;
    let kind = if on { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE };
    unsafe {
        // Dark mode tints the Acrylic dark; without it the blur is light under a dark UI.
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&dark as *const i32).cast(), 4);
        DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, (&kind as *const i32).cast(), 4) == 0
    }
}
#[cfg(not(windows))]
pub fn set_backdrop(_: &eframe::Frame, _: bool, _: bool) -> bool { false }

/// Hands pages the app touched once (driver start-up, font parsing, decoded images) back to Windows. They come back
/// on demand, so this only lowers the "Memory" figure in Task Manager; called after start-up, on hide and after work.
#[cfg(windows)]
pub fn trim_memory() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}
#[cfg(not(windows))]
pub fn trim_memory() {}

/// Maximize button of the drawn title bar, in client pixels (left, top, right, bottom); set by the title bar every frame.
pub static MAX_BUTTON: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];
/// True while the pointer rests on that button. Windows owns the mouse there (see `snap_layouts`), so egui sees no hover.
pub static MAX_HOVER: AtomicBool = AtomicBool::new(false);

/// Windows 11 Snap Layouts on the drawn maximize button: the main window answers `HTMAXBUTTON` for that rect, so
/// hovering it shows the snap flyout like a native caption. Clicks there come as non-client messages; this toggles
/// maximize itself. Installed once; harmless on Windows 10 (no flyout, the button just works).
#[cfg(windows)]
pub fn snap_layouts(frame: &eframe::Frame, ctx: &eframe::egui::Context) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWLP_WNDPROC};
    static INSTALLED: OnceLock<()> = OnceLock::new();
    if INSTALLED.get().is_some() { return; }
    let Ok(h) = frame.window_handle() else { return };
    let RawWindowHandle::Win32(w) = h.as_raw() else { return };
    let hwnd = w.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    let _ = snap::CTX.set(ctx.clone());
    // Store the original first: the new procedure may get a message the moment it is installed.
    let old = unsafe { GetWindowLongPtrW(hwnd, GWLP_WNDPROC) };
    if old == 0 { return; }
    snap::ORIGINAL.store(old, Ordering::Relaxed);
    if unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, snap::proc as *const () as usize as isize) } != 0 { let _ = INSTALLED.set(()); }
}
#[cfg(not(windows))]
pub fn snap_layouts(_: &eframe::Frame, _: &eframe::egui::Context) {}

#[cfg(windows)]
mod snap {
    use super::*;
    use std::sync::atomic::AtomicIsize;
    use windows_sys::Win32::{Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM}, Graphics::Gdi::ScreenToClient,
        UI::{Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT},
            WindowsAndMessaging::*}};
    pub static ORIGINAL: AtomicIsize = AtomicIsize::new(0);
    pub static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();

    fn hover(on: bool) {
        if MAX_HOVER.swap(on, Ordering::Relaxed) != on && let Some(c) = CTX.get() { c.request_repaint(); }
    }

    pub unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let on_button = wp == HTMAXBUTTON as usize;
        match msg {
            WM_NCHITTEST => {
                // Screen point in lParam, as signed 16-bit halves (negative on monitors left of or above the main one).
                let mut p = POINT { x: (lp & 0xFFFF) as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 };
                unsafe { ScreenToClient(h, &mut p) };
                let r: [i32; 4] = std::array::from_fn(|i| MAX_BUTTON[i].load(Ordering::Relaxed));
                if r[2] > r[0] && p.x >= r[0] && p.x < r[2] && p.y >= r[1] && p.y < r[3] { return HTMAXBUTTON as LRESULT; }
            }
            WM_NCMOUSEMOVE => {
                hover(on_button);
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
                unsafe { TrackMouseEvent(&mut t) };
            }
            WM_NCMOUSELEAVE | WM_MOUSEMOVE => hover(false),
            // The default handler would draw a classic caption button over the content: take the clicks here.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_button => return 0,
            WM_NCLBUTTONUP if on_button => {
                unsafe { ShowWindow(h, if IsZoomed(h) != 0 { SW_RESTORE } else { SW_MAXIMIZE }) };
                hover(false);
                return 0;
            }
            _ => {}
        }
        let original: WNDPROC = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
        unsafe { CallWindowProcW(original, h, msg, wp, lp) }
    }
}

/// Month (1–12) on the PC's clock, in its own time zone.
#[cfg(windows)]
pub fn local_month() -> Option<u32> {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    (1..=12).contains(&t.wMonth).then_some(t.wMonth as u32)
}
#[cfg(not(windows))]
pub fn local_month() -> Option<u32> { None }

/// True when the Windows region (Settings › Time & language › Region) lies south of the equator, where the
/// seasons are the other way round.
#[cfg(windows)]
pub fn southern_hemisphere() -> bool {
    static SOUTH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); // asked once: the wheel repaints every frame
    *SOUTH.get_or_init(|| {
        use windows_sys::Win32::Globalization::{GetGeoInfoW, GetUserGeoID, GEOCLASS_NATION, GEO_LATITUDE};
        let mut buf = [0u16; 32];
        let n = unsafe { GetGeoInfoW(GetUserGeoID(GEOCLASS_NATION), GEO_LATITUDE, buf.as_mut_ptr(), buf.len() as i32, 0) };
        if n <= 1 { return false; }
        String::from_utf16_lossy(&buf[..n as usize - 1]).trim().parse::<f32>().is_ok_and(|lat| lat < 0.0)
    })
}
#[cfg(not(windows))]
pub fn southern_hemisphere() -> bool { false }
