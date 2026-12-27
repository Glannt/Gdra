//! The resident and its main window as a user and a screen reader meet them: the real `gdra.exe`, driven through window
//! messages and UI Automation. Every test runs itself again on a desktop that is not on any screen, so nothing shows
//! and nothing takes the focus of whoever works on this PC.
use std::{os::windows::{io::AsRawHandle, process::CommandExt}, path::{Path, PathBuf}, process::{Child, Command}, time::{Duration, Instant}};
use windows::{Win32::{Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::Gdi::{ScreenToClient, UpdateWindow},
    System::{Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx}, Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next}, ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, GetThreadDesktop, GetUserObjectInformationW, UOI_NAME},
        Threading::{CREATE_NO_WINDOW, CreateProcessW, GetCurrentThreadId, GetExitCodeProcess, GetProcessTimes, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject}},
    UI::{Accessibility::*, Input::KeyboardAndMouse::{VK_DOWN, VK_RETURN, VK_UP}, WindowsAndMessaging::*}}, core::{HSTRING, Interface, PCWSTR, PWSTR, w}};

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
    if desktop().starts_with(DESKTOP) { return true; }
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
        std::fs::write(dir.join("settings.txt"), format!("gdra-settings 1\nlang=en\ntheme_mode=dark\n{settings}")).unwrap();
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
            let list = self.0.ElementFromHandle(w).unwrap().FindAll(TreeScope_Descendants, &self.0.ControlViewCondition().unwrap()).unwrap();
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
        assert!(!r.get(w, UIA_ButtonControlTypeId, "How to use").CurrentIsEnabled().unwrap().as_bool(), "disabled until the guide is there");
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
