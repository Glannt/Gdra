//! Windows adapter (SPEC §10.5): the only place with Win32 types. Signals go to the UI over a channel.
//!
//! Drag detection (FZ-01) without touching other processes: a low-level mouse hook runs in *our* process and
//! only notes "left button went down on Explorer/Desktop". A sampler thread then reads Shift/Escape state
//! while that button stays down (active-session-only sampling, SPEC R-02). Nothing is polled when idle.
use std::{path::PathBuf, sync::{atomic::{AtomicBool, AtomicI32, Ordering}, mpsc::Sender, Arc, Mutex, OnceLock}, time::Duration};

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
}

pub type Notify = Arc<dyn Fn() + Send + Sync>;

struct Shared { tx: Mutex<Sender<Signal>>, notify: Notify, paused: Arc<AtomicBool>, armed: AtomicBool, down: (AtomicI32, AtomicI32) }
static SHARED: OnceLock<Shared> = OnceLock::new();
/// True while a wheel is on screen; the sampler keeps watching Escape/Shift until it closes.
pub static WHEEL_OPEN: AtomicBool = AtomicBool::new(false);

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
        System::{DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard}, LibraryLoader::GetModuleHandleW, Ole::CF_HDROP, Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE}},
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_ESCAPE, VK_LBUTTON, VK_SHIFT, VK_SPACE},
            Shell::{DragQueryFileW, HDROP},
            WindowsAndMessaging::*,
        },
    };

    const HOTKEY_ID: i32 = 1;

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
            // Ctrl+Alt+Space: click-mode wheel with the files copied in Explorer (Ctrl+C).
            let hotkey = RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_SPACE as u32);
            if hotkey == 0 { log("Ctrl+Alt+Space is taken by another app"); }
            let _tray = tray(); // must live on a thread with a message loop
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_HOTKEY && msg.wParam as i32 == HOTKEY_ID && !paused_now() {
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
        }).expect("input thread");
    }

    fn paused_now() -> bool { SHARED.get().is_some_and(|s| s.paused.load(Ordering::Relaxed)) }
    fn log(s: &str) { eprintln!("gdra: {s}"); }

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
            let (mut shift, mut opened, mut moved) = (down(VK_SHIFT), !drag, false);
            loop {
                std::thread::sleep(Duration::from_millis(15));
                if drag && !down(VK_LBUTTON) { break; }
                if !drag && !WHEEL_OPEN.load(Ordering::Relaxed) { break; }
                let (x, y) = cursor();
                // A drag starts after the pointer moves a few pixels with the button held (SM_CXDRAG is 4 by default).
                moved |= (x - dx).abs() > 4 || (y - dy).abs() > 4;
                let now = down(VK_SHIFT);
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
        let w = r.right - r.left;
        let (x, y) = (cx - w / 2, cy - (r.bottom - r.top) / 2);
        if (r.left, r.top) != (x, y) {
            unsafe { SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        }
        Some(w as f32 / size_points)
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

    fn tray() -> Option<tray_icon::TrayIcon> {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        let open = MenuItem::new("Open Gdra", true, None);
        let pause = MenuItem::new("Pause / resume wheel", true, None);
        let exit = MenuItem::new("Exit", true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &pause, &PredefinedMenuItem::separator(), &exit]).ok()?;
        let ids = (open.id().clone(), pause.id().clone(), exit.id().clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            if e.id == ids.0 { send(Signal::ShowWorkspace) } else if e.id == ids.1 { send(Signal::TogglePause) } else if e.id == ids.2 { send(Signal::Exit) }
        }));
        tray_icon::TrayIconEvent::set_event_handler(Some(|e: tray_icon::TrayIconEvent| {
            if matches!(e, tray_icon::TrayIconEvent::DoubleClick { .. }) { send(Signal::ShowWorkspace) }
        }));
        tray_icon::TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("Gdra").with_icon(icon()?).build().ok()
    }

    /// A neutral ring (works on light and dark taskbars), drawn here so no artwork ships.
    fn icon() -> Option<tray_icon::Icon> {
        let n = 32u32;
        let rgba = (0..n * n).flat_map(|i| {
            let (x, y) = ((i % n) as f32 - 15.5, (i / n) as f32 - 15.5);
            let d = (x * x + y * y).sqrt();
            if d < 15.0 && d > 8.0 || d < 4.0 { [235, 235, 235, 255] } else { [0, 0, 0, 0] }
        }).collect();
        tray_icon::Icon::from_rgba(rgba, n, n).ok()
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
}
#[cfg(not(windows))]
pub use other::*;

/// Paths selected in the foreground Explorer window or on the desktop (documented Shell automation:
/// IShellWindows → IShellBrowser → IFolderView). None when the foreground is not Explorer.
#[cfg(windows)]
fn explorer_selection() -> Option<Vec<PathBuf>> {
    use windows::{core::Interface, Win32::{Foundation::HWND, System::{Com::*, Variant::VARIANT}, UI::Shell::*}};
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
        let _ = HWND::default();
        from(desk)
    }
}
#[cfg(not(windows))]
#[allow(dead_code)]
fn explorer_selection() -> Option<Vec<PathBuf>> { None }

/// Windows "Show animations in Windows" (Accessibility › Visual effects). Default for the app's reduced motion.
#[cfg(windows)]
pub fn system_animations() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
    on != 0
}
#[cfg(not(windows))]
pub fn system_animations() -> bool { true }
