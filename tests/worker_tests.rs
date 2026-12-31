//! The job pipeline as the resident uses it: real worker processes (`gdra --worker`, no window), started through `app`.
//! Faults come from files named crash, panic, garbage or hang (debug builds, see `worker::batch`).
use image_converter::{app::{App, history::History, host, images::State, jobs::{Job, Jobs, News, Status, Taken}, preview::{Preview, Request}, scan::Trouble},
    domain::{context::FileContext, conversion::{ConversionSettings, OutputFormat}, reason::Reason, registry::{self, Op}},
    ipc::{FromWorker, Task, Verdict, Work}};
use std::{collections::HashSet, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Arc, mpsc}, time::{Duration, Instant}};

mod common;

/// A folder for the files of one test, deleted at its end. The history lies beside it, so tests can count the files.
struct Dir { root: common::Dir, files: PathBuf }
impl std::ops::Deref for Dir { type Target = PathBuf; fn deref(&self) -> &PathBuf { &self.files } }

fn dir(name: &str) -> Dir {
    let root = common::dir(&format!("worker-{name}"));
    std::fs::create_dir(root.join("files")).unwrap();
    Dir { files: root.join("files"), root }
}

fn gdra() -> PathBuf { env!("CARGO_BIN_EXE_gdra").into() }

fn jobs(d: &Dir) -> Jobs {
    // SAFETY: Windows guards its environment with a lock, and every test sets the same value.
    unsafe { std::env::set_var("GDRA_WORKER_TEST", "1") };
    Jobs::new(gdra(), History::open(d.root.join("jobs.tsv"), 30, 0), Arc::new(|| {}))
}

fn picture(p: &Path, shade: u8) -> PathBuf {
    image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([(x * 4) as u8, (y * 5) as u8 ^ shade, (x * y) as u8])).save(p).unwrap();
    p.to_path_buf()
}
fn pictures(d: &Path, names: &[&str]) -> Vec<PathBuf> { names.iter().enumerate().map(|(i, n)| picture(&d.join(n), i as u8 * 25)).collect() }

fn op(op: Op) -> Work { Work::Op { op, dest: None, suffix: "new".into() } }
fn images(format: OutputFormat, out: &Path, replace: bool) -> Work {
    Work::Images { settings: ConversionSettings { format, output_dir: Some(out.into()), ..Default::default() }, replace }
}

fn wait(j: &mut Jobs, id: u64) -> &Job {
    let t = Instant::now();
    while j.list.iter().any(|j| j.id == id && j.status.active()) {
        j.poll();
        assert!(t.elapsed() < Duration::from_secs(60), "job hung");
        std::thread::sleep(Duration::from_millis(5));
    }
    j.list.iter().find(|j| j.id == id).unwrap()
}
fn undo(j: &mut Jobs, id: u64) -> (usize, Option<(PathBuf, String)>) {
    assert!(j.undo(id));
    let t = Instant::now();
    loop {
        for n in j.poll() { if let News::Undone(u) = n { assert_eq!(u.job, id); return (u.count, u.refused); } }
        assert!(t.elapsed() < Duration::from_secs(30), "undo hung");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn run(j: &mut Jobs, work: Work, files: &[PathBuf]) -> u64 { let id = j.submit(work, FileContext::new(files.to_vec())).unwrap(); wait(j, id); id }
fn result<'a>(job: &'a Job, input: &Path) -> &'a Result<PathBuf, String> {
    let mut all = job.items.iter().filter(|i| i.input == input);
    let first = &all.next().expect("every input is answered").output;
    assert!(all.next().is_none(), "and only once");
    first
}
fn names(d: &Path) -> HashSet<String> { std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect() }
fn no_temp_in(d: &Path) -> bool { names(d).iter().all(|n| !n.starts_with(".gdra-")) }

#[test]
fn a_worker_without_a_task_ends() {
    for input in [&b""[..], b"\xFF\xFF\xFF\xFF\x01", b"\x01\0\0\0\x07"] {
        let mut c = Command::new(gdra()).arg("--worker").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        std::io::Write::write_all(&mut c.stdin.take().unwrap(), input).unwrap();
        let out = c.wait_with_output().unwrap();
        assert!(!out.status.success() && out.stdout.is_empty(), "{input:?}");
    }
}

#[test]
fn results_of_a_batch_never_replace_an_input_or_each_other() {
    for replace in [false, true] {
        let d = dir("same");
        let inputs = pictures(&d, &["a.png", "a.jpg"]);
        let before: Vec<_> = inputs.iter().map(|p| std::fs::read(p).unwrap()).collect();
        let mut j = jobs(&d);
        for (format, total) in [(OutputFormat::WebP, 4), (OutputFormat::Jpeg, 6)] {
            let id = run(&mut j, images(format, &d, replace), &inputs);
            let job = j.list.iter().find(|j| j.id == id).unwrap();
            assert_eq!(job.status, Status::Succeeded, "{:?}", job.items);
            assert_eq!(names(&d).len(), total, "{format:?}, replace {replace}: two inputs, two results each");
        }
        assert_eq!(inputs.iter().map(|p| std::fs::read(p).unwrap()).collect::<Vec<_>>(), before);
    }
}

/// The second worker must know what the first one made.
#[test]
fn a_crash_does_not_make_a_job_replace_its_own_results() {
    let (d, out) = (dir("again"), dir("again-out"));
    let inputs = pictures(&d, &["a.png", "a.jpg", "a.bmp", "crash.png", "a.gif", "a.tiff", "a.tga", "a.qoi"]);
    let mut j = jobs(&d);
    let id = run(&mut j, images(OutputFormat::WebP, &out, true), &inputs);
    let made: HashSet<_> = wait(&mut j, id).items.iter().filter_map(|i| i.output.clone().ok()).collect();
    assert_eq!((made.len(), names(&out).len()), (7, 7), "{made:?}");
}

#[test]
fn a_fault_fails_only_its_own_file() {
    for (fault, reason) in [("crash", Reason::Crashed), ("panic", Reason::Crashed), ("garbage", Reason::Internal)] {
        let d = dir(fault);
        let bad = format!("{fault}.png");
        let inputs = pictures(&d, &["a.png", &bad, "b.png", "c.png", "d.png", "e.png", "f.png", "g.png", "h.png", "i.png"]);
        let mut j = jobs(&d);
        let id = run(&mut j, op(Op::Convert(OutputFormat::Jpeg)), &inputs);
        let job = wait(&mut j, id);
        assert_eq!((job.status, job.items.len()), (Status::Partial, 10));
        for p in &inputs {
            let r = result(job, p);
            if p.ends_with(&bad) { assert_eq!(r.as_ref().unwrap_err(), reason.key()); } else { assert_eq!(r.as_ref().unwrap(), &p.with_extension("jpg")); }
        }
        assert!(no_temp_in(&d));
    }
}

#[test]
fn cancel_ends_the_job_within_a_second_and_leaves_no_temp_file() {
    let d = dir("cancel");
    let inputs = pictures(&d, &["a.png", "hang.png", "b.png"]);
    let mut j = jobs(&d);
    let id = j.submit(op(Op::Convert(OutputFormat::Jpeg)), FileContext::new(inputs.clone())).unwrap();
    let after = j.submit(op(Op::Grayscale), FileContext::new(inputs[..1].to_vec())).unwrap();
    let t = Instant::now();
    while no_temp_in(&d) || j.list[0].items.len() < 2 { j.poll(); assert!(t.elapsed() < Duration::from_secs(20)); std::thread::sleep(Duration::from_millis(5)); }
    let t = Instant::now();
    j.cancel(id);
    let job = wait(&mut j, id);
    let took = t.elapsed();
    println!("cancelled in {took:?}");
    assert!(took < Duration::from_millis(1200), "{took:?}");
    assert_eq!(job.status, Status::Cancelled);
    assert_eq!(result(job, &inputs[1]).as_ref().unwrap_err(), Reason::Cancelled.key());
    assert!(result(job, &inputs[0]).is_ok() && result(job, &inputs[2]).is_ok(), "finished files count");
    assert!(no_temp_in(&d), "{:?}", names(&d));
    assert_eq!(wait(&mut j, after).status, Status::Succeeded, "the next job runs");
}

#[test]
fn a_silent_worker_is_given_up() {
    let d = dir("silent");
    let inputs = pictures(&d, &["a.png", "hang.png", "b.png"]);
    let mut j = jobs(&d);
    j.silence = Duration::from_secs(2);
    let id = run(&mut j, op(Op::Convert(OutputFormat::Jpeg)), &inputs);
    let job = wait(&mut j, id);
    assert_eq!((job.status, job.items.len()), (Status::Partial, 3));
    assert_eq!(result(job, &inputs[1]).as_ref().unwrap_err(), Reason::TookTooLong.key());
    assert!(no_temp_in(&d));
}

#[test]
fn jobs_run_in_order_and_a_waiting_one_can_be_cancelled() {
    let d = dir("order");
    let inputs = pictures(&d, &["a.png", "b.png", "c.png"]);
    let mut j = jobs(&d);
    let ids: Vec<_> = [OutputFormat::Jpeg, OutputFormat::Bmp, OutputFormat::Gif, OutputFormat::Tga].map(|f| j.submit(op(Op::Convert(f)), FileContext::new(inputs.clone())).unwrap()).into();
    assert_eq!(j.list.iter().map(|j| j.status).collect::<Vec<_>>(), [Status::Running, Status::Queued, Status::Queued, Status::Queued]);
    j.cancel(ids[2]);
    let mut news = Vec::new();
    let t = Instant::now();
    while news.len() < 7 {
        news.extend(j.poll());
        assert!(j.list.iter().filter(|j| j.status == Status::Running).count() <= 1);
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    use News::*;
    assert_eq!(news, [Began(ids[0]), Ended(ids[2]), Ended(ids[0]), Began(ids[1]), Ended(ids[1]), Began(ids[3]), Ended(ids[3])]);
    assert_eq!(j.list.iter().map(|j| j.status).collect::<Vec<_>>(), [Status::Succeeded, Status::Succeeded, Status::Cancelled, Status::Succeeded]);
    assert!(!d.join("a.gif").exists() && d.join("a.tga").exists());
    assert_eq!(j.history.entries().iter().map(|e| e.op.as_str()).collect::<Vec<_>>(), ["convert.image.tga", "convert.image.bmp", "convert.image.jpg", "convert.image.gif"]);
}

#[test]
fn stop_ends_all_jobs() {
    let d = dir("stop");
    let inputs = pictures(&d, &["hang.png", "a.png"]);
    let mut j = jobs(&d);
    for _ in 0..2 { j.submit(op(Op::Grayscale), FileContext::new(inputs.clone())).unwrap(); }
    std::thread::sleep(Duration::from_millis(500));
    j.stop();
    assert!(j.list.iter().all(|j| j.status == Status::Cancelled));
    assert!(no_temp_in(&d));
}

#[test]
fn clearing_the_history_keeps_what_still_runs_or_waits() {
    let d = dir("clear");
    let inputs = pictures(&d, &["a.png", "hang.png"]);
    let mut j = jobs(&d);
    let done = run(&mut j, op(Op::Grayscale), &inputs[..1]);
    let made = wait(&mut j, done).items[0].output.clone().unwrap();
    let left = [&inputs[1..], &inputs[..1]].map(|f| j.submit(op(Op::Convert(OutputFormat::Jpeg)), FileContext::new(f.to_vec())).unwrap());
    j.clear();
    assert_eq!(j.list.iter().map(|j| (j.id, j.status)).collect::<Vec<_>>(), [(left[0], Status::Running), (left[1], Status::Queued)]);
    assert!(made.exists() && j.history.entries().is_empty() && std::fs::read(d.root.join("jobs.tsv")).unwrap().is_empty());
    j.stop();
}

#[test]
fn a_dangerous_image_is_blocked_and_stays_where_it_is() {
    let d = dir("evil");
    // Harmless marker payload: a PNG with a ZIP appended (polyglot).
    let p = picture(&d.join("cat.png"), 0);
    let mut bytes = std::fs::read(&p).unwrap();
    bytes.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x05\0\0\0a.txtPIXELFORGE-TEST");
    std::fs::write(&p, &bytes).unwrap();
    let mut j = jobs(&d);
    for work in [op(Op::Convert(OutputFormat::Jpeg)), images(OutputFormat::WebP, &d, true)] {
        let id = run(&mut j, work, std::slice::from_ref(&p));
        let job = wait(&mut j, id);
        assert_eq!(job.status, Status::Failed);
        let (reason, detail) = Reason::parse(job.items[0].output.as_ref().unwrap_err());
        assert!(reason == Reason::Blocked && !detail.is_empty());
    }
    assert_eq!(names(&d), HashSet::from(["cat.png".to_string()]));
    assert_eq!(std::fs::read(&p).unwrap(), bytes);
}

/// Harmless: the marker of a ZIP behind the image, as a polyglot has it.
fn polyglot(p: PathBuf) -> PathBuf {
    let mut bytes = std::fs::read(picture(&p, 0)).unwrap();
    bytes.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x05\0\0\0a.txtPIXELFORGE-TEST");
    std::fs::write(&p, bytes).unwrap();
    p
}
fn wait_for(app: &mut App, what: &str, mut f: impl FnMut(&App) -> bool) {
    let t = Instant::now();
    while !f(app) { app.poll(); assert!(t.elapsed() < Duration::from_secs(30), "waited for {what}"); std::thread::sleep(Duration::from_millis(5)); }
}

#[test]
fn added_images_are_scanned_before_they_can_be_converted() {
    let (d, data) = (dir("scan"), dir("scan-data"));
    let _ = jobs(&d); // turns the faults on
    pictures(&d, &["a.png", "b.png", "crash.png", "c.png"]);
    let odd = d.join("odd.jpg");
    std::fs::copy(d.join("a.png"), &odd).unwrap();
    let evil = [polyglot(d.join("evil.png")), polyglot(d.join("evil 2.png"))];
    let mut app = App::open(&data, gdra(), Arc::new(|| {}));
    app.add_images(vec![d.to_path_buf()]);
    wait_for(&mut app, "the list", |a| !a.images.rows.is_empty());
    assert_eq!((app.scanning().map(|s| s.1), app.convert_images(false), app.scan.news().len()), (Some(7), None, 0), "nothing starts before the scan ends");
    wait_for(&mut app, "the scan", |a| a.scanning().is_none() && a.scan.news().len() == 2);
    let of = |a: &App, n: &str| a.images.rows.iter().find(|r| r.path.ends_with(n)).map(|r| (r.state.clone(), r.scan));
    assert_eq!(app.images.rows.len(), 5);
    for (name, verdict) in [("a.png", Verdict::Clean), ("c.png", Verdict::Clean), ("odd.jpg", Verdict::Suspicious), ("crash.png", Verdict::NotScanned)] { assert_eq!(of(&app, name), Some((State::Waiting, Some(verdict))), "{name}"); }
    assert!(d.join("crash.png").exists() && !evil[0].exists() && !evil[1].exists(), "a scanner that broke down moves nothing");
    assert!(app.images.found[odd.as_path()].reasons[0].0.len() > 5);
    let report = app.scan_report();
    for part in [",\"clean\",\"0\"", "odd.jpg\",\"suspicious\"", "crash.png\",\"not scanned\"", "evil.png\",\"quarantined\""] { assert!(report.contains(part), "{part} in {report}"); }

    // One goes back unless its name is taken, one is deleted for good.
    let stored = |a: &App, p: &Path| a.scan.entries.iter().find(|e| e.original == p).map(|e| e.stored.clone());
    let (back, gone) = (stored(&app, &evil[0]).unwrap(), stored(&app, &evil[1]).unwrap());
    picture(&evil[0], 9);
    app.scan.take_out(&back, false);
    wait_for(&mut app, "the refusal", |a| a.scan.trouble == Some((back.clone(), Trouble::NameTaken)));
    std::fs::remove_file(&evil[0]).unwrap();
    app.scan.take_out(&back, false);
    wait_for(&mut app, "the restored file", |a| a.scan.entries.len() == 1);
    app.scan.take_out(&gone, true);
    wait_for(&mut app, "the deletion", |a| a.scan.entries.is_empty());
    assert!(evil[0].exists() && !evil[1].exists() && names(&data.join("quarantine")).is_empty());

    app.set_flag("auto_scan", false);
    app.add_images(vec![evil[0].clone()]);
    wait_for(&mut app, "the row", |a| of(a, "evil.png").is_some());
    assert_eq!(of(&app, "evil.png"), Some((State::Waiting, None)));
    app.scan_images();
    wait_for(&mut app, "the second scan", |a| a.scanning().is_none() && a.scan.entries.len() == 1);
}

/// The quarantine folder and the blocklist as v0.4.1 left them in the data folder.
#[test]
fn the_quarantine_and_the_blocklist_of_v041_are_used() {
    let (d, data) = (dir("old-scan"), dir("old-scan-data"));
    let listed = picture(&d.join("listed.png"), 7);
    let sum = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(std::fs::read(&listed).unwrap()));
    std::fs::write(data.join("blocklist.txt"), format!("# mine\r\n{sum}\r\n")).unwrap();
    let store = data.join("quarantine");
    std::fs::create_dir_all(&store).unwrap();
    let old = d.join("Ảnh cũ.png");
    std::fs::write(store.join("0123456789abcdef-1766000000.quarantined"), b"PIXELFORGE-TEST").unwrap();
    std::fs::write(store.join("0123456789abcdef-1766000000.txt"), format!("{}\n1766000000\n0123456789abcdef\nFile hash is on the blocklist\tHash của file nằm trong danh sách chặn\t0123\n", old.display())).unwrap();

    let mut app = App::open(&data, gdra(), Arc::new(|| {}));
    app.scan.show();
    wait_for(&mut app, "the old entry", |a| a.scan.entries.len() == 1);
    let e = app.scan.entries[0].clone();
    assert_eq!((&e.original, e.when, e.reasons[0].0.as_str(), e.reasons[0].2.as_str()), (&old, 1_766_000_000, "File hash is on the blocklist", "0123"));
    app.scan.take_out(&e.stored, false);
    wait_for(&mut app, "the restored file", |a| a.scan.entries.is_empty());
    assert_eq!(std::fs::read(&old).unwrap(), b"PIXELFORGE-TEST");

    app.add_images(vec![listed.clone()]);
    wait_for(&mut app, "the scan", |a| a.scan.news().len() == 1);
    assert!(!listed.exists() && app.images.rows.is_empty());
}

#[test]
fn without_a_scanner_images_are_not_scanned_and_stay() {
    let (d, data) = (dir("no-scan"), dir("no-scan-data"));
    let evil = polyglot(d.join("evil.png"));
    let mut app = App::open(&data, d.join("none.exe"), Arc::new(|| {}));
    app.add_images(vec![evil.clone()]);
    wait_for(&mut app, "the answer", |a| a.images.rows.first().is_some_and(|r| r.scan == Some(Verdict::NotScanned)));
    assert!(evil.exists() && app.images.rows[0].state == State::Waiting);
}

#[test]
fn a_canceled_scan_leaves_the_rest_for_later() {
    let (d, data) = (dir("stop-scan"), dir("stop-scan-data"));
    let _ = jobs(&d);
    pictures(&d, &["hang.png"]);
    let mut app = App::open(&data, gdra(), Arc::new(|| {}));
    app.add_images(vec![d.to_path_buf()]);
    wait_for(&mut app, "the scan", |a| a.scan.is_running());
    app.cancel_scan();
    wait_for(&mut app, "the end", |a| !a.scan.is_running());
    assert_eq!((app.images.rows[0].state.clone(), app.images.rows[0].scan, app.scanning()), (State::Waiting, None, None));
}

/// The end of a scan that was stopped says nothing about images that came later.
#[test]
fn images_added_while_a_stopped_scan_ends_are_scanned_too() {
    let (d, data) = (dir("late"), dir("late-data"));
    let _ = jobs(&d);
    let hang = picture(&d.join("hang.png"), 1);
    let evil = ["evil 1.png", "evil 2.png", "evil 3.png"].map(|n| polyglot(d.join(n)));
    let mut app = App::open(&data, gdra(), Arc::new(|| {}));
    let start = |app: &mut App| {
        app.add_images(vec![hang.clone()]);
        wait_for(app, "the scan", |a| a.scan.is_running() && a.images.is_scanning());
    };
    start(&mut app);
    app.images.clear();
    app.poll();
    app.add_images(vec![evil[0].clone()]);
    wait_for(&mut app, "the first", |a| a.scan.entries.len() == 1);
    assert!(!evil[0].exists());

    // The same after Cancel. What waited at that moment is left alone, also what the worker did not have yet.
    start(&mut app);
    app.add_images(vec![evil[1].clone()]);
    wait_for(&mut app, "the row", |a| a.images.rows.len() == 2);
    app.cancel_scan();
    app.add_images(vec![evil[2].clone()]);
    wait_for(&mut app, "the third", |a| a.scan.entries.len() == 2 && a.scanning().is_none());
    assert!(evil[1].exists() && !evil[2].exists());
    assert_eq!(app.images.rows.iter().map(|r| (r.state.clone(), r.scan)).collect::<Vec<_>>(), [(State::Waiting, None), (State::Waiting, None)]);
}

/// Nobody reads the words of Windows or of a library, nor a path: the notice, the row and Activity all show `notice::reason`.
#[test]
fn a_file_that_fails_says_why_in_the_language_of_the_user() {
    use image_converter::ui::{i18n::Lang, notice::reason};
    let d = dir("why");
    let files = pictures(&d, &["damaged.png", "locked.png", "far.png", "polyglot.png"]);
    let whole = std::fs::read(&files[0]).unwrap();
    std::fs::write(&files[0], &whole[..whole.len() / 2]).unwrap();
    polyglot(files[3].clone());
    let zip = d.join("damaged.zip");
    std::fs::write(&zip, b"PK\x03\x04 and no more").unwrap();
    let _locked = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&files[1]).unwrap();
    let mut j = jobs(&d);
    let nowhere = Work::Op { op: Op::CopyTo, dest: Some(d.join("no such folder")), suffix: String::new() };
    for (work, file, en, vi) in [
        (op(Op::Convert(OutputFormat::Jpeg)), &files[0], "Damaged or unsupported image", "Ảnh hỏng hoặc không được hỗ trợ"),
        (images(OutputFormat::WebP, &d.join("out"), false), &files[0], "Damaged or unsupported image", "Ảnh hỏng hoặc không được hỗ trợ"),
        (op(Op::Convert(OutputFormat::Jpeg)), &files[1], "In use by another program", "Đang được chương trình khác dùng"),
        (nowhere, &files[2], "File or folder not found", "Không tìm thấy tệp hoặc thư mục"),
        (op(Op::Convert(OutputFormat::Jpeg)), &files[3], "Blocked: A hidden file or code follows the image data (polyglot)", "Đã chặn: Có tệp hoặc mã ẩn nằm sau dữ liệu ảnh (polyglot)"),
        (op(Op::Extract), &zip, "Not a readable zip", "Không đọc được tệp zip"),
    ] {
        let id = run(&mut j, work, std::slice::from_ref(file));
        let why = result(wait(&mut j, id), file).clone().unwrap_err();
        assert_eq!([Lang::En, Lang::Vi].map(|l| reason(&why, l)), [en, vi], "{why}");
        let past = j.history.items(&j.history.entries()[0]).unwrap();
        assert_eq!(reason(past[0].output.as_ref().unwrap_err(), Lang::Vi), vi, "after a restart");
    }
    let mut p = preview();
    p.show(request(&files[1], 50, (64, 64)));
    until(&mut p, "the reason", |p| !p.is_busy());
    assert_eq!(reason(p.error.as_ref().unwrap(), Lang::Vi), "Đang được chương trình khác dùng");
}

/// The same number of Windows has another cause in another place, and the text is about that place.
#[test]
fn a_cause_that_the_user_can_remove_is_named() {
    use image_converter::ui::{i18n::Lang, notice::reason};
    let d = dir("cause");
    let long = format!("{}.png", "x".repeat(250));
    let files = pictures(&d, &["a.png", &long]);
    let wide = d.join("wide.png");
    image::RgbImage::new(16_384, 1).save(&wide).unwrap();
    std::fs::write(d.join("converted"), "a file").unwrap();
    let zip = |name: &str, entries: &[&str]| {
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join(name)).unwrap());
        for e in entries { z.start_file(*e, zip::write::SimpleFileOptions::default()).unwrap(); }
        z.finish().unwrap();
        d.join(name)
    };
    let secret = zip("secret.zip", &["a.txt"]);
    let mut bytes = std::fs::read(&secret).unwrap();
    // The flag for "encrypted", in the header of the entry and in the list at the end.
    for (header, flags) in [(b"PK\x03\x04", 6), (b"PK\x01\x02", 8)] { let at = bytes.windows(4).position(|w| w == header).unwrap(); bytes[at + flags] |= 1; }
    std::fs::write(&secret, bytes).unwrap();
    let under = zip("under.zip", &["a", "a/b.txt"]);
    let mut j = jobs(&d);
    let beside = Work::Images { settings: ConversionSettings { format: OutputFormat::Jpeg, ..Default::default() }, replace: false };
    for (work, files, en, vi) in [
        (beside, &files[..1], "A file has the name of the output folder", "Có tệp trùng tên với thư mục kết quả"),
        (op(Op::Grayscale), &files[1..], "The name or path of the result is too long", "Tên hoặc đường dẫn kết quả quá dài"),
        (op(Op::Convert(OutputFormat::WebP)), &[wide], "Image too large for the format: WebP ≤ 16383 px", "Ảnh quá lớn so với định dạng: WebP ≤ 16383 px"),
        (op(Op::Extract), &[secret], "The zip needs a password", "Tệp zip cần mật khẩu"),
        (op(Op::Extract), &[under], "The same name twice in the zip: a/b.txt", "Tệp zip có hai mục trùng tên: a/b.txt"),
    ] {
        let before = names(&d);
        let id = run(&mut j, work, files);
        let why = result(wait(&mut j, id), &files[0]).clone().unwrap_err();
        assert_eq!([Lang::En, Lang::Vi].map(|l| reason(&why, l)), [en, vi], "{why}");
        assert_eq!(names(&d), before, "nothing is left");
    }
}

#[test]
fn stale_files_fail_and_retry_runs_only_the_failed_ones() {
    let d = dir("retry");
    let inputs = pictures(&d, &["good.png", "gone.png", "bad.png"]);
    std::fs::write(&inputs[2], b"PIXELFORGE-TEST not an image").unwrap();
    let files = FileContext::new(inputs.clone());
    std::fs::remove_file(&inputs[1]).unwrap();
    let mut j = jobs(&d);
    let id = j.submit(op(Op::Convert(OutputFormat::Jpeg)), files).unwrap();
    let job = wait(&mut j, id);
    assert_eq!(job.status, Status::Partial);
    assert_eq!(result(job, &inputs[1]).as_ref().unwrap_err(), Reason::Changed.key());
    picture(&inputs[2], 0);
    let (work, files) = j.again(id).unwrap();
    assert_eq!(files.len(), 2);
    let again = j.submit(work, FileContext::new(files)).unwrap();
    let job = wait(&mut j, again);
    assert_eq!((job.status, job.total), (Status::Succeeded, 1), "gone.png is dropped");
    assert_eq!(j.again(again), None);
}

#[test]
fn file_actions_run_in_the_worker_and_can_be_undone() {
    let (d, dest) = (dir("move"), dir("move-dest"));
    let inputs = pictures(&d, &["a.png", "b.png"]);
    std::fs::write(dest.join("a.png"), b"theirs").unwrap();
    let mut j = jobs(&d);
    let id = run(&mut j, Work::Op { op: Op::MoveTo, dest: Some(dest.clone()), suffix: String::new() }, &inputs);
    assert_eq!(result(wait(&mut j, id), &inputs[0]).as_ref().unwrap(), &dest.join("a (2).png"));
    assert!(names(&d).is_empty());
    assert_eq!(undo(&mut j, id), (2, None));
    assert_eq!(j.list.iter().find(|j| j.id == id).unwrap().undone, Taken::All);
    assert!(!j.undo(id), "once");
    assert_eq!((names(&d).len(), std::fs::read(dest.join("a.png")).unwrap()), (2, b"theirs".to_vec()));
    let id = run(&mut j, op(Op::Zip), &inputs);
    let job = wait(&mut j, id);
    assert_eq!((job.total, job.items[0].output.as_ref().unwrap()), (1, &d.join("Archive.zip")));
}

#[test]
fn undo_leaves_a_changed_result_alone_and_says_which() {
    let d = dir("undo");
    let inputs = pictures(&d, &["a.png", "b.png"]);
    let mut j = jobs(&d);
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    std::fs::write(d.join("a-new.png"), b"edited").unwrap();
    assert_eq!(undo(&mut j, id), (1, Some((d.join("a-new.png"), Reason::Changed.text("a-new.png changed; left as is")))));
    assert_eq!(j.list.iter().find(|j| j.id == id).unwrap().undone, Taken::NotAll);
    assert_eq!(names(&d), HashSet::from(["a.png", "b.png", "a-new.png"].map(String::from)));
    assert!(!j.undo(id), "a changed file stays changed");
}

#[test]
fn an_undo_that_was_refused_can_be_tried_again_for_what_is_left() {
    let d = dir("undo-again");
    let inputs = pictures(&d, &["a.png", "b.png"]);
    let mut j = jobs(&d);
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    let hold = |n: &str| std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(d.join(n)).unwrap();
    let state = |j: &Jobs| { let job = j.list.iter().find(|j| j.id == id).unwrap(); (job.undone, job.undo_open(Duration::MAX)) };
    let (a, b) = (hold("a-new.png"), hold("b-new.png"));
    assert_eq!((undo(&mut j, id).0, state(&j)), (0, (Taken::No, true)), "nothing was undone");
    drop(a);
    let (count, refused) = undo(&mut j, id);
    assert_eq!((count, refused.unwrap().0, state(&j)), (1, d.join("b-new.png"), (Taken::NotAll, true)));
    drop(b);
    assert_eq!((undo(&mut j, id), state(&j)), ((1, None), (Taken::All, false)));
    assert_eq!(names(&d), HashSet::from(["a.png", "b.png"].map(String::from)));

    // One that was changed is still not taken back when the other is.
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    let state = |j: &Jobs| { let job = j.list.iter().find(|j| j.id == id).unwrap(); (job.undone, job.undo_open(Duration::MAX)) };
    std::fs::write(d.join("a-new.png"), b"edited").unwrap();
    let b = hold("b-new.png");
    assert_eq!((undo(&mut j, id).0, state(&j)), (0, (Taken::No, true)));
    drop(b);
    assert_eq!((undo(&mut j, id).0, state(&j)), (1, (Taken::NotAll, false)));
}

/// What the page Activity shows as the result.
#[test]
fn after_an_undo_the_first_result_is_one_that_is_still_there() {
    let d = dir("undo-first");
    let inputs = pictures(&d, &["a.png", "b.png", "c.png"]);
    let mut j = jobs(&d);
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    std::fs::remove_file(d.join("b-new.png")).unwrap();
    std::fs::write(d.join("c-new.png"), b"edited").unwrap();
    let (count, refused) = undo(&mut j, id);
    let job = j.list.iter().find(|j| j.id == id).unwrap();
    assert_eq!((count, job.undone, job.gone.len(), job.first_left.clone()), (1, Taken::NotAll, 2, Some(d.join("c-new.png"))));
    // Whichever was made first.
    let (path, why) = refused.unwrap();
    assert_eq!(Reason::parse(&why).0, if path == d.join("b-new.png") { Reason::Gone } else { Reason::Changed });
    assert!(!job.undo_open(Duration::MAX), "nothing more can be taken back");
}

/// The next Gdra only has the history.
#[test]
fn an_undone_job_is_undone_after_a_restart() {
    let d = dir("undo-restart");
    let inputs = pictures(&d, &["a.png", "b.png"]);
    let mut j = jobs(&d);
    let read = || { let e = History::open(d.root.join("jobs.tsv"), 30, 0).entries()[0].clone(); (e.taken, e.summary.first) };
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    std::fs::write(d.join("a-new.png"), b"edited").unwrap();
    undo(&mut j, id);
    assert_eq!(read(), (Taken::NotAll, Some(d.join("a-new.png"))));
    let id = run(&mut j, op(Op::Rotate(90)), &inputs);
    undo(&mut j, id);
    assert_eq!(read(), (Taken::All, None));
    // Gdra is ended while the undo runs.
    let id = run(&mut j, op(Op::Grayscale), &inputs[1..]);
    let made = result(wait(&mut j, id), &inputs[1]).clone().unwrap();
    assert!(j.undo(id));
    j.stop();
    assert_eq!(read().0 == Taken::All, !made.exists());
}

/// The folder of the results goes with the last of them, whichever job made it.
#[test]
fn undone_in_any_order_the_jobs_leave_no_folder_that_gdra_made() {
    let d = dir("undo-folder");
    let (inputs, out) = (pictures(&d, &["a.png", "b.png"]), d.join("out"));
    let mut j = jobs(&d);
    let job = |j: &mut Jobs| run(j, images(OutputFormat::WebP, &out, false), &inputs);
    for older_first in [true, false] {
        let (one, two, three) = (job(&mut j), job(&mut j), job(&mut j));
        for id in if older_first { [one, two, three] } else { [three, two, one] } {
            assert!(out.exists());
            assert_eq!(undo(&mut j, id), (2, None));
        }
        assert!(!out.exists(), "older first: {older_first}");
    }

    // The user has the folder now, though Gdra made one of that name before.
    std::fs::create_dir(&out).unwrap();
    let (one, two) = (job(&mut j), job(&mut j));
    for id in [one, two] { undo(&mut j, id); }
    assert!(names(&out).is_empty());

    // It is not removed with something in it, and not by a job that has no result there.
    std::fs::remove_dir(&out).unwrap();
    let (one, two) = (job(&mut j), job(&mut j));
    std::fs::create_dir(out.join("mine")).unwrap();
    for id in [one, two] { undo(&mut j, id); }
    assert_eq!(names(&out), HashSet::from(["mine".to_string()]));
    std::fs::remove_dir_all(&out).unwrap();
    let (one, other) = (job(&mut j), run(&mut j, op(Op::Grayscale), &inputs));
    for made in std::fs::read_dir(&out).unwrap() { std::fs::remove_file(made.unwrap().path()).unwrap(); }
    undo(&mut j, other);
    assert!(out.exists());
    undo(&mut j, one);
    assert!(!out.exists());
}

/// The chosen folder was deleted with those above it.
#[test]
fn an_undo_removes_the_folders_above_the_results_that_gdra_made() {
    let d = dir("undo-parents");
    let inputs = pictures(&d, &["a.png", "b.png"]);
    let mut j = jobs(&d);
    let job = |j: &mut Jobs, out: &str| run(j, images(OutputFormat::WebP, &d.join(out), false), &inputs);
    std::fs::create_dir(d.join("mine")).unwrap();
    for (outs, older_first) in [(["mine/p/q/out"; 2], true), (["mine/p/q/out"; 2], false), (["mine/p/q/out", "mine/p/two"], true), (["mine/p/q/out", "mine/p/two"], false)] {
        let mut ids = outs.map(|o| job(&mut j, o));
        if !older_first { ids.reverse(); }
        undo(&mut j, ids[0]);
        assert!(d.join("mine/p").exists());
        undo(&mut j, ids[1]);
        assert_eq!((names(&d.join("mine")), names(&d).contains("mine")), (HashSet::new(), true), "{outs:?}, older first: {older_first}");
    }
    // One with something in it stays, and those above it.
    let id = job(&mut j, "mine/p/q/out");
    std::fs::write(d.join("mine/p/q/theirs.txt"), "x").unwrap();
    undo(&mut j, id);
    assert_eq!(names(&d.join("mine/p/q")), HashSet::from(["theirs.txt".to_string()]));
}

#[test]
fn an_undo_counts_all_that_it_leaves_whatever_the_reasons() {
    let d = dir("undo-count");
    let inputs = pictures(&d, &["a.png", "b.png", "c.png", "d.png"]);
    let mut j = jobs(&d);
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    let _held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(d.join("b-new.png")).unwrap();
    std::fs::write(d.join("c-new.png"), b"edited").unwrap();
    std::fs::remove_file(d.join("d-new.png")).unwrap();
    assert!(j.undo(id));
    let t = Instant::now();
    let done = loop {
        if let Some(News::Undone(u)) = j.poll().pop() { break u; }
        assert!(t.elapsed() < Duration::from_secs(30), "undo hung");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!((done.count, done.kept, done.refused.is_some()), (1, 3, true));
}

#[test]
fn an_undo_that_is_refused_says_why() {
    use image_converter::ui::{i18n::Lang, notice::reason};
    use std::os::windows::fs::OpenOptionsExt;
    let (d, dest) = (dir("refused"), dir("refused-dest"));
    let inputs = pictures(&d, &["a.png", "b.png", "c.png"]);
    let mut j = jobs(&d);
    let hold = |p: &Path| std::fs::OpenOptions::new().read(true).share_mode(1).open(p).unwrap();
    let mut refused = |work, files: &[PathBuf], out: &Path, block: &dyn Fn() -> Option<std::fs::File>, en: &str, vi: &str| {
        let id = run(&mut j, work, files);
        let _held = block();
        let (count, why) = undo(&mut j, id);
        let (path, why) = why.unwrap();
        assert_eq!((count, path.as_path(), [Lang::En, Lang::Vi].map(|l| reason(&why, l))), (0, out, [en.to_string(), vi.to_string()]), "{why}");
        assert!(out.exists());
    };
    let made = d.join("a-new.png");
    refused(op(Op::Grayscale), &inputs[..1], &made, &|| Some(hold(&made)), "In use by another program", "Đang được chương trình khác dùng");
    let to = || Work::Op { op: Op::MoveTo, dest: Some(dest.clone()), suffix: String::new() };
    let moved = dest.join("b.png");
    refused(to(), &inputs[1..2], &moved, &|| { std::fs::write(&inputs[1], "newer").unwrap(); None }, "A file with this name is already there", "Đã có tệp trùng tên ở đó");
    let moved = dest.join("c.png");
    refused(to(), &inputs[2..], &moved, &|| Some(hold(&moved)), "In use by another program", "Đang được chương trình khác dùng");
    assert_eq!(std::fs::read(&inputs[1]).unwrap(), b"newer");
}

/// It would have to be copied and deleted, which can lose links and streams. Tests this where TEMP and `target` are on
/// different drives.
#[test]
fn a_folder_is_not_moved_to_another_drive_and_the_reason_names_the_way_out() {
    use image_converter::ui::{i18n::Lang, notice::reason};
    let d = dir("far");
    std::fs::create_dir_all(d.join("f/sub")).unwrap();
    std::fs::write(d.join("f/sub/x.txt"), "x").unwrap();
    let dest = std::path::absolute(format!("target/gdra-far-{}", std::process::id())).unwrap();
    if dest.components().next() == d.components().next() { return; }
    std::fs::create_dir_all(&dest).unwrap();
    let mut j = jobs(&d);
    let id = run(&mut j, Work::Op { op: Op::MoveTo, dest: Some(dest.clone()), suffix: String::new() }, &[d.join("f")]);
    let why = result(wait(&mut j, id), &d.join("f")).clone().unwrap_err();
    let left = names(&dest);
    std::fs::remove_dir_all(&dest).unwrap();
    assert_eq!([Lang::En, Lang::Vi].map(|l| reason(&why, l)), ["A folder cannot be moved to another drive. Use Copy to.", "Không thể di chuyển thư mục sang ổ đĩa khác. Hãy dùng Sao chép tới."], "{why}");
    assert_eq!((left, std::fs::read(d.join("f/sub/x.txt")).unwrap()), (HashSet::new(), b"x".to_vec()));
}

/// The destination is inside the copied folder: the copy must not copy itself.
#[test]
fn a_folder_can_be_copied_into_itself() {
    let d = dir("inside");
    std::fs::create_dir_all(d.join("f/sub")).unwrap();
    std::fs::write(d.join("f/x.txt"), "x").unwrap();
    let mut j = jobs(&d);
    let id = run(&mut j, Work::Op { op: Op::CopyTo, dest: Some(d.join("f")), suffix: String::new() }, &[d.join("f")]);
    assert_eq!(wait(&mut j, id).status, Status::Succeeded);
    assert_eq!(names(&d.join("f/f")), HashSet::from(["x.txt".to_string(), "sub".to_string()]));
}

#[test]
fn a_missing_program_fails_the_job() {
    let d = dir("no-exe");
    let inputs = pictures(&d, &["a.png", "b.png"]);
    let mut j = Jobs::new(d.join("none.exe"), History::open(d.join("jobs.tsv"), 30, 0), Arc::new(|| {}));
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    let job = wait(&mut j, id);
    assert_eq!((job.status, job.items.len()), (Status::Failed, 2));
    assert_eq!(Reason::parse(job.items[0].output.as_ref().unwrap_err()).0, Reason::Internal);
}

#[test]
fn file_information_comes_from_a_worker() {
    let d = dir("info");
    let p = picture(&d.join("a.png"), 0);
    let (tx, rx) = mpsc::channel();
    let (fields, end) = (tx.clone(), tx);
    let handle = host::ask(gdra(), Task::Info(p), Vec::new(), move |m| { let _ = fields.send(Ok(m)); }, move |r| { let _ = end.send(Err(r)); }).unwrap();
    let all: Vec<_> = rx.iter().take_while(|m| m != &Err(Ok(()))).collect();
    assert!(all.contains(&Ok(FromWorker::Field(["Image", "Dimensions", "64 × 48 px"].map(String::from)))), "{all:?}");
    handle.stop();
}

#[test]
fn app_checks_the_files_and_names_results_in_the_users_language() {
    let (d, data) = (dir("app"), dir("app-data"));
    let p = picture(&d.join("a.png"), 0);
    let mut app = App::open(&data, gdra(), Arc::new(|| {}));
    let get = |id: &str| registry::all().find(|d| d.id == id).unwrap();
    let files = || FileContext::new([p.clone()]);
    assert_eq!(app.run(&get("convert.image.png"), files(), None, true), Err("Already in this format"));
    let id = app.run(&get("tool.image.grayscale"), files(), None, true).unwrap();
    wait(&mut app.jobs, id);
    app.store.set("english_suffix", "1");
    let id = app.run(&get("tool.image.grayscale"), files(), None, true).unwrap();
    wait(&mut app.jobs, id);
    assert_eq!(names(&d), HashSet::from(["a.png", "a-xám.png", "a-gray.png"].map(String::from)));
    assert_eq!(App::open(&data, gdra(), Arc::new(|| {})).jobs.history.entries().len(), 2);
}

/// Manual: `cargo test --release --test worker_tests measure -- --ignored --nocapture`
#[test]
#[ignore]
fn measure() {
    let d = dir("measure");
    let src = d.join("big.jpg");
    let mut seed = 1u32;
    image::RgbImage::from_fn(4000, 3000, |x, y| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); let n = (seed >> 28) as u8; image::Rgb([(x / 16) as u8 ^ n, (y / 12) as u8 ^ n, ((x + y) / 28) as u8 ^ n]) }).save(&src).unwrap();
    let mut j = jobs(&d);
    let t = Instant::now();
    run(&mut j, op(Op::Convert(OutputFormat::WebP)), std::slice::from_ref(&src));
    println!("12 MP JPG ({} KB) to WebP: {:?}", std::fs::metadata(&src).unwrap().len() / 1024, t.elapsed());
    let id = j.submit(op(Op::Convert(OutputFormat::Avif)), FileContext::new([src])).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let t = Instant::now();
    j.cancel(id);
    wait(&mut j, id);
    println!("AVIF cancelled in {:?}", t.elapsed());
    assert!(no_temp_in(&d));
}

// ---- the preview

fn preview() -> Preview { Preview::new(gdra(), Arc::new(|| {})) }
fn until(p: &mut Preview, what: &str, mut f: impl FnMut(&Preview) -> bool) {
    let t = Instant::now();
    while !f(p) {
        p.poll();
        assert!(t.elapsed() < Duration::from_secs(30), "waited for {what}: {:?}", p.error);
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn request(path: &Path, quality: u8, area: (u32, u32)) -> Request {
    Request { path: path.into(), settings: ConversionSettings { format: OutputFormat::WebP, quality, ..Default::default() }, area }
}

#[test]
fn a_preview_shows_what_the_job_makes_and_writes_nothing() {
    let d = dir("preview");
    let file = picture(&d.join("a.png"), 3);
    let mut p = preview();
    let r = request(&file, 60, (32, 100));
    p.show(r.clone());
    assert!(p.is_busy());
    until(&mut p, "the result", |p| !p.is_busy());
    let s = p.shown.as_ref().unwrap();
    assert_eq!((s.original.size, s.original.pixels.width(), s.original.pixels.height()), ((64, 48), 32, 24));
    let result = &s.result.as_ref().unwrap().1;
    assert_eq!((result.size, result.pixels.width()), ((64, 48), 32));
    assert_eq!(names(&d).len(), 1);
    let sizes = p.sizes(&file, &r.settings).unwrap();
    let mut j = jobs(&d);
    let id = run(&mut j, Work::Images { settings: r.settings.clone(), replace: false }, std::slice::from_ref(&file));
    let made = result_file(wait(&mut j, id), &file);
    assert_eq!(sizes, (std::fs::metadata(&file).unwrap().len(), std::fs::metadata(made).unwrap().len()), "the same encoder");
    assert_eq!(p.sizes(&file, &ConversionSettings { quality: 61, ..r.settings.clone() }), None, "other settings");
    p.clear();
    assert!(p.shown.is_none() && !p.is_busy());
}
fn result_file(job: &Job, input: &Path) -> PathBuf { result(job, input).clone().unwrap() }

#[test]
fn only_the_last_wish_is_answered_and_an_idle_worker_is_used_again() {
    let d = dir("wishes");
    let (a, b) = (picture(&d.join("a.png"), 3), picture(&d.join("b.png"), 90));
    let mut p = preview();
    for q in 1..=9 { p.show(request(&a, q * 10, (64, 64))); p.poll(); }
    until(&mut p, "the last", |p| !p.is_busy());
    assert!(p.sizes(&a, &request(&a, 90, (0, 0)).settings).is_some() && p.error.is_none());
    // Idle: the next one is asked of the same worker, and after its 3 seconds of a new one.
    for wait in [0, 3100] {
        std::thread::sleep(Duration::from_millis(wait));
        p.show(request(&a, 20 + (wait / 100) as u8, (64, 64)));
        assert!(p.shown.is_some(), "the old picture stays");
        until(&mut p, "again", |p| !p.is_busy());
        assert!(p.sizes(&a, &request(&a, 20 + (wait / 100) as u8, (0, 0)).settings).is_some(), "{:?}", p.error);
    }
    p.show(request(&b, 50, (64, 64)));
    until(&mut p, "the other file", |p| !p.is_busy());
    assert_eq!(p.shown.as_ref().unwrap().path, b);
}

#[test]
fn a_file_without_a_preview_says_why() {
    let d = dir("no-preview");
    let (good, bad) = (picture(&d.join("a.png"), 3), d.join("bad.png"));
    std::fs::write(&bad, b"not a picture").unwrap();
    let mut p = preview();
    p.show(request(&good, 50, (64, 64)));
    until(&mut p, "the good one", |p| !p.is_busy());
    p.show(request(&bad, 50, (64, 64)));
    until(&mut p, "the reason", |p| !p.is_busy());
    assert!(p.error.is_some() && p.shown.is_none(), "and no picture of another file");
    p.show(request(&good, 50, (64, 64)));
    assert_eq!(p.error, None);
    until(&mut p, "the good one again", |p| p.shown.as_ref().is_some_and(|s| s.result.is_some()));
}

#[test]
fn the_page_runs_its_list_as_a_job() {
    let d = dir("page");
    let mut files = pictures(&d, &["a.png", "b.png", "c.png"]);
    std::fs::write(d.join("bad.png"), b"not a picture").unwrap();
    files.insert(1, d.join("bad.png"));
    let mut a = App::open(&d.root.join("data"), gdra(), Arc::new(|| {}));
    a.set_flag("auto_scan", false);
    a.images.folder = Some(d.join("out"));
    a.add_images(vec![d.files.clone()]);
    let t = Instant::now();
    let until = |a: &mut App, f: fn(&App) -> bool| while !f(a) {
        a.jobs.poll();
        a.images.poll(&a.jobs.list);
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    };
    until(&mut a, |a| !a.images.is_adding());
    assert_eq!(a.images.rows.len(), 4);
    a.convert_images(false).unwrap();
    assert_eq!(a.convert_images(false), None, "one job at a time");
    until(&mut a, |a| !a.images.is_running());
    let ended = a.images.ended.clone().unwrap();
    assert_eq!((ended.good, ended.total, ended.folder), (3, 4, Some(d.join("out"))));
    for r in &a.images.rows {
        let name = r.path.file_name().unwrap();
        match &r.state {
            State::Done { bytes, .. } => assert_eq!(*bytes, std::fs::metadata(d.join("out").join(name)).unwrap().len()),
            State::Failed(_) => assert_eq!(name, "bad.png"),
            other => panic!("{name:?} {other:?}"),
        }
    }
    a.images.selected = Some(0);
    a.convert_images(true).unwrap();
    until(&mut a, |a| !a.images.is_running());
    assert_eq!(names(&d.join("out")).len(), 4, "the second result of one file got a free name");
}

#[test]
fn after_an_undo_the_page_and_the_disk_are_as_before_the_job() {
    let d = dir("page-undo");
    let inputs = pictures(&d, &["a.png", "b.png", "c.png"]);
    let mut a = App::open(&d.root.join("data"), gdra(), Arc::new(|| {}));
    a.set_flag("auto_scan", false);
    a.add_images(inputs.clone());
    wait_for(&mut a, "the list", |a| a.images.rows.len() == 3);
    let converted = d.join("converted");
    let convert = |a: &mut App| { let id = a.convert_images(false).unwrap(); wait_for(a, "the job", |a| !a.images.is_running()); assert_eq!(names(&converted).len(), 3); id };
    let undo = |a: &mut App, id| { assert!(a.jobs.undo(id)); wait_for(a, "the undo", |a| a.jobs.list.iter().any(|j| j.id == id && j.undone != Taken::Running)); };
    let waiting = |a: &App| a.images.rows.iter().map(|r| r.state == State::Waiting).collect::<Vec<_>>();

    let id = convert(&mut a);
    undo(&mut a, id);
    assert_eq!((waiting(&a), a.images.ended.clone()), (vec![true; 3], None));
    assert_eq!(names(&d), HashSet::from(["a.png", "b.png", "c.png"].map(String::from)), "Gdra made the folder");

    // One result is in use at first.
    let id = convert(&mut a);
    let result = converted.join("b.png");
    let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(&result).unwrap();
    undo(&mut a, id);
    assert_eq!(waiting(&a), [true, false, true]);
    let ended = a.images.ended.clone().unwrap();
    let saved = |p: &Path| std::fs::metadata(p).unwrap().len() as i64;
    assert_eq!((ended.good, ended.total, ended.saved, ended.folder), (1, 1, saved(&inputs[1]) - saved(&result), Some(converted.clone())));
    drop(held);
    undo(&mut a, id);
    assert_eq!((waiting(&a), a.images.ended.clone(), converted.exists()), (vec![true; 3], None, false));

    // The user had the folder.
    std::fs::create_dir(&converted).unwrap();
    let id = convert(&mut a);
    undo(&mut a, id);
    assert!(converted.exists());
    // Gdra made it, and the user put something in it.
    std::fs::remove_dir(&converted).unwrap();
    let id = convert(&mut a);
    std::fs::create_dir(converted.join("mine")).unwrap();
    undo(&mut a, id);
    assert_eq!(names(&converted), HashSet::from(["mine".to_string()]));
}

/// Three folders deep, one of the user in between, and jobs undone in every order. Only what Gdra made and is empty goes.
#[test]
fn folders_of_the_user_between_those_of_gdra_stay() {
    let orders: [&[usize]; 6] = [&[0, 1, 2], &[0, 2, 1], &[1, 0, 2], &[1, 2, 0], &[2, 0, 1], &[2, 1, 0]];
    let tree = |root: &Path| { let mut all = Vec::new(); let mut todo = vec![root.to_path_buf()]; while let Some(d) = todo.pop() { for e in std::fs::read_dir(&d).unwrap() { let p = e.unwrap().path(); all.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")); if p.is_dir() { todo.push(p); } } } all.sort(); all };
    // What the user does after the jobs ran, and what must be left of `x`.
    type After<'a> = &'a dyn Fn(&Path);
    let cases: [(&str, [&str; 3], After, &[&str]); 7] = [
        ("one folder", ["x/y/z"; 3], &|_| (), &[]),
        ("three branches", ["x/y/z", "x/y", "x/w/v"], &|_| (), &[]),
        ("a file of the user in the middle", ["x/y/z"; 3], &|d| std::fs::write(d.join("x/y/own.txt"), "own").unwrap(), &["x", "x/y", "x/y/own.txt"]),
        ("an empty folder of the user in the middle", ["x/y/z"; 3], &|d| std::fs::create_dir(d.join("x/y/own")).unwrap(), &["x", "x/y", "x/y/own"]),
        ("an empty folder of the user at the bottom", ["x/y/z"; 3], &|d| std::fs::create_dir(d.join("x/y/z/own")).unwrap(), &["x", "x/y", "x/y/z", "x/y/z/own"]),
        ("a file of the user beside", ["x/y/z", "x/y", "x/w/v"], &|d| std::fs::write(d.join("x/w/own.txt"), "own").unwrap(), &["x", "x/w", "x/w/own.txt"]),
        ("renamed by the user", ["x/y/z"; 3], &|d| { std::fs::rename(d.join("x/y"), d.join("x/mine")).unwrap(); }, &["?"]),
    ];
    for (name, outs, after, want) in cases {
        for order in orders {
            let d = dir("between");
            let inputs = pictures(&d, &["a.png", "b.png"]);
            let mut j = jobs(&d);
            let ids: Vec<u64> = outs.iter().map(|o| run(&mut j, images(OutputFormat::WebP, &d.join(o), false), &inputs)).collect();
            after(&d);
            for i in order { undo(&mut j, ids[*i]); }
            let left: Vec<String> = tree(&d).into_iter().filter(|p| p.starts_with('x')).collect();
            if want == ["?"] { assert!(left.iter().filter(|p| p.ends_with(".webp")).count() == 6, "{name} {order:?}: {left:?}"); continue; }
            assert_eq!(left, want, "{name}, {order:?}");
            assert_eq!(inputs.iter().filter(|p| p.exists()).count(), 2);
        }
    }
    // The middle one was there before: it stays although it is empty, and those above it.
    for order in orders {
        let d = dir("between");
        let inputs = pictures(&d, &["a.png", "b.png"]);
        std::fs::create_dir_all(d.join("x/y")).unwrap();
        let mut j = jobs(&d);
        let ids: Vec<u64> = (0..3).map(|_| run(&mut j, images(OutputFormat::WebP, &d.join("x/y/z/deep"), false), &inputs)).collect();
        for i in order { undo(&mut j, ids[*i]); }
        assert_eq!(tree(&d), ["a.png", "b.png", "x", "x/y"], "{order:?}");
    }
    // The user makes the whole path again after the first undo of all: later jobs do not take it.
    let d = dir("between");
    let inputs = pictures(&d, &["a.png"]);
    let mut j = jobs(&d);
    let job = |j: &mut Jobs| run(j, images(OutputFormat::WebP, &d.join("x/y/z"), false), &inputs);
    let one = job(&mut j);
    undo(&mut j, one);
    std::fs::create_dir_all(d.join("x/y/z")).unwrap();
    let two = job(&mut j);
    undo(&mut j, two);
    assert_eq!(tree(&d), ["a.png", "x", "x/y", "x/y/z"]);
}

/// Whenever Gdra ends during an undo, the next one says what is on the disk.
#[test]
fn an_undo_cut_off_by_the_end_of_gdra_is_told_as_it_is() {
    const COUNT: usize = 1500; // more than a worker takes back in its last 0.8 s
    let d = dir("cut");
    let names: Vec<String> = (0..COUNT).map(|i| format!("p{i:03}.png")).collect();
    let first = picture(&d.join("p000.png"), 1);
    let inputs: Vec<PathBuf> = names.iter().map(|n| { let p = d.join(n); if p != first { std::fs::copy(&first, &p).unwrap(); } p }).collect();
    let mut j = jobs(&d);
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    let made: Vec<PathBuf> = wait(&mut j, id).items.iter().map(|i| i.output.clone().unwrap()).collect();
    assert!(j.undo(id));
    j.stop();
    drop(j);
    let left = made.iter().filter(|p| p.exists()).count();
    let h = History::open(d.root.join("jobs.tsv"), 30, 0);
    let e = &h.entries()[0];
    assert_eq!(e.taken, match left { 0 => Taken::All, COUNT => Taken::No, _ => Taken::NotAll }, "{left} are left");
    assert!(e.summary.first.as_ref().map_or(left == 0, |p| p.exists()), "{left} are left, first {:?}", e.summary.first);
    assert_eq!((h.entries().len(), h.items(e).unwrap().len()), (1, COUNT));
}

/// Whole, in parts and twice, each read again as after a restart.
#[test]
fn every_way_to_undo_is_the_same_after_a_restart() {
    let d = dir("ways");
    let inputs = pictures(&d, &["a.png", "b.png", "c.png"]);
    let mut j = jobs(&d);
    let hold = |n: &str| std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(d.join(n)).unwrap();
    let read = || History::open(d.root.join("jobs.tsv"), 30, 0).entries().iter().map(|e| (e.taken, e.summary.first.as_ref().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()))).collect::<Vec<_>>();
    let id = run(&mut j, op(Op::Grayscale), &inputs);
    let before = read();
    // All in use: nothing was undone, so nothing is written.
    let held = [hold("a-new.png"), hold("b-new.png"), hold("c-new.png")];
    assert_eq!(undo(&mut j, id).0, 0);
    assert_eq!((read(), before[0].0), (before.clone(), Taken::No));
    let [a, b, c] = held;
    drop(a);
    assert_eq!(undo(&mut j, id).0, 1);
    let r = read();
    assert!(r[0].0 == Taken::NotAll && r[0].1.as_ref().is_some_and(|n| d.join(n).exists()), "{r:?}");
    // Another job in between moves nothing.
    let other = run(&mut j, op(Op::Rotate(90)), &inputs);
    drop(b);
    assert_eq!(undo(&mut j, id).0, 1);
    let r = read();
    assert_eq!((r.len(), r[1].clone(), r[0].0), (2, (Taken::NotAll, Some("c-new.png".into())), Taken::No));
    undo(&mut j, other);
    drop(c);
    assert_eq!(undo(&mut j, id), (1, None));
    assert_eq!(read(), [(Taken::All, None), (Taken::All, None)]);
    let text = std::fs::read_to_string(d.root.join("jobs.tsv")).unwrap();
    assert_eq!((text.lines().count(), text.matches("undone").count()), (2, 2), "one mark each: {text:?}");
}
