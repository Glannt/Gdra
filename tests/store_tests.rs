//! Settings and history on disk: upgrade from v0.4.0, and nothing lost when a file is damaged, newer, read-only or was
//! being written when the PC stopped.
use image_converter::{app::{history::History, store::{write_atomic, Notice, Store}}, domain::{context::FileContext, conversion::Compression,
    jobs::{ItemResult, Jobs, Status}, preset, registry, settings::Window}};
use std::{path::{Path, PathBuf}, sync::Arc};

const RON: &str = include_str!("fixtures/app.ron");

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gdra-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    v.sort();
    v
}
fn set_read_only(p: &Path, on: bool) {
    let mut m = std::fs::metadata(p).unwrap().permissions();
    m.set_readonly(on);
    std::fs::set_permissions(p, m).unwrap();
}

#[test]
fn settings_of_v040_are_taken_over_once() {
    for (tag, ron) in [("lf", RON.replace("\r\n", "\n")), ("crlf", RON.replace("\r\n", "\n").replace('\n', "\r\n"))] {
        let d = dir(&format!("import-{tag}"));
        std::fs::write(d.join("app.ron"), &ron).unwrap();
        let store = Store::open(&d);
        assert_eq!(store.notice, None);
        let s = store.settings();
        for (k, v) in [("convert_format", "avif"), ("dwell_ms", "650"), ("wheel_hidden", "convert.image.tga,action.zip"),
            ("wheel_order", "convert.image.webp,convert.image.png"), ("wheel_motion_off", "1"), ("transparency", "0"), ("onboarded", "1"), ("auto_scan", "0"),
            ("notifications", "0"), ("theme_mode", "dark"), ("deep_scan", "1"), ("hotkeys", "6:71;3:86;0:0;1:80"), ("wheel_season", "2"), ("defender", "1"),
            ("page", "images"), ("keep_format", "0"), ("lang", "vi"), ("clamav", "1"), ("english_suffix", "1"), ("history_days", "90"), ("trigger", "17"),
            ("start_minimized", "1")] { assert_eq!(s.get(k), v, "{k}"); }
        assert_eq!(s.window(), Some(Window { x: -300, y: 85, w: 1010.0, h: 655.5, scale: 1.25, maximized: true }));
        let p = preset::load(s.get("presets"));
        assert_eq!((p[0].name.as_str(), p[0].resize, p[1].name.as_str(), p[1].compression), ("Ảnh \"shop\"", Some((1200, 900)), "C:\\Tiny", Compression::TargetKb(50)));
        assert!(s.module_on("wheel") && !s.module_on("menu"), "module defaults");
        let text = std::fs::read_to_string(d.join("settings.txt")).unwrap();
        assert!(!text.contains("glass_tint") && !text.contains("egui"));
        assert_eq!(std::fs::read_to_string(d.join("app.ron")).unwrap(), ron, "app.ron stays for v0.4.0");
        // From now on only settings.txt counts.
        std::fs::write(d.join("app.ron"), "{\"lang\": \"en\"}").unwrap();
        assert_eq!(Store::open(&d).settings(), store.settings());
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_new_install_writes_nothing_until_something_changes() {
    let d = dir("new");
    let mut s = Store::open(&d);
    s.set("quality", "85"); // the default
    s.set("quality", "999");
    assert!(names(&d).is_empty() && s.notice.is_none());
    s.set("quality", "60");
    s.set("module.menu", "1");
    let again = Store::open(&d);
    assert_eq!((again.settings().int("quality"), again.settings().module_on("menu")), (60, true));
    assert_eq!(names(&d), ["settings.txt"]);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_damaged_file_is_kept_and_defaults_are_used() {
    let cases: [(&str, Vec<u8>); 3] = [("header", b"quality=60\n".to_vec()), ("utf8", b"gdra-settings 1\nlang=\xFF\xFE\n".to_vec()),
        ("huge", [b"gdra-settings 1\n".to_vec(), vec![b'a'; 1 << 20]].concat())];
    for (tag, bytes) in cases {
        let d = dir(&format!("bad-{tag}"));
        std::fs::write(d.join("app.ron"), RON).unwrap();
        std::fs::write(d.join("settings.txt"), &bytes).unwrap();
        let mut s = Store::open(&d);
        let Some(Notice::Damaged(kept)) = s.notice.clone() else { panic!("{tag}: {:?}", s.notice) };
        assert!(kept.file_name().unwrap().to_string_lossy().starts_with("settings.bad-"));
        assert_eq!(std::fs::read(&kept).unwrap(), bytes);
        assert_eq!(s.settings().get("lang"), "system");
        assert_eq!(Store::open(&d).settings().get("lang"), "system", "app.ron is not imported a second time");
        s.set("lang", "en");
        let again = Store::open(&d);
        assert_eq!((again.settings().get("lang"), again.settings().get("theme_mode"), &again.notice), ("en", "system", &None));
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_damaged_app_ron_stays_where_it_is() {
    let d = dir("bad-ron");
    std::fs::write(d.join("app.ron"), &RON[..RON.len() / 2]).unwrap();
    let s = Store::open(&d);
    assert_eq!((s.notice.clone(), s.settings().get("lang")), (Some(Notice::Damaged(d.join("app.ron"))), "system"));
    assert_eq!(names(&d), ["app.ron"]);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_file_of_a_newer_version_is_read_but_never_written() {
    let d = dir("newer");
    let text = "gdra-settings 2\nlang=vi\nnew_thing=1\n";
    std::fs::write(d.join("settings.txt"), text).unwrap();
    let mut s = Store::open(&d);
    assert_eq!((s.settings().get("lang"), &s.notice), ("vi", &Some(Notice::Newer)));
    s.set("lang", "en");
    assert_eq!(s.settings().get("lang"), "en", "works until exit");
    assert_eq!(std::fs::read_to_string(d.join("settings.txt")).unwrap(), text);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
#[cfg(windows)]
fn a_read_only_file_keeps_working_in_memory() {
    let d = dir("read-only");
    let text = "gdra-settings 1\nlang=vi\n";
    std::fs::write(d.join("settings.txt"), text).unwrap();
    set_read_only(&d.join("settings.txt"), true);
    let mut s = Store::open(&d);
    assert_eq!(s.notice, None);
    s.set("lang", "en");
    assert_eq!((s.settings().get("lang"), &s.notice), ("en", &Some(Notice::NotSaved)));
    assert_eq!(std::fs::read_to_string(d.join("settings.txt")).unwrap(), text);
    assert_eq!(names(&d), ["settings.txt"], "no temp file left");
    set_read_only(&d.join("settings.txt"), false);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
#[cfg(windows)]
fn a_locked_file_is_not_written_over() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = dir("locked");
    let text = "gdra-settings 1\nlang=vi\n";
    std::fs::write(d.join("settings.txt"), text).unwrap();
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(d.join("settings.txt")).unwrap();
    let mut s = Store::open(&d);
    drop(held);
    assert_eq!(s.notice, Some(Notice::NotSaved));
    s.set("quality", "10"); // would drop `lang`, which could not be read
    assert_eq!(std::fs::read_to_string(d.join("settings.txt")).unwrap(), text);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_crash_before_the_rename_leaves_the_old_settings() {
    let d = dir("crash");
    std::fs::write(d.join("settings.txt"), "gdra-settings 1\nlang=vi\n").unwrap();
    std::fs::write(d.join("settings.txt.tmp"), "gdra-settings 1\nla").unwrap();
    let mut s = Store::open(&d);
    assert_eq!((s.settings().get("lang"), &s.notice), ("vi", &None));
    s.set("quality", "10");
    assert_eq!(names(&d), ["settings.txt"]);
    assert_eq!(Store::open(&d).settings().get("lang"), "vi");
    let _ = std::fs::remove_dir_all(d);
}

const NOW: u64 = 1_800_000_000;
fn result(input: &str, output: Result<&str, &str>) -> ItemResult { ItemResult { input: input.into(), output: output.map(PathBuf::from).map_err(String::from) } }

#[test]
fn history_keeps_unknown_jobs_and_drops_old_and_broken_lines() {
    let d = dir("history");
    let file = d.join("jobs.tsv");
    let fresh = format!("{}\tconvert.image.png\tPartial\t2\tC:\\a.jpg\x1fC:\\a.png\x1eC:\\b.jpg\x1f!Blocked: odd\n{}\tfuture.op\tSucceeded\t1\tC:\\c\x1fC:\\d\n", NOW - 500, NOW - 400);
    let text = format!("{}\taction.zip\tSucceeded\t1\tC:\\old\x1fC:\\old.zip\nnot a job\n{fresh}{}\taction.zip\tSucc", NOW - 31 * 86_400, NOW - 10);
    std::fs::write(&file, text).unwrap();
    let mut h = History::open(file.clone(), 30, NOW);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), fresh);
    assert_eq!(h.entries().iter().map(|e| e.op.as_str()).collect::<Vec<_>>(), ["future.op", "convert.image.png"]);
    let e = &h.entries()[1];
    assert_eq!((e.finished, e.status, e.total), (NOW - 500, Status::Partial, 2));
    let items = h.items(e).unwrap();
    assert_eq!((items[0].output.clone(), items[1].output.clone()), (Ok("C:\\a.png".into()), Err("Blocked: odd".into())));
    h.append(7, NOW, "image.batch", Status::Failed, 1, &[result("C:\\Ảnh.png", Err("a\tb\nc"))]).unwrap();
    for h in [&h, &History::open(file.clone(), 30, NOW)] {
        assert_eq!(h.entries().len(), 3);
        assert_eq!(h.items(&h.entries()[0]).unwrap()[0].output, Err("a b c".into()));
        assert_eq!(h.items(&h.entries()[2]).unwrap().len(), 2, "older jobs are still found");
    }
    assert_eq!((h.entries()[0].job, h.entries()[2].job), (Some(7), None), "only a job of this run can still be in the list");
    let s = &h.entries()[2].summary;
    assert_eq!((s.first.clone(), s.done, s.failed, s.errors[0].input.clone()), (Some("C:\\a.png".into()), 1, 1, "C:\\b.jpg".into()));
    // Fewer days: older jobs go from the file too, and the items of the others are still found.
    h.prune(1, NOW + 86_400 - 450);
    assert_eq!(h.entries().iter().map(|e| (e.op.as_str(), h.items(e).unwrap().len())).collect::<Vec<_>>(), [("image.batch", 1), ("future.op", 1)]);
    assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 2);
    h.clear().unwrap();
    assert!(h.entries().is_empty() && History::open(file, 30, NOW).entries().is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn history_lists_the_newest_200_and_keeps_the_rest_in_the_file() {
    let d = dir("history-long");
    let mut h = History::open(d.join("jobs.tsv"), 30, NOW);
    for i in 0..230 { h.append(i, NOW + i, "action.zip", Status::Succeeded, 1, &[result("C:\\a", Ok("C:\\a.zip"))]).unwrap(); }
    for h in [&h, &History::open(d.join("jobs.tsv"), 30, NOW)] { assert_eq!((h.entries().len(), h.entries()[0].finished, h.entries()[199].finished), (200, NOW + 229, NOW + 30)); }
    assert_eq!(std::fs::read_to_string(d.join("jobs.tsv")).unwrap().lines().count(), 230);
    let _ = std::fs::remove_dir_all(d);
}

/// Both ways: today's job list reads what the new module writes, and the other way round.
#[test]
fn history_is_the_same_file_as_in_v040() {
    let d = dir("history-both");
    let (file, png) = (d.join("jobs.tsv"), d.join("a.png"));
    image::RgbImage::new(4, 4).save(&png).unwrap();
    let mut jobs = Jobs::new(Arc::new(|| {}));
    jobs.load_history(file.clone(), 30);
    let op = registry::all().find(|o| o.id == "convert.image.bmp").unwrap();
    let id = jobs.submit(op, &FileContext::new([png.clone()]), None, String::new());
    while !jobs.poll().contains(&id) { std::thread::sleep(std::time::Duration::from_millis(10)); }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut h = History::open(file.clone(), 30, now);
    assert_eq!((h.entries()[0].op.as_str(), h.entries()[0].status), (op.id, Status::Succeeded));
    assert_eq!(h.items(&h.entries()[0]).unwrap()[0].output, Ok(d.join("a.bmp")));
    h.append(1, now, "action.zip", Status::Partial, 2, &[result("C:\\a", Ok("C:\\a.zip")), result("C:\\b", Err("Cancelled"))]).unwrap();
    let mut old = Jobs::new(Arc::new(|| {}));
    old.load_history(file, 30);
    assert_eq!((old.list.len(), old.list[1].status, old.list[1].items.len()), (2, Status::Partial, 2));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn write_atomic_creates_the_folder_and_replaces() {
    let d = dir("atomic");
    let p = d.join("sub").join("f.txt");
    write_atomic(&p, b"one").unwrap();
    write_atomic(&p, b"two").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"two");
    assert_eq!(names(&d.join("sub")), ["f.txt"]);
    let _ = std::fs::remove_dir_all(d);
}

/// eframe chose the folder in v0.4.0; this test goes when eframe does.
#[test]
fn the_data_folder_is_the_one_of_v040() {
    assert_eq!(Some(image_converter::security::data_dir()), eframe::storage_dir("Gdra"));
}

/// Backup and antivirus programs read the file at any moment, and so does anyone who waits for a change.
#[test]
fn a_reader_does_not_keep_a_setting_from_being_saved() {
    let d = dir("reader");
    let (file, stop) = (d.join("settings.txt"), std::sync::atomic::AtomicBool::new(false));
    std::fs::write(&file, "start").unwrap();
    let failed: Vec<_> = std::thread::scope(|s| {
        for _ in 0..2 { s.spawn(|| while !stop.load(std::sync::atomic::Ordering::Relaxed) { let _ = std::fs::read(&file); }); }
        let failed = (0..500).filter_map(|i| write_atomic(&file, i.to_string().as_bytes()).err().map(|e| (i, e.to_string()))).collect();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        failed
    });
    assert!(failed.is_empty(), "{} of 500: {:?}", failed.len(), failed.first());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "499");
    let _ = std::fs::remove_dir_all(&d);
}
