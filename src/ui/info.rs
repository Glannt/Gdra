//! File info: what is known about one file. A worker reads it, and FFprobe for audio and video; both end with the window.
use super::{canvas::Rect, core::{Id, Key, Ui}, i18n::Lang, notice::{SHOW, name, reason}, pages::{images, scan}, text::{Align, Overflow, Style}, widgets::*, window::{Kind, Spec, View}};
use crate::{app::{Act, App, Command, watch::Watch}, domain::{context::{FileContext, FileKind, Item}, reason::Reason, registry::{Op, Text}}, ipc::{FromWorker, Verdict, Work}, media::info::NEEDS_FFMPEG};
use std::path::{Path, PathBuf};

const ID: Id = Id::new("info");
const PAD: f32 = 24.0;
const FOOT: f32 = 64.0;
const LABEL: f32 = 136.0;
const COPY: char = '\u{E8C8}';
const OPEN: char = '\u{ED25}';

#[derive(Debug, PartialEq, Clone)]
struct Line { label: Text, value: String, /** A state, not a fact: nobody copies it. */ dim: bool, /** The file that can be shown. */ show: Option<PathBuf> }
struct Group { title: Text, lines: Vec<Line> }

impl Line {
    fn new(label: Text, value: String) -> Self { Self { label, value, dim: false, show: None } }
    fn dim(label: Text, value: &str) -> Self { Self { dim: true, ..Self::new(label, value.into()) } }
}

pub struct FileInfo {
    file: Item,
    /// Section, name and value as `media::info` gives them.
    pub(super) fields: Vec<[String; 3]>,
    reading: Option<Watch>,
    /// FFmpeg came while the window was open, so the file was read once more.
    again: bool,
    pub(super) started: bool,
}

const STREAMS: Text = ("Streams", "Luồng");
const READING: Text = ("Reading…", "Đang đọc…");

impl FileInfo {
    pub fn new(file: Item) -> Self { Self { file, fields: Vec::new(), reading: None, again: false, started: false } }
    pub fn spec() -> Spec { Spec { key: "info", kind: Kind::Tool { resizable: true }, size: (480.0, 560.0), min: (380.0, 320.0), saved: None } }

    fn read(&mut self, app: &App) { (self.fields, self.reading) = (Vec::new(), Watch::info(app, self.file.path.clone())); }

    fn poll(&mut self, app: &mut App) {
        if !std::mem::replace(&mut self.started, true) { app.copied = None; self.read(app); }
        if self.needs_ffmpeg() && app.ffmpeg.folder().is_some() && !std::mem::replace(&mut self.again, true) { self.read(app); }
        if let Some(w) = &mut self.reading { while let Some(m) = w.answer() { if let FromWorker::Field(f) = m { self.fields.push(f); } } }
    }

    fn get(&self, section: &str, name: &str) -> Option<&str> { self.fields.iter().find(|f| f[0] == section && f[1] == name).map(|f| &*f[2]).filter(|v| *v != "—") }
    fn needs_ffmpeg(&self) -> bool { self.get("Media", "Streams") == Some(NEEDS_FFMPEG) }
    fn has_exif(&self) -> bool { self.get("Embedded metadata", "EXIF block").is_some_and(|v| v != "None") }

    /// `end`: nothing more comes, and why.
    fn groups(&self, end: Option<Result<(), Reason>>, l: Lang) -> Vec<Group> {
        let is_media = matches!(self.file.kind, FileKind::Audio | FileKind::Video);
        let mut out = vec![Group { title: ("File", "Tệp"), lines: self.lines(&[
            ("General", "Type", ("Type", "Loại")), ("General", "Path", ("Path", "Đường dẫn")), ("General", "Size", ("Size", "Dung lượng")),
            ("File system", "Created", ("Created", "Tạo lúc")), ("File system", "Modified", ("Modified", "Sửa lúc")), ("File system", "Accessed", ("Accessed", "Mở lúc")), ("File system", "Read-only", ("Read-only", "Chỉ đọc")),
        ], l) }];
        if self.fields.is_empty() {
            let state = match end { None => l.pick(READING).into(), Some(r) => reason(r.err().unwrap_or(Reason::Internal).key(), l) };
            out[0].lines = vec![self.path(), Line::dim(("Status", "Trạng thái"), &state)];
            return out;
        }
        let mut image = self.lines(&[("Image", "Dimensions", ("Dimensions", "Kích thước"))], l);
        let camera: Vec<&str> = ["Camera make", "Camera model"].iter().filter_map(|n| self.get("Embedded metadata", n)).collect();
        // Many cameras put their maker into the name of the model, too.
        let camera = match camera[..] { [make, model] if model.starts_with(make) => model.into(), _ => camera.join(" ") };
        if !camera.is_empty() { image.push(Line::new(("Camera", "Máy ảnh"), camera)); }
        image.extend(self.lines(&[("Embedded metadata", "Taken", ("Taken", "Chụp lúc")), ("Embedded metadata", "Author", ("Author", "Tác giả")), ("Embedded metadata", "Location (GPS)", ("Location (GPS)", "Vị trí (GPS)"))], l));
        out.push(Group { title: ("Image", "Ảnh"), lines: image });
        if is_media { out.push(Group { title: ("Media", "Đa phương tiện"), lines: self.media(end, l) }); }
        out.retain(|g| !g.lines.is_empty());
        out
    }

    fn media(&self, end: Option<Result<(), Reason>>, l: Lang) -> Vec<Line> {
        let late: Text = ("Took too long to read", "Đọc quá lâu, đã dừng");
        let state = match (self.get("Media", "Error"), end) {
            _ if self.needs_ffmpeg() => Some(("FFmpeg is needed to read them", "Cần FFmpeg để đọc")),
            (Some(e), _) if e == late.0 => Some(late),
            (Some(_), _) => Some(("Not a readable media file", "Không đọc được tệp này")),
            (_, None) if self.get("Media", "Container").is_none() => Some(READING),
            (_, Some(Err(Reason::TookTooLong))) => Some(late),
            (_, Some(Err(_))) => Some(("Not a readable media file", "Không đọc được tệp này")),
            _ => None,
        };
        if let Some(s) = state { return vec![Line::dim(STREAMS, l.pick(s))]; }
        let mut lines = self.lines(&[("Media", "Container", ("Container", "Định dạng chứa")), ("Media", "Duration", ("Duration", "Thời lượng")), ("Media", "Bit rate", ("Bit rate", "Bitrate")),
            ("Media", "Title", ("Title", "Tiêu đề")), ("Media", "Artist", ("Artist", "Nghệ sĩ")), ("Media", "Album", ("Album", "Album"))], l);
        const KINDS: [Text; 6] = [("Audio", "Âm thanh"), ("Video", "Video"), ("Subtitle", "Phụ đề"), ("Data", "Dữ liệu"), ("Attachment", "Đính kèm"), ("Cover art", "Ảnh bìa")];
        lines.extend(self.fields.iter().filter(|f| f[0] == "Streams").map(|f| Line::new(KINDS.into_iter().find(|k| k.0 == f[1]).unwrap_or(STREAMS), stream(&f[2], l))));
        lines
    }

    fn lines(&self, wanted: &[(&str, &str, Text)], l: Lang) -> Vec<Line> { wanted.iter().filter_map(|(s, n, label)| self.get(s, n).map(|v| if *n == "Path" { self.path() } else { Line::new(*label, shown(n, v, l)) })).collect() }
    fn path(&self) -> Line { Line { show: Some(self.file.path.clone()), ..Line::new(("Path", "Đường dẫn"), self.file.path.display().to_string()) } }
}

/// A value of `media::info` for the user.
fn shown(field: &str, value: &str, l: Lang) -> String {
    match (field, value) {
        (_, "Yes") => l.tr("Yes", "Có").into(),
        (_, "No") => l.tr("No", "Không").into(),
        ("Location (GPS)", v) => (if v == "None" { l.tr("None", "Không") } else { l.tr("Present", "Có") }).into(),
        ("Size", v) => match v.split_once('(').and_then(|(_, r)| r.strip_suffix(" bytes)")?.parse::<u64>().ok()) {
            Some(n) => format!("{} ({} {})", l.size(n), grouped(n, l), l.tr("bytes", "byte")),
            None => v.into(),
        },
        // EXIF writes a date as 2026:08:14.
        ("Taken", v) => v.replacen(':', "-", 2),
        (_, v) => v.into(),
    }
}

/// A line of `media::info::stream_line` for the user.
fn stream(line: &str, l: Lang) -> String {
    if l == Lang::En { return line.into(); }
    line.split(" · ").map(|part| match part {
        "mono" => "1 kênh (mono)".into(),
        "stereo" => "2 kênh (stereo)".into(),
        p if p.ends_with(" kHz") => p.replace('.', ","),
        p => p.into(),
    }).collect::<Vec<String>>().join(" · ")
}

/// "4,302,118", in Vietnamese "4.302.118".
fn grouped(n: u64, l: Lang) -> String {
    let digits = n.to_string();
    let parts: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    parts.join(l.tr(",", "."))
}

/// What Gdra itself knows about a file that is on the list of the Images page.
fn of_list(path: &Path, app: &App, l: Lang) -> Vec<Line> {
    let Some(row) = app.images.rows.iter().find(|r| *r.path == *path) else { return Vec::new() };
    let mut lines = Vec::new();
    let status = match &row.state {
        crate::app::images::State::Failed(e) => format!("{}: {}", l.tr("Failed", "Lỗi"), reason(e, l)),
        crate::app::images::State::Done { .. } => l.tr("Done", "Xong").into(),
        _ => images::state(row, l).1.to_string(),
    };
    lines.push(Line::new(("Status", "Trạng thái"), status));
    let verdict = match row.scan {
        None | Some(Verdict::NotScanned) => l.tr("Not scanned", "Chưa quét"),
        Some(Verdict::Clean) => l.tr("Clean", "Sạch"),
        Some(Verdict::Suspicious) => l.tr("Suspicious", "Đáng ngờ"),
        Some(Verdict::Dangerous) => l.tr("Dangerous", "Nguy hiểm"),
    };
    let found = app.images.found.get(path);
    // The scan keeps what it found only where there was something.
    let points = found.map_or(0, |f| f.score);
    let verdict = if matches!(row.scan, None | Some(Verdict::NotScanned)) { verdict.into() } else { format!("{verdict}, {points} {}", l.tr(if points == 1 { "point" } else { "points" }, "điểm")) };
    let reasons = found.into_iter().flat_map(|f| f.reasons.iter().map(|r| scan::why(r, l)));
    lines.push(Line::new(("Scan", "Kết quả quét"), std::iter::once(verdict).chain(reasons).collect::<Vec<_>>().join("\n")));
    let output = app.jobs.list.iter().rev().filter(|j| matches!(j.work, Work::Images { .. })).find_map(|j| j.items.iter().find(|i| i.input == path)?.output.as_ref().ok());
    if let (Some(output), crate::app::images::State::Done { bytes, .. }) = (output, &row.state) {
        lines.push(Line { show: Some(output.clone()), ..Line::new(("Output", "Tệp kết quả"), output.display().to_string()) });
        lines.push(Line::new(("Output size", "Cỡ kết quả"), l.size(*bytes)));
    }
    lines
}

impl View for FileInfo {
    fn title(&self, l: Lang) -> String { l.tr("File info", "Thông tin tệp").into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        if ui.canvas().is_none() { self.poll(app); }
        let (l, t, all) = (ui.lang, ui.theme, ui.area);
        let end = match &self.reading { Some(w) => w.ended, None => None };
        let mut groups = self.groups(end, l);
        let lines = of_list(&self.file.path, app, l);
        if !lines.is_empty() { groups.push(Group { title: ("Gdra", "Gdra"), lines }); }
        ui.scroll(ID.at(0), all.cut_bottom(FOOT), &mut |ui| {
            let used = ui.within(ui.area.inset(PAD, 0.0), &mut |ui| {
                ui.space(4.0);
                let r = ui.row(32.0);
                label(ui, r, &name(&self.file.path), Style::Title, Align::Left, Overflow::Middle, t.text);
                for (g, group) in groups.iter().enumerate() {
                    heading(ui, l.pick(group.title), false);
                    ui.card(ID.at(10 + g), &mut |ui| for (i, line) in group.lines.iter().enumerate() { draw(ui, app, ID.at(100 * (g + 1) + i), line); });
                }
            });
            ui.space(used + 16.0);
        });
        self.foot(ui, app, all);
        if ui.take_key(Key::Escape) { ui.close(); }
    }
}

fn draw(ui: &mut Ui, app: &mut App, id: Id, line: &Line) {
    let (l, t) = (ui.lang, ui.theme);
    let copied = !line.dim && app.copied.as_ref() == Some(&line.value);
    let done = l.tr("Copied", "Đã sao chép");
    let done_w = if copied { ui.text.measure(done, Style::Caption, f32::INFINITY).0.ceil() + 12.0 } else { 0.0 };
    let buttons = 44.0 + if line.show.is_some() { 36.0 } else { 0.0 };
    let width = (ui.area.w - 16.0 - LABEL - 12.0 - done_w - buttons - 4.0).max(24.0);
    let h = ui.text.measure(&line.value, Style::Body, width).1;
    let r = ui.row((h + 20.0).max(40.0));
    ui.divider(r);
    let inner = r.cut_left(16.0).cut_right(4.0);
    label(ui, Rect { w: LABEL, h: 20.0, y: r.y + 10.0, ..inner }, l.pick(line.label), Style::Body, Align::Left, Overflow::End, t.text2);
    label(ui, Rect { w: width, h, y: r.y + 10.0, ..inner.cut_left(LABEL + 12.0) }, &line.value, Style::Body, Align::Left, Overflow::Wrap, if line.dim { t.text2 } else { t.text });
    if line.dim { return; }
    let mut right = Rect { y: r.y + 4.0, h: 32.0, ..inner };
    let copy = l.tr("Copy", "Sao chép");
    if icon_button(ui, id.at(0), right.at_right(32.0, 32.0), if copied { icon::CHECK } else { COPY }, &format!("{copy}: {}", l.pick(line.label))) { app.later(Command::Do(Act::Copy(line.value.clone()))); }
    ui.tip(copy);
    right = right.cut_right(36.0);
    if let Some(path) = &line.show {
        if icon_button(ui, id.at(1), right.at_right(32.0, 32.0), OPEN, &format!("{}: {}", l.pick(SHOW), l.pick(line.label))) { app.later(Command::Do(Act::Reveal(path.clone()))); }
        ui.tip(l.pick(SHOW));
        right = right.cut_right(36.0);
    }
    if copied { label(ui, right.cut_right(4.0), done, Style::Caption, Align::Right, Overflow::End, t.text2); }
}

impl FileInfo {
    fn foot(&self, ui: &mut Ui, app: &mut App, all: Rect) {
        let (l, t) = (ui.lang, ui.theme);
        let foot = Rect { y: all.bottom() - FOOT, h: FOOT, ..all };
        ui.divider(foot);
        let mut rest = foot.inset(PAD, 0.0);
        let mut place = |ui: &mut Ui, id, text: &str| {
            let w = button_width(ui, text, None);
            let used = button(ui, ID.at(id), rest.at_right(w, 32.0), text, None, Look::Normal);
            rest = rest.cut_right(w + 8.0);
            used
        };
        if place(ui, 1, l.tr("Close", "Đóng")) { ui.close(); }
        if self.needs_ffmpeg() && place(ui, 2, l.tr("Get FFmpeg", "Tải FFmpeg")) { app.later(Command::Do(Act::Audio)); }
        if self.has_exif() {
            if place(ui, 3, l.tr("Remove metadata", "Xóa metadata")) { app.later(Command::Do(Act::Start(Op::StripMetadata, FileContext { items: vec![self.file.clone()] }))); }
            let (text, room) = (l.tr("Saves a clean copy.", "Lưu một bản sao sạch."), rest.cut_right(8.0));
            let h = ui.text.measure(text, Style::Caption, room.w).1;
            label(ui, room.at_left(room.w, h), text, Style::Caption, Align::Left, Overflow::Wrap, t.text2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(kind: FileKind, fields: &[(&str, &str, &str)]) -> FileInfo {
        let mut i = FileInfo::new(Item { path: r"D:\a.jpg".into(), name: "a.jpg".into(), kind });
        i.fields = fields.iter().map(|f| [f.0.into(), f.1.into(), f.2.into()]).collect();
        i
    }
    fn texts(i: &FileInfo, end: Option<Result<(), Reason>>, l: Lang) -> Vec<String> {
        i.groups(end, l).iter().flat_map(|g| std::iter::once(l.pick(g.title).to_string()).chain(g.lines.iter().map(|x| format!("{}={}", l.pick(x.label), x.value)))).collect()
    }

    #[test]
    fn an_image_shows_its_facts_in_both_languages() {
        let i = info(FileKind::Image, &[("General", "Name", "a.jpg"), ("General", "Type", "JPG"), ("General", "Size", "4.1 MB (4302118 bytes)"), ("File system", "Read-only", "No"), ("File system", "Created", "—"),
            ("Image", "Dimensions", "4032 × 3024 px"), ("Embedded metadata", "Camera make", "Fujifilm"), ("Embedded metadata", "Camera model", "X-T5"), ("Embedded metadata", "Taken", "2026:08:14 09:21:00"),
            ("Embedded metadata", "Location (GPS)", "Present"), ("Embedded metadata", "EXIF block", "812 bytes")]);
        assert_eq!(texts(&i, None, Lang::En), ["File", "Type=JPG", "Size=4.1 MB (4,302,118 bytes)", "Read-only=No", "Image", "Dimensions=4032 × 3024 px", "Camera=Fujifilm X-T5", "Taken=2026-08-14 09:21:00", "Location (GPS)=Present"]);
        assert_eq!(texts(&i, None, Lang::Vi)[2..4], ["Dung lượng=4,1 MB (4.302.118 byte)", "Chỉ đọc=Không"]);
        assert!(i.has_exif() && !info(FileKind::Image, &[("Embedded metadata", "EXIF block", "None")]).has_exif());
        let i = info(FileKind::Image, &[("Embedded metadata", "Camera make", "Canon"), ("Embedded metadata", "Camera model", "Canon EOS R5")]);
        assert_eq!(texts(&i, None, Lang::En), ["Image", "Camera=Canon EOS R5"]);
    }

    #[test]
    fn streams_say_what_happens_to_them() {
        let state = |fields: &[(&str, &str, &str)], end| texts(&info(FileKind::Audio, &[&[("General", "Type", "MP3")], fields].concat()), end, Lang::En)[3..].to_vec();
        assert_eq!(state(&[], None), ["Streams=Reading…"]);
        assert_eq!(state(&[("Media", "Streams", NEEDS_FFMPEG)], None), ["Streams=FFmpeg is needed to read them"]);
        assert_eq!(state(&[("Media", "Error", "Took too long to read")], Some(Ok(()))), ["Streams=Took too long to read"]);
        assert_eq!(state(&[("Media", "Error", "x")], Some(Ok(()))), ["Streams=Not a readable media file"]);
        assert_eq!(state(&[], Some(Err(Reason::TookTooLong))), ["Streams=Took too long to read"], "the worker hung");
        assert_eq!(state(&[("Media", "Container", "MP3"), ("Media", "Duration", "3:05"), ("Streams", "Audio", "#0 mp3"), ("Streams", "Cover art", "#1 png")], Some(Ok(()))), ["Container=MP3", "Duration=3:05", "Audio=#0 mp3", "Cover art=#1 png"]);
    }

    #[test]
    fn a_stream_is_in_the_words_and_numbers_of_the_user() {
        let of = |value: &str| [Lang::En, Lang::Vi].map(|l| texts(&info(FileKind::Audio, &[("Media", "Container", "MP3"), ("Streams", "Audio", value)]), Some(Ok(())), l).pop().unwrap());
        assert_eq!(of("#0 mp3 · 44.1 kHz · stereo · 192 kb/s · Tiếng Việt"), ["Audio=#0 mp3 · 44.1 kHz · stereo · 192 kb/s · Tiếng Việt", "Âm thanh=#0 mp3 · 44,1 kHz · 2 kênh (stereo) · 192 kb/s · Tiếng Việt"]);
        assert_eq!(of("#0 aac · 48 kHz · mono")[1], "Âm thanh=#0 aac · 48 kHz · 1 kênh (mono)");
        assert_eq!(of("#0 ac3 · 48 kHz · 5.1 · 384 kb/s")[1], "Âm thanh=#0 ac3 · 48 kHz · 5.1 · 384 kb/s");
    }

    #[test]
    fn before_the_answer_the_path_is_there() {
        let i = info(FileKind::Image, &[]);
        assert_eq!(texts(&i, None, Lang::En), ["File", r"Path=D:\a.jpg", "Status=Reading…"]);
        assert_eq!(texts(&i, Some(Err(Reason::Crashed)), Lang::Vi).len(), 3);
        assert_eq!([0, 999, 1000, 4_302_118].map(|n| grouped(n, Lang::En)), ["0", "999", "1,000", "4,302,118"]);
    }
}
