//! `gdra --shot <gallery, wheel-<see `pose`>, notice-<name>, dialog-<name>, info-<name>, editor-<name>, or a page of the main window> <out.png> [--theme dark|light|hc] [--lang en|vi] [--scale 1.5] [--size 838x1200] [--pointer 700,400]`: draws a view
//! into a picture without making a window, and prints how long painting took and what memory the process holds.
use super::{canvas::{self, Canvas, Color, Pt}, core::{Env, Event, Ui, UiState}, dialog::{Confirm, Quarantined, SavePreset, SetShortcut, WIDE}, editor::Editor, ffmpeg::Prompt, guide::{self, Guide}, info::FileInfo, gallery::{self, Gallery}, i18n::Lang, main_window::MainWindow, notice::Notice, season::Season, text::TextEngine, theme::{self, SysColors, Theme}, wheel::{Config, Wheel}, wheel_paint, window::View};
use crate::{app::{App, ffmpeg::State, images::{self, Row}, preview::Shown, scan::Trouble, jobs::{ItemResult, Job, Status, Taken, Undone}}, domain::{context::{FileContext, FileKind, Item}, conversion::{AudioFormat, OutputFormat}, reason::Reason, registry::{EditParams, Mode, Op}, undo::Undo}, ipc::{Picture, Verdict, Work}, media::{info::NEEDS_FFMPEG, install::{BUILD, DAMAGED, Step}}, security::quarantine::Entry, win::keys::{Combo, Shortcut}};
use std::{ffi::OsString, path::Path, sync::Arc, time::{Duration, Instant, SystemTime}};
use windows::Win32::{Foundation::RECT, Graphics::Gdi::{CreateCompatibleDC, DeleteDC}, System::{ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2}, Threading::GetCurrentProcess}};

pub const ARG: &str = "--shot";

/// Inside of the main window when it opens for the first time.
const MAIN: (f32, f32) = (1104.0, 661.0);

/// Draws, and has this size when no other is asked for.
type Scene = (Box<dyn FnMut(&mut Ui)>, (f32, f32));

/// The gallery, or the main window on the page `name`. `dir`: for the settings of the app.
fn scene(name: &str, dir: &Path) -> Scene {
    if name == "gallery" { let g = Gallery::default(); return (Box::new(move |ui| g.ui(ui)), gallery::SIZE); }
    if let Some(what) = name.strip_prefix("wheel-") {
        let (mut wheel, now) = pose(what);
        return (Box::new(move |ui| {
            if ui.theme.high_contrast { wheel.config.season = None; }
            let (theme, lang) = (ui.theme, ui.lang);
            if let Some(c) = ui.canvas() { wheel_paint::paint(c, &wheel, theme, lang, now); }
        }), (wheel_paint::SIZE, wheel_paint::SIZE));
    }
    let mut app = App::open(dir, Default::default(), Arc::new(|| {}));
    app.windows.transparency = true;
    if let Some((mut view, size)) = small(name, &mut app) { return (Box::new(move |ui| view.ui(ui, &mut app)), size); }
    app.store.set("page", name.split('-').next().unwrap_or(name));
    if name == "activity-jobs" { jobs(&mut app); }
    if name.starts_with("scan") { scan(&mut app, name); }
    if name.starts_with("menu-") { app.store.set("module.menu", "1"); }
    if name == "menu-failed" { app.menu_error = Some("Access is denied. (os error 5)".into()); app.store.set("module.menu", "0"); }
    if name == "menu-part" { app.store.set("module.audio", "0"); app.store.set("module.wheel", "0"); }
    if let Some(what) = name.strip_prefix("audio") { ffmpeg(&mut app, what.trim_start_matches('-')); }
    let mut main = MainWindow::default();
    if let Some(what) = name.strip_prefix("images-") { images(&mut app, &mut main, what); }
    (Box::new(move |ui| main.ui(ui, &mut app)), MAIN)
}

/// The list of the mockup: `files`, `run`, `done`, `drag`, `options` (its other states), `none` selected, `broken`.
fn images(app: &mut App, main: &mut MainWindow, what: &str) {
    use images::State::*;
    let kb = |n: f64| (n * 1024.0) as u64;
    let mb = |n: f64| kb(n * 1024.0);
    let failed = || Failed("The content does not match the file type".into());
    let mut rows = vec![("DSC_0417.png", mb(4.1), Waiting), ("DSC_0418.png", mb(3.8), Waiting), ("ảnh bìa mùa hè – bản cuối cùng gửi in.jpg", mb(6.2), Waiting), ("banner_old.gif", mb(1.9), Waiting), ("IMG_2203.heic.jpg", mb(2.7), Scanning),
        ("logo.svg", kb(18.0), Waiting), ("DSC_0419.png", mb(3.9), Waiting), ("DSC_0420.png", mb(4.4), Waiting), ("DSC_0421.png", mb(5.0), Waiting), ("DSC_0422.png", mb(5.1), Waiting), ("DSC_0423.png", mb(5.4), Waiting), ("DSC_0424.png", mb(5.6), Waiting)];
    if matches!(what, "run" | "done") {
        for (row, state) in rows.iter_mut().zip([Done { bytes: kb(612.0), job: 1 }, Done { bytes: kb(574.0), job: 1 }, Working, failed()]) { row.2 = state; }
        for row in &mut rows[4..] { row.2 = if what == "done" { Done { bytes: row.1 / 7, job: 1 } } else { Waiting }; }
        if what == "done" { rows[2].2 = Skipped; }
    }
    app.images.rows = rows.into_iter().map(|(name, bytes, state)| Row { path: Path::new(r"D:\Ảnh").join(name).into(), bytes, state, scan: (name == "banner_old.gif").then_some(Verdict::Suspicious) }).collect();
    app.images.selected = (what != "none").then_some(0);
    app.set_image("keep_format", "0");
    app.set_image("quality", "80");
    if what != "options" { app.images.limit = Some((1920, 1920)); }
    if what == "drag" { app.images.dragged = true; }
    if what == "options" {
        app.set_image("compression", "300");
        app.images.limit = Some((1920, 1080));
        app.images.folder = Some(r"D:\Ảnh\Kết quả năm 2026\đã chuyển đổi cho khách".into());
        (main.images.options, main.images.advanced) = (true, true);
    }
    if what == "broken" {
        app.images.refused = images::Refused { not_images: 3, known: 12, too_many: 0 };
        app.images.preview.error = Some("The content does not match the file type".into());
    } else {
        let picture = |result, bytes, coarse| Picture { result, size: if result { (1920, 1440) } else { (4032, 3024) }, bytes, pixels: gallery::hills(coarse) };
        let settings = crate::domain::conversion::ConversionSettings { output_dir: None, ..app.image_settings() };
        app.images.preview.shown = Some(Shown { path: app.images.rows[0].path.to_path_buf(), original: picture(false, mb(4.1), 1), result: Some((settings, picture(true, kb(612.0), 8))) });
    }
    if what == "run" {
        let mut j = Job::new(1, Work::Images { settings: app.image_settings(), replace: false }, 12);
        j.items = (0..3).map(|i| ItemResult { input: format!("{i}").into(), output: Err(String::new()) }).collect();
        (j.status, j.current) = (Status::Running, Some(app.images.rows[2].path.to_path_buf()));
        app.jobs.list.push(j);
        app.images.began(1, 0, 0);
    }
    if what == "done" { app.images.ended = Some(images::Ended { job: 1, good: 10, total: 12, saved: mb(40.9) as i64, folder: Some(r"D:\Ảnh\converted".into()) }); }
}

/// How it is with FFmpeg: `down`, `check`, `failed`, `own`, `busy` (own while a job runs), `path`, or missing.
fn ffmpeg(app: &mut App, what: &str) {
    let get = |step| State::Getting(step);
    app.ffmpeg.state = match what { "down" => get(Step::Downloading(BUILD.size * 2 / 5)), "check" => get(Step::Verifying), "own" | "busy" => State::Own(r"C:\Users\An\AppData\Local\Gdra\ffmpeg\bin".into()), "path" => State::OnPath(r"C:\Program Files\ffmpeg\bin".into()), _ => State::Missing };
    if what == "failed" { app.ffmpeg.error = Some(DAMAGED.into()); }
    if what == "busy" { let mut j = Job::new(1, Work::Op { op: Op::Audio(AudioFormat::Mp3), dest: None, suffix: String::new() }, 1); j.status = Status::Running; app.jobs.list.push(j); }
}

/// File info: `photo`, `reading`, `ffmpeg` (needed), `song`, `list` (from the Images page).
fn info(app: &mut App, what: &str) -> FileInfo {
    let image = matches!(what, "photo" | "list");
    let (path, kind) = if image { (r"D:\Ảnh\DSC_0417.png", FileKind::Image) } else { (r"D:\Ghi âm\phỏng vấn 03.m4a", FileKind::Audio) };
    let mut view = FileInfo::new(Item { path: path.into(), name: String::new(), kind });
    let mut fields = vec![("General", "Type", if image { "PNG" } else { "M4A" }), ("General", "Path", path), ("General", "Size", if image { "(4302118 bytes)" } else { "(40055603 bytes)" }),
        ("File system", "Created", "2026-08-14 09:21"), ("File system", "Modified", "2026-08-14 09:21"), ("File system", "Accessed", "2026-12-27 18:05"), ("File system", "Read-only", "No")];
    if image { fields.extend([("Image", "Dimensions", "4032 × 3024 px"), ("Embedded metadata", "Camera make", "Fujifilm"), ("Embedded metadata", "Camera model", "X-T5"), ("Embedded metadata", "Taken", "2026:08:14 09:21:07"), ("Embedded metadata", "Location (GPS)", "Present"), ("Embedded metadata", "EXIF block", "812 bytes")]); }
    if what == "ffmpeg" { fields.push(("Media", "Streams", NEEDS_FFMPEG)); }
    if what == "song" { fields.extend([("Media", "Container", "MP4/M4A"), ("Media", "Duration", "41:07"), ("Media", "Bit rate", "130 kb/s"), ("Media", "Title", "Phỏng vấn"), ("Streams", "Audio", "#0 aac · 44.1 kHz · stereo · 128 kb/s · Tiếng Việt"), ("Streams", "Cover art", "#1 mjpeg · 500×500")]); }
    (view.fields, view.started) = (fields.into_iter().map(|f| [f.0.into(), f.1.into(), f.2.into()]).collect(), true);
    if what == "photo" { app.copied = Some("4032 × 3024 px".into()); }
    if what == "list" {
        images(app, &mut MainWindow::default(), "done");
        app.images.rows[0].scan = Some(Verdict::Clean);
        let mut j = Job::new(1, Work::Images { settings: app.image_settings(), replace: false }, 1);
        (j.status, j.items) = (Status::Succeeded, vec![ItemResult { input: path.into(), output: Ok(r"D:\Ảnh\converted\DSC_0417.webp".into()) }]);
        app.jobs.list.push(j);
    }
    view
}

/// The editor: `one` image, or `many` while the first loads, with a size that cannot be.
fn editor(what: &str) -> Editor {
    let many = what == "many";
    let mut e = Editor::new(FileContext { items: (0..if many { 8 } else { 1 }).map(|i| Item { path: format!(r"D:\Ảnh\DSC_{:04}.png", 417 + i).into(), name: String::new(), kind: FileKind::Image }).collect() });
    if many { e.percent = "0".into(); return e; }
    (e.params, e.by_side) = (EditParams { rotate: 90, ..EditParams::NONE }, true);
    e.original = Some(Picture { result: false, size: (4032, 3024), bytes: 0, pixels: gallery::hills(1) });
    e
}

/// `scan`: as in the mockup; `scan-none`: nothing there; `scan-run`: it runs, one file could not be restored.
fn scan(app: &mut App, name: &str) {
    app.scan.tools = Some([true, false]);
    if name == "scan-none" { return; }
    let mut main = MainWindow::default();
    images(app, &mut main, "none");
    app.store.set("page", "scan");
    for (i, r) in app.images.rows.iter_mut().enumerate() { (r.state, r.scan) = (images::State::Waiting, match i { 0 => None, 3 => Some(Verdict::Suspicious), _ => Some(Verdict::Clean) }); }
    quarantine(app, 1);
    if name == "scan-run" {
        for r in &mut app.images.rows[2..] { r.state = images::State::Scanning; }
        quarantine(app, 2);
        app.scan.trouble = Some((app.scan.entries[0].stored.clone(), Trouble::NameTaken));
    }
}
fn quarantine(app: &mut App, n: usize) {
    let evil = [("invoice_scan.png", r"D:\Downloads", "Data appended after the image is an archive or program (polyglot)", "Dữ liệu gắn sau ảnh là file nén hoặc chương trình (polyglot)", "ZIP"), ("banner_free.gif", r"D:\Downloads\web", "File hash is on the blocklist", "Hash của file nằm trong danh sách chặn", "")];
    app.scan.entries = (0..n).map(|i| {
        let (name, folder, en, vi, detail) = evil[i % 2];
        Entry { original: Path::new(folder).join(name), stored: format!("{i}").into(), when: 0, sha256: String::new(), reasons: vec![(en.into(), vi.into(), detail.into())] }
    }).collect();
}

/// One job of each kind, as in the mockup and some more.
fn jobs(app: &mut App) {
    let item = |i: usize, output: Result<&str, &str>| ItemResult { input: format!(r"D:\Ảnh\scan_{i:02}.png").into(), output: output.map(Into::into).map_err(Into::into) };
    let mut add = |id: u64, op: Op, status: Status, total: usize, fails: &[&str], ago: u64| {
        let mut j = Job::new(id, Work::Op { op, dest: None, suffix: String::new() }, total);
        let done = match status { Status::Queued => 0, Status::Running => 3, _ => total };
        j.items = (0..done).map(|i| item(i + 4, fails.get(i).map_or(Ok(r"D:\Ảnh\a.png"), |e| Err(e)))).collect();
        j.status = status;
        if !status.active() {
            j.finished = Some(SystemTime::now() - Duration::from_secs(ago));
            j.undo = j.items.iter().filter_map(|i| Some(Undo::after(Some(op), &i.input, i.output.as_ref().ok()?))).collect();
            let _ = app.jobs.history.append(id, crate::app::now() - ago, j.work.id(), status, total, &j.items);
        }
        app.jobs.list.push(j);
    };
    let (memory, changed) = ("Not enough memory for this image", "File changed or missing since it was picked");
    add(1, Op::Zip, Status::Succeeded, 1, &[], 200_000);
    add(2, Op::Convert(OutputFormat::Avif), Status::Failed, 8, &[memory; 8], 86_400);
    add(3, Op::Convert(OutputFormat::Jpeg), Status::Failed, 1, &["Blocked: A file is hidden inside the image"], 3);
    add(4, Op::Rotate(90), Status::Succeeded, 1, &[], 2);
    add(5, Op::Compress(70), Status::Partial, 20, &[memory, changed], 1);
    add(6, Op::Convert(OutputFormat::WebP), Status::Running, 12, &[], 0);
    add(7, Op::Audio(AudioFormat::Mp3), Status::Queued, 1, &[], 0);
    if let Some(j) = app.jobs.list.iter_mut().find(|j| j.id == 4) { j.undone = Taken::All; }
}

const LONG: &str = r"D:\Ảnh\ảnh bìa mùa hè 2026 – bản cuối cùng gửi in.jpeg";

/// A notice or a dialog, and the size of its inside.
fn small(name: &str, app: &mut App) -> Option<(Box<dyn View>, (f32, f32))> {
    let convert = Work::Op { op: Op::Convert(OutputFormat::WebP), dest: None, suffix: String::new() };
    let mut job = Job::new(1, convert, 12);
    let item = |i: usize| ItemResult { input: format!(r"D:\Ảnh\DSC_{:04}.png", 417 + i).into(), output: Ok(format!(r"D:\Ảnh\DSC_{:04}.webp", 417 + i).into()) };
    (job.status, job.items, job.current) = (Status::Running, (0..3).map(item).collect(), Some(r"D:\Ảnh\DSC_0419.png".into()));
    let mut ended = |status, total, failed: Option<(usize, &str)>| {
        (job.status, job.total, job.finished) = (status, total, Some(SystemTime::now()));
        job.items = (0..total).map(item).collect();
        if let Some((n, why)) = failed { for i in &mut job.items[..n] { i.output = Err(why.into()); } }
        job.undo = job.items.iter().filter_map(|i| Some(Undo::after(None, &i.input, i.output.as_ref().ok()?))).collect();
    };
    let notice = match name {
        "notice-runs" => Notice::Job(1),
        "notice-part" => {
            (job.work, job.total, job.items, job.current) = (Work::Op { op: Op::Audio(AudioFormat::Mp3), dest: None, suffix: String::new() }, 1, Vec::new(), Some(r"D:\Ghi âm\phỏng vấn 03.m4a".into()));
            job.parts.insert("".into(), 43);
            Notice::Job(1)
        }
        "notice-done" => { ended(Status::Succeeded, 12, None); Notice::Job(1) }
        "notice-partly" => { ended(Status::Partial, 20, Some((2, "Not enough memory for this image"))); Notice::Job(1) }
        "notice-failed" => { ended(Status::Failed, 1, Some((1, "The content does not match the file type"))); Notice::Job(1) }
        "notice-long" => { ended(Status::Failed, 1, Some((1, Reason::FolderToOtherDrive.key()))); job.items[0].input = LONG.into(); Notice::Job(1) }
        "notice-long-changed" => Notice::Undone(Undone { job: 1, count: 0, kept: 1, refused: Some((LONG.into(), Reason::Changed.key().into())) }),
        "notice-folder" => Notice::NoFolder("Ctrl+Alt+V".into()),
        "notice-undone" => Notice::Undone(Undone { job: 1, count: 12, kept: 0, refused: None }),
        "notice-changed" => Notice::Undone(Undone { job: 1, count: 11, kept: 1, refused: Some((r"D:\Ảnh\DSC_0417.webp".into(), Reason::Changed.key().into())) }),
        "notice-refused" => Notice::Undone(Undone { job: 1, count: 0, kept: 1, refused: Some((r"D:\Ảnh\DSC_0417.webp".into(), Reason::InUse.key().into())) }),
        "notice-refused-two" => Notice::Undone(Undone { job: 1, count: 1, kept: 2, refused: Some((r"D:\Ảnh\DSC_0417.webp".into(), Reason::InUse.key().into())) }),
        "notice-long-many" => Notice::Undone(Undone { job: 1, count: 0, kept: 100, refused: Some((LONG.into(), Reason::Changed.key().into())) }),
        "notice-quarantine" => Notice::Quarantined(2, "invoice_scan.png".into()),
        "notice-report" => Notice::Report(Ok(r"D:\Ảnh\gdra-scan.csv".into())),
        "dialog-quarantine" | "dialog-quarantine-many" => {
            quarantine(app, if name.ends_with("many") { 9 } else { 2 });
            app.scan.fresh = app.scan.entries.iter().map(|e| e.stored.clone()).collect();
            return Some((Box::new(Quarantined), (WIDE, 300.0)));
        }
        "dialog-restore" | "dialog-delete" => return Some((Box::new(Confirm::TakeOut { stored: "0".into(), name: "invoice_scan.png".into(), delete: name == "dialog-delete" }), (440.0, 176.0))),
        "notice-paused" => Notice::Wheel { on: false },
        "dialog-move" => {
            let file = |i| Item { path: format!(r"D:\Downloads\{i}.pdf").into(), name: format!("{i}.pdf"), kind: FileKind::Pdf };
            return Some((Box::new(Confirm::Move { files: FileContext { items: (0..12).map(file).collect() }, to: r"E:\Lưu trữ\2026".into() }), (440.0, 176.0)));
        }
        "dialog-stop" => return Some((Box::new(Confirm::Stop { job: "WebP".into(), done: 3, all: 12 }), (440.0, 176.0))),
        "dialog-shortcut" => {
            app.recorded = Some(Combo { mods: 3, vk: 0x56 });
            return Some((Box::new(SetShortcut::new(Some(Shortcut::Wheel), app)), (440.0, 236.0)));
        }
        "dialog-key" => return Some((Box::new(SetShortcut::new(None, app)), (440.0, 236.0))),
        "dialog-preset" => return Some((Box::new(SavePreset::default()), (440.0, 196.0))),
        "dialog-ffmpeg" | "dialog-ffmpeg-down" | "dialog-ffmpeg-failed" => { ffmpeg(app, name.trim_start_matches("dialog-ffmpeg").trim_start_matches('-')); return Some((Box::new(Prompt::default()), (440.0, 200.0))); }
        "dialog-guide" => return Some((Box::new(Guide), (guide::WIDTH, 480.0))),
        "info-photo" | "info-reading" | "info-ffmpeg" | "info-song" | "info-list" => return Some((Box::new(info(app, &name[5..])), (480.0, 560.0))),
        "editor-one" | "editor-many" => return Some((Box::new(editor(&name[7..])), (760.0, 500.0))),
        "dialog-clear" => return Some((Box::new(Confirm::ClearHistory), (440.0, 176.0))),
        _ => return None,
    };
    app.jobs.list.push(job);
    Some((Box::new(notice), (360.0, 100.0)))
}

/// A wheel 8 seconds after it opened: a ring (convert, tools, actions, or that of a wav or mp4), group, empty, nothing, or a season.
fn pose(what: &str) -> (Wheel, Instant) {
    let season = [("spring", Season::Spring), ("summer", Season::Summer), ("autumn", Season::Autumn), ("winter", Season::Winter)].into_iter().find(|s| s.0 == what).map(|s| s.1);
    let images = |n: usize| FileContext { items: (0..n).map(|i| Item { path: format!("{i}.svg").into(), name: format!("{i}.svg"), kind: FileKind::Image }).collect() };
    let one = |ext: &str, kind| Some(FileContext { items: vec![Item { path: format!("a.{ext}").into(), name: format!("a.{ext}"), kind }] });
    let (mode, files, hot) = match what {
        "tools" => (Mode::Tools, None, 0),
        "summer" | "winter" => (Mode::Tools, None, 3),
        "actions" => (Mode::Actions, Some(images(1)), 1),
        "group" => (Mode::Tools, None, 0),
        "wav" | "mp4" => (Mode::Convert, one(what, if what == "wav" { FileKind::Audio } else { FileKind::Video }), 0),
        "empty" => (Mode::Convert, one("txt", FileKind::Other), 0),
        "nothing" => (Mode::Convert, Some(FileContext::default()), 0),
        _ => (Mode::Convert, Some(images(3)), 2),
    };
    let opened = Instant::now();
    let mut w = Wheel::new(Config::plain(season), mode, true, files, opened);
    let point = |w: &mut Wheel| { let a = hot as f32 * std::f32::consts::TAU / w.ring.len().max(1) as f32; w.point(Some(Pt { x: a.sin() * 120.0, y: -a.cos() * 120.0 }), opened); };
    point(&mut w);
    if what == "group" { w.tick(opened + Duration::from_secs(1)); point(&mut w); }
    (w, opened + Duration::from_secs(8))
}

/// The exit code.
pub fn main(args: impl Iterator<Item = OsString>) -> i32 {
    match run(&args.filter_map(|a| a.into_string().ok()).collect::<Vec<_>>()) {
        Ok(()) => 0,
        Err(e) => { eprintln!("{e}"); 1 }
    }
}

fn run(args: &[String]) -> anyhow::Result<()> {
    let [view, out, ..] = args else { anyhow::bail!("--shot needs a view and a file") };
    let option = |name: &str, default: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map_or(default, |v| v).to_string();
    let theme = match option("--theme", "dark").as_str() { "light" => theme::LIGHT, "hc" => aquatic(), _ => theme::DARK };
    let lang = if option("--lang", "en") == "vi" { Lang::Vi } else { Lang::En };
    let scale: f32 = option("--scale", "1").parse()?;
    let size = match option("--size", "").split_once('x') { Some((w, h)) => (w.parse()?, h.parse()?), None => (0.0, 0.0) };
    let dir = std::env::temp_dir().join(format!("gdra-shot-{}", std::process::id()));
    let (mut view, own) = scene(view, &dir);
    let size = if size.0 > 0.0 { size } else { own };

    let text = TextEngine::new()?;
    let env = Env { text: &text, theme: &theme, lang, scale };
    let mut state = UiState::default();
    let pointer = option("--pointer", "").split_once(',').and_then(|(x, y)| Some(Pt { x: x.parse().ok()?, y: y.parse().ok()? }));
    state.handle(env, size, Event::None, &mut view);
    if let Some(p) = pointer { state.handle(env, size, Event::Move(p), &mut view); }
    // What takes its height from its content, and the back of a notice, are as on screen.
    let size = if [360.0, 440.0, WIDE, guide::WIDTH].contains(&own.0) { state.handle(env, (own.0, state.height), Event::None, &mut view); (own.0, state.height) } else { size };
    let back = match own.0 { 360.0 => theme.popup, 400.0 => Color::new(0x808890, 100), _ => theme.window };
    if own == gallery::SIZE { Gallery::pose(&mut state); }
    let mut draw = |c: Canvas| state.draw(env, size, c, &mut view);

    let px = |v: f32| (v * scale).round() as i32;
    let (width, height) = (px(size.0), px(size.1));
    // SAFETY: a memory DC of its own; what is copied to it goes nowhere.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut time = |r: RECT, times: u32| {
            let start = Instant::now();
            for _ in 0..times { canvas::paint(dc, r, scale, back, &text, &mut draw); }
            start.elapsed().as_secs_f64() * 1000.0 / times as f64
        };
        let full = RECT { left: 0, top: 0, right: width, bottom: height };
        let row = RECT { left: px(24.0), top: px(76.0), right: px(814.0), bottom: px(120.0) };
        let (first, full, row) = (time(full, 1), time(full, 20), time(row, 50));
        let _ = DeleteDC(dc);
        let (private_ws, private) = memory();
        println!("{width}x{height}: first paint {first:.1} ms, full {full:.1} ms, one row {row:.2} ms, private working set {private_ws:.1} MB, private bytes {private:.1} MB");
    }
    let mut buf = image((width, height), scale, back, &text, &mut draw);
    for p in buf.as_chunks_mut::<4>().0 { p.swap(0, 2); }
    image::save_buffer(out, &buf, width as u32, height as u32, image::ExtendedColorType::Rgba8)?;
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// The whole window as BGRA.
fn image((w, h): (i32, i32), scale: f32, clear: Color, text: &TextEngine, draw: &mut dyn FnMut(Canvas)) -> Vec<u8> {
    let mut buf = vec![0; (w * h * 4) as usize];
    canvas::fill_all(&mut buf, clear);
    draw(Canvas::new(&mut buf, w, (0, 0), scale, text));
    buf
}

/// Private working set and private bytes in MB.
fn memory() -> (f64, f64) {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // SAFETY: `m` is as large as `cb` says.
    unsafe { let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb); }
    let mb = |bytes: usize| bytes as f64 / 1048576.0;
    (mb(m.PrivateWorkingSetSize), mb(m.PrivateUsage))
}

/// The colours of the Windows contrast theme "Aquatic", as in the mockup.
fn aquatic() -> Theme {
    let c = |rgb| Color::new(rgb, 100);
    Theme::high_contrast(&SysColors { window: c(0x202020), window_text: c(0xFFFFFF), gray_text: c(0xA6A6A6), button_face: c(0x202020), button_text: c(0xFFFFFF), highlight: c(0x8EE3F0), highlight_text: c(0x263B50) })
}

#[cfg(test)]
mod again;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_of_the_main_window_fits_in_both_languages() {
        let (dir, text) = (crate::common::dir("fits"), TextEngine::new().unwrap());
        for (page, lang, width) in ["files", "general", "wheel", "activity", "activity-jobs", "images", "images-files", "images-run", "images-done", "images-options", "images-none", "images-broken", "scan", "scan-none", "scan-run", "audio", "audio-down", "audio-check", "audio-failed", "audio-own", "audio-busy", "audio-path", "menu", "menu-on", "menu-failed", "menu-part"].into_iter().flat_map(|p| [Lang::En, Lang::Vi].map(|l| (p, l))).flat_map(|(p, l)| [MAIN.0, 640.0].map(|w| (p, l, w))) {
            let (mut view, _) = scene(page, &dir);
            let mut state = UiState::default();
            // As high as it takes to see the whole page.
            let size = (width, 1600.0);
            let env = Env { text: &text, theme: &theme::DARK, lang, scale: 1.0 };
            state.handle(env, size, Event::None, &mut view);
            text.cut.take();
            image((size.0 as i32, size.1 as i32), 1.0, theme::DARK.window, &text, &mut |c| state.draw(env, size, c, &mut view));
            assert_eq!(text.cut.take(), [""; 0], "{page} in {} at {width}", lang.tr("English", "Vietnamese"));
        }
    }

    /// As in a maximized window: only Images has parts beside each other that can use the width.
    #[test]
    fn images_takes_the_whole_width_and_the_other_pages_stay_readable() {
        use crate::ui::core::Role;
        let (dir, text) = (crate::common::dir("width"), TextEngine::new().unwrap());
        let env = Env { text: &text, theme: &theme::DARK, lang: Lang::En, scale: 1.0 };
        for (page, width, left, right) in [("images-files", 1920.0, 264.0, 1896.0), ("images-files", MAIN.0, 264.0, 1080.0), ("files", 1920.0, 580.0, 1580.0)] {
            let (mut view, mut state) = (scene(page, &dir).0, UiState::default());
            state.handle(env, (width, 1000.0), Event::None, &mut view);
            let title = state.nodes().iter().find(|n| n.role == Role::Heading).unwrap().rect;
            let edge = state.nodes().iter().filter(|n| n.rect.x >= left).map(|n| n.rect.right()).fold(0.0, f32::max);
            // With the focus ring of the switch.
            assert_eq!((title.x, edge), (left, right + 4.0), "{page} at {width}");
        }
    }

    #[test]
    fn every_text_of_the_small_windows_fits_in_both_languages() {
        let (dir, text) = (crate::common::dir("small"), TextEngine::new().unwrap());
        let names = ["wheel-convert", "wheel-tools", "wheel-actions", "wheel-group", "wheel-empty", "wheel-nothing", "notice-runs", "notice-part", "notice-done", "notice-partly", "notice-failed", "notice-folder", "notice-undone",
            "notice-changed", "notice-refused", "notice-refused-two", "notice-long-many", "notice-long", "notice-long-changed", "notice-paused", "dialog-move", "dialog-stop", "dialog-shortcut", "dialog-key", "dialog-clear", "dialog-preset", "notice-quarantine", "notice-report", "dialog-quarantine", "dialog-quarantine-many", "dialog-restore", "dialog-delete",
            "dialog-ffmpeg", "dialog-ffmpeg-down", "dialog-ffmpeg-failed", "dialog-guide", "info-photo", "info-reading", "info-ffmpeg", "info-song", "info-list", "editor-one", "editor-many"];
        for (name, lang) in names.into_iter().flat_map(|n| [(n, Lang::En), (n, Lang::Vi)]) {
            let (mut view, size) = scene(name, &dir);
            let (env, mut state) = (Env { text: &text, theme: &theme::DARK, lang, scale: 1.0 }, UiState::default());
            state.handle(env, size, Event::None, &mut view);
            text.cut.take();
            image((size.0 as i32, 700), 1.0, theme::DARK.window, &text, &mut |c| state.draw(env, size, c, &mut view));
            assert_eq!(text.cut.take(), [""; 0], "{name} in {}", lang.tr("English", "Vietnamese"));
        }
    }

    #[test]
    fn a_long_file_name_leaves_room_for_the_reason() {
        let (dir, text) = (crate::common::dir("long"), TextEngine::new().unwrap());
        let reasons: Vec<Reason> = (0..).map_while(Reason::from_code).collect();
        for (why, lang) in reasons.iter().flat_map(|r| [(r, Lang::En), (r, Lang::Vi)]) {
            let mut app = App::open(&dir, Default::default(), Arc::new(|| {}));
            let Some((mut notice, size)) = small("notice-long", &mut app) else { unreachable!() };
            app.jobs.list[0].items[0].output = Err(why.key().into());
            let (env, mut state) = (Env { text: &text, theme: &theme::DARK, lang, scale: 1.0 }, UiState::default());
            let mut view = |ui: &mut Ui| notice.ui(ui, &mut app);
            state.handle(env, size, Event::None, &mut view);
            text.cut.take();
            image((size.0 as i32, 200), 1.0, theme::DARK.window, &text, &mut |c| state.draw(env, size, c, &mut view));
            assert_eq!(text.cut.take(), [""; 0], "{why:?}");
        }
    }

    /// Someone who hears the window needs a name for each control, and someone without a mouse needs a way to each.
    #[test]
    fn every_control_has_a_name_and_is_reached_by_keys() {
        use crate::ui::core::{Key, Role};
        let (dir, text) = (crate::common::dir("keys"), TextEngine::new().unwrap());
        for name in ["files", "general", "wheel", "activity-jobs", "images", "images-files", "images-run", "images-done", "images-options", "scan", "scan-none", "audio", "audio-down", "audio-own", "menu",
            "notice-runs", "notice-done", "dialog-move", "dialog-shortcut", "dialog-preset", "dialog-quarantine", "dialog-ffmpeg", "dialog-guide", "info-list", "editor-one", "editor-many"] {
            let (mut view, size) = scene(name, &dir);
            let (env, size, mut state) = (Env { text: &text, theme: &theme::DARK, lang: Lang::En, scale: 1.0 }, (size.0, 1600.0), UiState::default());
            state.handle(env, size, Event::None, &mut view);
            let (mut controls, mut reached) = (state.nodes().to_vec(), std::collections::HashSet::new());
            for _ in 0..controls.len() {
                state.handle(env, size, Event::Key(Key::Tab), &mut view);
                let Some(id) = state.focused() else { break };
                if !reached.insert(id) { break; }
                state.handle(env, size, Event::Edited(id, false), &mut view); // Tab opens the box of a field
            }
            controls.extend_from_slice(state.nodes()); // a row shows its buttons only with the focus
            for n in controls.iter().filter(|n| n.role.takes_focus()) {
                assert!(!n.name.trim().is_empty(), "a {:?} without a name at {:?} in {name}", n.role, n.rect);
                // Tab goes to one of a group, and the arrow keys to the others.
                if n.enabled && !matches!(n.role, Role::Radio | Role::Tab) { assert!(reached.contains(&n.id), "{:?} \"{}\" in {name}", n.role, n.name); }
            }
        }
    }

    #[test]
    fn a_wheel_without_motion_stands_still_from_the_first_moment() {
        let text = TextEngine::new().unwrap();
        for season in ["spring", "summer", "autumn", "winter"] {
            let mut wheel = pose(season).0;
            let mut at = |motion, ms| {
                wheel.config.motion = motion;
                let now = wheel.opened + Duration::from_millis(ms);
                assert!(motion || wheel_paint::zoom(&wheel, now) == 1.0);
                image((400, 400), 1.0, Color::CLEAR, &text, &mut |mut c| wheel_paint::paint(&mut c, &wheel, &theme::DARK, Lang::En, now))
            };
            assert!(at(false, 0) == at(false, 100) && at(false, 0) == at(false, 8000), "{season}");
            assert!(at(true, 7000) != at(true, 8000), "{season} moves otherwise");
        }
    }

    #[test]
    fn a_ring_of_one_item_has_no_line_in_it() {
        let text = TextEngine::new().unwrap();
        for lit in [true, false] {
            let (mut wheel, now) = pose("wav");
            assert_eq!(wheel.ring.len(), 1);
            if !lit { wheel.point(None, now); }
            for scale in [1.0, 1.25, 1.5] {
                let side = (400.0 * scale) as usize;
                let all = image((side as i32, side as i32), scale, Color::CLEAR, &text, &mut |mut c| wheel_paint::paint(&mut c, &wheel, &theme::DARK, Lang::En, now));
                // Across the place opposite of its text, from the hub to the rim.
                for y in (268.0 * scale) as usize..(370.0 * scale) as usize {
                    let row = &all[(y * side + side / 2 - 6) * 4..(y * side + side / 2 + 6) * 4];
                    assert!(row.chunks(4).all(|p| p == &row[..4]), "{y} at {scale}, lit: {lit}");
                }
            }
        }
    }

    /// Draws the gallery whole, and in bands put together.
    fn draw_both(lang: Lang, theme: &Theme, scale: f32) -> (TextEngine, Vec<u8>, Vec<u8>) {
        let text = TextEngine::new().unwrap();
        let env = Env { text: &text, theme, lang, scale };
        let (gallery, mut state) = (Gallery::default(), UiState::default());
        state.handle(env, gallery::SIZE, Event::None, &mut |ui| gallery.ui(ui));
        let mut draw = |c: Canvas| state.draw(env, gallery::SIZE, c, &mut |ui| gallery.ui(ui));
        let (w, h) = ((gallery::SIZE.0 * scale) as i32, (gallery::SIZE.1 * scale) as i32);
        let whole = image((w, h), scale, theme.window, &text, &mut draw);
        let mut bands = vec![0; whole.len()];
        canvas::fill_all(&mut bands, theme.window);
        for (i, band) in bands.chunks_mut(w as usize * 4 * 37).enumerate() { draw(Canvas::new(band, w, (0, i as i32 * 37), scale, &text)); }
        (text, whole, bands)
    }

    #[test]
    fn bands_and_one_piece_give_the_same_picture() {
        for scale in [1.0, 1.25] {
            let (_, whole, bands) = draw_both(Lang::Vi, &theme::LIGHT, scale);
            // tiny-skia rounds the edge of a curve a little differently where a band cuts it: single pixels in corners.
            let off = whole.iter().zip(&bands).filter(|(a, b)| a.abs_diff(**b) > 48).count();
            assert_eq!(off, 0, "bytes that differ at {scale}");
        }
    }

    /// Only the texts that are too long on purpose may lose a part. A control whose text is cut is too narrow.
    #[test]
    fn every_text_fits_its_box_in_both_languages() {
        for lang in [Lang::En, Lang::Vi] {
            let (text, ..) = draw_both(lang, &theme::DARK, 1.0);
            let mut cut = text.cut.take();
            cut.retain(|s| !s.ends_with(".jpg") && !s.ends_with(".png"));
            // "Off" beside it leaves too little in a nav item of 116; the real one is 224 wide.
            assert_eq!(cut, [lang.tr("Audio", "Âm thanh")]);
        }
    }

    /// A window paints only what `handle` gives back, so every pixel that is different must be in there. A picture of a whole
    /// window does not show such a mistake.
    #[test]
    fn whatever_looks_different_is_painted_again() {
        const SCALE: f32 = 1.25; // edges fall between pixels
        let text = TextEngine::new().unwrap();
        let dir = crate::common::dir("shot-again");
        let mut wrong = Vec::new();
        for (names, size) in [
            (&["images", "images-files", "images-run", "images-done", "images-options", "images-none", "images-broken", "images-drag"][..], MAIN),
            (&["activity", "activity-jobs"], MAIN), (&["scan", "scan-none", "scan-run"], MAIN), (&["menu", "menu-on", "menu-failed", "menu-part"], MAIN),
            (&["audio", "audio-down", "audio-check", "audio-failed", "audio-own", "audio-busy", "audio-path"], MAIN), (&["general", "files", "wheel", "images-done"], MAIN),
            (&["notice-runs", "notice-done", "notice-partly", "notice-failed", "notice-undone"], (360.0, 140.0)),
        ] {
            for (from, to) in names.windows(2).flat_map(|w| [(w[0], w[1]), (w[1], w[0])]) {
                let env = Env { text: &text, theme: &theme::DARK, lang: Lang::En, scale: SCALE };
                let (mut state, pixels) = (UiState::default(), ((size.0 * SCALE) as i32, (size.1 * SCALE) as i32));
                let ((mut before, _), (mut after, _)) = (scene(from, &dir), scene(to, &dir));
                for _ in 0..2 { state.handle(env, size, Event::None, &mut before); }
                let old = image(pixels, SCALE, theme::DARK.window, &text, &mut |c| state.draw(env, size, c, &mut before));
                let painted = state.handle(env, size, Event::None, &mut after);
                let new = image(pixels, SCALE, theme::DARK.window, &text, &mut |c| state.draw(env, size, c, &mut after));
                let missed = old.chunks(4).zip(new.chunks(4)).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| (i as i32 % pixels.0, i as i32 / pixels.0))
                    .filter(|(x, y)| !painted.iter().map(|r| crate::ui::window::dirty(*r, SCALE)).any(|r| *x >= r.left && *x < r.right && *y >= r.top && *y < r.bottom)).collect::<Vec<_>>();
                if let Some(first) = missed.first() { wrong.push(format!("{from} to {to}: {} pixels, first at {first:?}, last at {:?}", missed.len(), missed.last().unwrap())); }
            }
        }
        assert!(wrong.is_empty(), "{} changes are not painted:\n{}", wrong.len(), wrong.join("\n"));
    }
}
