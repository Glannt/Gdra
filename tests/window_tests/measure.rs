//! Memory, time and CPU of a release build. No tests: they print numbers and run only when asked for.
use super::{*, explorer_menu::{NoMenu, choose, start_as_com, trial_files, trial_keys}};
use image_converter::{domain::menu::TRIAL, win::verb};
use windows::Win32::{Foundation::FILETIME, Graphics::Gdi::UpdateWindow,
    System::{Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next},
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2}, Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetGuiResources, GetProcessHandleCount, GetProcessTimes}}};

/// `GDRA_EXE=<release exe, with backslashes> cargo test --test window_tests -- --ignored measure --nocapture`
#[test]
#[ignore = "measures a release build for a minute"]
fn measure() {
    let exe = std::env::var_os("GDRA_EXE").expect("GDRA_EXE is the release build");
    if !hidden("measure::measure") { return; }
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
    let before = g.cpu();
    std::thread::sleep(Duration::from_secs(10));
    println!("CPU in 10 s in the tray: {:.0} ms", g.cpu() - before);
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
    let (w, r) = (g.window(), Reader::new());
    for name in ["Images", "Audio", "Files and clipboard", "Image scan", "Wheel", "Explorer menu", "Activity", "General"] {
        let at = unsafe { r.get(w, UIA_TabItemControlTypeId, name).CurrentBoundingRectangle() }.unwrap();
        let mut p = POINT { x: at.left + 20, y: at.top + 10 };
        unsafe { let _ = ScreenToClient(w, &mut p); }
        let t = Instant::now();
        for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] { post(w, m, 0, (p.y << 16 | p.x) as isize); }
        r.get(w, UIA_TextControlTypeId, name); // its title; to ask for it takes most of the time
        println!("page {name}: {} ms at most", t.elapsed().as_millis());
    }
}

/// As `measure`, for the wheel, in a fresh process.
#[test]
#[ignore = "measures a release build for half a minute"]
fn measure_wheel() {
    let exe = std::env::var_os("GDRA_EXE").expect("GDRA_EXE is the release build");
    if !hidden("measure::measure_wheel") { return; }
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
    if !hidden("measure::measure_menu") { return; }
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
pub fn has_child(owner: u32) -> bool {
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
    if !hidden("measure::measure_images") { return; }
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
    unsafe { r.get(w, UIA_ListControlTypeId, "Images to convert").SetFocus().unwrap(); }
    let t = Instant::now();
    for k in [0x24, 0x0D] { post(w, WM_KEYDOWN, k, 0); } // Home, Enter
    let info = wait("file info", || other(w));
    let shown = t.elapsed().as_millis();
    r.get(info, UIA_TextControlTypeId, "4000 × 3000 px");
    println!("file info: open after {shown} ms, its facts are there after {} ms", t.elapsed().as_millis());
    report(&g, "file info beside the page");
    for w in [info, w] { post(w, WM_CLOSE, 0, 0); }
    post(g.hidden(), WM_INPUT, DRAG_OPENS, 300 << 32 | 300);
    wheel();
    post(g.hidden(), WM_INPUT, CANCEL, 0);
    no_wheel();
    report(&g, "all closed again");
    let _ = std::fs::remove_dir_all(&dir);
}

/// As `measure`, for the editor with a photo of 12 megapixels, file info and the Audio page. A release build knows no
/// `--pick`, so the trial menu brings the file.
#[test]
#[ignore = "measures a release build for a minute"]
fn measure_tools() {
    let exe = std::env::var_os("GDRA_EXE").expect("GDRA_EXE is the release build");
    let _none = NoMenu::new();
    if !hidden("measure::measure_tools") { return; }
    let exe = Path::new(&exe);
    let report = |g: &Gdra, what: &str| { std::thread::sleep(Duration::from_secs(5)); println!("{what}: {}", g.state()); };
    let g = Gdra::start_exe(exe, "measure-tools", "module.menu=1\nwheel_season=0\npage=audio\nwheel_order=action.info\n", &["--menu", "--minimized"]);
    let (hidden, keys, files) = (g.hidden(), trial_keys(exe, &g.dir), [g.dir.join("DSC_0417.gdratest")]);
    wait("the menu", || verb::is_written(&TRIAL, &keys).then_some(()));
    let jpg = g.dir.join("DSC_0417.jpg");
    photo(&jpg, 4000, 3000);
    std::fs::rename(jpg, &files[0]).unwrap();
    report(&g, "tray");
    choose(&files, Some("Edit…"), || ());
    let editor = g.window();
    Reader::new().get(editor, UIA_TextControlTypeId, "4000 × 3000 → 4000 × 3000 px");
    report(&g, "editor with 12 MP");
    post(editor, WM_CLOSE, 0, 0);
    report(&g, "editor closed");
    choose(&files, Some("All actions…"), || ());
    let w = wheel();
    for _ in 0..2 { post(hidden, WM_INPUT, NEXT_RING, 0); }
    unsafe { SendMessageW(hidden, WM_NULL, None, None); }
    std::thread::sleep(Duration::from_millis(400));
    click(w, 200, 80);
    no_wheel();
    let info = g.window();
    Reader::new().get(info, UIA_TextControlTypeId, "Modified");
    report(&g, "file info");
    post(info, WM_CLOSE, 0, 0);
    report(&g, "file info closed");
    post(hidden, WM_SHOW, 0, 0);
    let main = g.window();
    report(&g, "Audio page");
    post(main, WM_CLOSE, 0, 0);
    report(&g, "all closed");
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
        let mut handles = 0;
        // SAFETY: only asks about the process.
        let [gdi, user] = unsafe { let _ = GetProcessHandleCount(self.handle(), &mut handles); [GR_GDIOBJECTS, GR_USEROBJECTS].map(|k| GetGuiResources(self.handle(), k)) };
        let mb = |b: usize| b as f64 / 1048576.0;
        format!("private working set {:.1} MB, private bytes {:.1} MB, {threads} threads, {handles} handles, {gdi} GDI and {user} user objects", mb(m.PrivateWorkingSetSize), mb(m.PrivateUsage))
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
