//! Activity: jobs that wait, run or are done, and what can still be done about them.
use crate::{app::{self, Act, App, Command, history::{Entry, Summary}, jobs::{Job, Status, Taken}}, domain::{reason::Reason, registry::{self, Op}},
    ui::{canvas::{Color, Rect}, core::{Id, Role, Ui}, i18n::Lang, notice::{INFO, RUNS, SHOW, WAITS, count, how_far, job_title, name, op_title, part, reason, waits}, text::{Align, Overflow, Style}, widgets::*}, win::{keys, system::{self, Local}}};
use std::{borrow::Cow, time::{Duration, UNIX_EPOCH}};

const ID: Id = Id::new("activity");
/// Below this width the buttons of a job go under its text.
const NARROW: f32 = 640.0;
/// Failed files listed when all are asked for.
const LISTED: usize = 50;
const LINE: f32 = 16.0;

#[derive(Default)]
pub struct State {
    /// The job whose failed files are all listed, with their texts.
    open: Option<(Id, Vec<String>)>,
}

/// A job as the list shows it. `job` is there while it can still be undone or retried.
struct Shown<'a> { id: Id, op: &'a str, status: Status, total: usize, finished: Option<u64>, summary: Cow<'a, Summary>, job: Option<&'a Job>, entry: Option<&'a Entry> }

impl<'a> Shown<'a> {
    fn live(j: &'a Job) -> Self {
        let summary = if j.status.active() { Summary::default() } else { Summary::of(j.items.iter().cloned()) };
        let finished = j.finished.map(|f| f.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
        Self { id: ID.at(j.id as usize), op: j.work.id(), status: j.status, total: j.total, finished, summary: Cow::Owned(summary), job: Some(j), entry: None }
    }

    fn past(e: &'a Entry, job: Option<&'a Job>) -> Self {
        let id = e.job.map_or_else(|| Id::new(&e.op).at(e.finished as usize).at(e.total), |j| ID.at(j as usize));
        Self { id, op: &e.op, status: e.status, total: e.total, finished: Some(e.finished), summary: Cow::Borrowed(&e.summary), job, entry: Some(e) }
    }

    fn taken(&self) -> Taken { self.job.map(|j| j.undone).or(self.entry.map(|e| e.taken)).unwrap_or(Taken::No) }

    fn title(&self, l: Lang) -> String {
        if let Some(j) = self.job { return job_title(&j.work, l); }
        match registry::all().find(|d| d.id == self.op) {
            Some(d) => op_title(d.op, l),
            None if self.op == "image.batch" => l.tr("Convert images", "Chuyển đổi ảnh").into(),
            None => self.op.into(), // from a newer version
        }
    }

    /// The reason when the scan stopped the only file: then it is the state of the job.
    fn blocked(&self) -> Option<&str> {
        let [e] = &self.summary.errors[..] else { return None };
        e.output.as_ref().err().map(String::as_str).filter(|e| self.total == 1 && Reason::parse(e).0 == Reason::Blocked)
    }

    /// Failed files under the text.
    fn errors(&self) -> usize { if self.blocked().is_some() { 0 } else { self.summary.errors.len() } }

    /// State, count and time.
    fn line(&self, time: Option<&Local>, l: Lang) -> String {
        let moved = self.op == registry::id_of(Op::MoveTo);
        let of = |state: &str, done| format!("{state}, {}", part(done, self.total, l));
        let state = match (self.taken(), self.status) {
            (Taken::Running, _) => l.tr("Undoing", "Đang hoàn tác").into(),
            (Taken::All, _) if moved => l.tr("Undone, files are back", "Đã hoàn tác, tệp đã về chỗ cũ").into(),
            (Taken::All, _) => l.tr("Undone, result moved to the Recycle Bin", "Đã hoàn tác, kết quả đã vào Thùng rác").into(),
            (Taken::NotAll, _) => l.tr("Partly undone", "Hoàn tác một phần").into(),
            (_, Status::Queued) => self.job.map_or(String::new(), |j| waits(j, l)),
            (_, Status::Running) => format!("{}, {}", l.tr("Running", "Đang chạy"), self.job.map_or(String::new(), |j| how_far(j, l))),
            (_, Status::Succeeded) => format!("{}, {}", l.tr("Done", "Xong"), count(self.total, l)),
            (_, Status::Partial) => of(l.tr("Partly done", "Xong một phần"), self.summary.done),
            (_, Status::Failed) => self.blocked().map_or_else(|| l.tr("Failed", "Lỗi").into(), |e| reason(e, l)),
            (_, Status::Cancelled) => of(l.tr("Cancelled", "Đã hủy"), self.summary.done),
        };
        match time { Some(t) => format!("{state}, {:02}:{:02}", t.hour, t.minute), None => state }
    }

    fn buttons(&self, l: Lang) -> Vec<(String, Act)> {
        let text = |en, vi| l.tr(en, vi).to_string();
        let mut list = Vec::new();
        if let Some(j) = self.job {
            if self.status.active() { return vec![(text("Cancel", "Hủy"), Act::Cancel(j.id))]; }
            let failed = self.summary.failed;
            if failed > 0 && !j.work.is_aggregate() { list.push((format!("{} {failed} {}", l.tr("Retry", "Thử lại"), l.tr("failed", "tệp lỗi")), Act::Retry(j.id))); }
            if j.undo_open(Duration::MAX) { list.push((text("Undo", "Hoàn tác"), Act::Undo(j.id))); }
        }
        let first = match self.job { Some(j) if !j.gone.is_empty() => &j.first_left, _ => &self.summary.first };
        if let Some(p) = first.as_ref().filter(|_| matches!(self.taken(), Taken::No | Taken::NotAll)) { list.push((l.pick(SHOW).into(), Act::Reveal(p.clone()))); }
        list
    }

    fn icon(&self, ui: &Ui) -> (char, Color) {
        let t = ui.theme;
        match self.status {
            Status::Queued => (WAITS, t.text),
            Status::Running => (RUNS, t.text),
            Status::Succeeded => (icon::CHECK, t.text),
            Status::Partial => (icon::WARNING, t.warning),
            Status::Failed => (icon::FAILED, t.danger),
            Status::Cancelled => (INFO, t.text),
        }
    }
}

/// What runs or waits comes first, in its order; then all that ended, newest first.
fn list(app: &App) -> Vec<Shown<'_>> {
    let (jobs, past) = (&app.jobs.list, app.jobs.history.entries());
    let active = jobs.iter().filter(|j| j.status.active()).map(Shown::live);
    // Ended, but the history file could not take it.
    let unsaved = jobs.iter().rev().filter(|j| !j.status.active() && !past.iter().any(|e| e.job == Some(j.id))).map(Shown::live);
    active.chain(unsaved).chain(past.iter().map(|e| Shown::past(e, e.job.and_then(|id| jobs.iter().find(|j| j.id == id))))).collect()
}

/// Title of the group for a job that ended on this day.
fn day(d: &Local, today: &Local, yesterday: &Local, l: Lang) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    if d.date() == today.date() { return l.tr("Today", "Hôm nay").into(); }
    if d.date() == yesterday.date() { return l.tr("Yesterday", "Hôm qua").into(); }
    match l {
        Lang::En => format!("{} {} {}", d.day, MONTHS[(d.month as usize).clamp(1, 12) - 1], d.year),
        Lang::Vi => format!("{:02}/{:02}/{}", d.day, d.month, d.year),
    }
}

/// The texts of the failed files of `s`; the last one says how many more there are.
fn failures(app: &App, s: &Shown, l: Lang) -> Vec<String> {
    let items = match (s.entry, s.job) { (Some(e), _) => app.jobs.history.items(e).unwrap_or_default(), (None, Some(j)) => j.items.clone(), _ => Vec::new() };
    let mut out: Vec<String> = items.iter().filter(|i| i.failed()).take(LISTED).map(|i| failure(i, l)).collect();
    if s.summary.failed > out.len() { out.push(more(s.summary.failed - out.len(), l)); }
    out
}

fn failure(i: &app::jobs::ItemResult, l: Lang) -> String { format!("{}: {}", name(&i.input), reason(i.output.as_ref().err().map_or("", |e| e), l)) }
fn more(n: usize, l: Lang) -> String { match l { Lang::En => format!("and {n} more"), Lang::Vi => format!("và {n} tệp khác") } }

pub fn ui(state: &mut State, ui: &mut Ui, app: &mut App) {
    ui.space(20.0);
    if app.jobs.not_saved {
        let l = ui.lang;
        let text = l.tr("The history cannot be saved. Finished jobs stay here until you exit Gdra.", "Không lưu được lịch sử. Việc đã xong chỉ còn ở đây tới khi bạn thoát Gdra.");
        if let Some(Bar::Close) = info_bar(ui, ID.at(usize::MAX - 9), text, "", false) { app.jobs.not_saved = false; }
        ui.space(12.0);
    }
    keep(ui, app);
    let all = list(app);
    if all.is_empty() { return empty(ui, app); }
    let now = app::now();
    let (today, yesterday) = (system::local(now), system::local(now.saturating_sub(86_400)));
    let times: Vec<Local> = all.iter().map(|s| s.finished.map_or(today, system::local)).collect();
    let (mut acts, mut toggle, mut at) = (Vec::new(), None, 0);
    while at < all.len() {
        let end = at + times[at..].iter().take_while(|t| t.date() == times[at].date()).count();
        let title = day(&times[at], &today, &yesterday, ui.lang);
        heading(ui, &title, false);
        ui.card(Id::new(&title), &mut |ui| for i in at..end {
            let (s, open) = (&all[i], state.open.as_ref().filter(|o| o.0 == all[i].id).map(|o| &o.1[..]));
            match row(ui, s, s.finished.map(|_| &times[i]), open) { Some(Used::Do(a)) => acts.push(a), Some(Used::Toggle) => toggle = Some(i), None => {} }
        });
        at = end;
    }
    if let Some(s) = toggle.map(|i| &all[i]) { state.open = if state.open.as_ref().is_some_and(|o| o.0 == s.id) { None } else { Some((s.id, failures(app, s, ui.lang))) }; }
    for a in acts { app.later(Command::Do(a)); }
}

/// How long the history is kept, and the button that clears it.
fn keep(ui: &mut Ui, app: &mut App) {
    const DAYS: f32 = 104.0;
    let l = ui.lang;
    let clear = l.tr("Clear history…", "Xóa lịch sử…");
    let w = button_width(ui, clear, None);
    let row = Row { icon: Some(WAITS), name: l.tr("Keep history for", "Giữ lịch sử trong"), help: l.tr("Older jobs are removed. Your files stay.", "Việc cũ hơn sẽ bị xóa khỏi danh sách. Tệp của bạn vẫn còn."), ..Row::default() };
    ui.card(ID.at(usize::MAX - 1), &mut |ui| setting_row(ui, ID.at(usize::MAX - 2), &row, DAYS + 8.0 + w, &mut |ui, r| {
        let days = app.store.settings().get("history_days").to_string();
        let f = Field { name: row.name, value: &days, unit: l.tr("days", "ngày"), ..Field::default() };
        if let Some(new) = field(ui, ID.at(usize::MAX - 3), r.at_left(DAYS, 32.0), &f) { app.set_history_days(&new); }
        ui.enabled(!app.jobs.history.entries().is_empty(), &mut |ui| if button(ui, ID.at(usize::MAX - 4), r.at_right(w, 32.0), clear, None, Look::Normal) { app.later(Command::ClearHistory); });
    }));
}

fn empty(ui: &mut Ui, app: &App) {
    let (l, t) = (ui.lang, ui.theme);
    ui.space(64.0);
    let r = ui.row(20.0);
    label(ui, r, l.tr("No jobs yet", "Chưa có việc nào"), Style::Strong, Align::Center, Overflow::End, t.text);
    ui.space(4.0);
    let key = keys::name(app.store.settings().int("trigger"));
    let how = [l.tr("In Explorer, drag a file and tap ", "Trong Explorer, kéo một tệp rồi bấm "), &key, "."].concat();
    let h = ui.text.measure(&how, Style::Body, ui.area.w).1;
    let r = ui.row(h);
    label(ui, r, &how, Style::Body, Align::Center, Overflow::Wrap, t.text2);
}

enum Used { Do(Act), Toggle }

/// `open`: the texts of all failed files, when they are asked for.
fn row(ui: &mut Ui, s: &Shown, time: Option<&Local>, open: Option<&[String]>) -> Option<Used> {
    const TOP: f32 = 14.0;
    const TEXT_AT: f32 = 52.0;
    let (l, t, narrow) = (ui.lang, ui.theme, ui.area.w < NARROW);
    let buttons = s.buttons(l);
    let (running, below) = (s.status == Status::Running, narrow && !buttons.is_empty());
    let hidden = s.summary.failed - s.summary.errors.len().min(s.summary.failed);
    let lines = open.map_or(s.errors(), <[_]>::len);
    let mut h = TOP + 20.0 + LINE + if running { 22.0 } else { TOP };
    if lines > 0 { h += 8.0 + lines as f32 * LINE - 2.0; }
    if hidden > 0 { h += 28.0; }
    if below { h += 40.0; }
    let r = ui.row(h);
    if ui.is_far(r) { return None; }

    let (title, line) = (s.title(l), s.line(time, l));
    ui.node(s.id, r, Role::Group, &title, &line);
    ui.divider(r);
    let (glyph, color) = s.icon(ui);
    ui.draw_text(glyph.encode_utf8(&mut [0; 4]), Style::IconL, Rect::new(r.x + 16.0, r.y + 22.0, 20.0, 20.0), Align::Center, Overflow::End, color);
    let mut used = None;
    let widths: Vec<f32> = buttons.iter().map(|b| button_width(ui, &b.0, None)).collect();
    let wide = widths.iter().map(|w| w + 8.0).sum::<f32>();
    let body = r.cut_left(TEXT_AT).cut_right(16.0);
    let text = if narrow { body } else { body.cut_right(wide + 8.0) };
    label(ui, Rect { y: r.y + TOP, h: 20.0, ..text }, &title, Style::Strong, Align::Left, Overflow::End, t.text);
    label(ui, Rect { y: r.y + TOP + 20.0, h: LINE, ..text }, &line, Style::Caption, Align::Left, Overflow::End, t.text2);
    let mut y = r.y + TOP + 20.0 + LINE + 8.0;
    if running {
        progress(ui, Rect { y, h: 4.0, ..body }, &title, s.job.map_or(0.0, Job::progress));
        y += 12.0;
    }
    let short: Vec<String>;
    let texts = match open { Some(o) => o, None => { short = s.summary.errors[..lines].iter().map(|e| failure(e, l)).collect(); &short } };
    for e in texts {
        label(ui, Rect { y, h: LINE, ..body }, e, Style::Caption, Align::Left, Overflow::End, t.danger);
        y += LINE;
    }
    if hidden > 0 {
        let text = if open.is_some() { l.tr("Show less", "Thu gọn").to_string() } else { more(hidden, l) };
        if link(ui, s.id.at(0), Rect { y: y + 2.0, h: 24.0, ..body }, &text) { used = Some(Used::Toggle); }
        y += 28.0;
    }
    let mut x = if below { body.x } else { body.right() + 8.0 - wide };
    let y = if !below { r.y + 16.0 } else if lines > 0 { y + 8.0 } else { y };
    for (i, ((label, act), w)) in buttons.into_iter().zip(widths).enumerate() {
        if button(ui, s.id.at(1 + i), Rect::new(x, y, w, 32.0), &label, None, Look::Normal) { used = Some(Used::Do(act)); }
        x += w + 8.0;
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::jobs::ItemResult, domain::{conversion::OutputFormat, undo::Undo}, ipc::Work};
    use std::{path::PathBuf, sync::Arc, time::SystemTime};

    fn job(id: u64, op: Op, status: Status, total: usize, results: &[Result<&str, &str>]) -> Job {
        let mut j = Job::new(id, Work::Op { op, dest: None, suffix: String::new() }, total);
        j.items = results.iter().enumerate().map(|(i, r)| ItemResult { input: format!(r"D:\in\{i}.png").into(), output: r.map(PathBuf::from).map_err(String::from) }).collect();
        j.undo = j.items.iter().filter_map(|i| Some(Undo::after(Some(op), &i.input, i.output.as_ref().ok()?))).collect();
        (j.status, j.finished) = (status, (!status.active()).then(SystemTime::now));
        j
    }
    fn both(j: &Job) -> [(String, String, Vec<String>); 2] {
        let time = Local { year: 2026, month: 12, day: 28, hour: 9, minute: 5 };
        [Lang::En, Lang::Vi].map(|l| { let s = Shown::live(j); (s.title(l), s.line(j.finished.map(|_| &time), l), s.buttons(l).into_iter().map(|b| b.0).collect()) })
    }
    fn is(title: &str, line: &str, buttons: &[&str]) -> (String, String, Vec<String>) { (title.into(), line.into(), buttons.iter().map(|b| b.to_string()).collect()) }
    const WEBP: Op = Op::Convert(OutputFormat::WebP);

    #[test]
    fn a_job_says_what_it_does_and_what_can_be_done() {
        assert_eq!(both(&job(1, WEBP, Status::Running, 12, &[Ok("a"), Ok("b"), Err("x")])), [is("Convert to WebP", "Running, 3 of 12", &["Cancel"]), is("Chuyển sang WebP", "Đang chạy, 3/12", &["Hủy"])]);
        let mut j = job(1, Op::Audio(crate::domain::conversion::AudioFormat::Mp3), Status::Running, 1, &[]);
        j.parts.insert("a.wav".into(), 43);
        assert_eq!(both(&j), [is("Convert to MP3", "Running, 43%", &["Cancel"]), is("Chuyển sang MP3", "Đang chạy, 43%", &["Hủy"])]);
        assert_eq!(both(&job(1, WEBP, Status::Queued, 1, &[]))[0], is("Convert to WebP", "Waiting, 1 file", &["Cancel"]));
        let failed = Err("Not enough memory for this image");
        let mut j = job(1, Op::Compress(70), Status::Partial, 4, &[Ok("a.png"), failed, Err("Cancelled"), failed]);
        assert_eq!(both(&j), [is("Compress, balanced", "Partly done, 1 of 4, 09:05", &["Retry 2 failed", "Undo", "Show"]), is("Nén, cân bằng", "Xong một phần, 1/4, 09:05", &["Thử lại 2 tệp lỗi", "Hoàn tác", "Hiện tệp"])]);
        j.undone = Taken::All;
        assert_eq!(both(&j)[1], is("Nén, cân bằng", "Đã hoàn tác, kết quả đã vào Thùng rác, 09:05", &["Thử lại 2 tệp lỗi"]));
        assert_eq!(both(&job(1, Op::Zip, Status::Failed, 1, &[Err("x")]))[0], is("Compress to ZIP", "Failed, 09:05", &[]), "all or nothing: no single file to retry");
    }

    #[test]
    fn show_leads_to_a_result_that_is_still_there() {
        let mut j = job(1, WEBP, Status::Succeeded, 2, &[Ok("a"), Ok("b")]);
        let show = |j: &Job| Shown::live(j).buttons(Lang::En).into_iter().map(|b| b.1).find(|a| matches!(a, Act::Reveal(_)));
        assert_eq!(show(&j), Some(Act::Reveal("a".into())));
        // An undo took back the first.
        (j.undone, j.gone, j.first_left) = (Taken::NotAll, ["a".into()].into(), Some("b".into()));
        assert_eq!(show(&j), Some(Act::Reveal("b".into())));
        j.first_left = None;
        assert_eq!(show(&j), None, "the user deleted the second");
    }

    #[test]
    fn a_job_of_an_earlier_run_says_that_it_was_undone() {
        let dir = crate::common::dir("activity-undone");
        let mut h = crate::app::history::History::open(dir.join("jobs.tsv"), 30, 0);
        let items = ["a", "b"].map(|n| ItemResult { input: n.into(), output: Ok(format!("{n}.new").into()) });
        for (id, op, taken, left) in [(1, WEBP, Taken::All, None), (2, Op::MoveTo, Taken::All, None), (3, WEBP, Taken::NotAll, Some(1))] {
            h.append(id, id, registry::id_of(op), Status::Succeeded, 2, &items).unwrap();
            h.undone(id, taken, left).unwrap();
        }
        let shown = |e| { let s = Shown::past(e, None); (s.line(None, Lang::En), s.buttons(Lang::En).into_iter().map(|b| b.1).collect::<Vec<_>>()) };
        assert_eq!(h.entries().iter().map(shown).collect::<Vec<_>>(), [("Partly undone".into(), vec![Act::Reveal("b.new".into())]), ("Undone, files are back".into(), vec![]), ("Undone, result moved to the Recycle Bin".into(), vec![])]);
    }

    #[test]
    fn a_blocked_file_is_the_state_of_its_job() {
        let j = job(1, WEBP, Status::Failed, 1, &[Err("Blocked: Decompression bomb")]);
        assert_eq!((both(&j)[1].1.as_str(), Shown::live(&j).errors()), ("Đã chặn: Bom giải nén, 09:05", 0));
        let j = job(1, WEBP, Status::Failed, 2, &[Err("Blocked: Decompression bomb"), Err("Blocked: odd bytes")]);
        assert_eq!((both(&j)[0].1.as_str(), Shown::live(&j).errors()), ("Failed, 09:05", 2));
    }

    #[test]
    fn days_have_names() {
        let at = |year, month, day| Local { year, month, day, hour: 0, minute: 0 };
        let title = |d: Local, l| day(&d, &at(2026, 1, 1), &at(2025, 12, 31), l);
        assert_eq!([title(at(2026, 1, 1), Lang::En), title(at(2025, 12, 31), Lang::Vi), title(at(2025, 12, 3), Lang::En), title(at(2025, 12, 3), Lang::Vi)], ["Today", "Hôm qua", "3 December 2025", "03/12/2025"]);
    }

    #[test]
    fn every_job_is_listed_once() {
        let dir = crate::common::dir("activity");
        let mut app = App::open(&dir, PathBuf::new(), Arc::new(|| {}));
        app.jobs.list = vec![job(1, WEBP, Status::Succeeded, 1, &[Ok("a")]), job(2, WEBP, Status::Succeeded, 1, &[Ok("b")]), job(3, WEBP, Status::Running, 1, &[]), job(4, WEBP, Status::Queued, 1, &[])];
        let old = [ItemResult { input: "c".into(), output: Ok("d".into()) }];
        app.jobs.history.append(9, app::now() - 90, "future.op", Status::Succeeded, 1, &old).unwrap();
        app.jobs.history.append(1, app::now(), "convert.image.webp", Status::Succeeded, 1, &old).unwrap();
        let all = list(&app);
        assert_eq!(all.iter().map(|s| (s.job.map(|j| j.id), s.op)).collect::<Vec<_>>(), [(Some(3), "convert.image.webp"), (Some(4), "convert.image.webp"), (Some(2), "convert.image.webp"), (Some(1), "convert.image.webp"), (None, "future.op")]);
        assert_eq!(all[4].title(Lang::En), "future.op");
    }
}
