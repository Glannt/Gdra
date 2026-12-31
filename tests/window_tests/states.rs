//! States that a user meets less often: a module that is off, a damaged settings file, an empty page, several images in
//! the editor, a suspicious image, a notice whose time is over, the tray icon.
use super::{*, measure::has_child};
use windows::Win32::UI::Shell::NIN_SELECT;

/// The files that stand for the selection, and their folder.
fn picked(test: &str, names: &[&str]) -> (common::Dir, Vec<String>) {
    let dir = folder(test);
    let args = names.iter().flat_map(|n| ["--pick".into(), dir.join(n).to_str().unwrap().into()]).collect();
    (dir, args)
}
fn strs(list: &[String]) -> Vec<&str> { list.iter().map(String::as_str).collect() }
fn is_on(r: &Reader, w: HWND, name: &str) -> bool { unsafe { toggle(&r.get(w, UIA_ButtonControlTypeId, name)).CurrentToggleState().unwrap() == ToggleState_On } }

#[test]
fn a_module_that_is_off_says_so_and_stays_off() {
    if !hidden("states::a_module_that_is_off_says_so_and_stays_off") { return; }
    unsafe { no_ffmpeg(); } // this process runs one test
    let (dir, args) = picked("off", &["song.wav"]);
    std::fs::write(dir.join("song.wav"), b"RIFF\0\0\0\0WAVEfmt ").unwrap();
    let mut g = Gdra::start("off", "page=audio\nwheel_season=0\n", &strs(&args));
    let (r, w) = (Reader::new(), g.window());
    let says = |w| unsafe { r.get(w, UIA_TabItemControlTypeId, "Audio").cast::<IUIAutomationElement6>().unwrap().CurrentFullDescription().unwrap().to_string() };
    assert_eq!((is_on(&r, w, "Audio"), says(w)), (true, String::new()));
    unsafe { toggle(&r.get(w, UIA_ButtonControlTypeId, "Audio")).Toggle().unwrap(); }
    g.wait_saved("module.audio=0");
    wait("Off", || (says(w) == "Off").then_some(()));
    assert!(!unsafe { r.get(w, UIA_ButtonControlTypeId, "Open source page").CurrentIsEnabled() }.unwrap().as_bool(), "its cards are disabled");
    // Where MP3 was, the next wheel has nothing: a click there only closes it.
    post(g.hidden(), WM_INPUT, SHORTCUT, 0);
    click(wheel(), 200, 80);
    no_wheel();
    std::thread::sleep(Duration::from_millis(500));
    assert!(other(w).is_none() && !g.dir.join("jobs.tsv").exists(), "nothing ran and nothing asks for FFmpeg");
    g.again();
    let w = g.window();
    assert_eq!((is_on(&r, w, "Audio"), says(w)), (false, "Off".into()), "after a restart");
}

#[test]
fn a_damaged_settings_file_is_told_and_kept() {
    if !hidden("states::a_damaged_settings_file_is_told_and_kept") { return; }
    let dir = folder("damaged");
    std::fs::write(dir.join("settings.txt"), "not the settings of Gdra").unwrap();
    let g = Gdra { process: run(Path::new(env!("CARGO_BIN_EXE_gdra")), &dir, &[]), dir: dir.clone() };
    let (r, first) = (Reader::new(), g.window());
    // In the language of Windows, whichever that is.
    let texts = ["The settings file was damaged, so Gdra started with default settings. A copy of the old file was kept.", "Tệp cài đặt bị hỏng nên Gdra dùng cài đặt mặc định. Bản cũ vẫn được giữ lại."];
    // The guide opens too, because the default settings know no earlier start, and either window can be the first one found.
    let (t, mut seen) = (Instant::now(), Vec::new());
    while !seen.iter().any(|n: &String| texts.contains(&&**n)) {
        assert!(t.elapsed() < Duration::from_secs(15), "waited for the info bar, there was {seen:?}");
        seen = [Some(first), other(first)].into_iter().flatten().flat_map(|w| names(&r, w, UIA_TextControlTypeId)).collect();
        std::thread::sleep(Duration::from_millis(10));
    }
    let kept = std::fs::read_dir(&g.dir).unwrap().map(|e| e.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("settings.bad-")).expect("a copy");
    assert_eq!(std::fs::read(kept).unwrap(), b"not the settings of Gdra");
}

#[test]
fn an_empty_images_page_starts_nothing_and_the_list_survives_closing() {
    if !hidden("states::an_empty_images_page_starts_nothing_and_the_list_survives_closing") { return; }
    let (dir, args) = picked("empty", &["a.png", "b.png"]);
    for n in ["a.png", "b.png"] { photo(&dir.join(n), 64, 48); }
    let g = Gdra::start("empty", "page=images\nauto_scan=0\n", &strs(&args));
    let (r, w) = (Reader::new(), g.window());
    r.get(w, UIA_TextControlTypeId, "Drop images or folders here");
    r.get(w, UIA_TextControlTypeId, "Output folder");
    let compare = |w| r.all(w).iter().any(|e| unsafe { e.CurrentName() }.is_ok_and(|n| n == "Compare"));
    assert!(!compare(w) && !has_child(g.process.id()), "no preview and no worker");
    assert!(!unsafe { r.get(w, UIA_ButtonControlTypeId, "Compress").CurrentIsEnabled() }.unwrap().as_bool());
    press(&r, w, "Add images");
    r.get(w, UIA_TextControlTypeId, "2 images");
    g.close();
    post(g.hidden(), WM_SHOW, 0, 0);
    r.get(g.window(), UIA_TextControlTypeId, "2 images");
}

#[test]
fn several_images_are_edited_as_one_job() {
    if !hidden("states::several_images_are_edited_as_one_job") { return; }
    let (dir, args) = picked("many", &["a.png", "b.png"]);
    let g = Gdra::start("many", "wheel_season=0\nwheel_order=tool.image.edit\n", &[&["--minimized"], &strs(&args)[..]].concat());
    for n in ["a.png", "b.png"] { photo(&dir.join(n), 32, 24); }
    let r = Reader::new();
    post(g.hidden(), WM_INPUT, SHORTCUT, 0);
    let w = wheel();
    post(g.hidden(), WM_INPUT, NEXT_RING, 0);
    unsafe { SendMessageW(g.hidden(), WM_NULL, None, None); }
    std::thread::sleep(Duration::from_millis(400)); // the ring turns
    click(w, 200, 80);
    let editor = window_with(&r, "2 images, first one shown");
    unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(editor, UIA_RadioButtonControlTypeId, "90°"), UIA_SelectionItemPatternId).Select().unwrap(); }
    wait("the button", || unsafe { r.get(editor, UIA_ButtonControlTypeId, "Apply to 2 images").CurrentIsEnabled() }.unwrap().as_bool().then_some(()));
    press(&r, editor, "Apply to 2 images");
    gone(editor);
    assert_eq!(g.wait_jobs(1).2, 2, "one job for both");
    for n in ["a", "b"] { assert_eq!(image::image_dimensions(dir.join(format!("{n}-edited.png"))).unwrap(), (24, 32)); }
}

#[test]
fn a_suspicious_image_is_marked_explained_and_still_converted() {
    if !hidden("states::a_suspicious_image_is_marked_explained_and_still_converted") { return; }
    let dir = folder("odd");
    photo(&dir.join("a.png"), 32, 24);
    let odd = dir.join("odd.jpg");
    std::fs::rename(dir.join("a.png"), &odd).unwrap();
    let g = Gdra::start("odd", "keep_format=0\nconvert_format=webp\nnotifications=0\n", &[odd.to_str().unwrap()]);
    let (r, main) = (Reader::new(), g.window());
    with_part(&r, main, UIA_ListItemControlTypeId, "Suspicious");
    unsafe { r.get(main, UIA_ListControlTypeId, "Images to convert").SetFocus().unwrap(); }
    let info = || { for k in [0x24, 0x0D] { post(main, WM_KEYDOWN, k, 0); } window_with(&r, "Path") }; // Home, Enter
    let first = info();
    let why = wait("the reasons", || names(&r, first, UIA_TextControlTypeId).into_iter().find(|n| n.starts_with("Suspicious, ")));
    let (points, reasons) = why["Suspicious, ".len()..].split_once(" points\n").unwrap();
    assert!(points.parse::<u32>().unwrap() > 0 && reasons.len() > 5, "{why}");
    post(first, WM_KEYDOWN, 0x1B, 0);
    gone(first);
    press(&r, main, "Convert 1 image");
    with_part(&r, main, UIA_TextControlTypeId, "1 image done");
    let made = dir.join("converted").join("odd.webp");
    assert!(made.exists());
    unsafe { r.get(main, UIA_ListControlTypeId, "Images to convert").SetFocus().unwrap(); }
    let second = info();
    for text in ["Done", "Output", made.to_str().unwrap(), "Output size"] { r.get(second, UIA_TextControlTypeId, text); }
    r.get(second, UIA_ButtonControlTypeId, "Show: Output");
}

/// No path, no English and no words of a library, wherever the user looks.
#[test]
fn a_damaged_image_says_why_in_vietnamese() {
    if !hidden("states::a_damaged_image_says_why_in_vietnamese") { return; }
    let dir = folder("broken");
    photo(&dir.join("half.png"), 64, 48);
    let whole = std::fs::read(dir.join("half.png")).unwrap();
    std::fs::write(dir.join("half.png"), &whole[..whole.len() / 2]).unwrap();
    let g = Gdra::start("broken", "lang=vi\nkeep_format=0\nconvert_format=webp\n", &[dir.join("half.png").to_str().unwrap()]);
    let (r, main) = (Reader::new(), g.window());
    let why = "Ảnh hỏng hoặc không được hỗ trợ";
    press(&r, main, "Chuyển đổi 1 ảnh");
    let notice = wait("the notice", || other(main));
    assert_eq!(with_part(&r, notice, UIA_TextControlTypeId, "half.png: "), format!("half.png: {why}"));
    assert!(with_part(&r, main, UIA_ListItemControlTypeId, "Lỗi").contains(why));
    r.get(main, UIA_TextControlTypeId, &format!("Không xem trước được: {why}"));
    open_page(&r, main, "Hoạt động");
    assert_eq!(with_part(&r, main, UIA_TextControlTypeId, "half.png: "), format!("half.png: {why}"));
}

#[test]
fn a_shortcut_is_turned_off_and_reset() {
    if !hidden("states::a_shortcut_is_turned_off_and_reset") { return; }
    let g = Gdra::start("reset", "page=files\n", &[]);
    let (main, r) = (g.window(), Reader::new());
    let edit = || { press(&r, main, "Edit shortcut"); wait("the dialog", || other(main)) };
    let dialog = edit();
    press(&r, dialog, "Turn off");
    g.wait_saved("hotkeys=3:32;0:0;0:0;0:0");
    gone(dialog);
    let dialog = edit();
    post(g.hidden(), WM_INPUT, RECORDED, 0x41 << 32 | 4); // Shift+A
    r.get(dialog, UIA_TextControlTypeId, "Add Ctrl, Alt or Win");
    assert!(!unsafe { r.get(dialog, UIA_ButtonControlTypeId, "Save").CurrentIsEnabled() }.unwrap().as_bool());
    press(&r, dialog, "Reset");
    r.get(dialog, UIA_TextControlTypeId, "V");
    press(&r, dialog, "Save");
    gone(dialog);
    wait("the default", || (!g.saved().contains("hotkeys=3:32;0:0")).then_some(()));
}

/// The pointer that stops the clock cannot be on an invisible desktop.
#[test]
fn a_notice_goes_after_ten_seconds() {
    if !hidden("states::a_notice_goes_after_ten_seconds") { return; }
    let g = Gdra::start("life", "", &["--minimized"]);
    post(g.hidden(), WM_INPUT, SHORTCUT, 2);
    g.window();
    let t = Instant::now();
    wait("the notice to go", || find(w!("Gdra.Window")).is_none().then_some(()));
    assert!((9_500..11_500).contains(&t.elapsed().as_millis()), "{:?}", t.elapsed());
}

#[test]
fn the_tray_icon_opens_the_last_page_and_the_guide() {
    if !hidden("states::the_tray_icon_opens_the_last_page_and_the_guide") { return; }
    let g = Gdra::start("icon", "page=scan\n", &["--minimized"]);
    let (hidden, r) = (g.hidden(), Reader::new());
    post(hidden, WM_TRAY, 0, NIN_SELECT as isize);
    let main = g.window();
    assert!(unsafe { pattern::<IUIAutomationSelectionItemPattern>(&r.get(main, UIA_TabItemControlTypeId, "Image scan"), UIA_SelectionItemPatternId).CurrentIsSelected() }.unwrap().as_bool());
    let menu = |keys: &[u16]| {
        post(hidden, WM_TRAY, 0, WM_CONTEXTMENU as isize);
        wait("the menu", || find(w!("#32768")).filter(|m| unsafe { IsWindowVisible(*m) }.as_bool()));
        for k in keys { post(hidden, WM_KEYDOWN, *k as usize, 0); }
        wait("the menu to go", || find(w!("#32768")).is_none_or(|m| !unsafe { IsWindowVisible(m) }.as_bool()).then_some(()));
    };
    menu(&[0x1B]);
    assert!(other(main).is_none(), "Esc chooses nothing");
    menu(&[VK_UP.0, VK_UP.0, VK_UP.0, VK_RETURN.0]);
    let guide = window_with(&r, "Gdra works inside Explorer");
    post(guide, WM_KEYDOWN, 0x1B, 0);
    gone(guide);
}
