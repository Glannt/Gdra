//! The small window at the bottom right that says what became of a job or shortcut. There is one; the newest replaces it.
use super::{canvas::{Color, Rect}, core::{Id, Role, Ui}, i18n::Lang, pages::images::SHIELD, text::{Align, Overflow, Style, TextEngine}, widgets::*, window::{Kind, Spec, View}};
use crate::{app::{Act, App, Command, jobs::{Job, Status, Undone}}, domain::{reason::{Reason, os_code}, registry::{self, Op, Text}}, ipc::Work, security};
use std::{path::{Path, PathBuf}, time::Duration};

const WIDTH: f32 = 360.0;
/// How long a result stays, and how long its Undo is offered.
const LIFE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// This job runs, or it ended.
    Job(u64),
    Undone(Undone),
    /// The clipboard became this file.
    Saved(PathBuf),
    NotSaved(String),
    NothingToSave,
    /// The keys of the clipboard shortcut.
    NoFolder(String),
    Copied(Text),
    Wheel { on: bool },
    /// The chosen action cannot be done with the files, for this reason of `registry::can_apply`.
    NoFit(&'static str),
    /// So many dangerous files went to quarantine; this is one of them.
    Quarantined(usize, String),
    /// The table of the scan was saved here, or why not.
    Report(Result<PathBuf, String>),
}

impl Notice {
    pub const KEY: &str = "notice";
    pub fn spec(&self, app: &App) -> Spec {
        let runs = matches!(self, Self::Job(id) if app.jobs.list.iter().any(|j| j.id == *id && j.status.active()));
        Spec { key: Self::KEY, kind: Kind::Notice { life: (!runs).then_some(LIFE) }, size: (WIDTH, 100.0), min: (WIDTH, 0.0), saved: None }
    }

    fn content(&self, app: &App, l: Lang) -> Content {
        match self {
            Self::Job(id) => app.jobs.list.iter().find(|j| j.id == *id).map(|j| of_job(j, l)).unwrap_or_default(),
            Self::Undone(u) => of_undone(u, l),
            Self::Saved(path) => Content { buttons: vec![(SHOW, Act::Reveal(path.clone()))], ..say(icon::CHECK, l.tr("Clipboard saved", "Đã lưu clipboard"), name(path)) },
            Self::NotSaved(why) => say(icon::FAILED, l.tr("Clipboard not saved", "Chưa lưu được clipboard"), reason(why, l)),
            Self::NothingToSave => say(INFO, l.tr("Nothing to save", "Không có gì để lưu"), l.tr("Copy an image or text first.", "Hãy sao chép ảnh hoặc chữ trước.").into()),
            Self::NoFolder(keys) => say(INFO, l.tr("No folder in front", "Chưa mở thư mục nào"), [l.tr("Open a folder in Explorer, then press ", "Mở một thư mục trong Explorer rồi nhấn lại "), keys, l.tr(" again.", ".")].concat()),
            Self::Copied(what) => say(icon::CHECK, l.pick(*what), String::new()),
            Self::NoFit(registry::SAME_FORMAT) => say(INFO, l.tr("Nothing to convert", "Không cần chuyển đổi"), l.tr("Already in this format.", "Tệp đã ở định dạng này.").into()),
            Self::NoFit(_) => say(icon::FAILED, l.tr("Not done", "Không thực hiện"), l.tr("This action does not fit all these files.", "Thao tác này không hợp với tất cả tệp này.").into()),
            Self::Quarantined(n, first) => Content { buttons: vec![(("Review", "Xem lại"), Act::Review)], ..say(SHIELD, &super::dialog::quarantined(*n, l), and_more(first.clone(), *n, l)) },
            Self::Report(Ok(path)) => Content { buttons: vec![(SHOW, Act::Reveal(path.clone()))], ..say(icon::CHECK, l.tr("Report saved", "Đã lưu báo cáo"), name(path)) },
            Self::Report(Err(why)) => say(icon::FAILED, l.tr("Report not saved", "Chưa lưu được báo cáo"), reason(why, l)),
            Self::Wheel { on: true } => say(icon::CHECK, l.tr("Wheel is on", "Đã bật vòng thao tác"), String::new()),
            Self::Wheel { on: false } => say('\u{E769}', l.tr("Wheel paused", "Đã tạm dừng vòng thao tác"), String::new()),
        }
    }
}

fn say(icon: char, title: &str, detail: String) -> Content { Content { icon, title: title.into(), detail, ..Content::default() } }

fn of_undone(u: &Undone, l: Lang) -> Content {
    let Some((path, why)) = &u.refused else { return say(UNDO, l.tr("Undone", "Đã hoàn tác"), count(u.count, l)) };
    let name = name(path);
    let mut title = [l.tr("Not undone: ", "Chưa hoàn tác: "), &and_more(name.clone(), u.kept, l)].concat();
    let mut detail = Vec::new();
    let changed = l.tr(" was changed", " đã bị sửa");
    // The reason is that of the first file; the others may have another.
    match (Reason::parse(why).0 == Reason::Changed, u.kept > 1) {
        (true, false) => title = [&title, changed, "."].concat(),
        (true, true) => detail.push([&name, changed].concat()),
        (false, false) => detail.push(reason(why, l)),
        (false, true) => detail.push(format!("{name}: {}", reason(why, l))),
    }
    if u.count > 0 { detail.push([l.tr("Undone: ", "Đã hoàn tác: "), &count(u.count, l)].concat()); }
    let buttons = if Reason::parse(why).0 == Reason::Gone { Vec::new() } else { vec![(SHOW, Act::Reveal(path.clone()))] };
    Content { name, buttons, ..say(icon::WARNING, &title, detail.join(". ")) }
}

const UNDO: char = '\u{E7A7}';
pub const INFO: char = '\u{E946}';
pub const RUNS: char = '\u{E895}';
pub const SHOW: Text = ("Show", "Hiện tệp");
pub const WAITS: char = '\u{E823}';
/// What a job waits for: FFmpeg, or the jobs before it.
pub fn waits(j: &Job, l: Lang) -> String {
    if j.needs_ffmpeg { l.tr("Waiting for FFmpeg", "Đang chờ FFmpeg").into() } else { format!("{}, {}", l.tr("Waiting", "Đang chờ"), count(j.total, l)) }
}
const CANCEL: Text = ("Cancel", "Hủy");
const DETAILS: Text = ("Details", "Chi tiết");

#[derive(Default, Debug, PartialEq)]
struct Content { icon: char, title: String, detail: String, /** Of a file, in the title or the detail: it gives way where they are too long. */ name: String, done: Option<f32>, buttons: Vec<(Text, Act)> }

pub fn name(p: &Path) -> String { p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into() }
pub fn count(n: usize, l: Lang) -> String { format!("{n} {}", l.tr(if n == 1 { "file" } else { "files" }, "tệp")) }
/// "a.png and 1 more"
fn and_more(first: String, n: usize, l: Lang) -> String { if n > 1 { format!("{first}{}{}{}", l.tr(" and ", " và "), n - 1, l.tr(" more", " tệp khác")) } else { first } }
/// "3 of 12"; of long files also "0 of 2, 43%", or "43%" of the only one.
pub fn how_far(j: &Job, l: Lang) -> String {
    let count = part(j.items.len(), j.total, l);
    if !j.says_percent() { return count; }
    let done = percent(j.progress());
    if j.total == 1 { format!("{done}%") } else { format!("{count}, {done}%") }
}
/// "3 of 12"
pub fn part(done: usize, all: usize, l: Lang) -> String { format!("{done}{}{all}", l.tr(" of ", "/")) }

/// The text of an error for the user. The words of Windows and of libraries stay in the history file: they are in one
/// language, and full of paths.
pub fn reason(text: &str, l: Lang) -> String {
    let (r, detail) = Reason::parse(text);
    let label = l.pick(r.label());
    match r {
        Reason::Windows => os_code(detail).map_or(label.into(), |n| format!("{label} {n}")),
        // The name of the entry, or the limit of the format.
        Reason::UnsafeZip | Reason::ZipSameName | Reason::TooLargeForFormat if !detail.is_empty() => format!("{label}: {detail}"),
        Reason::Blocked => {
            let why: Vec<String> = detail.split("; ").filter_map(|en| security::TEXTS.iter().find(|t| t.0 == en)).map(|t| l.tr(t.0, &tep(t.1)).into()).collect();
            if why.is_empty() { label.into() } else { format!("{label}: {}", why.join("; ")) }
        }
        _ => label.into(),
    }
}

/// The Vietnamese texts of the scanner say "file"; the design says "tệp".
pub fn tep(text: &str) -> String { text.replace("File", "Tệp").replace("file", "tệp") }

/// What a job does, as in the list of jobs.
pub fn job_title(work: &Work, l: Lang) -> String {
    op_title(match work { Work::Images { settings, .. } => Op::Convert(settings.format), Work::Op { op, .. } => *op }, l)
}

pub fn op_title(op: Op, l: Lang) -> String {
    let label = registry::all().find(|d| d.id == registry::id_of(op)).map_or("", |d| l.pick(d.label));
    match op {
        Op::Convert(_) | Op::Audio(_) if label.is_empty() => l.tr("Compress images", "Nén ảnh").into(), // every file keeps its format
        Op::Convert(_) | Op::Audio(_) => format!("{} {label}", l.tr("Convert to", "Chuyển sang")),
        Op::Compress(_) => format!("{}, {}", l.tr("Compress", "Nén"), label.to_lowercase()),
        Op::Rotate(_) => format!("{} {}", l.tr("Rotate", "Xoay"), label.to_lowercase()),
        Op::Flip(_) => format!("{} {}", l.tr("Flip", "Lật"), label.to_lowercase()),
        _ => label.trim_end_matches('…').into(),
    }
}

fn of_job(j: &Job, l: Lang) -> Content {
    let title = job_title(&j.work, l);
    let good: Vec<&PathBuf> = j.items.iter().filter_map(|i| i.output.as_ref().ok()).collect();
    let (bad, name_of_bad) = j.items.iter().find_map(|i| i.output.as_ref().err().map(|e| (format!("{}: {}", name(&i.input), reason(e, l)), name(&i.input)))).unwrap_or_default();
    let image = match &j.work { Work::Op { op: Op::Convert(f), .. } => Some(f), _ => None };
    let results = good.first().map(|p| and_more(name(p), good.len(), l)).unwrap_or_default();
    let mut buttons = Vec::new();
    if !j.status.active() && j.undo_open(Duration::MAX) { buttons.push((("Undo", "Hoàn tác"), Act::Undo(j.id))); }
    if let Some(first) = good.first().filter(|_| !j.status.active()) { buttons.push((SHOW, Act::Reveal((*first).clone()))); }
    match j.status {
        Status::Queued => Content { icon: WAITS, title, detail: waits(j, l), buttons: vec![(CANCEL, Act::Cancel(j.id))], ..Content::default() },
        Status::Running => Content {
            icon: RUNS, title: format!("{title}, {}", how_far(j, l)), detail: j.current.as_deref().map(name).unwrap_or_default(), done: Some(j.progress()),
            buttons: vec![(CANCEL, Act::Cancel(j.id))], ..Content::default()
        },
        Status::Succeeded => {
            let title = match image {
                Some(f) => format!("{} {} {} {}", l.tr("Converted", "Đã chuyển"), good.len(), l.tr(if good.len() == 1 { "image to" } else { "images to" }, "ảnh sang"), f.label()),
                None => format!("{title}, {}", l.tr("done", "xong")),
            };
            Content { icon: icon::CHECK, title, detail: results, buttons, ..Content::default() }
        }
        Status::Partial => {
            buttons.push((DETAILS, Act::Details));
            Content { icon: icon::WARNING, title: format!("{}, {}", l.tr("Partly done", "Xong một phần"), part(good.len(), j.total, l)), detail: bad, name: name_of_bad, done: None, buttons }
        }
        Status::Failed => {
            let title = if image.is_some() { l.tr("Not converted", "Không chuyển đổi được").into() } else { format!("{title}, {}", l.tr("failed", "lỗi")) };
            Content { icon: icon::FAILED, title, detail: bad, name: name_of_bad, done: None, buttons: vec![(DETAILS, Act::Details)] }
        }
        Status::Cancelled => Content { icon: INFO, title: format!("{title}, {}", l.tr("cancelled", "đã hủy")), detail: results, buttons, ..Content::default() },
    }
}

/// `text` for a line of `width`: what is too much is taken out of the middle of `name`, but its extension stays.
fn fit(engine: &TextEngine, text: &str, name: &str, style: Style, width: f32) -> String {
    /// Room for ".jpeg" behind the dots and as much before them.
    const LEAST: f32 = 80.0;
    let wide = |s: &str| engine.measure(s, style, f32::INFINITY).0;
    let over = wide(text) - width;
    // Kerning beside the name can add a part of a pixel.
    if name.is_empty() || over <= 0.0 { text.into() } else { text.replacen(name, &engine.shortened(name, style, (wide(name) - over - 1.0).max(LEAST)), 1) }
}

const ID: Id = Id::new("notice");

impl View for Notice {
    fn title(&self, _: Lang) -> String { "Gdra".into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let (t, l, c) = (ui.theme, ui.lang, self.content(app, ui.lang));
        let whole = Rect { x: 0.0, y: 0.0, ..ui.area };
        if let Some(canvas) = ui.canvas() { canvas.stroke(whole, 8.0, 1.0, t.pop_stroke); }
        let color: Color = match c.icon { icon::WARNING => t.warning, icon::FAILED | SHIELD => t.danger, _ => t.text };

        ui.space(4.0);
        let head = ui.row(32.0).cut_left(16.0).cut_right(4.0);
        ui.draw_text(c.icon.encode_utf8(&mut [0; 4]), Style::Icon, head.at_left(16.0, 16.0), Align::Center, Overflow::End, color);
        let r = head.cut_left(28.0).cut_right(36.0);
        ui.text_node(r, Role::Text, &c.title, t.text);
        ui.draw_text(&fit(ui.text, &c.title, &c.name, Style::Strong, r.w), Style::Strong, r, Align::Left, Overflow::End, t.text);
        if icon_button(ui, ID.at(0), head.at_right(32.0, 32.0), icon::CLOSE, l.tr("Close", "Đóng")) { ui.close(); }

        let inside = |r: Rect| r.cut_left(44.0).cut_right(16.0);
        if !c.detail.is_empty() {
            let shown = fit(ui.text, &c.detail, &c.name, Style::Caption, WIDTH - 60.0);
            // Beside buttons the detail has one line, alone it has two, and so has a reason that is long by itself.
            let h = if c.buttons.is_empty() || !c.name.is_empty() { ui.text.measure(&shown, Style::Caption, WIDTH - 60.0).1 } else { 16.0 };
            let (h, overflow) = if h > 16.0 && h <= 32.0 { (h, Overflow::Wrap) } else { (16.0, Overflow::End) };
            let r = inside(ui.row(h));
            ui.text_node(r, Role::Text, &c.detail, t.text2);
            ui.draw_text(&shown, Style::Caption, r, Align::Left, overflow, t.text2);
        }
        if let Some(done) = c.done {
            ui.space(12.0);
            let r = inside(ui.row(4.0));
            progress(ui, r, &c.title, done);
        }
        if !c.buttons.is_empty() {
            ui.space(12.0);
            let mut r = inside(ui.row(32.0));
            for (i, (text, act)) in c.buttons.into_iter().enumerate() {
                let text = l.pick(text);
                let w = button_width(ui, text, None);
                if button(ui, ID.at(1 + i), r.at_left(w, 32.0), text, None, Look::Normal) { app.later(Command::Do(act)); ui.close(); }
                r = r.cut_left(w + 8.0);
            }
        }
        ui.space(12.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::jobs::{ItemResult, Taken}, domain::{conversion::OutputFormat, undo::Undo}};
    use std::time::SystemTime;

    fn job(op: Op, status: Status, total: usize, results: &[Result<&str, &str>]) -> Job {
        let items: Vec<_> = results.iter().enumerate().map(|(i, r)| ItemResult { input: format!(r"D:\in\{i}.png").into(), output: r.map(PathBuf::from).map_err(String::from) }).collect();
        let undo = items.iter().filter_map(|i| i.output.as_ref().ok().map(|o| Undo::after(Some(op), &i.input, o))).collect();
        let mut j = Job::new(7, Work::Op { op, dest: None, suffix: String::new() }, total);
        (j.status, j.items, j.undo, j.finished) = (status, items, undo, (!status.active()).then(SystemTime::now));
        j
    }
    /// Title, detail and buttons.
    fn both(j: &Job) -> [(String, String, Vec<&'static str>); 2] {
        [Lang::En, Lang::Vi].map(|l| { let c = of_job(j, l); (c.title, c.detail, c.buttons.iter().map(|b| l.pick(b.0)).collect()) })
    }
    fn is(title: &str, detail: &str, buttons: &[&'static str]) -> (String, String, Vec<&'static str>) { (title.into(), detail.into(), buttons.to_vec()) }

    #[test]
    fn a_running_job_shows_its_file_and_can_be_cancelled() {
        let mut j = job(Op::Convert(OutputFormat::WebP), Status::Running, 12, &[Ok("a.webp"), Ok("b.webp"), Err("x")]);
        j.current = Some(r"D:\DSC_0419.png".into());
        assert_eq!(both(&j), [is("Convert to WebP, 3 of 12", "DSC_0419.png", &["Cancel"]), is("Chuyển sang WebP, 3/12", "DSC_0419.png", &["Hủy"])]);
        assert_eq!(of_job(&j, Lang::En).done, Some(0.25));
    }

    #[test]
    fn a_long_file_shows_how_far_it_is() {
        let mut j = job(Op::Audio(crate::domain::conversion::AudioFormat::Mp3), Status::Running, 1, &[]);
        assert_eq!(both(&j)[0].0, "Convert to MP3, 0 of 1", "the duration is not known");
        assert_eq!(both(&job(Op::Audio(crate::domain::conversion::AudioFormat::Mp3), Status::Running, 2, &[]))[0].0, "Convert to MP3, 0 of 2");
        j.parts.insert("a.wav".into(), 43);
        assert_eq!([both(&j)[0].0.as_str(), both(&j)[1].0.as_str()], ["Convert to MP3, 43%", "Chuyển sang MP3, 43%"]);
        assert_eq!(of_job(&j, Lang::En).done, Some(0.43));
        // Of several, each counts for its part.
        let mut j = job(Op::Audio(crate::domain::conversion::AudioFormat::Mp3), Status::Running, 4, &[Ok("a.mp3")]);
        j.parts.extend([("b.wav".into(), 50), ("c.wav".into(), 50)]);
        assert_eq!((both(&j)[0].0.as_str(), both(&j)[1].0.as_str(), of_job(&j, Lang::En).done), ("Convert to MP3, 1 of 4, 50%", "Chuyển sang MP3, 1/4, 50%", Some(0.5)));
        // Also between the end of one file and the first word of the next.
        j.parts.clear();
        assert_eq!(both(&j)[0].0, "Convert to MP3, 1 of 4, 25%");
        // The last percent are for the end.
        j.parts.extend(["b.wav", "c.wav", "d.wav"].map(|n| (n.into(), 99)));
        assert_eq!(both(&j)[0].0, "Convert to MP3, 1 of 4, 99%");
    }

    #[test]
    fn a_job_that_waits_says_so() {
        let mut j = job(Op::Convert(OutputFormat::WebP), Status::Queued, 12, &[]);
        assert_eq!(both(&j), [is("Convert to WebP", "Waiting, 12 files", &["Cancel"]), is("Chuyển sang WebP", "Đang chờ, 12 tệp", &["Hủy"])]);
        assert_eq!(of_job(&j, Lang::En).done, None);
        j.needs_ffmpeg = true;
        assert_eq!(both(&j)[0].1, "Waiting for FFmpeg");
    }

    #[test]
    fn a_result_says_what_was_done_and_offers_undo() {
        let j = job(Op::Convert(OutputFormat::WebP), Status::Succeeded, 2, &[Ok(r"D:\a.webp"), Ok(r"D:\b.webp")]);
        assert_eq!(both(&j), [is("Converted 2 images to WebP", "a.webp and 1 more", &["Undo", "Show"]), is("Đã chuyển 2 ảnh sang WebP", "a.webp và 1 tệp khác", &["Hoàn tác", "Hiện tệp"])]);
        let mut j = job(Op::Zip, Status::Succeeded, 1, &[Ok("Archive.zip")]);
        assert_eq!(both(&j)[1], is("Nén thành ZIP, xong", "Archive.zip", &["Hoàn tác", "Hiện tệp"]));
        j.undone = Taken::All;
        assert_eq!(both(&j)[0], is("Compress to ZIP, done", "Archive.zip", &["Show"]));
    }

    #[test]
    fn a_failure_names_the_file_and_the_reason() {
        let j = job(Op::Compress(70), Status::Partial, 3, &[Ok("a.png"), Err("Not enough memory for this image"), Ok("c.png")]);
        assert_eq!(both(&j), [is("Partly done, 2 of 3", "1.png: Not enough memory for this image", &["Undo", "Show", "Details"]), is("Xong một phần, 2/3", "1.png: Không đủ bộ nhớ cho ảnh này", &["Hoàn tác", "Hiện tệp", "Chi tiết"])]);
        let j = job(Op::Convert(OutputFormat::Png), Status::Failed, 1, &[Err("Blocked: Decompression bomb; A file is hidden inside the image; from a newer Gdra")]);
        assert_eq!(both(&j)[1], is("Không chuyển đổi được", "0.png: Đã chặn: Bom giải nén; Có tệp ẩn nằm bên trong ảnh", &["Chi tiết"]));
        assert_eq!(both(&job(Op::Extract, Status::Failed, 1, &[Err("Not a readable zip")]))[0].0, "Extract here, failed");
    }

    #[test]
    fn a_refused_undo_names_the_file_and_the_reason() {
        let of = |count, kept, why: Reason, detail: &str| {
            let u = Undone { job: 1, count, kept, refused: Some((r"D:\a.png".into(), why.text(detail))) };
            [Lang::En, Lang::Vi].map(|l| { let c = of_undone(&u, l); [c.title, c.detail] })
        };
        let both = |count, why, detail| of(count, 1, why, detail);
        assert_eq!(both(0, Reason::InUse, "x (os error 32)"), [["Not undone: a.png", "In use by another program"], ["Chưa hoàn tác: a.png", "Đang được chương trình khác dùng"]]);
        assert_eq!(both(11, Reason::Windows, "x (os error 23)")[0], ["Not undone: a.png", "Windows error 23. Undone: 11 files"]);
        assert_eq!(both(11, Reason::Changed, ""), [["Not undone: a.png was changed.", "Undone: 11 files"], ["Chưa hoàn tác: a.png đã bị sửa.", "Đã hoàn tác: 11 tệp"]]);
        // The others may have other reasons.
        assert_eq!(of(0, 2, Reason::InUse, ""), [["Not undone: a.png and 1 more", "a.png: In use by another program"], ["Chưa hoàn tác: a.png và 1 tệp khác", "a.png: Đang được chương trình khác dùng"]]);
        assert_eq!(of(1, 3, Reason::Changed, ""), [["Not undone: a.png and 2 more", "a.png was changed. Undone: 1 file"], ["Chưa hoàn tác: a.png và 2 tệp khác", "a.png đã bị sửa. Đã hoàn tác: 1 tệp"]]);
    }

    #[test]
    fn a_long_name_gives_way_to_the_reason() {
        let e = TextEngine::new().unwrap();
        let fit = |text: &str, name| fit(&e, text, name, Style::Caption, 300.0);
        let name = "ảnh bìa mùa hè 2026 – bản cuối cùng gửi in.jpeg";
        for reason in ["Ảnh hỏng hoặc không được hỗ trợ", "A folder cannot be moved to another drive. Use Copy to."] {
            let shown = fit(&format!("{name}: {reason}"), name);
            let (start, end) = shown.split_once('…').unwrap();
            assert!(name.starts_with(start) && !start.is_empty() && end.ends_with(&format!(".jpeg: {reason}")), "{shown}");
        }
        assert_eq!(fit("a.png: Blocked", "a.png"), "a.png: Blocked");
    }

    #[test]
    fn no_words_of_windows_or_of_a_library_reach_the_user() {
        let both = |text| [Lang::En, Lang::Vi].map(|l| reason(text, l));
        assert_eq!(both(r"Cannot read D:\a.png: Data error (os error 23)"), ["Windows error 23", "Lỗi Windows 23"]);
        assert_eq!(both("Unsafe path in archive: ../a.exe"), ["Unsafe path in archive: ../a.exe", "Tệp nén chứa đường dẫn không an toàn: ../a.exe"]);
        assert_eq!(both("Blocked: from another version"), ["Blocked", "Đã chặn"]);
        assert_eq!(both("no free output name"), ["All names for the result are taken", "Mọi tên cho tệp kết quả đều đã được dùng"], "a history of v0.4");
        assert_eq!(both("Recycle Bin refused a.png"), ["Internal error", "Lỗi nội bộ"]);
    }

    #[test]
    fn titles_read_like_a_sentence() {
        let title = |op, l| job_title(&Work::Op { op, dest: None, suffix: String::new() }, l);
        for (op, en, vi) in [(Op::Compress(70), "Compress, balanced", "Nén, cân bằng"), (Op::Rotate(90), "Rotate 90° right", "Xoay phải 90°"), (Op::MoveTo, "Move to", "Di chuyển tới"), (Op::StripMetadata, "Remove metadata", "Xóa metadata")] {
            assert_eq!((title(op, Lang::En).as_str(), title(op, Lang::Vi).as_str()), (en, vi));
        }
    }
}
