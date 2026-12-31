//! Settings and history on disk: upgrade from v0.4.1, and nothing lost when a file is damaged, newer, read-only or was
//! being written when the PC stopped.
use image_converter::{app::{history::History, jobs::{ItemResult, Status, Taken}, store::{write_atomic, Notice, Store}}, domain::{conversion::Compression, preset, settings::Window}};
use std::path::{Path, PathBuf};

mod common;
use common::dir;

/// Both written by v0.4.1 itself; only the folder in the history is another.
const RON: &str = include_str!("fixtures/app.ron");
const JOBS: &str = include_str!("fixtures/jobs.tsv");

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
fn settings_of_v041_are_taken_over_once() {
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
        assert_eq!(std::fs::read_to_string(d.join("app.ron")).unwrap(), ron, "app.ron stays for v0.4.1");
        // From now on only settings.txt counts.
        std::fs::write(d.join("app.ron"), "{\"lang\": \"en\"}").unwrap();
        assert_eq!(Store::open(&d).settings(), store.settings());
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
    }
}

#[test]
fn a_damaged_app_ron_stays_where_it_is() {
    let d = dir("bad-ron");
    std::fs::write(d.join("app.ron"), &RON[..RON.len() / 2]).unwrap();
    let s = Store::open(&d);
    assert_eq!((s.notice.clone(), s.settings().get("lang")), (Some(Notice::Damaged(d.join("app.ron"))), "system"));
    assert_eq!(names(&d), ["app.ron"]);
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
}

#[test]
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
}

#[test]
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
}

#[test]
fn history_lists_the_newest_200_and_keeps_the_rest_in_the_file() {
    let d = dir("history-long");
    let mut h = History::open(d.join("jobs.tsv"), 30, NOW);
    for i in 0..230 { h.append(i, NOW + i, "action.zip", Status::Succeeded, 1, &[result("C:\\a", Ok("C:\\a.zip"))]).unwrap(); }
    for h in [&h, &History::open(d.join("jobs.tsv"), 30, NOW)] { assert_eq!((h.entries().len(), h.entries()[0].finished, h.entries()[199].finished), (200, NOW + 229, NOW + 30)); }
    assert_eq!(std::fs::read_to_string(d.join("jobs.tsv")).unwrap().lines().count(), 230);
}

/// Both ways: what v0.4.1 wrote is read, and what is added looks the same.
#[test]
fn history_is_the_same_file_as_in_v041() {
    let d = dir("history-v041");
    let file = d.join("jobs.tsv");
    let text = JOBS.replace("\r\n", "\n"); // git may have changed it
    std::fs::write(&file, &text).unwrap();
    let written: u64 = text.split('\t').next().unwrap().parse().unwrap();
    let mut h = History::open(file.clone(), 30, written + 60);
    let e = h.entries()[0].clone();
    assert_eq!((e.op.as_str(), e.status, e.total), ("tool.image.grayscale", Status::Succeeded, 1));
    let items = h.items(&e).unwrap();
    assert_eq!(items, [result("C:\\Pictures\\Ảnh 1.png", Ok("C:\\Pictures\\Ảnh 1-demo.png"))]);
    h.append(1, written, &e.op, e.status, e.total, &items).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text.repeat(2));
}

/// What v0.4.1 makes of the file: the lines it keeps when it writes it again, and the items of each. As in its `load_history`.
fn read_by_v041(text: &str) -> (String, Vec<Vec<ItemResult>>) {
    let (mut kept, mut list) = (String::new(), Vec::new());
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let [secs, id, _, _, items] = f[..] else { continue };
        if secs.parse::<u64>().is_err() || !image_converter::domain::registry::all().any(|d| d.id == id) { continue; }
        list.push(items.split('\x1e').filter(|s| !s.is_empty()).filter_map(|s| {
            let (input, out) = s.split_once('\x1f')?;
            Some(ItemResult { input: input.into(), output: match out.strip_prefix('!') { Some(e) => Err(e.to_string()), None => Ok(out.into()) } })
        }).collect());
        kept.push_str(line);
        kept.push('\n');
    }
    (kept, list)
}

#[test]
fn an_undo_is_in_the_history_and_v041_reads_it_as_before() {
    let d = dir("history-undo");
    let file = d.join("jobs.tsv");
    std::fs::write(&file, JOBS.replace("\r\n", "\n")).unwrap();
    let mut h = History::open(file.clone(), 30, 0);
    let items = [result("C:\\a.jpg", Ok("C:\\a.png")), result("C:\\b.jpg", Err("Blocked: odd")), result("C:\\c.jpg", Ok("C:\\c.png"))];
    for id in 1..=4 { h.append(id, NOW + id, "convert.image.png", Status::Partial, 3, &items).unwrap(); }
    let before = read_by_v041(&std::fs::read_to_string(&file).unwrap());
    h.undone(2, Taken::NotAll, None).unwrap();
    h.undone(1, Taken::All, None).unwrap();
    h.undone(2, Taken::NotAll, Some(2)).unwrap(); // another try
    h.undone(3, Taken::NotAll, None).unwrap();
    h.undone(99, Taken::All, None).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    for h in [&h, &History::open(file.clone(), 30, 0)] {
        assert_eq!(h.entries().iter().map(|e| (e.taken, e.summary.first.clone(), e.summary.done, e.summary.failed)).collect::<Vec<_>>(), [
            (Taken::No, Some("C:\\a.png".into()), 2, 1), (Taken::NotAll, None, 2, 1), (Taken::NotAll, Some("C:\\c.png".into()), 2, 1), (Taken::All, None, 2, 1), (Taken::No, Some("C:\\Pictures\\Ảnh 1-demo.png".into()), 1, 0)]);
        for e in &h.entries()[..4] { assert_eq!(h.items(e).unwrap(), items); }
    }
    assert_eq!(read_by_v041(&text), (text.clone(), before.1), "no line lost, no item read in another way");
    // Another program changed the file: nothing is written into the middle of a line.
    std::fs::write(&file, &text[10..]).unwrap();
    assert!(h.undone(4, Taken::All, None).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text[10..]);
}

#[test]
fn write_atomic_creates_the_folder_and_replaces() {
    let d = dir("atomic");
    let p = d.join("sub").join("f.txt");
    write_atomic(&p, b"one").unwrap();
    write_atomic(&p, b"two").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"two");
    assert_eq!(names(&d.join("sub")), ["f.txt"]);
}

#[test]
fn the_data_folder_is_the_one_of_v041() {
    assert_eq!(image_converter::security::data_dir(), PathBuf::from(std::env::var_os("APPDATA").unwrap()).join("Gdra").join("data"));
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
}

/// Hundreds of lines, marks put on many of them in any order: only the line of the job changes.
#[test]
fn marks_in_a_long_history_touch_only_their_own_line() {
    let d = dir("history-marks");
    let file = d.join("jobs.tsv");
    let old = JOBS.replace("\r\n", "\n");
    // 40 lines of v0.4.1, then 200 of this run; names of different lengths, also not ASCII.
    std::fs::write(&file, old.repeat(40)).unwrap();
    let mut h = History::open(file.clone(), 30, 0);
    let items = |i: u64| (0..=(i % 4)).map(|k| { let n = "ảnh".repeat((i * 7 + k) as usize % 9 + 1); result(&format!("C:\\{n}{i}-{k}.jpg"), if (i + k) % 3 == 2 { Err("undone") } else { Ok("C:\\undone partly 1.png") }) }).collect::<Vec<_>>();
    for i in 1..=200 { h.append(i, NOW + i, "convert.image.png", Status::Partial, 4, &items(i)).unwrap(); }
    let mut lines: Vec<String> = std::fs::read_to_string(&file).unwrap().lines().map(String::from).collect();
    let (first, before) = (lines.len() - 200, read_by_v041(&std::fs::read_to_string(&file).unwrap()));
    let clean = lines.clone();
    let mut seed = 7_u64;
    for step in 0..600 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let i = (seed >> 33) % 200 + 1;
        let (taken, left, mark) = match (seed >> 20) % 3 { 0 => (Taken::All, None, "undone".to_string()), 1 => (Taken::NotAll, None, "undone partly".into()), _ => (Taken::NotAll, Some(0), "undone partly 0".into()) };
        h.undone(i, taken, left).unwrap();
        let at = first + i as usize - 1;
        lines[at] = format!("{}\x1e{mark}", clean[at]);
        if step % 50 == 49 {
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(text.lines().eq(lines.iter().map(String::as_str)), "step {step}");
            let again = History::open(file.clone(), 30, 0);
            for (a, b) in h.entries().iter().zip(again.entries()) { assert_eq!((a.finished, a.taken, &a.summary), (b.finished, b.taken, &b.summary)); }
            for e in h.entries().iter().filter(|e| e.finished > NOW) { assert_eq!(h.items(e).unwrap(), items(e.finished - NOW), "step {step}"); }
            assert_eq!(read_by_v041(&text), (text.clone(), before.1.clone()));
        }
    }
    // Jobs that are too old go, the marks of the others stay and the places are right.
    h.prune(30, NOW + 100 + 30 * 86_400);
    for e in h.entries() { assert!(e.finished >= NOW + 100); assert_eq!(h.items(e).unwrap(), items(e.finished - NOW)); }
    h.undone(150, Taken::All, None).unwrap();
    h.append(201, NOW + 201, "convert.image.png", Status::Succeeded, 1, &items(1)).unwrap();
    h.undone(201, Taken::All, None).unwrap();
    for e in h.entries() { if e.finished <= NOW + 200 { assert_eq!(h.items(e).unwrap(), items(e.finished - NOW)); } }
    assert_eq!(h.entries()[0].taken, Taken::All);
}
