//! The Explorer menu, with a CLSID and file types that only these tests have (`menu::TRIAL`).
use super::*;
use image_converter::{domain::menu::{Key, TRIAL}, win::verb};
use windows::{Win32::{System::{Com::{CLSCTX_LOCAL_SERVER, CLSIDFromString, COINIT_APARTMENTTHREADED, CoTaskMemFree, CoUninitialize},
        Threading::{OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess}},
    UI::Shell::{BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFOEX, Common::ITEMIDLIST, IContextMenu, IContextMenu3, IExecuteCommand, IInitializeCommand, IObjectWithSelection, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHParseDisplayName}}, core::PCSTR};

/// Removes the trial menu, whatever happens. In both processes of a test: the one on the desktop may be ended from outside.
/// There is one trial menu, so one test at a time.
pub struct NoMenu { _turn: std::sync::MutexGuard<'static, ()> }
impl NoMenu {
    pub fn new() -> Self {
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
pub fn choose(files: &[PathBuf], item: Option<&str>, before: impl FnOnce() + Send) -> (Vec<String>, Instant) {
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
    pub fn wait_jobs(&self, n: usize) -> (String, String, usize) { wait("the job", || { let j = self.jobs(); assert!(j.len() <= n, "{j:?}"); (j.len() == n).then(|| j[n - 1].clone()) }) }
}
pub fn trial_keys(exe: &Path, dir: &Path) -> Vec<Key> { TRIAL.keys(&exe.display().to_string(), &format!("--isolated --data \"{}\" --menu", dir.display()), false, |_| true) }
pub fn trial_files(dir: &Path, n: usize) -> Vec<PathBuf> {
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
    if !hidden("explorer_menu::the_explorer_menu_comes_works_and_goes") { return; }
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
pub fn start_as_com(exe: &Path, dir: &Path) -> Child {
    let p = run(exe, dir, &["--menu", "-Embedding"]);
    wait("the COM server", || as_explorer(|| unsafe { CoCreateInstance::<_, IExecuteCommand>(&CLSIDFromString(&HSTRING::from(TRIAL.clsid)).unwrap(), None, CLSCTX_LOCAL_SERVER).is_ok() }).then_some(()));
    p
}

/// COM itself starts nothing here: programs that run inside a packaged app write to a registry of their own, which COM
/// does not see. See `explorer_starts_gdra_by_itself`.
#[test]
fn a_start_for_the_explorer_menu_shows_no_window_or_finds_the_gdra_that_runs() {
    let _none = NoMenu::new();
    if !hidden("explorer_menu::a_start_for_the_explorer_menu_shows_no_window_or_finds_the_gdra_that_runs") { return; }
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
    if !hidden("explorer_menu::explorer_starts_gdra_by_itself") { return; }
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
