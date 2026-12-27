//! The resident and its main window as a user and a screen reader meet them: the real `gdra.exe`, driven through window
//! messages and UI Automation. Every test runs itself again on a desktop that is not on any screen, so nothing shows
//! and nothing takes the focus of whoever works on this PC.
use image_converter::{domain::menu::{Key, TRIAL}, win::verb};
use std::{os::windows::{io::AsRawHandle, process::CommandExt}, path::{Path, PathBuf}, process::{Child, Command}, time::{Duration, Instant}};
use windows::{Win32::{Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::Gdi::{ScreenToClient, UpdateWindow},
    System::{Com::{CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CLSIDFromString, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize}, Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next}, ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, GetThreadDesktop, GetUserObjectInformationW, UOI_NAME},
        Threading::{CREATE_NO_WINDOW, CreateProcessW, GetCurrentThreadId, GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, STARTUPINFOW, TerminateProcess, WaitForSingleObject}},
    UI::{Accessibility::*, HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext}, Input::KeyboardAndMouse::{VK_DOWN, VK_RETURN, VK_UP}, Shell::{BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFOEX, Common::ITEMIDLIST, IContextMenu, IContextMenu3, IExecuteCommand, IInitializeCommand, IObjectWithSelection, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHParseDisplayName}, WindowsAndMessaging::*}}, core::{HSTRING, Interface, PCSTR, PCWSTR, PWSTR, w}};

const DESKTOP: &str = "GdraTests";

fn desktop() -> String {
    let mut name = [0_u16; 256];
    // SAFETY: the buffer is as long as said.
    unsafe {
        let d = GetThreadDesktop(GetCurrentThreadId()).unwrap();
        GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(name.as_mut_ptr().cast()), 512, None).unwrap();
    }
    String::from_utf16_lossy(&name).trim_end_matches('\0').into()
}

/// True on the invisible desktop. Elsewhere it runs this test there and passes its result on.
fn hidden(test: &str) -> bool {
    if desktop().starts_with(DESKTOP) {
        // Real pixels, whatever the scale of the monitor is.
        unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
        return true;
    }
    let name = HSTRING::from(format!("{DESKTOP}-{test}"));
    // SAFETY: `name` and `command` outlive the calls; all handles are closed.
    unsafe {
        let d = CreateDesktopW(&name, None, None, DESKTOP_CONTROL_FLAGS(0), 0x1000_0000, None).unwrap(); // GENERIC_ALL
        let mut command: Vec<u16> = format!("\"{}\" {test} --exact --nocapture --include-ignored", std::env::current_exe().unwrap().display()).encode_utf16().chain([0]).collect();
        let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(name.as_ptr() as _), ..Default::default() };
        let mut p = PROCESS_INFORMATION::default();
        CreateProcessW(None, Some(PWSTR(command.as_mut_ptr())), None, None, false, PROCESS_CREATION_FLAGS(0), None, None, &start, &mut p).unwrap();
        let ended = WaitForSingleObject(p.hProcess, 180_000).0 == 0;
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        for h in [p.hProcess, p.hThread] { let _ = CloseHandle(h); }
        let _ = CloseDesktop(d);
        assert!(ended && code == 0, "{test} on its desktop: ended {ended}, exit code {code}");
    }
    false
}

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t = Instant::now();
    loop {
        if let Some(v) = f() { return v; }
        assert!(t.elapsed() < Duration::from_secs(15), "waited for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn find(class: PCWSTR) -> Option<HWND> { unsafe { FindWindowW(class, None).ok() } }
fn post(w: HWND, m: u32, wp: usize, lp: isize) { unsafe { PostMessageW(Some(w), m, WPARAM(wp), LPARAM(lp)).unwrap() } }
fn rect(w: HWND) -> RECT { let mut r = RECT::default(); unsafe { GetWindowRect(w, &mut r).unwrap() }; r }

const WM_SHOW: u32 = WM_APP + 2;
const WM_TRAY: u32 = WM_APP + 3;

/// A running `gdra --isolated` with its data folder. Ended and deleted at the end.
struct Gdra { process: Child, dir: PathBuf }
impl Drop for Gdra {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        if std::thread::panicking() { eprintln!("settings: {}", self.saved()); }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Gdra {
    fn start(test: &str, settings: &str, args: &[&str]) -> Self { Self::start_exe(Path::new(env!("CARGO_BIN_EXE_gdra")), test, settings, args) }
    fn start_exe(exe: &Path, test: &str, settings: &str, args: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!("gdra-window-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.txt"), format!("gdra-settings 1\nlang=en\ntheme_mode=dark\n{}{settings}", if settings.contains("onboarded") { "" } else { "onboarded=1\n" })).unwrap();
        Self { process: run(exe, &dir, args), dir }
    }
    /// Ends it as the end of the Windows session does, and starts it again with the same data.
    fn again(&mut self) {
        post(self.hidden(), WM_ENDSESSION, 1, 0);
        wait("the window to go", || find(w!("Gdra.Window")).is_none().then_some(()));
        self.process.kill().unwrap();
        self.process.wait().unwrap();
        self.process = run(Path::new(env!("CARGO_BIN_EXE_gdra")), &self.dir, &[]);
    }
    fn hidden(&self) -> HWND { wait("the resident", || find(w!("Gdra.Isolated"))) }
    fn window(&self) -> HWND { wait("the window", || find(w!("Gdra.Window")).filter(|w| unsafe { IsWindowVisible(*w) }.as_bool())) }
    fn close(&self) { post(self.window(), WM_CLOSE, 0, 0); wait("the window to close", || find(w!("Gdra.Window")).is_none().then_some(())); }
    fn saved(&self) -> String { std::fs::read_to_string(self.dir.join("settings.txt")).unwrap_or_default() }
    fn wait_saved(&self, line: &str) { wait(line, || self.saved().lines().any(|l| l == line).then_some(())); }
}

/// Never without `--isolated`, and never on the desktop of the user.
fn run(exe: &Path, dir: &Path, args: &[&str]) -> Child {
    assert!(desktop().starts_with(DESKTOP));
    Command::new(exe).arg("--isolated").arg("--data").arg(dir).args(args).creation_flags(CREATE_NO_WINDOW.0).spawn().unwrap()
}

// ---- UI Automation

struct Reader(IUIAutomation);

impl Reader {
    fn new() -> Self {
        // SAFETY: starts COM on this thread.
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); Self(CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap()) }
    }
    fn all(&self, w: HWND) -> Vec<IUIAutomationElement> {
        // SAFETY: plain calls of the client.
        unsafe {
            // A window that is just closing has none.
            let Ok(list) = self.0.ElementFromHandle(w).and_then(|e| e.FindAll(TreeScope_Descendants, &self.0.ControlViewCondition().unwrap())) else { return Vec::new() };
            (0..list.Length().unwrap()).map(|i| list.GetElement(i).unwrap()).collect()
        }
    }
    fn get(&self, w: HWND, kind: UIA_CONTROLTYPE_ID, name: &str) -> IUIAutomationElement {
        wait(name, || self.all(w).into_iter().find(|e| unsafe { e.CurrentControlType().ok() == Some(kind) && e.CurrentName().is_ok_and(|n| n == name) }))
    }
}

fn pattern<T: Interface>(e: &IUIAutomationElement, id: UIA_PATTERN_ID) -> T { unsafe { e.GetCurrentPatternAs(id).unwrap() } }
fn toggle(e: &IUIAutomationElement) -> IUIAutomationTogglePattern { pattern(e, UIA_TogglePatternId) }
fn names(r: &Reader, w: HWND, kind: UIA_CONTROLTYPE_ID) -> Vec<String> {
    r.all(w).iter().filter(|e| unsafe { e.CurrentControlType() }.ok() == Some(kind)).map(|e| unsafe { e.CurrentName() }.unwrap().to_string()).collect()
}

#[test]
fn a_screen_reader_reads_and_uses_the_main_window() {
    if !hidden("a_screen_reader_reads_and_uses_the_main_window") { return; }
    let g = Gdra::start("reader", "page=general\n", &[]);
    let (w, r) = (g.window(), Reader::new());
    assert_eq!(names(&r, w, UIA_TabItemControlTypeId), ["Images", "Audio", "Files and clipboard", "Image scan", "Wheel", "Explorer menu", "Activity", "General"]);
    let selected = |name| unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(w, UIA_TabItemControlTypeId, name), UIA_SelectionItemPatternId).CurrentIsSelected().unwrap().as_bool() };
    assert!(selected("General") && !selected("Images"));

    let notices = r.get(w, UIA_ButtonControlTypeId, "Notices");
    unsafe {
        assert_eq!(toggle(&notices).CurrentToggleState().unwrap(), ToggleState_On);
        toggle(&notices).Toggle().unwrap();
        g.wait_saved("notifications=0");
        assert_eq!(wait("off", || Some(toggle(&notices).CurrentToggleState().unwrap()).filter(|s| *s == ToggleState_Off)), ToggleState_Off);
        let theme = r.get(w, UIA_ComboBoxControlTypeId, "Theme");
        assert_eq!(pattern::<IUIAutomationValuePattern>(&theme, UIA_ValuePatternId).CurrentValue().unwrap(), "Dark");
        // The point UI Automation gives must be the place on screen.
        let (at, mut p) = (theme.CurrentBoundingRectangle().unwrap(), POINT::default());
        assert!(theme.GetClickablePoint(&mut p).unwrap().as_bool() && at.right - at.left > 100 && p.x > at.left && p.x < at.right, "{at:?} {p:?}");

        pattern::<IUIAutomationSelectionItemPattern>(&r.get(w, UIA_TabItemControlTypeId, "Files and clipboard"), UIA_SelectionItemPatternId).Select().unwrap();
        g.wait_saved("page=files");
    }
    let page = r.get(w, UIA_TextControlTypeId, "Files and clipboard");
    assert!(unsafe { page.CurrentIsEnabled() }.unwrap().as_bool() && selected("Files and clipboard"));
}

#[test]
fn an_isolated_run_without_a_folder_does_not_start() {
    if !hidden("an_isolated_run_without_a_folder_does_not_start") { return; }
    assert_eq!(Command::new(env!("CARGO_BIN_EXE_gdra")).arg("--isolated").status().unwrap().code(), Some(2));
}

#[test]
fn the_window_comes_back_where_it_was() {
    if !hidden("the_window_comes_back_where_it_was") { return; }
    let mut g = Gdra::start("place", "", &[]);
    let first = rect(g.window());
    let mut work = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut work).cast()), Default::default()).unwrap(); }
    assert!((first.left + first.right - work.left - work.right).abs() <= 1 && (first.top + first.bottom - work.top - work.bottom).abs() <= 1, "in the middle: {first:?} of {work:?}");

    let moved = RECT { left: work.left + 60, top: work.top + 40, right: work.left + 960, bottom: work.top + 640 };
    unsafe { SetWindowPos(g.window(), None, moved.left, moved.top, 900, 600, SWP_NOZORDER | SWP_NOACTIVATE).unwrap(); }
    g.close();
    assert!(g.process.try_wait().unwrap().is_none(), "Gdra stays in the tray");
    post(g.hidden(), WM_SHOW, 0, 0);
    assert_eq!(rect(g.window()), moved, "opened again");
    unsafe { let _ = ShowWindow(g.window(), SW_MAXIMIZE); }
    g.again();
    assert!(unsafe { IsZoomed(g.window()) }.as_bool(), "maximized after a restart");
    unsafe { let _ = ShowWindow(g.window(), SW_RESTORE); }
    assert_eq!(rect(g.window()), moved, "and the size below it is kept");
}

/// The files that v0.4.1 left behind; it had Gdra start in the tray, maximized, in Vietnamese.
#[test]
fn the_first_start_after_v041_takes_its_settings_and_history() {
    if !hidden("the_first_start_after_v041_takes_its_settings_and_history") { return; }
    let dir = std::env::temp_dir().join(format!("gdra-window-v041-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ron = include_str!("fixtures/app.ron");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let job = format!("{now}\t{}", include_str!("fixtures/jobs.tsv").split_once('\t').unwrap().1);
    std::fs::write(dir.join("app.ron"), ron).unwrap();
    std::fs::write(dir.join("jobs.tsv"), &job).unwrap();
    let mut g = Gdra { process: run(Path::new(env!("CARGO_BIN_EXE_gdra")), &dir, &[]), dir };
    g.hidden();
    g.wait_saved("theme_mode=dark");
    assert!(find(w!("Gdra.Window")).is_none(), "it starts in the tray");
    post(g.hidden(), WM_SHOW, 0, 0);
    let (w, r) = (g.window(), Reader::new());
    assert!(unsafe { IsZoomed(w) }.as_bool());
    open_page(&r, w, "Hoạt động");
    r.get(w, UIA_TextControlTypeId, "Ảnh xám");
    g.wait_saved("page=activity");
    g.again();
    g.hidden();
    for line in ["lang=vi", "convert_format=avif", "hotkeys=6:71;3:86;0:0;1:80", "trigger=17", "page=activity"] { g.wait_saved(line); }
    assert_eq!(std::fs::read_to_string(g.dir.join("app.ron")).unwrap(), ron);
    assert_eq!(std::fs::read_to_string(g.dir.join("jobs.tsv")).unwrap(), job);
}

/// Whoever checks a real window beside a working user relies on this.
#[test]
fn a_debug_window_opens_exactly_where_it_was_told() {
    if !hidden("a_debug_window_opens_exactly_where_it_was_told") { return; }
    for args in [&["--at", "70,50"][..], &["--at", "70,50", "--gallery"]] {
        let g = Gdra::start("at", "", args);
        let r = rect(g.window());
        assert_eq!((r.left, r.top), (70, 50), "{args:?}");
        assert!(unsafe { GetWindowLongW(g.window(), GWL_EXSTYLE) } as u32 & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 == (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0, "never takes the focus, and FancyZones leaves it alone");
    }
}

#[test]
fn choices_come_from_a_native_menu() {
    if !hidden("choices_come_from_a_native_menu") { return; }
    let g = Gdra::start("menu", "page=general\n", &[]);
    let (w, r) = (g.window(), Reader::new());
    let open = |name: &str| unsafe {
        pattern::<IUIAutomationExpandCollapsePattern>(&r.get(w, UIA_ComboBoxControlTypeId, name), UIA_ExpandCollapsePatternId).Expand().unwrap();
        wait("the menu", || find(w!("#32768")).filter(|m| IsWindowVisible(*m).as_bool()));
    };
    open("Theme");
    for k in [VK_DOWN, VK_DOWN, VK_RETURN] { post(w, WM_KEYDOWN, k.0 as usize, 0); }
    g.wait_saved("theme_mode=light");
    open("Language");
    for k in [VK_UP, VK_RETURN] { post(w, WM_KEYDOWN, k.0 as usize, 0); }
    g.wait_saved("lang=vi");
    r.get(w, UIA_TabItemControlTypeId, "Cài đặt chung");
}

#[test]
fn the_tray_menu_pauses_the_wheel_and_exits() {
    if !hidden("the_tray_menu_pauses_the_wheel_and_exits") { return; }
    let mut g = Gdra::start("tray", "", &["--minimized"]);
    let hidden = g.hidden();
    let choose = |steps_up: usize| {
        post(hidden, WM_TRAY, 0, WM_CONTEXTMENU as isize);
        wait("the menu", || find(w!("#32768")).filter(|m| unsafe { IsWindowVisible(*m) }.as_bool()));
        for _ in 0..steps_up { post(hidden, WM_KEYDOWN, VK_UP.0 as usize, 0); }
        post(hidden, WM_KEYDOWN, VK_RETURN.0 as usize, 0);
        wait("the menu to go", || find(w!("#32768")).is_none_or(|m| !unsafe { IsWindowVisible(m) }.as_bool()).then_some(()));
    };
    assert!(find(w!("Gdra.Window")).is_none(), "started in the tray");
    choose(2);
    g.wait_saved("module.wheel=0");
    choose(1);
    let code = wait("the end", || g.process.try_wait().unwrap());
    assert!(code.success(), "{code}");
}

#[test]
fn text_is_typed_into_a_native_box() {
    if !hidden("text_is_typed_into_a_native_box") { return; }
    let g = Gdra::start("edit", "", &["--gallery"]);
    let (w, r) = (g.window(), Reader::new());
    let value = |v: &str| { wait(v, || {
        let e = r.get(w, UIA_EditControlTypeId, "Live");
        (unsafe { pattern::<IUIAutomationValuePattern>(&e, UIA_ValuePatternId).CurrentValue() }.unwrap() == v).then_some(())
    }); };
    let open = || {
        let at = unsafe { r.get(w, UIA_EditControlTypeId, "Live").CurrentBoundingRectangle() }.unwrap();
        let mut p = POINT { x: at.left + 20, y: at.top + 10 };
        unsafe { let _ = ScreenToClient(w, &mut p); }
        let at = (p.y << 16 | p.x) as isize;
        post(w, WM_LBUTTONDOWN, 0, at);
        post(w, WM_LBUTTONUP, 0, at);
        wait("the text box", || unsafe { FindWindowExW(Some(w), None, w!("EDIT"), None) }.ok())
    };
    let gone = || wait("the box to go", || unsafe { FindWindowExW(Some(w), None, w!("EDIT"), None) }.is_err().then_some(()));
    for c in "ẤB".encode_utf16() { post(open_once(&open), WM_CHAR, c as usize, 0); }
    post(open_once(&open), WM_KEYDOWN, VK_RETURN.0 as usize, 0);
    gone();
    value("ẤB");
    // A click beside it keeps the text, too.
    post(open(), WM_CHAR, 'C' as usize, 0);
    post(w, WM_LBUTTONDOWN, 0, 5 << 16 | 5);
    post(w, WM_LBUTTONUP, 0, 5 << 16 | 5);
    gone();
    value("C");
}

/// The box that is open, or a new one.
fn open_once(open: &dyn Fn() -> HWND) -> HWND {
    find(w!("Gdra.Window")).and_then(|w| unsafe { FindWindowExW(Some(w), None, w!("EDIT"), None) }.ok()).unwrap_or_else(open)
}

// ---- wheel, notices, dialogs. The hooks are never there in an isolated run; tests post what they would say.

const WM_INPUT: u32 = WM_APP + 4;
const SHORTCUT: usize = 0;
const RECORDED: usize = 1;
const DRAG_OPENS: usize = 2;
const NEXT_RING: usize = 3;
const CANCEL: usize = 4;
const DRAG_ENDED: usize = 5;

/// A visible window beside `w`, whichever of the two is on top.
fn other(w: HWND) -> Option<HWND> {
    let first = unsafe { FindWindowExW(None, None, w!("Gdra.Window"), None) }.ok();
    std::iter::successors(first, |w| unsafe { FindWindowExW(None, Some(*w), w!("Gdra.Window"), None) }.ok()).find(|o| *o != w && unsafe { IsWindowVisible(*o) }.as_bool())
}
fn wheel() -> HWND { wait("the wheel", || find(w!("Gdra.Wheel")).filter(|w| unsafe { IsWindowVisible(*w) }.as_bool())) }
fn no_wheel() { wait("the wheel to go", || find(w!("Gdra.Wheel")).is_none().then_some(())); }
/// Clicks at this place of the 400 x 400 wheel.
fn click(w: HWND, x: i32, y: i32) {
    let r = rect(w);
    let at = |v: i32| (v * (r.right - r.left) / 400) as isize;
    post(w, WM_LBUTTONUP, 0, at(y) << 16 | at(x));
}
fn press(r: &Reader, w: HWND, name: &str) { unsafe { pattern::<IUIAutomationInvokePattern>(&r.get(w, UIA_ButtonControlTypeId, name), UIA_InvokePatternId).Invoke().unwrap() } }
fn picture(g: &Gdra, name: &str) -> PathBuf {
    let p = g.dir.join(name);
    image::RgbImage::from_pixel(32, 24, image::Rgb([200, 40, 40])).save(&p).unwrap();
    p
}

#[test]
fn a_click_on_the_wheel_converts_and_the_notice_takes_it_back() {
    if !hidden("a_click_on_the_wheel_converts_and_the_notice_takes_it_back") { return; }
    let pick = std::env::temp_dir().join(format!("gdra-window-click-{}", std::process::id())).join("a.png");
    let g = Gdra::start("click", "wheel_season=0\n", &["--minimized", "--pick", pick.to_str().unwrap()]);
    let (made, r) = (picture(&g, "a.png").with_extension("jpg"), Reader::new());
    post(g.hidden(), WM_INPUT, SHORTCUT, 0);
    let w = wheel();
    let style = unsafe { GetWindowLongW(w, GWL_EXSTYLE) } as u32;
    assert_eq!(style & (WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST).0, (WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST).0);
    click(w, 200, 80);
    no_wheel();
    let notice = g.window();
    r.get(notice, UIA_TextControlTypeId, "Converted 1 image to JPG");
    assert!(made.exists() && unsafe { GetWindowLongW(notice, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE.0 != 0);
    let (at, mut work) = (rect(notice), RECT::default());
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut work).cast()), Default::default()).unwrap(); }
    assert!(work.right - at.right == work.bottom - at.bottom && (12..=36).contains(&(work.right - at.right)), "{at:?} in {work:?}");
    press(&r, notice, "Undo");
    wait("the undo", || (!made.exists()).then_some(()));
    r.get(g.window(), UIA_TextControlTypeId, "Undone");
    press(&r, g.window(), "Close");
    wait("the notice to go", || find(w!("Gdra.Window")).is_none().then_some(()));
}

#[test]
fn the_wheel_goes_away_by_itself_and_when_told() {
    if !hidden("the_wheel_goes_away_by_itself_and_when_told") { return; }
    let g = Gdra::start("goes", "", &["--minimized"]);
    let hidden = g.hidden();
    let open = || { post(hidden, WM_INPUT, DRAG_OPENS, 300 << 32 | 300); wheel() };
    open();
    post(hidden, WM_INPUT, NEXT_RING, 0);
    let t = Instant::now();
    post(hidden, WM_INPUT, DRAG_ENDED, 0);
    no_wheel();
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    open();
    post(hidden, WM_INPUT, CANCEL, 0);
    no_wheel();
    // Nothing is selected: the wheel says so, and a click beside the hub closes it.
    post(hidden, WM_INPUT, SHORTCUT, 0);
    click(wheel(), 200, 80);
    no_wheel();
    for bad in [(6, 0), (0, 9), (1, -1)] { post(hidden, WM_INPUT, bad.0, bad.1); }
    post(hidden, WM_INPUT, SHORTCUT, 2);
    g.wait_saved("module.wheel=0");
    Reader::new().get(g.window(), UIA_TextControlTypeId, "Wheel paused");
    post(hidden, WM_INPUT, DRAG_OPENS, 300 << 32 | 300);
    std::thread::sleep(Duration::from_millis(200));
    assert!(find(w!("Gdra.Wheel")).is_none(), "paused");
}

#[test]
fn a_shortcut_is_recorded_and_saved() {
    if !hidden("a_shortcut_is_recorded_and_saved") { return; }
    let g = Gdra::start("record", "page=files\n", &[]);
    let (main, r) = (g.window(), Reader::new());
    let edit = || { press(&r, main, "Edit shortcut"); wait("the dialog", || other(main)) };
    let enabled = || unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(main) }.as_bool();
    let dialog = edit();
    assert!(!enabled());
    // Those of the wheel are taken.
    post(g.hidden(), WM_INPUT, RECORDED, 0x20 << 32 | 3);
    r.get(dialog, UIA_TextControlTypeId, "Already used for: For selected files");
    assert!(!unsafe { r.get(dialog, UIA_ButtonControlTypeId, "Save").CurrentIsEnabled() }.unwrap().as_bool());
    post(g.hidden(), WM_INPUT, RECORDED, 0x45 << 32 | 8);
    r.get(dialog, UIA_TextControlTypeId, "Win");
    press(&r, dialog, "Save");
    g.wait_saved("hotkeys=3:32;8:69;0:0;0:0");
    wait("the main window", || enabled().then_some(()));
    post(edit(), WM_KEYDOWN, 0x1B, 0);
    wait("Esc", || enabled().then_some(()));
}

/// The middle of an element inside of `w`, for a posted mouse message.
fn middle(w: HWND, e: &IUIAutomationElement) -> (i32, i32) {
    let r = unsafe { e.CurrentBoundingRectangle() }.unwrap();
    let mut p = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    unsafe { let _ = ScreenToClient(w, &mut p); }
    (p.x, p.y)
}
fn at(p: (i32, i32)) -> isize { (p.1 << 16 | p.0) as isize }

#[test]
fn the_wheel_page_sets_the_key_and_the_actions() {
    if !hidden("the_wheel_page_sets_the_key_and_the_actions") { return; }
    let g = Gdra::start("wheel-page", "page=wheel\n", &[]);
    let (w, r) = (g.window(), Reader::new());
    press(&r, w, "Edit shortcut"); // the first one is the key for dragging
    let dialog = wait("the dialog", || other(w));
    r.get(dialog, UIA_TextControlTypeId, "Set the key");
    post(g.hidden(), WM_INPUT, RECORDED, 0x11 << 32);
    r.get(dialog, UIA_TextControlTypeId, "Ctrl");
    press(&r, dialog, "Save");
    g.wait_saved("trigger=17");
    r.get(w, UIA_TextControlTypeId, "Ctrl");

    let value = |name: &str, k: usize| { unsafe { r.get(w, UIA_SliderControlTypeId, name).SetFocus().unwrap(); } post(w, WM_KEYDOWN, k, 0); };
    value("Delay before a group opens", 0x27);
    g.wait_saved("dwell_ms=1050");

    unsafe { toggle(&r.get(w, UIA_CheckBoxControlTypeId, "JPG")).Toggle().unwrap(); }
    g.wait_saved("wheel_hidden=convert.image.jpg");
    // The row with the focus has the arrows; Tab goes from its check box to the first of them.
    unsafe { r.get(w, UIA_CheckBoxControlTypeId, "JPG").SetFocus().unwrap(); }
    for k in [0x09, 0x20] { post(w, WM_KEYDOWN, k, 0); }
    let first = |two: &str| { wait(two, || g.saved().lines().any(|l| l.starts_with(&format!("wheel_order={two}"))).then_some(())); };
    first("convert.image.jpg,convert.image.png,convert.image.webp,");
    assert_eq!(names(&r, w, UIA_CheckBoxControlTypeId)[..3], ["JPG", "PNG", "WebP"]);
    // The handle at the right end of JPG goes to the row of WebP. The focus on AVIF brings all of them into view.
    unsafe { r.get(w, UIA_CheckBoxControlTypeId, "AVIF").SetFocus().unwrap(); }
    std::thread::sleep(Duration::from_millis(300));
    let (from, to) = (r.get(w, UIA_CheckBoxControlTypeId, "JPG"), r.get(w, UIA_CheckBoxControlTypeId, "WebP"));
    let x = middle(w, &r.get(w, UIA_ButtonControlTypeId, "Reset")).0 + 19;
    let (from, to) = ((x, middle(w, &from).1), (x, middle(w, &to).1));
    for (m, p) in [(WM_LBUTTONDOWN, from), (WM_MOUSEMOVE, (x, from.1 + 20)), (WM_MOUSEMOVE, to), (WM_LBUTTONUP, to)] { post(w, m, 0, at(p)); }
    first("convert.image.png,convert.image.webp,convert.image.jpg,");
    press(&r, w, "Reset");
    wait("the reset", || g.saved().lines().all(|l| !l.contains("convert.image")).then_some(()));
    assert!(!unsafe { r.get(w, UIA_ButtonControlTypeId, "Reset").CurrentIsEnabled() }.unwrap().as_bool());
}

#[test]
fn a_failed_job_is_retried_and_the_history_cleared() {
    if !hidden("a_failed_job_is_retried_and_the_history_cleared") { return; }
    let pick = std::env::temp_dir().join(format!("gdra-window-activity-{}", std::process::id())).join("half.png");
    let g = Gdra::start("activity", "wheel_season=0\nnotifications=0\npage=activity\n", &["--pick", pick.to_str().unwrap()]);
    let (w, r) = (g.window(), Reader::new());
    r.get(w, UIA_TextControlTypeId, "No jobs yet");
    let whole = std::fs::read(picture(&g, "half.png")).unwrap();
    std::fs::write(&pick, &whole[..whole.len() / 2]).unwrap();
    post(g.hidden(), WM_INPUT, SHORTCUT, 0);
    click(wheel(), 200, 80);
    r.get(w, UIA_TextControlTypeId, "Convert to JPG");
    r.get(w, UIA_ButtonControlTypeId, "Retry 1 failed");
    std::fs::write(&pick, whole).unwrap();
    press(&r, w, "Retry 1 failed");
    r.get(w, UIA_ButtonControlTypeId, "Undo");
    assert!(pick.with_extension("jpg").exists());
    assert_eq!(names(&r, w, UIA_TextControlTypeId).iter().filter(|n| *n == "Convert to JPG").count(), 2);

    let clear = || { press(&r, w, "Clear history…"); wait("the question", || other(w)) };
    post(clear(), WM_KEYDOWN, 0x0D, 0);
    wait("the answer", || other(w).is_none().then_some(()));
    r.get(w, UIA_ButtonControlTypeId, "Undo"); // Enter was for Cancel
    press(&r, clear(), "Clear");
    r.get(w, UIA_TextControlTypeId, "No jobs yet");
    assert_eq!(std::fs::read(g.dir.join("jobs.tsv")).unwrap(), b"");
    assert!(pick.with_extension("jpg").exists(), "the files stay");
}

#[test]
fn a_long_job_shows_its_progress_and_the_exit_asks() {
    if !hidden("a_long_job_shows_its_progress_and_the_exit_asks") { return; }
    unsafe { std::env::set_var("GDRA_WORKER_TEST", "1") }; // this process runs one test
    let pick = std::env::temp_dir().join(format!("gdra-window-long-{}", std::process::id())).join("hang.png");
    let mut g = Gdra::start("long", "wheel_season=0\n", &["--minimized", "--pick", pick.to_str().unwrap()]);
    picture(&g, "hang.png");
    let (hidden, r) = (g.hidden(), Reader::new());
    post(hidden, WM_INPUT, SHORTCUT, 0);
    let t = Instant::now();
    click(wheel(), 200, 80);
    let notice = g.window();
    assert!(t.elapsed() > Duration::from_millis(900), "nothing pops up in the first second");
    r.get(notice, UIA_TextControlTypeId, "Convert to JPG, 0 of 1");
    r.get(notice, UIA_TextControlTypeId, "hang.png");
    let exit = || {
        post(hidden, WM_TRAY, 0, WM_CONTEXTMENU as isize);
        wait("the menu", || find(w!("#32768")).filter(|m| unsafe { IsWindowVisible(*m) }.as_bool()));
        for k in [VK_UP, VK_RETURN] { post(hidden, WM_KEYDOWN, k.0 as usize, 0); }
        wait("the question", || other(notice))
    };
    press(&r, exit(), "Keep running");
    wait("the answer", || other(notice).is_none().then_some(()));
    r.get(notice, UIA_TextControlTypeId, "Convert to JPG, 0 of 1");
    press(&r, exit(), "Stop and exit");
    assert!(wait("the end", || g.process.try_wait().unwrap()).success());
}

/// A picture that gets smaller with less quality.
fn photo(path: &Path, w: u32, h: u32) {
    let bit = |x: u32, y: u32| (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)).wrapping_mul(0x9E37_79B9) >> 28;
    image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 200 / w + bit(x, y)) as u8, (y * 200 / h + bit(y, x)) as u8, ((x + y) * 200 / (w + h)) as u8])).save(path).unwrap();
}
/// The first name of this kind that has `part` in it.
fn with_part(r: &Reader, w: HWND, kind: UIA_CONTROLTYPE_ID, part: &str) -> String { wait(part, || names(r, w, kind).into_iter().find(|n| n.contains(part))) }

#[test]
fn images_are_added_previewed_and_converted() {
    if !hidden("images_are_added_previewed_and_converted") { return; }
    let dir = std::env::temp_dir().join(format!("gdra-window-images-{}", std::process::id()));
    let more = dir.join("more");
    std::fs::create_dir_all(more.join("deep")).unwrap();
    for (p, w) in [(dir.join("a.jpg"), 640), (more.join("b.jpg"), 320), (more.join("deep").join("c.jpg"), 320), (dir.join("d.jpg"), 320)] { photo(&p, w, 240); }
    std::fs::write(dir.join("notes.txt"), "no image").unwrap();
    let text = |n: &str| dir.join(n).to_str().unwrap().to_string();
    let g = Gdra::start("images", "keep_format=0\nconvert_format=webp\nquality=80\n", &[&text("a.jpg"), "--pick", &text("more"), "--pick", &text("notes.txt"), "--pick", &text("a.jpg")]);
    let (w, r) = (g.window(), Reader::new());

    // Command line, a folder with its subfolder, and what cannot be added.
    r.get(w, UIA_TextControlTypeId, "1 image");
    press(&r, w, "Add folder");
    r.get(w, UIA_TextControlTypeId, "3 images");
    let bar = with_part(&r, w, UIA_TextControlTypeId, "skipped");
    assert!(bar.contains("1 file was skipped: not images.") && bar.contains("1 already in the list."), "{bar}");

    // The first image is selected by a key; its preview comes from a worker.
    unsafe { r.get(w, UIA_ListControlTypeId, "Images to convert").SetFocus().unwrap(); }
    post(w, WM_KEYDOWN, 0x24, 0); // Home
    with_part(&r, w, UIA_TextControlTypeId, "640 × 240");
    r.get(w, UIA_SliderControlTypeId, "Compare");
    let first = with_part(&r, w, UIA_TextControlTypeId, "About ");
    let quality = r.get(w, UIA_SliderControlTypeId, "Quality");
    unsafe { quality.SetFocus().unwrap(); }
    for _ in 0..30 { post(w, WM_KEYDOWN, 0x25, 0); }
    g.wait_saved("quality=50");
    wait("another estimate", || names(&r, w, UIA_TextControlTypeId).into_iter().find(|n| n.starts_with("About ") && *n != first));

    // A preset: the box is open, Enter saves.
    press(&r, w, "Save current settings…");
    let dialog = wait("the dialog", || other(w));
    let edit = wait("the text box", || unsafe { FindWindowExW(Some(dialog), None, w!("EDIT"), None) }.ok());
    for c in "Mine".encode_utf16() { post(edit, WM_CHAR, c as usize, 0); }
    post(edit, WM_KEYDOWN, VK_RETURN.0 as usize, 0);
    wait("the dialog to go", || other(w).is_none().then_some(()));
    wait("the preset", || g.saved().contains("Mine").then_some(()));
    press(&r, w, "Delete this preset");
    wait("no preset", || (!g.saved().contains("Mine")).then_some(()));

    press(&r, w, "Convert 3 images");
    with_part(&r, w, UIA_TextControlTypeId, "3 images done");
    r.get(w, UIA_ButtonControlTypeId, "Open output folder");
    for p in [dir.join("converted/a.webp"), more.join("converted/b.webp"), more.join("deep/converted/c.webp")] { assert!(p.exists(), "{}", p.display()); }
    with_part(&r, w, UIA_ListItemControlTypeId, "smaller");

    // Another Gdra sends a file; anything else is not taken.
    let list: Vec<u16> = dir.join("d.jpg").to_str().unwrap().encode_utf16().chain([0]).collect();
    let send = |kind: usize| {
        let data = windows::Win32::System::DataExchange::COPYDATASTRUCT { dwData: kind, cbData: size_of_val(&list[..]) as u32, lpData: list.as_ptr() as _ };
        unsafe { SendMessageW(g.hidden(), WM_COPYDATA, None, Some(LPARAM((&raw const data) as isize))).0 }
    };
    assert_eq!((send(7), send(0x4764_7261)), (0, 1));
    r.get(w, UIA_TextControlTypeId, "4 images");
    let row = with_part(&r, w, UIA_ListItemControlTypeId, "d.jpg");
    assert!(row.contains("Waiting"), "{row}");

    unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(w, UIA_TabItemControlTypeId, "Activity"), UIA_SelectionItemPatternId).Select().unwrap(); }
    with_part(&r, w, UIA_TextControlTypeId, "WebP");
    unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(w, UIA_TabItemControlTypeId, "Images"), UIA_SelectionItemPatternId).Select().unwrap(); }
    press(&r, w, "Clear");
    r.get(w, UIA_TextControlTypeId, "No images yet");
    assert!(dir.join("a.jpg").exists(), "clearing forgets the list, not the files");
}

#[test]
fn converting_images_is_canceled() {
    if !hidden("converting_images_is_canceled") { return; }
    unsafe { std::env::set_var("GDRA_WORKER_TEST", "1") }; // this process runs one test
    let dir = std::env::temp_dir().join(format!("gdra-window-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    photo(&dir.join("hang.png"), 64, 48);
    photo(&dir.join("hang.2.png"), 64, 48);
    let text = |n: &str| dir.join(n).to_str().unwrap().to_string();
    let g = Gdra::start("cancel", "auto_scan=0\nkeep_format=0\nconvert_format=jpg\nnotifications=0\n", &[&text("hang.png"), &text("hang.2.png")]);
    let (w, r) = (g.window(), Reader::new());
    press(&r, w, "Convert 2 images");
    r.get(w, UIA_TextControlTypeId, "Converting 0 of 2");
    with_part(&r, w, UIA_ListItemControlTypeId, "Processing…");
    assert!(!unsafe { r.get(w, UIA_ButtonControlTypeId, "Clear").CurrentIsEnabled() }.unwrap().as_bool());
    press(&r, w, "Cancel");
    r.get(w, UIA_ButtonControlTypeId, "Convert 2 images");
    let rows = names(&r, w, UIA_ListItemControlTypeId);
    assert!(rows.len() == 2 && rows.iter().all(|n| n.contains("Skipped")), "{rows:?}");
    assert!(!dir.join("converted/hang.2.jpg").exists());
}

/// Harmless: the marker of a ZIP behind an image, as a polyglot has it.
fn polyglot(p: &Path) {
    photo(p, 32, 24);
    let mut bytes = std::fs::read(p).unwrap();
    bytes.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x05\0\0\0a.txtPIXELFORGE-TEST");
    std::fs::write(p, bytes).unwrap();
}
fn enabled(w: HWND) -> bool { unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(w) }.as_bool() }
/// The window with this text in it. Not one that waits for a question: UI Automation counts the question as a part of it.
fn window_with(r: &Reader, text: &str) -> HWND {
    let all = || { let mut last = None; std::iter::from_fn(move || { last = unsafe { FindWindowExW(None, last, w!("Gdra.Window"), None) }.ok(); last }).collect::<Vec<_>>() };
    // Asked last: the question may open while the texts are read.
    wait(text, || all().into_iter().find(|w| unsafe { IsWindowVisible(*w) }.as_bool() && names(r, *w, UIA_TextControlTypeId).iter().any(|n| n == text) && enabled(*w)))
}

#[test]
fn dangerous_images_are_quarantined_restored_and_deleted() {
    if !hidden("dangerous_images_are_quarantined_restored_and_deleted") { return; }
    let dir = std::env::temp_dir().join(format!("gdra-window-scan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    photo(&dir.join("good.png"), 32, 24);
    let evil = ["evil 1.png", "evil 2.png"].map(|n| dir.join(n));
    evil.iter().for_each(|p| polyglot(p));
    let (all, report) = (["good.png", "evil 1.png", "evil 2.png"].map(|n| dir.join(n).to_str().unwrap().to_string()), dir.join("report.csv").to_str().unwrap().to_string());
    let g = Gdra::start("scan", "page=scan\n", &[&all[0], &all[1], &all[2], "--pick", &report]);
    let (r, main) = (Reader::new(), g.window());

    // One question for both; Enter keeps them where they are.
    let question = window_with(&r, "2 dangerous files quarantined");
    assert!(!enabled(main) && evil.iter().all(|p| !p.exists()));
    let rows = names(&r, question, UIA_GroupControlTypeId);
    assert!(rows.iter().any(|n| n == "evil 1.png") && rows.iter().any(|n| n == "evil 2.png"), "{rows:?}");
    post(question, WM_KEYDOWN, VK_RETURN.0 as usize, 0);
    wait("the main window", || enabled(main).then_some(()));

    unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(main, UIA_TabItemControlTypeId, "Image scan"), UIA_SelectionItemPatternId).Select().unwrap(); }
    let restore = || r.all(main).into_iter().filter(|e| unsafe { e.CurrentName() }.is_ok_and(|n| n == "Restore…")).collect::<Vec<_>>();
    wait("two rows", || (restore().len() == 2).then_some(()));
    let use_first = |name: &str| { press(&r, main, name); other(main).unwrap_or_else(|| wait("the question", || other(main))) };

    // The safe answer is the main one.
    post(use_first("Restore…"), WM_KEYDOWN, VK_RETURN.0 as usize, 0);
    wait("the answer", || enabled(main).then_some(()));
    assert!(evil.iter().all(|p| !p.exists()));
    press(&r, use_first("Restore…"), "Restore");
    let back = wait("the file", || evil.iter().find(|p| p.exists()));
    wait("one row", || (restore().len() == 1).then_some(()));
    press(&r, use_first("Delete for good…"), "Delete for good");
    r.get(main, UIA_GroupControlTypeId, "No quarantined files.");
    assert!(evil.iter().filter(|p| p.exists()).eq([back]) && std::fs::read_dir(g.dir.join("quarantine")).unwrap().next().is_none());

    press(&r, main, "Export CSV…");
    let text = wait("the table", || std::fs::read_to_string(&report).ok().filter(|t| t.len() > 40));
    assert!(text.contains("good.png\",\"clean\""), "{text}");
}

#[test]
fn a_hidden_window_gets_a_notice_and_then_the_question() {
    if !hidden("a_hidden_window_gets_a_notice_and_then_the_question") { return; }
    unsafe { std::env::set_var("GDRA_WORKER_TEST", "1") }; // this process runs one test
    let dir = std::env::temp_dir().join(format!("gdra-window-review-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Slow enough for the window to be closed first.
    let evil = dir.join("slow.evil.png");
    polyglot(&evil);
    let g = Gdra::start("review", "", &[evil.to_str().unwrap()]);
    let r = Reader::new();
    g.close();
    let notice = window_with(&r, "1 dangerous file quarantined");
    r.get(notice, UIA_TextControlTypeId, "slow.evil.png");
    assert!(unsafe { GetWindowLongW(notice, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE.0 != 0 && !evil.exists());
    press(&r, notice, "Review");
    r.get(window_with(&r, "They show signs of malware. They are locked away and cannot run."), UIA_ButtonControlTypeId, "Keep in quarantine");
}

// ---- file info, editor, FFmpeg, guide

/// A small JPEG that says where it was taken.
fn with_gps(p: &Path) {
    let mut jpg = Vec::new();
    image::RgbImage::from_pixel(32, 24, image::Rgb([9, 9, 9])).write_to(&mut std::io::Cursor::new(&mut jpg), image::ImageFormat::Jpeg).unwrap();
    let exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x25\x88\x04\0\x01\0\0\0\0\0\0\0\0\0\0\0";
    let head = [&[0xFF, 0xE1], &(exif.len() as u16 + 2).to_be_bytes()[..], exif].concat();
    jpg.splice(2..2, head);
    std::fs::write(p, jpg).unwrap();
}
fn folder(test: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gdra-window-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
/// Packs the fake FFmpeg as the real one comes. The programs of this process find it instead of the network, and none on `PATH`.
fn fake_ffmpeg(zip: &Path) {
    let exe = std::fs::read(Path::new(env!("CARGO_BIN_EXE_gdra")).with_file_name("examples").join("fake_ffmpeg.exe")).unwrap();
    let mut z = zip::ZipWriter::new(std::fs::File::create(zip).unwrap());
    for (name, bytes) in [("x/bin/ffmpeg.exe", &exe[..]), ("x/bin/ffprobe.exe", &exe[..]), ("x/LICENSE.txt", b"LGPL")] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut z, bytes).unwrap();
    }
    z.finish().unwrap();
    std::fs::write(zip.with_added_extension("sha256"), format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(std::fs::read(zip).unwrap()))).unwrap();
    // This process runs one test.
    unsafe { std::env::set_var("GDRA_TEST_FFMPEG", zip); no_ffmpeg(); }
}
/// # Safety
/// No other thread reads the environment.
unsafe fn no_ffmpeg() { unsafe { std::env::set_var("PATH", Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32")); } }
/// What an installation leaves behind, below the data folder of the test.
fn leftovers(g: &Gdra) -> Vec<String> { std::fs::read_dir(g.dir.join("local/Gdra")).map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into()).collect()).unwrap_or_default() }

#[test]
fn file_info_is_read_copied_and_cleaned() {
    if !hidden("file_info_is_read_copied_and_cleaned") { return; }
    let photo = folder("info").join("gps.jpg");
    with_gps(&photo);
    let g = Gdra::start("info", "", &[photo.to_str().unwrap()]);
    let (r, main) = (Reader::new(), g.window());
    with_part(&r, main, UIA_ListItemControlTypeId, "Waiting"); // scanned
    unsafe { r.get(main, UIA_ListControlTypeId, "Images to convert").SetFocus().unwrap(); }
    for k in [0x24, 0x0D] { post(main, WM_KEYDOWN, k, 0); } // Home, Enter
    let info = window_with(&r, "Path");
    for value in ["32 × 24 px", "Present", "Clean", "Waiting", photo.to_str().unwrap()] { r.get(info, UIA_TextControlTypeId, value); }
    press(&r, info, "Copy: Dimensions");
    r.get(info, UIA_TextControlTypeId, "Copied");
    press(&r, info, "Remove metadata");
    let clean = photo.with_file_name("gps-clean.jpg");
    wait("the clean copy", || clean.exists().then_some(()));
    assert!(image_converter::media::info::read(&clean).iter().any(|f| f.1 == "EXIF block" && f.2 == "None") && photo.exists());
    post(info, WM_KEYDOWN, 0x1B, 0);
    wait("it to close", || (!unsafe { IsWindow(Some(info)) }.as_bool()).then_some(()));
}

#[test]
fn closing_file_info_ends_the_probe() {
    if !hidden("closing_file_info_ends_the_probe") { return; }
    let dir = folder("probe");
    unsafe { no_ffmpeg(); } // this process runs one test
    let bin = dir.join("local/Gdra/ffmpeg/bin");
    std::fs::create_dir_all(&bin).unwrap();
    for n in ["ffmpeg.exe", "ffprobe.exe"] { std::fs::copy(Path::new(env!("CARGO_BIN_EXE_gdra")).with_file_name("examples").join("fake_ffmpeg.exe"), bin.join(n)).unwrap(); }
    let song = dir.join("slow.wav");
    std::fs::write(&song, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
    let r = Reader::new();
    // Windows lets nobody write to a program that runs.
    let probes = || std::fs::OpenOptions::new().write(true).open(bin.join("ffprobe.exe")).is_err();
    let g = Gdra::start("probe", "wheel_season=0\nwheel_order=action.info\n", &["--minimized", "--pick", song.to_str().unwrap()]);
    post(g.hidden(), WM_INPUT, SHORTCUT, 0);
    let w = wheel();
    for _ in 0..2 { post(g.hidden(), WM_INPUT, NEXT_RING, 0); }
    unsafe { SendMessageW(g.hidden(), WM_NULL, None, None); }
    std::thread::sleep(Duration::from_millis(400)); // the ring turns
    click(w, 200, 80);
    let info = window_with(&r, "slow.wav");
    r.get(info, UIA_TextControlTypeId, "Reading…");
    wait("the probe", || probes().then_some(()));
    let t = Instant::now();
    post(info, WM_KEYDOWN, 0x1B, 0);
    wait("it to close", || (!unsafe { IsWindow(Some(info)) }.as_bool()).then_some(()));
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    wait("the probe to end", || (!probes()).then_some(()));
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

#[test]
fn an_image_is_edited_into_a_new_file() {
    if !hidden("an_image_is_edited_into_a_new_file") { return; }
    let photo = folder("edit").join("a.png");
    let g = Gdra::start("edit", "wheel_season=0\nwheel_order=tool.image.edit\n", &["--minimized", "--pick", photo.to_str().unwrap()]);
    picture(&g, "a.png");
    let (r, before) = (Reader::new(), std::fs::read(&photo).unwrap());
    let open = || {
        post(g.hidden(), WM_INPUT, SHORTCUT, 0);
        let w = wheel();
        post(g.hidden(), WM_INPUT, NEXT_RING, 0);
        unsafe { SendMessageW(g.hidden(), WM_NULL, None, None); }
        std::thread::sleep(Duration::from_millis(400)); // the ring turns
        click(w, 200, 80);
        window_with(&r, "a.png")
    };
    let gone = |w: HWND| wait("it to close", || (!unsafe { IsWindow(Some(w)) }.as_bool()).then_some(()));
    let select = |w, name| unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(w, UIA_RadioButtonControlTypeId, name), UIA_SelectionItemPatternId).Select().unwrap() };

    let w = open();
    r.get(w, UIA_TextControlTypeId, "32 × 24 → 32 × 24 px");
    let apply = |w| unsafe { r.get(w, UIA_ButtonControlTypeId, "Apply").CurrentIsEnabled() }.unwrap().as_bool();
    assert!(!apply(w), "nothing would change");
    select(w, "90°");
    r.get(w, UIA_TextControlTypeId, "32 × 24 → 24 × 32 px");
    assert!(apply(w));
    // Escape writes nothing.
    post(w, WM_KEYDOWN, 0x1B, 0);
    gone(w);

    let w = open();
    select(w, "90°");
    let box_ = r.get(w, UIA_EditControlTypeId, "Size");
    let set = |v: &str| {
        let (x, y) = middle(w, &box_);
        post(w, WM_LBUTTONDOWN, 0, at((x - 20, y)));
        post(w, WM_LBUTTONUP, 0, at((x - 20, y)));
        let edit = wait("the text box", || unsafe { FindWindowExW(Some(w), None, w!("EDIT"), None) }.ok());
        // What was there is selected.
        for c in v.encode_utf16() { post(edit, WM_CHAR, c as usize, 0); }
        post(edit, WM_KEYDOWN, VK_RETURN.0 as usize, 0);
        wait("the box to go", || unsafe { FindWindowExW(Some(w), None, w!("EDIT"), None) }.is_err().then_some(()));
    };
    set("0");
    r.get(w, UIA_TextControlTypeId, "Use 1 to 400");
    assert!(!apply(w));
    set("50"); // now Enter is for the main button, too
    gone(w);
    let made = photo.with_file_name("a-edited.png");
    let size = wait("the file", || image::image_dimensions(&made).ok());
    assert_eq!((size, std::fs::read(&photo).unwrap() == before), ((12, 16), true));
}

/// The wheel on a sound, then MP3.
fn to_mp3(g: &Gdra) { post(g.hidden(), WM_INPUT, SHORTCUT, 0); click(wheel(), 200, 80); }

#[test]
fn an_audio_job_waits_for_ffmpeg_and_then_runs() {
    if !hidden("an_audio_job_waits_for_ffmpeg_and_then_runs") { return; }
    let dir = folder("ffmpeg");
    let (zip, song) = (dir.join("fake.zip"), dir.join("song.wav"));
    std::fs::write(&song, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
    fake_ffmpeg(&zip);
    let good = std::fs::read(&zip).unwrap();
    std::fs::write(&zip, &good[..good.len() - 1]).unwrap();
    let g = Gdra::start("ffmpeg", "wheel_season=0\npage=activity\n", &["--pick", song.to_str().unwrap()]);
    let (r, main) = (Reader::new(), g.window());
    to_mp3(&g);
    let question = window_with(&r, "Audio needs FFmpeg");
    with_part(&r, main, UIA_TextControlTypeId, "Waiting for FFmpeg");
    assert!(enabled(main) && leftovers(&g).is_empty(), "nothing before the user agrees: {:?}", leftovers(&g));
    press(&r, question, "Download");
    r.get(question, UIA_TextControlTypeId, "Download failed: the file was damaged on the way. Try again.");
    assert!(leftovers(&g).is_empty(), "{:?}", leftovers(&g));
    std::fs::write(&zip, good).unwrap();
    press(&r, question, "Download again");
    wait("the song", || song.with_extension("mp3").exists().then_some(()));
    wait("the question to go", || (!unsafe { IsWindow(Some(question)) }.as_bool()).then_some(()));
    assert_eq!(leftovers(&g), ["ffmpeg"]);

    unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(main, UIA_TabItemControlTypeId, "Audio"), UIA_SelectionItemPatternId).Select().unwrap(); }
    with_part(&r, main, UIA_GroupControlTypeId, "is ready");
    wait("no job", || unsafe { r.get(main, UIA_ButtonControlTypeId, "Remove").CurrentIsEnabled() }.unwrap().as_bool().then_some(()));
    press(&r, main, "Remove");
    with_part(&r, main, UIA_GroupControlTypeId, "FFmpeg is not installed");
    assert!(leftovers(&g).is_empty());
}

#[test]
fn a_download_is_canceled_with_its_job() {
    if !hidden("a_download_is_canceled_with_its_job") { return; }
    let dir = folder("stop");
    let song = dir.join("song.wav");
    std::fs::write(&song, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
    fake_ffmpeg(&dir.join("slow.zip"));
    let g = Gdra::start("stop", "wheel_season=0\npage=activity\n", &["--pick", song.to_str().unwrap()]);
    let (r, main) = (Reader::new(), g.window());
    to_mp3(&g);
    let question = window_with(&r, "Audio needs FFmpeg");
    press(&r, question, "Download");
    r.get(question, UIA_TextControlTypeId, "33 of 83 MB");
    wait("the file", || leftovers(&g).contains(&"ffmpeg-download.zip.partial".into()).then_some(()));
    press(&r, question, "Cancel");
    wait("nothing left", || leftovers(&g).is_empty().then_some(()));
    with_part(&r, main, UIA_TextControlTypeId, "Cancelled");
    assert!(!song.with_extension("mp3").exists());
}

#[test]
fn an_ffmpeg_of_the_user_is_used_and_left_alone() {
    if !hidden("an_ffmpeg_of_the_user_is_used_and_left_alone") { return; }
    let dir = folder("path");
    let bin = dir.join("tools");
    std::fs::create_dir_all(&bin).unwrap();
    for n in ["ffmpeg.exe", "ffprobe.exe"] { std::fs::copy(Path::new(env!("CARGO_BIN_EXE_gdra")).with_file_name("examples").join("fake_ffmpeg.exe"), bin.join(n)).unwrap(); }
    unsafe { std::env::set_var("PATH", &bin); } // this process runs one test
    let song = dir.join("song.wav");
    std::fs::write(&song, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
    let g = Gdra::start("path", "wheel_season=0\npage=audio\n", &["--pick", song.to_str().unwrap()]);
    let (r, main) = (Reader::new(), g.window());
    with_part(&r, main, UIA_GroupControlTypeId, "FFmpeg is ready");
    assert!(names(&r, main, UIA_ButtonControlTypeId).iter().all(|n| n != "Remove" && n != "Download"));
    to_mp3(&g);
    wait("the song", || song.with_extension("mp3").exists().then_some(()));
}

#[test]
fn the_guide_comes_once() {
    if !hidden("the_guide_comes_once") { return; }
    let mut g = Gdra::start("guide", "onboarded=0\npage=general\ntrigger=17\n", &[]);
    let r = Reader::new();
    let guide = window_with(&r, "Gdra works inside Explorer");
    let texts = names(&r, guide, UIA_TextControlTypeId);
    assert!(texts.iter().any(|t| t == "Drag a file, then tap Ctrl"), "{texts:?}");
    unsafe {
        let menu = toggle(&r.get(guide, UIA_ButtonControlTypeId, "Add Gdra to the right-click menu"));
        assert_eq!(menu.CurrentToggleState().unwrap(), ToggleState_Off);
        menu.Toggle().unwrap();
    }
    g.wait_saved("module.menu=1");
    press(&r, guide, "Got it");
    g.wait_saved("onboarded=1");
    g.again();
    let main = g.window();
    r.get(main, UIA_ButtonControlTypeId, "How to use");
    assert!(other(main).is_none(), "not again");
    press(&r, main, "How to use");
    press(&r, window_with(&r, "Gdra works inside Explorer"), "Got it");
}

// ---- the Explorer menu, with a CLSID and file types that only these tests have (`menu::TRIAL`)

/// Removes the trial menu, whatever happens. In both processes of a test: the one on the desktop may be ended from outside.
/// There is one trial menu, so one test at a time.
struct NoMenu { _turn: std::sync::MutexGuard<'static, ()> }
impl NoMenu {
    fn new() -> Self {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        Self { _turn: TURN.lock().unwrap_or_else(|e| e.into_inner()) }
    }
    fn check() { for r in TRIAL.roots() { assert!(!registry::exists(&r), "{r} is left"); } }
}
impl Drop for NoMenu { fn drop(&mut self) { let _ = verb::remove(&TRIAL); if !std::thread::panicking() { Self::check(); } } }

mod registry {
    use windows::{Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ, HKEY, RegCloseKey, RegOpenKeyExW}, core::HSTRING};
    pub fn exists(path: &str) -> bool {
        let mut k = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut k).is_ok() && RegCloseKey(k).is_ok() }
    }
}

fn open_page(r: &Reader, w: HWND, name: &str) { unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(w, UIA_TabItemControlTypeId, name), UIA_SelectionItemPatternId).Select().unwrap() } }

/// Runs `f` on a thread that has COM as Explorer has it.
fn as_explorer<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| s.spawn(|| {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap(); }
        let r = f();
        unsafe { CoUninitialize(); }
        r
    }).join().unwrap())
}

fn selection(files: &[PathBuf]) -> IShellItemArray {
    unsafe {
        let ids: Vec<*const ITEMIDLIST> = files.iter().map(|f| { let mut id = std::ptr::null_mut(); SHParseDisplayName(&HSTRING::from(f.as_os_str()), None, &mut id, 0, None).unwrap(); id.cast_const() }).collect();
        let list = SHCreateShellItemArrayFromIDLists(&ids).unwrap();
        for id in ids { CoTaskMemFree(Some(id.cast())); }
        list
    }
}

/// Opens the menu of `files` as Explorer does and chooses `item`. Gives the texts under "Gdra", "-" for a line, and how
/// long the call took. `before`: runs between.
fn choose(files: &[PathBuf], item: Option<&str>, before: impl FnOnce() + Send) -> (Vec<String>, Instant) {
    as_explorer(|| unsafe {
        let menu: IContextMenu = selection(files).BindToHandler(None, &BHID_SFUIObject).unwrap();
        let popup = CreatePopupMenu().unwrap();
        menu.QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_NORMAL).ok().unwrap();
        let text = |m: HMENU, i: i32| { let mut t = [0_u16; 256]; let n = GetMenuStringW(m, i as u32, Some(&mut t), MF_BYPOSITION); String::from_utf16_lossy(&t[..n as usize]).replace('&', "") };
        let entries: Vec<i32> = (0..GetMenuItemCount(Some(popup))).filter(|i| text(popup, *i) == "Gdra" && !GetSubMenu(popup, *i).is_invalid()).collect();
        let mut shown = Vec::new();
        let Some(&at) = entries.iter().find(|i| {
            let sub = GetSubMenu(popup, **i);
            // Explorer fills it when it opens.
            if let Ok(m) = menu.cast::<IContextMenu3>() { let _ = m.HandleMenuMsg(WM_INITMENUPOPUP, WPARAM(sub.0 as usize), LPARAM(**i as isize)); }
            shown = (0..GetMenuItemCount(Some(sub))).map(|i| match text(sub, i) { t if t.is_empty() => "-".into(), t => t }).collect();
            true
        }) else { let _ = DestroyMenu(popup); return (shown, Instant::now()) };
        assert_eq!(entries.len(), 1, "one entry");
        before();
        let sub = GetSubMenu(popup, at);
        let start = Instant::now();
        if let Some(item) = item {
            let i = shown.iter().position(|t| t == item).unwrap_or_else(|| panic!("{item} is not in {shown:?}"));
            let n = GetMenuItemID(sub, i as i32) - 1;
            let what = CMINVOKECOMMANDINFOEX { cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32, fMask: 0x2000_0000 | 0x4000, lpVerb: PCSTR(n as usize as _), lpVerbW: PCWSTR(n as usize as _), nShow: SW_SHOWNOACTIVATE.0, ptInvoke: POINT { x: 420, y: 360 }, ..Default::default() };
            menu.InvokeCommand((&raw const what).cast()).unwrap();
            pump(300);
        }
        let _ = DestroyMenu(popup);
        (shown, start)
    })
}
fn pump(ms: u64) {
    let (t, mut m) = (Instant::now(), MSG::default());
    while t.elapsed() < Duration::from_millis(ms) {
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() { unsafe { DispatchMessageW(&m); } }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Calls the COM object as any program could, without a menu.
fn call(verb: &str, files: impl FnOnce() -> IShellItemArray + Send) -> windows::core::Result<()> {
    as_explorer(|| unsafe {
        let id = CLSIDFromString(&HSTRING::from(TRIAL.clsid)).unwrap();
        let o: IExecuteCommand = CoCreateInstance(&id, None, CLSCTX_LOCAL_SERVER)?;
        o.cast::<IInitializeCommand>()?.Initialize(&HSTRING::from(verb), None)?;
        o.cast::<IObjectWithSelection>()?.SetSelection(&files())?;
        o.Execute()
    })
}

impl Gdra {
    /// Operation, status and number of files of every finished job.
    fn jobs(&self) -> Vec<(String, String, usize)> {
        let text = std::fs::read_to_string(self.dir.join("jobs.tsv")).unwrap_or_default();
        text.lines().map(|l| { let f: Vec<&str> = l.split('\t').collect(); (f[1].into(), f[2].into(), f[4].split('\u{1e}').count()) }).collect()
    }
    fn wait_jobs(&self, n: usize) -> (String, String, usize) { wait("the job", || { let j = self.jobs(); assert!(j.len() <= n, "{j:?}"); (j.len() == n).then(|| j[n - 1].clone()) }) }
}
fn trial_keys(exe: &Path, dir: &Path) -> Vec<Key> { TRIAL.keys(&exe.display().to_string(), &format!("--isolated --data \"{}\" --menu", dir.display()), false, |_| true) }
fn trial_files(dir: &Path, n: usize) -> Vec<PathBuf> {
    (0..n).map(|i| {
        let p = dir.join(format!("ảnh {i:03} & (1).gdratest"));
        image::RgbImage::from_pixel(8, 8, image::Rgb([i as u8, 40, 40])).save_with_format(&p, image::ImageFormat::Png).unwrap();
        p
    }).collect()
}
/// Ends a Gdra that COM started: the one with this hidden window, on the desktop of the test.
fn end(hidden: HWND) {
    let mut id = 0;
    unsafe {
        GetWindowThreadProcessId(hidden, Some(&mut id));
        let p = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, id).unwrap();
        SendMessageW(hidden, WM_ENDSESSION, Some(WPARAM(1)), None);
        TerminateProcess(p, 0).unwrap();
        WaitForSingleObject(p, 5000);
        CloseHandle(p).unwrap();
    }
}

#[test]
fn the_explorer_menu_comes_works_and_goes() {
    let _none = NoMenu::new();
    if !hidden("the_explorer_menu_comes_works_and_goes") { return; }
    NoMenu::check();
    let g = Gdra::start("menu-trial", "page=menu\nwheel_season=0\n", &["--menu"]);
    let (r, w, exe) = (Reader::new(), g.window(), Path::new(env!("CARGO_BIN_EXE_gdra")));
    let turn = || unsafe { toggle(&r.get(w, UIA_ButtonControlTypeId, "Explorer menu")).Toggle().unwrap() };
    let keys = trial_keys(exe, &g.dir);
    NoMenu::check(); // off by default
    turn();
    g.wait_saved("module.menu=1");
    wait("the menu", || verb::is_written(&TRIAL, &keys).then_some(()));
    g.close();

    let dir = g.dir.join("tệp");
    std::fs::create_dir_all(&dir).unwrap();
    let files = trial_files(&dir, 100);
    let shown = choose(&files[..1], None, || ()).0;
    assert_eq!(shown, ["Convert to PNG", "Convert to JPG", "Convert to WebP", "Convert to AVIF", "-", "Compress, high quality", "Compress, balanced", "Compress, smallest", "-", "Edit…", "All actions…"]);
    // One job with every file, however many.
    for (i, n) in [1, 20, 100].into_iter().enumerate() {
        choose(&files[..n], Some("Convert to JPG"), || ());
        assert_eq!(g.wait_jobs(i + 1), ("convert.image.jpg".into(), "Succeeded".into(), n));
        r.get(g.window(), UIA_TextControlTypeId, &format!("Converted {n} image{} to JPG", if n == 1 { "" } else { "s" }));
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().filter(|f| f.as_ref().unwrap().path().extension().unwrap() == "jpg").count(), 121);
    assert!(choose(&trial_files(&dir, 101), None, || ()).0.is_empty(), "Windows hides it from 101 files on");

    // What does not fit is not run, and says so.
    let no = |why: &str| { r.get(g.window(), UIA_TextControlTypeId, why); press(&r, g.window(), "Close"); wait("the notice to go", || find(w!("Gdra.Window")).is_none().then_some(())); };
    let fake = dir.join("fake.gdratest");
    std::fs::write(&fake, b"%PDF-1.4 not an image").unwrap();
    choose(std::slice::from_ref(&fake), Some("Convert to JPG"), || ());
    no("This action does not fit all these files.");
    assert_eq!(std::fs::read(&fake).unwrap(), b"%PDF-1.4 not an image");
    let gone = dir.join("gone.gdratest");
    std::fs::write(&gone, b"x").unwrap();
    choose(std::slice::from_ref(&gone), Some("Compress, balanced"), || std::fs::remove_file(&gone).unwrap());
    no("This action does not fit all these files.");
    let bin = || unsafe { let mut id = std::ptr::null_mut(); SHParseDisplayName(w!("::{645FF040-5081-101B-9F08-00AA002F954E}"), None, &mut id, 0, None).unwrap(); SHCreateShellItemArrayFromIDLists(&[id.cast_const()]).unwrap() };
    call("10.convert.image.png", bin).unwrap();
    no("This action does not fit all these files.");
    let one = files[0].clone();
    for bad in ["10.action.move_to", "convert.image.jpg", "", "10.convert.image.jpg\\..\\x"] { call(bad, || selection(std::slice::from_ref(&one))).unwrap(); }
    assert!(call("10.convert.image.jpg", || selection(&vec![one.clone(); verb::MOST + 1])).is_err(), "too many");
    assert_eq!(g.jobs().len(), 3);
    // The same file twice is one file.
    call("20.convert.image.jpg", || selection(&[one.clone(), one.clone()])).unwrap();
    assert_eq!(g.wait_jobs(4).2, 1);
    // A path longer than 260 letters.
    let deep = (0..5).fold(dir.clone(), |d, _| d.join("s".repeat(60)));
    std::fs::create_dir_all(&deep).unwrap();
    let long = deep.join("a.gdratest");
    std::fs::copy(&one, &long).unwrap();
    choose(std::slice::from_ref(&long), Some("Convert to WebP"), || ());
    assert_eq!(g.wait_jobs(5), ("convert.image.webp".into(), "Succeeded".into(), 1));
    assert!(long.with_extension("webp").exists());

    // Other types have their own menus; a zip job takes all files as one.
    let others = [dir.join("a.gdratesto"), dir.join("b.gdratesto")];
    for f in &others { std::fs::write(f, b"text").unwrap(); }
    assert_eq!(choose(&others, Some("Compress to ZIP"), || ()).0, ["Compress to ZIP", "-", "All actions…"]);
    assert_eq!(g.wait_jobs(6).0, "action.zip");
    for (name, items) in [("s.gdratesta", ["Convert to MP3", "Convert to WAV", "-", "All actions…"].as_slice()), ("z.gdratestz", &["Extract here", "-", "All actions…"])] {
        std::fs::write(dir.join(name), b"x").unwrap();
        assert_eq!(choose(&[dir.join(name)], None, || ()).0, items);
    }

    // The wheel opens where the menu was, with these files.
    choose(&files[..3], Some("All actions…"), || ());
    let at = rect(wheel());
    assert_eq!(((at.left + at.right) / 2, (at.top + at.bottom) / 2), (420, 360));
    click(wheel(), 200, 80);
    assert_eq!(g.wait_jobs(7), ("convert.image.jpg".into(), "Succeeded".into(), 3));
    choose(&files[..1], Some("Convert to PNG"), || ());
    no("Already in this format.");

    // Another language, a module that is off, and off.
    post(g.hidden(), WM_SHOW, 0, 0);
    let w = g.window();
    open_page(&r, w, "Audio");
    unsafe { toggle(&r.get(w, UIA_ButtonControlTypeId, "Audio")).Toggle().unwrap(); }
    wait("the menu without audio", || (!registry::exists(r"Software\Classes\SystemFileAssociations\.gdratesta")).then_some(()));
    open_page(&r, w, "Explorer menu");
    unsafe { toggle(&r.get(w, UIA_ButtonControlTypeId, "Explorer menu")).Toggle().unwrap(); }
    g.wait_saved("module.menu=0");
    wait("the keys to go", || verb::is_written(&TRIAL, &[]).then_some(()));
    NoMenu::check();
    assert!(call("20.convert.image.jpg", || selection(std::slice::from_ref(&one))).is_err(), "nobody answers");
}

/// Ended with the test, also after a panic.
struct Second(Child);
impl Drop for Second { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }

/// Starts Gdra with what COM adds to the command, and waits until it answers for the menu.
fn start_as_com(exe: &Path, dir: &Path) -> Child {
    let p = run(exe, dir, &["--menu", "-Embedding"]);
    wait("the COM server", || as_explorer(|| unsafe { CoCreateInstance::<_, IExecuteCommand>(&CLSIDFromString(&HSTRING::from(TRIAL.clsid)).unwrap(), None, CLSCTX_LOCAL_SERVER).is_ok() }).then_some(()));
    p
}

/// COM itself starts nothing here: programs that run inside a packaged app write to a registry of their own, which COM
/// does not see. See `explorer_starts_gdra_by_itself`.
#[test]
fn a_start_for_the_explorer_menu_shows_no_window_or_finds_the_gdra_that_runs() {
    let _none = NoMenu::new();
    if !hidden("a_start_for_the_explorer_menu_shows_no_window_or_finds_the_gdra_that_runs") { return; }
    NoMenu::check();
    let exe = Path::new(env!("CARGO_BIN_EXE_gdra"));
    let mut g = Gdra::start("menu-start", "module.menu=0\n", &["--menu", "--minimized"]);
    let (keys, old) = (trial_keys(exe, &g.dir), trial_keys(Path::new(r"C:\old place\Gdra.exe"), &g.dir));
    let (hidden, files) = (g.hidden(), trial_files(&g.dir, 3));
    verb::write(&TRIAL, &keys).unwrap();
    // The one that runs does not answer, as when it is just starting. The second passes the choice on and ends.
    let mut second = Second(start_as_com(exe, &g.dir));
    choose(&files, Some("Convert to JPG"), || ());
    assert_eq!(g.wait_jobs(1), ("convert.image.jpg".into(), "Succeeded".into(), 3));
    assert!(wait("the second to end", || second.0.try_wait().unwrap()).success());
    assert_eq!(g.hidden(), hidden);

    // The exe was moved. Off: a start leaves the keys alone. On: it repairs them.
    verb::write(&TRIAL, &old).unwrap();
    let dir = g.dir.clone();
    let mut again = |menu: u8, how: &dyn Fn(&Path) -> Child| {
        g.process.kill().unwrap();
        g.process.wait().unwrap();
        std::fs::write(g.dir.join("settings.txt"), format!("gdra-settings 1\nlang=en\nmodule.menu={menu}\nmodule.wheel=0\n")).unwrap();
        g.process = how(&g.dir);
        g.hidden();
    };
    again(0, &|d| run(exe, d, &["--menu", "--minimized"]));
    std::thread::sleep(Duration::from_millis(500));
    assert!(verb::is_written(&TRIAL, &old));
    again(1, &|d| run(exe, d, &["--menu", "--minimized"]));
    let keys = TRIAL.keys(&exe.display().to_string(), &format!("--isolated --data \"{}\" --menu", dir.display()), false, |m| m != "wheel");
    wait("the repair", || verb::is_written(&TRIAL, &keys).then_some(()));

    // It did not run: no window, not even the guide of a first start, only the notice of the job.
    again(1, &|d| start_as_com(exe, d));
    choose(&files[..2], Some("Convert to WebP"), || assert!(find(w!("Gdra.Window")).is_none(), "it opened a window"));
    assert_eq!(g.wait_jobs(2), ("convert.image.webp".into(), "Succeeded".into(), 2));
    Reader::new().get(g.window(), UIA_TextControlTypeId, "Converted 2 images to WebP");
    assert!(other(g.window()).is_none(), "only the notice");
    // The wheel is off, so nothing would close it: a call for it opens nothing.
    call("90.wheel", || selection(&files)).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert!(find(w!("Gdra.Wheel")).is_none());
}

/// The whole way, with the start by COM. For a shell whose registry is the real one.
#[test]
#[ignore = "writes to the registry that Explorer reads, for a file type that does not exist"]
fn explorer_starts_gdra_by_itself() {
    let _none = NoMenu::new();
    if !hidden("explorer_starts_gdra_by_itself") { return; }
    // Without notices, so that nothing could show if COM took another desktop.
    let mut g = Gdra::start("menu-cold", "module.menu=1\nnotifications=0\n", &["--menu", "--minimized"]);
    let keys = trial_keys(Path::new(env!("CARGO_BIN_EXE_gdra")), &g.dir);
    wait("the menu", || verb::is_written(&TRIAL, &keys).then_some(()));
    g.process.kill().unwrap();
    g.process.wait().unwrap();
    choose(&trial_files(&g.dir, 2), Some("Convert to WebP"), || ());
    assert_eq!(g.wait_jobs(1), ("convert.image.webp".into(), "Succeeded".into(), 2));
    end(wait("the Gdra that COM started, on this desktop", || find(w!("Gdra.Isolated"))));
}

// ---- memory and CPU

/// `GDRA_EXE=<release exe> cargo test --test window_tests -- --ignored measure --nocapture`
#[test]
#[ignore = "measures a release build for a minute"]
fn measure() {
    let exe = std::env::var_os("GDRA_EXE").expect("GDRA_EXE is the release build");
    if !hidden("measure") { return; }
    let g = Gdra::start_exe(Path::new(&exe), "measure", "page=general\n", &["--minimized"]);
    let hidden = g.hidden();
    let show = || {
        let t = Instant::now();
        post(hidden, WM_SHOW, 0, 0);
        let w = g.window();
        // Answers only after the window has painted.
        unsafe { let _ = UpdateWindow(w); SendMessageW(w, WM_NULL, None, None); }
        t.elapsed().as_secs_f64() * 1000.0
    };
    let report = |what: &str| { std::thread::sleep(Duration::from_secs(3)); println!("{what}: {}", g.state()); };
    report("tray");
    println!("first open: {:.0} ms", show());
    report("General open");
    let before = g.cpu();
    std::thread::sleep(Duration::from_secs(20));
    println!("CPU in 20 s with the window open: {:.0} ms", g.cpu() - before);
    g.close();
    let times: Vec<f64> = (0..20).map(|_| { let t = show(); g.close(); t }).collect();
    println!("opened again: {:.0} ms on average, {:.0} at most", times.iter().sum::<f64>() / 20.0, times.iter().fold(0.0_f64, |a, b| a.max(*b)));
    report("tray after 20 times");
    show();
    report("General open after 20 times");
}

/// As `measure`, for the wheel, in a fresh process.
#[test]
#[ignore = "measures a release build for half a minute"]
fn measure_wheel() {
    let exe = std::env::var_os("GDRA_EXE").expect("GDRA_EXE is the release build");
    if !hidden("measure_wheel") { return; }
    let g = Gdra::start_exe(Path::new(&exe), "measure-wheel", "wheel_season=3\n", &["--minimized"]);
    let hidden = g.hidden();
    std::thread::sleep(Duration::from_secs(3));
    println!("tray: {}", g.state());
    let open = || {
        let t = Instant::now();
        post(hidden, WM_INPUT, DRAG_OPENS, 300 << 32 | 300);
        // Answers after the wheel was painted and shown.
        unsafe { SendMessageW(hidden, WM_NULL, None, None); }
        wheel();
        t.elapsed().as_secs_f64() * 1000.0
    };
    let close = || { post(hidden, WM_INPUT, CANCEL, 0); no_wheel(); };
    println!("first open: {:.1} ms", open());
    std::thread::sleep(Duration::from_secs(2));
    println!("wheel open: {}", g.state());
    let (before, cores) = (g.cpu(), std::thread::available_parallelism().unwrap().get() as f64);
    std::thread::sleep(Duration::from_secs(10));
    let used = g.cpu() - before;
    println!("particles for 10 s: {used:.0} ms of CPU = {:.1} % of a core, {:.2} % of {cores} cores", used / 100.0, used / 100.0 / cores);
    close();
    let times: Vec<f64> = (0..20).map(|_| { let t = open(); close(); t }).collect();
    println!("opened again: {:.1} ms on average, {:.1} at most", times.iter().sum::<f64>() / 20.0, times.iter().fold(0.0_f64, |a, b| a.max(*b)));
    std::thread::sleep(Duration::from_secs(3));
    println!("tray after 20 times: {}", g.state());
    open();
    std::thread::sleep(Duration::from_secs(2));
    println!("wheel open after 20 times: {}", g.state());
}

/// As `measure`, for the Explorer menu: from the click to the start of the worker process.
#[test]
#[ignore = "measures a release build for half a minute"]
fn measure_menu() {
    let exe = std::env::var_os("GDRA_EXE").expect("GDRA_EXE is the release build");
    let _none = NoMenu::new();
    if !hidden("measure_menu") { return; }
    let exe = Path::new(&exe);
    let mut g = Gdra::start_exe(exe, "measure-menu", "module.menu=1\nnotifications=0\n", &["--menu", "--minimized"]);
    let keys = trial_keys(exe, &g.dir);
    wait("the menu", || verb::is_written(&TRIAL, &keys).then_some(()));
    std::thread::sleep(Duration::from_secs(3));
    println!("tray with the menu: {}", g.state());
    let files = trial_files(&g.dir, 1);
    choose(&files, None, || ()); // Loads the shell into this process, which Explorer has long done.
    let mut done = 0;
    let mut click = |g: &Gdra| {
        let (owner, start) = (g.process.id(), Instant::now());
        let seen = std::thread::spawn(move || wait("the worker", || has_child(owner).then(Instant::now)));
        let clicked = choose(&files, Some("Convert to JPG"), || ()).1;
        let ms = (seen.join().unwrap() - clicked).as_secs_f64() * 1000.0;
        assert!(clicked >= start);
        done += 1;
        g.wait_jobs(done);
        wait("the worker to end", || (!has_child(owner)).then_some(()));
        ms
    };
    let times: Vec<f64> = (0..10).map(|_| click(&g)).collect();
    println!("click to worker, Gdra runs: {:.0} ms on average, {:.0} at most", times.iter().sum::<f64>() / 10.0, times.iter().fold(0.0_f64, |a, b| a.max(*b)));
    std::thread::sleep(Duration::from_secs(3));
    println!("tray after 10 calls: {}", g.state());
    g.process.kill().unwrap();
    g.process.wait().unwrap();
    let t = Instant::now();
    g.process = start_as_com(exe, &g.dir);
    println!("start until it answers COM: {:.0} ms, then click to worker: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0, click(&g));
}
fn has_child(owner: u32) -> bool {
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = Process32FirstW(all, &mut p).is_ok();
        while found && p.th32ParentProcessID != owner { found = Process32NextW(all, &mut p).is_ok(); }
        CloseHandle(all).unwrap();
        found
    }
}

/// As `measure`, for the Images page. Files come from the command line, so nothing but the last part needs UI Automation.
#[test]
#[ignore = "measures a release build for a minute"]
fn measure_images() {
    let exe = std::env::var_os("GDRA_EXE").expect("GDRA_EXE is the release build");
    if !hidden("measure_images") { return; }
    let dir = std::env::temp_dir().join(format!("gdra-window-measure-many-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("DSC_00000.png");
    photo(&small, 16, 16);
    for i in 1..10_000 { std::fs::copy(&small, dir.join(format!("DSC_{i:05}.png"))).unwrap(); }
    let report = |g: &Gdra, what: &str| { std::thread::sleep(Duration::from_secs(5)); println!("{what}: {}", g.state()); };
    {
        let g = Gdra::start_exe(Path::new(&exe), "measure-many", "page=images\n", &[]);
        let w = g.window();
        report(&g, "Images, no files");
        let list = dir.to_str().unwrap().encode_utf16().chain([0]).collect::<Vec<u16>>();
        let data = windows::Win32::System::DataExchange::COPYDATASTRUCT { dwData: 0x4764_7261, cbData: size_of_val(&list[..]) as u32, lpData: list.as_ptr() as _ };
        unsafe { SendMessageW(g.hidden(), WM_COPYDATA, None, Some(LPARAM((&raw const data) as isize))); }
        report(&g, "10,000 files");
        let at = rect(w);
        let place = (at.top + (at.bottom - at.top) * 3 / 4) << 16 | (at.left + (at.right - at.left) * 2 / 5);
        let t = Instant::now();
        for _ in 0..200 {
            post(w, WM_MOUSEWHEEL, (-120_i32 << 16) as usize, place as isize);
            unsafe { let _ = UpdateWindow(w); SendMessageW(w, WM_NULL, None, None); }
        }
        println!("200 wheel steps through 10,000 files: {:.1} ms each", t.elapsed().as_secs_f64() * 5.0);
        report(&g, "10,000 files after scrolling");
        let r = Reader::new();
        r.get(w, UIA_TextControlTypeId, "10000 images");
    }
    std::fs::create_dir_all(&dir).unwrap();
    let big = dir.join("DSC_0417.jpg");
    photo(&big, 4000, 3000);
    let g = Gdra::start_exe(Path::new(&exe), "measure-photo", "page=images\nkeep_format=0\nconvert_format=jpg\nquality=80\n", &[big.to_str().unwrap()]);
    let w = g.window();
    report(&g, "preview of 12 MP");
    post(w, WM_CLOSE, 0, 0);
    report(&g, "after closing");
    post(g.hidden(), WM_SHOW, 0, 0);
    let w = g.window();
    report(&g, "opened again");
    let r = Reader::new();
    let about = || r.all(w).iter().find(|e| unsafe { e.CurrentControlType().ok() == Some(UIA_SliderControlTypeId) && e.CurrentName().is_ok_and(|n| n == "Compare") })
        .map(|e| unsafe { pattern::<IUIAutomationValuePattern>(e, UIA_ValuePatternId).CurrentValue() }.unwrap().to_string());
    let mut last = wait("a result", about);
    unsafe { r.get(w, UIA_SliderControlTypeId, "Quality").SetFocus().unwrap(); }
    for step in ["the first change (a new worker)", "the next one", "the next one"] {
        let t = Instant::now();
        for _ in 0..15 { post(w, WM_KEYDOWN, 0x25, 0); }
        last = wait("another result", || about().filter(|a| *a != last));
        println!("{step}: {} ms to {last}", t.elapsed().as_millis());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// As `measure`, for the editor with a photo of 12 megapixels, file info and the Audio page.
#[test]
#[ignore = "measures a release build for a minute"]
fn measure_tools() {
    let exe = std::env::var_os("GDRA_EXE").expect("GDRA_EXE is the release build");
    if !hidden("measure_tools") { return; }
    let photo_ = folder("measure-tools").join("DSC_0417.jpg");
    photo(&photo_, 4000, 3000);
    let report = |g: &Gdra, what: &str| { std::thread::sleep(Duration::from_secs(5)); println!("{what}: {}", g.state()); };
    let g = Gdra::start_exe(Path::new(&exe), "measure-tools", "wheel_season=0\npage=audio\nwheel_order=tool.image.edit,action.info\n", &["--minimized", "--pick", photo_.to_str().unwrap()]);
    let hidden = g.hidden();
    let open = |rings: usize| {
        post(hidden, WM_INPUT, SHORTCUT, 0);
        let w = wheel();
        for _ in 0..rings { post(hidden, WM_INPUT, NEXT_RING, 0); }
        unsafe { SendMessageW(hidden, WM_NULL, None, None); }
        std::thread::sleep(Duration::from_millis(400));
        click(w, 200, 80);
        no_wheel();
        g.window()
    };
    report(&g, "tray");
    let editor = open(1);
    report(&g, "editor with 12 MP");
    post(editor, WM_CLOSE, 0, 0);
    report(&g, "editor closed");
    let info = open(2);
    report(&g, "file info");
    post(info, WM_CLOSE, 0, 0);
    report(&g, "file info closed");
    post(hidden, WM_SHOW, 0, 0);
    let main = g.window();
    report(&g, "Audio page");
    post(main, WM_CLOSE, 0, 0);
    report(&g, "all closed");
    let _ = std::fs::remove_dir_all(photo_.parent().unwrap());
}

impl Gdra {
    fn handle(&self) -> HANDLE { HANDLE(self.process.as_raw_handle()) }
    fn state(&self) -> String {
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let mut t = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut threads = 0;
        // SAFETY: both structures are as large as they say.
        unsafe {
            GetProcessMemoryInfo(self.handle(), (&raw mut m).cast(), m.cb).unwrap();
            let all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
            let mut more = Thread32First(all, &mut t);
            while more.is_ok() { threads += (t.th32OwnerProcessID == self.process.id()) as u32; more = Thread32Next(all, &mut t); }
            let _ = CloseHandle(all);
        }
        let mb = |b: usize| b as f64 / 1048576.0;
        format!("private working set {:.1} MB, private bytes {:.1} MB, {threads} threads", mb(m.PrivateWorkingSetSize), mb(m.PrivateUsage))
    }
    /// Milliseconds used so far.
    fn cpu(&self) -> f64 {
        let mut t = [FILETIME::default(); 4];
        let [a, b, kernel, user] = &mut t;
        // SAFETY: four places for four times.
        unsafe { GetProcessTimes(self.handle(), a, b, kernel, user).unwrap(); }
        t[2..].iter().map(|t| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 10_000.0).sum()
    }
}
