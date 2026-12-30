//! The program that stays: one hidden window for the tray icon, for news from other threads and processes and for
//! changes of Windows itself; it does what pages asked for (`app::Command`). Its thread owns all windows and sleeps in
//! `GetMessageW`.
use crate::{app::{App, Command}, domain::{context::{FileKind, Item as FileItem}, menu as explorer, menu::Place}, security, shortcuts, ui::{dialog::SavePreset, guide::Guide, i18n::Lang, main_window::MainWindow, window}, win::{WM_INPUT, WM_SHOW, WM_TRAY, WM_WORK, hooks::Signal, menu::{self, Item, Spot}, process::{self, Sent}, system, tray::{self, Tray}, verb::{self, Call}}};
use std::{cell::{Cell, RefCell}, ffi::OsString, path::PathBuf, rc::Rc, sync::{Arc, atomic::{AtomicBool, Ordering::SeqCst}}};
use windows::{Win32::{Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM}, System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::{NIN_SELECT, NINF_KEY}, WindowsAndMessaging::*}}, core::{HSTRING, PCWSTR, w}};

/// Class of the hidden window. A second Gdra looks for it, but never for that of an isolated run.
const CLASS: &str = "Gdra.Resident";
const ISOLATED: &str = "Gdra.Isolated";

/// For tests and measuring, beside a running Gdra: no single instance, tray icon, registry or saved user data.
const ISOLATED_ARG: &str = "--isolated";
/// An isolated run with this has an Explorer menu, but only for file types that do not exist (`menu::TRIAL`).
const TRIAL_ARG: &str = "--menu";
const TRIAL_MUTEX: &str = "Local\\Gdra.MenuTrial";
/// For the uninstaller.
pub const REMOVE_MENU: &str = "--remove-menu";

#[derive(Default, PartialEq, Debug)]
struct Options {
    /// The data folder of an isolated run.
    isolated: Option<PathBuf>,
    minimized: bool,
    /// COM started it, because an item of the Explorer menu was chosen.
    called: bool,
    trial: bool,
    /// Debug builds: opens the main window with its corner here, never in front and without the focus.
    at: Option<(i32, i32)>,
    /// Debug builds: opens the gallery of controls instead.
    gallery: bool,
    /// Debug builds: these count as selected in Explorer, and as chosen in a file dialog, in an isolated run.
    pick: Vec<PathBuf>,
    /// To add to the Images page.
    files: Vec<PathBuf>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, &'static str> {
        let (mut o, mut isolated, mut data) = (Self::default(), false, None);
        while let Some(a) = args.next() {
            match a.to_str() {
                Some(ISOLATED_ARG) => isolated = true,
                Some("--data") => data = args.next().map(PathBuf::from),
                Some(system::MINIMIZED) => o.minimized = true,
                Some("-Embedding" | "/Embedding") => o.called = true,
                Some(TRIAL_ARG) => o.trial = true,
                #[cfg(debug_assertions)]
                Some("--at") => o.at = args.next().and_then(|v| { let v = v.into_string().ok()?; let (x, y) = v.split_once(',')?; Some((x.parse().ok()?, y.parse().ok()?)) }),
                #[cfg(debug_assertions)]
                Some("--gallery") => o.gallery = true,
                #[cfg(debug_assertions)]
                Some("--pick") => o.pick.extend(args.next().map(PathBuf::from)),
                _ if a.to_string_lossy().starts_with('-') => {} // from another version
                // The folder of the user may be another than that of the first Gdra.
                _ => o.files.extend(std::path::absolute(&a)),
            }
        }
        match (isolated, data) {
            (true, None) => Err("--isolated needs --data <folder>"),
            (true, data) => { o.isolated = data; Ok(o) }
            (false, _) => { o.trial = false; Ok(o) }
        }
    }
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    /// An isolated run must not touch the registry.
    static ALONE: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    /// Where the Explorer menu is written, and the arguments of its command. An isolated run without a trial has none.
    static MENU: RefCell<Option<(Place, String)>> = const { RefCell::new(None) };
    static SERVER: RefCell<Option<verb::Server>> = const { RefCell::new(None) };
}

/// `WM_WORK` is on its way.
static WOKEN: AtomicBool = AtomicBool::new(false);

/// Runs until the user exits; the result is the exit code.
pub fn main(args: impl Iterator<Item = OsString>) -> i32 {
    let options = match Options::parse(args) { Ok(o) => o, Err(e) => { eprintln!("{e}"); return 2 } };
    let mutex = if options.trial { Some(TRIAL_MUTEX) } else { options.isolated.is_none().then_some(process::MUTEX) };
    if let Some(name) = mutex && !process::is_first(name) {
        if options.called { return pass_on(&options); }
        if !options.trial { process::show_first(CLASS, &options.files); }
        return 0;
    }
    match run(options) { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } }
}

fn run(o: Options) -> windows::core::Result<()> {
    let isolated = o.isolated.is_some();
    ALONE.set(isolated);
    // SAFETY: no other thread runs yet. The workers get it, too, so none of them sees the FFmpeg that the user has in Gdra.
    if let Some(dir) = &o.isolated { unsafe { std::env::set_var("LOCALAPPDATA", dir.join("local")); } }
    let hidden = hidden_window(if isolated { ISOLATED } else { CLASS })?;
    let target = hidden.0 as isize;
    // Thousands of answers at once need one look, or the windows would fall behind and the answers pile up.
    let notify = Arc::new(move || if !WOKEN.swap(true, SeqCst) {
        // SAFETY: only posts; when the window is gone nothing happens.
        if unsafe { PostMessageW(Some(HWND(target as _)), WM_WORK, WPARAM(0), LPARAM(0)) }.is_err() { WOKEN.store(false, SeqCst); }
    });
    MENU.set(match &o.isolated {
        None => Some((explorer::PLACE, String::new())),
        Some(dir) => o.trial.then(|| (explorer::TRIAL, format!("{ISOLATED_ARG} --data \"{}\" {TRIAL_ARG}", dir.display()))),
    });
    let mut app = App::open(&o.isolated.unwrap_or_else(security::data_dir), std::env::current_exe().unwrap_or_default(), notify);
    let hide = o.minimized || o.called || app.store.settings().flag("start_minimized");
    if let Some((x, y)) = o.at { move_to(&mut app, x, y); }
    window::start(app, o.at.is_some());
    if !isolated { TRAY.set(Some(Tray::new(hidden, &tip()))); }
    shortcuts::start(hidden, o.pick);
    set_menu(true);
    // Also when the menu was there but should not be: Explorer waits for an answer.
    if o.called { serve(); }
    if o.gallery { show_gallery(); } else if !o.files.is_empty() { add(o.files); } else if !hide { show_main(None); }
    let mut m = MSG::default();
    // SAFETY: the message loop of this thread. `TranslateMessage` is for the text boxes.
    unsafe {
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

fn hidden_window(class: &str) -> windows::core::Result<HWND> {
    let name = HSTRING::from(class);
    // SAFETY: plain window calls; `name` outlives them.
    unsafe {
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let exe = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: exe.into(), lpszClassName: PCWSTR(name.as_ptr()), ..Default::default() });
        // Not a message-only window: those do not hear that the theme changed or the taskbar came back.
        let window = CreateWindowExW(WS_EX_TOOLWINDOW, &name, w!("Gdra"), WS_POPUP, 0, 0, 0, 0, None, None, Some(exe.into()), None)?;
        // When Gdra runs as administrator, a normal second one and Explorer must still reach it.
        for m in [WM_SHOW, TASKBAR_CREATED.get()] { let _ = ChangeWindowMessageFilterEx(window, m, MSGFLT_ALLOW, None); }
        Ok(window)
    }
}

/// Moves the saved place of the main window, so that `--at` needs no path of its own.
fn move_to(app: &mut App, x: i32, y: i32) {
    use crate::domain::settings::Window;
    let at = app.store.settings().window().unwrap_or(Window { x, y, w: 1120.0, h: 700.0, scale: 1.0, maximized: false });
    app.store.set("window", &Window { x, y, maximized: false, ..at }.to_string());
}

#[cfg(debug_assertions)]
fn show_gallery() {
    use crate::ui::gallery::{Gallery, spec};
    if let Some(spec) = window::app(|a| spec(a)) { let _ = window::open(spec, Box::new(Gallery::default())); }
}
#[cfg(not(debug_assertions))]
fn show_gallery() {}

pub fn is_isolated() -> bool { ALONE.get() }

/// Opens the main window, on `page` or where the user left it.
pub fn show_main(page: Option<&str>) {
    let Some(spec) = window::app(|a| {
        if let Some(p) = page { a.store.set("page", p); }
        a.windows.starts_gdra = !ALONE.get() && system::starts_with_windows();
        MainWindow::spec(a)
    }) else { return };
    let _ = window::open(spec, Box::new(MainWindow::default()));
    if page.is_some() { window::update_all(); }
    if window::app(|a| a.store.settings().flag("onboarded")) == Some(false) { show_guide(); }
    shortcuts::tell_of_quarantine();
}

fn show_guide() { let _ = window::open(Guide::spec(), Box::new(Guide)); }

/// Files from a command line.
fn add(files: Vec<PathBuf>) {
    window::app(|a| a.drop_images(files));
    show_main(Some("images"));
}

fn paused() -> bool { window::app(|a| !a.module_on("wheel")).unwrap_or(false) }
fn tip() -> String { if paused() { window::lang().tr("Gdra, wheel paused", "Gdra, đang tạm dừng") } else { "Gdra" }.into() }

// ---- tray menu

#[derive(Clone, Copy, PartialEq, Debug)]
enum Choice { State, Line, Open, Activity, Settings, Guide, Pause, Exit }

fn tray_menu(l: Lang, paused: bool) -> Vec<(Choice, Item)> {
    let line = || (Choice::Line, Item::default());
    let state = if paused { l.tr("Wheel is paused", "Vòng thao tác đang tạm dừng") } else { l.tr("Gdra is ready", "Gdra đang sẵn sàng") };
    let pause = if paused { l.tr("Resume wheel", "Bật lại vòng thao tác") } else { l.tr("Pause wheel", "Tạm dừng vòng thao tác") };
    vec![
        (Choice::State, Item { off: true, ..Item::new(state) }),
        line(),
        (Choice::Open, Item { main: true, ..Item::new(l.tr("Open Gdra", "Mở Gdra")) }),
        (Choice::Activity, Item::new(l.tr("Activity", "Hoạt động"))),
        (Choice::Settings, Item::new(l.tr("Settings", "Cài đặt"))),
        (Choice::Guide, Item::new(l.tr("How to use", "Cách dùng"))),
        line(),
        (Choice::Pause, Item::new(pause)),
        (Choice::Exit, Item::new(l.tr("Exit", "Thoát"))),
    ]
}

/// `x`, `y`: where Windows says the icon was used.
fn show_tray_menu(hidden: HWND, x: i32, y: i32) {
    let icon = TRAY.with_borrow(|t| t.as_ref().and_then(Tray::place)).unwrap_or(RECT { left: x, top: y, right: x + 1, bottom: y + 1 });
    let (choices, items): (Vec<_>, Vec<_>) = tray_menu(window::lang(), paused()).into_iter().unzip();
    let spot: Spot = tray::menu_spot(icon, &system::monitors());
    match menu::popup(hidden, &items, spot).map(|i| choices[i]) {
        Some(Choice::Open) => show_main(None),
        Some(Choice::Activity) => show_main(Some("activity")),
        Some(Choice::Settings) => show_main(Some("general")),
        Some(Choice::Guide) => show_guide(),
        Some(Choice::Pause) => { let on = paused(); window::app(|a| a.set_module("wheel", on)); }
        Some(Choice::Exit) if !shortcuts::ask_to_stop() => leave(),
        _ => {}
    }
}

/// Ends the program.
pub fn leave() {
    end();
    // SAFETY: ends the loop of this thread; Windows takes the hidden window with it.
    unsafe { PostQuitMessage(0); }
}

/// Saves the windows and ends the workers, so that no temp file stays behind.
fn end() {
    shortcuts::stop();
    SERVER.set(None);
    window::close_all();
    window::app(|a| { a.jobs.stop(); a.scan.stop(); a.ffmpeg.stop(); });
    TRAY.set(None);
}

// ---- commands of the pages

fn work() {
    for c in window::app(App::take_commands).unwrap_or_default() {
        match c {
            Command::Look => { window::refresh(); set_tip(); set_menu(false); }
            Command::Modules => { set_menu(false); window::update_all(); set_tip(); shortcuts::set_hooks(); }
            Command::StartWithWindows(on) => {
                let done = ALONE.get() || std::env::current_exe().is_ok_and(|exe| system::start_with_windows(on, &exe));
                if done { window::app(|a| a.windows.starts_gdra = on); }
                window::update_all();
            }
            Command::Open(_) | Command::Licences if is_isolated() => {} // they would open on the desktop of the user
            Command::Open(path) => system::open(&path),
            Command::Licences => open_licences(),
            Command::Guide => show_guide(),
            Command::Info(path) => shortcuts::show_info(FileItem { name: path.file_name().unwrap_or_default().to_string_lossy().into(), path, kind: FileKind::Image }),
            Command::EditShortcut(which) => shortcuts::edit(which),
            Command::ClearHistory => shortcuts::ask_to_clear(),
            Command::Choose(what) => shortcuts::choose(what),
            Command::Convert { only_selected } => shortcuts::convert(only_selected),
            Command::SavePreset => { let _ = window::open(SavePreset::spec(), Box::new(SavePreset::default())); }
            Command::TakeOut { stored, delete } => shortcuts::ask_to_take_out(stored, delete),
            Command::Files(files) => add(files),
            Command::Keys => shortcuts::set_hooks(),
            Command::Do(act) => shortcuts::act(act),
            Command::Picked(d, files) => shortcuts::picked(d, files),
        }
    }
    shortcuts::work();
}

// ---- the Explorer menu

/// Makes the Explorer menu what the settings say. At the `start` of Gdra a menu that is off is left alone.
fn set_menu(start: bool) {
    let Some((place, args)) = MENU.with_borrow(Clone::clone) else { return };
    let vietnamese = window::lang() == Lang::Vi;
    let Some((on, keys)) = window::app(|a| {
        let on = a.module_on("menu");
        let exe = std::env::current_exe().unwrap_or_default().display().to_string();
        (on, if on { place.keys(&exe, &args, vietnamese, |m| a.module_on(m)) } else { Vec::new() })
    }) else { return };
    if start && !on { return; }
    if !verb::is_written(&place, &keys) {
        let done = verb::write(&place, &keys);
        if !is_isolated() { verb::tell_explorer(); }
        // As `std` writes it, with the number that `Reason::parse` knows.
        window::app(|a| a.menu_error = done.as_ref().err().map(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF).to_string()));
        if done.is_err() && on {
            window::app(|a| a.set_flag("module.menu", false));
            SERVER.set(None);
            return window::update_all();
        }
    }
    if on { serve(); } else { SERVER.set(None); }
}

/// Without it, Explorer starts a second Gdra, which passes the choice on.
fn serve() {
    let Some((place, _)) = MENU.with_borrow(Clone::clone) else { return };
    SERVER.with_borrow_mut(|s| if s.is_none() { *s = verb::serve(&place, shortcuts::called).ok(); });
}

/// Another Gdra runs, but COM did not find the menu there: it is just starting, or runs as administrator and Explorer
/// does not. Takes the choice and gives it to that one.
fn pass_on(o: &Options) -> i32 {
    /// Milliseconds for COM to come with the choice, and to hear that it was taken.
    const COMING: u32 = 30_000;
    const DONE: u32 = 100;
    let place = if o.trial { explorer::TRIAL } else { explorer::PLACE };
    let class = if o.trial { ISOLATED } else { CLASS };
    // SAFETY: a timer without a window; the loop below gets its message.
    let wait = |ms| unsafe { SetTimer(None, 0, ms, None) };
    let (calls, timer) = (Rc::new(RefCell::new(Vec::<Call>::new())), Rc::new(Cell::new(wait(COMING))));
    let (taken, ends) = (calls.clone(), timer.clone());
    let Ok(server) = verb::serve(&place, move |c| { taken.borrow_mut().push(c); ends.set(wait(DONE)); }) else { return 1 };
    let mut m = MSG::default();
    // SAFETY: the message loop of this thread.
    unsafe { while GetMessageW(&mut m, None, 0, 0).0 > 0 && !(m.message == WM_TIMER && m.hwnd.is_invalid() && m.wParam.0 == timer.get()) { DispatchMessageW(&m); } }
    drop(server);
    // Every one is passed on, also after one was refused.
    let refused = calls.take().iter().filter(|c| !process::pass_on(class, c)).count() > 0;
    if refused && !o.trial {
        let setting = crate::app::store::Store::open(&security::data_dir()).settings().get("lang").to_string();
        let text = Lang::of(&setting).tr("Gdra is running as administrator, so the Explorer menu cannot reach it. Exit Gdra from the tray and start it again without administrator rights.", "Gdra đang chạy với quyền quản trị nên menu Explorer không gửi được tệp. Hãy thoát Gdra ở khay hệ thống rồi mở lại bình thường.");
        // SAFETY: a plain message.
        unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Gdra"), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND); }
    }
    refused as i32
}

/// Removes the menu when it is that of this copy; another one may be in use. The result is the exit code.
pub fn remove_menu() -> i32 {
    let ours = std::env::current_exe().is_ok_and(|exe| verb::command(&explorer::PLACE).is_some_and(|c| c.to_lowercase() == explorer::command(&exe.display().to_string(), "").to_lowercase()));
    if !ours { return 0; }
    let removed = verb::remove(&explorer::PLACE).is_ok();
    verb::tell_explorer();
    !removed as i32
}

fn set_tip() { let tip = tip(); TRAY.with_borrow_mut(|t| if let Some(t) = t { t.set_tip(&tip); }); }

/// The notices built into the exe (build.rs), written to a temp file and opened in the text editor.
fn open_licences() {
    let path = std::env::temp_dir().join("Gdra-THIRD-PARTY-LICENSES.txt");
    if std::fs::write(&path, licences()).is_ok() { system::open(&path); }
}
fn licences() -> Vec<u8> { miniz_oxide::inflate::decompress_to_vec(include_bytes!(concat!(env!("OUT_DIR"), "/licenses.deflate"))).unwrap_or_default() }

const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

unsafe extern "system" fn procedure(hwnd: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        // Taken back before the look, not after: what comes meanwhile gets a message of its own.
        WM_WORK => { WOKEN.swap(false, SeqCst); work() }
        WM_SHOW => show_main(None),
        WM_COPYDATA => {
            // SAFETY: this is that message.
            match unsafe { process::sent(l) } {
                Some(Sent::Files(files)) => { window::app(|a| a.later(Command::Files(files))); }
                Some(Sent::Call(c)) => shortcuts::called(c),
                None => return LRESULT(0),
            }
            return LRESULT(1);
        }
        WM_INPUT => if let Some(s) = Signal::unpack(w, l) { shortcuts::signal(s); },
        WM_TIMER => shortcuts::timer(w.0),
        WM_TRAY => match l.0 as u32 & 0xFFFF {
            NIN_SELECT | NIN_KEYSELECT => show_main(None),
            WM_CONTEXTMENU => show_tray_menu(hwnd, w.0 as i16 as i32, (w.0 >> 16) as i16 as i32),
            _ => {}
        },
        // Theme, contrast, transparency, language, wallpaper: too many names to tell apart, and it is cheap.
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => { window::refresh(); set_tip(); }
        WM_ENDSESSION if w.0 != 0 => end(),
        _ if m == TASKBAR_CREATED.get() && m != 0 => TRAY.with_borrow(|t| if let Some(t) = t { t.show(); }),
        // SAFETY: the values Windows gave.
        _ => return unsafe { DefWindowProcW(hwnd, m, w, l) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, &'static str> { Options::parse(args.iter().map(OsString::from)) }

    #[test]
    fn an_isolated_run_always_has_its_own_folder() {
        assert_eq!(parse(&["--isolated", "--data", "D:\\t"]).unwrap().isolated, Some("D:\\t".into()));
        assert!(parse(&["--isolated"]).is_err() && parse(&["--data", "D:\\t", "--isolated"]).is_ok() && parse(&["--isolated", "--data"]).is_err());
        assert_eq!(parse(&["--data", "D:\\t"]).unwrap(), Options::default(), "alone it means nothing, so nobody edits the wrong settings");
        assert!(parse(&["--minimized"]).unwrap().minimized);
        assert!(!parse(&["--menu"]).unwrap().trial && parse(&["--menu", "--isolated", "--data", "D:\\t"]).unwrap().trial, "never beside the settings of the user");
        let o = parse(&["-Embedding", "D:\\a b.png", "--later", "c.png"]).unwrap();
        assert!(o.called);
        assert_eq!(o.files, [PathBuf::from("D:\\a b.png"), std::env::current_dir().unwrap().join("c.png")]);
    }

    #[test]
    fn the_tray_menu_offers_what_applies_now() {
        let texts = |paused| tray_menu(Lang::Vi, paused).into_iter().map(|(_, i)| i.text).collect::<Vec<_>>();
        assert_eq!(texts(false), ["Gdra đang sẵn sàng", "", "Mở Gdra", "Hoạt động", "Cài đặt", "Cách dùng", "", "Tạm dừng vòng thao tác", "Thoát"]);
        assert_eq!((texts(true)[0].as_str(), texts(true)[7].as_str()), ("Vòng thao tác đang tạm dừng", "Bật lại vòng thao tác"));
    }

    #[test]
    fn licences_are_built_in() {
        let text = String::from_utf8(licences()).unwrap();
        assert!(text.contains("libwebp-sys") && text.contains("rav1e") && text.contains("Permission is hereby granted"));
    }
}
