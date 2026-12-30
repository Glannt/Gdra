//! Images: the list of files with a preview above it, the options beside it, and the bar that starts the job.
use crate::{app::{App, Choose, Command, images::{Ended, Images, Row, State as RowState}, preview::Request}, domain::{conversion::{Compression, OutputFormat}, preset::Preset},
    ui::{canvas::{Color, Rect}, core::{Id, Ui}, i18n::Lang, notice::{INFO, RUNS, WAITS, name, part, reason}, text::{Align, Overflow, Style}, widgets::*}};
use crate::ipc::{Picture, Verdict};
use std::path::{Path, PathBuf};

pub const ICON: char = '\u{EB9F}';
const ADD: char = '\u{E710}';
pub const FOLDER: char = '\u{E8B7}';
const BIN: char = '\u{E74D}';
const SAVE: char = '\u{E74E}';
pub const SHIELD: char = '\u{EA18}';

const ID: Id = Id::new("images");
const LIST: Id = Id::new("images-list");
const OPTIONS: Id = Id::new("images-options");

/// Narrower than this, the list and the options take turns in one column.
const TWO_COLUMNS: f32 = 640.0;
const OPTIONS_W: f32 = 336.0;
const BAR: f32 = 56.0;
const ROW: f32 = 48.0;
/// Name, size and the switch under the preview.
const STRIP: f32 = 32.0;

/// What the page remembers while the window is open.
pub struct State { split: f32, compare: bool, /** The options are shown when there is one column. */ pub options: bool, pub advanced: bool, /** Where results go or went, whether a job had ended then, and whether the folder is there. */ target: Option<(PathBuf, bool, bool)>, /** Values of the sliders while they are dragged. */ quality: Option<f32>, speed: Option<f32> }
impl Default for State { fn default() -> Self { Self { split: 0.5, compare: true, options: false, advanced: false, target: None, quality: None, speed: None } } }

/// "12 images"
fn images(n: usize, l: Lang) -> String { format!("{n} {}", l.tr(if n == 1 { "image" } else { "images" }, "ảnh")) }

/// "85% smaller"
fn change(before: u64, after: u64, l: Lang) -> String {
    let percent = (before.abs_diff(after) as f64 / before.max(1) as f64 * 100.0).round();
    let (en, vi) = if percent == 0.0 { return l.tr("same size", "cùng cỡ").into() } else if after < before { ("smaller", "nhỏ hơn") } else { ("larger", "lớn hơn") };
    match l { Lang::En => format!("{percent}% {en}"), Lang::Vi => format!("{vi} {percent}%") }
}

/// Fills the area it is given.
pub fn ui(s: &mut State, ui: &mut Ui, app: &mut App) {
    refused(ui, app);
    let one = ui.area.w < TWO_COLUMNS;
    ui.space(if one { 8.0 } else { 12.0 });
    let tools = ui.row(32.0);
    toolbar(s, ui, app, tools, one);
    ui.space(8.0);
    let body = ui.area.cut_bottom(BAR + 8.0);
    let left = if one { body } else { body.cut_right(OPTIONS_W + 16.0) };
    let rest = if app.images.rows.is_empty() { left } else {
        let h = (left.h * 0.48).round().clamp(120.0, 480.0);
        preview(s, ui, app, Rect { h, ..left });
        left.cut_top(h + 8.0)
    };
    let right = if one { rest } else { body.at_right(OPTIONS_W, body.h) };
    if !one || !s.options { if app.images.rows.is_empty() { empty(ui, app, rest); } else { list(ui, app, rest); } }
    if !one || s.options { ui.scroll(OPTIONS, right, &mut |ui| { let on = !app.images.is_running(); ui.enabled(on, &mut |ui| options(s, ui, app)); }); }
    let bar = Rect { y: ui.area.bottom() - BAR, h: BAR, ..ui.area };
    action_bar(ui, app, bar, one);
}

/// What was left out when files were added.
fn refused(ui: &mut Ui, app: &mut App) {
    let (r, l) = (app.images.refused, ui.lang);
    let mut lines = Vec::new();
    let files = l.tr(if r.not_images == 1 { "file was" } else { "files were" }, "");
    if r.not_images > 0 { lines.push(match l { Lang::En => format!("{} {files} skipped: not images.", r.not_images), Lang::Vi => format!("Bỏ qua {} tệp: không phải ảnh.", r.not_images) }); }
    if r.known > 0 { lines.push(format!("{} {}", r.known, l.tr("already in the list.", "tệp đã có trong danh sách."))); }
    if r.too_many > 0 { lines.push(format!("{} {}", r.too_many, l.tr("left out: the list is full.", "tệp không thêm được: danh sách đã đầy."))); }
    if lines.is_empty() { return; }
    ui.space(12.0);
    if info_bar(ui, ID.at(0), &lines.join(" "), "", false).is_some() { app.images.refused = Default::default(); }
}

fn toolbar(s: &mut State, ui: &mut Ui, app: &mut App, r: Rect, one: bool) {
    let (l, t, n, running) = (ui.lang, ui.theme, app.images.rows.len(), app.images.is_running());
    let (add, folder, clear) = (l.tr("Add images", "Thêm ảnh"), l.tr("Add folder", "Thêm thư mục"), l.tr("Clear", "Xóa danh sách"));
    let mut rest = r;
    let mut used = None;
    ui.enabled(!running, &mut |ui| {
        let clear_on = n > 0;
        if one {
            let mut at = r.at_right(3.0 * 32.0 + 2.0 * 8.0, 32.0);
            for (i, icon, text) in [(0, ADD, add), (1, FOLDER, folder), (2, BIN, clear)] {
                if !running || i == 2 { ui.enabled(i < 2 || clear_on, &mut |ui| if icon_button(ui, ID.at(10 + i), at.at_left(32.0, 32.0), icon, text) { used = Some(i); }); ui.tip(text); }
                at = at.cut_left(40.0);
            }
            return;
        }
        let shown: Vec<_> = [(0, Some(ADD), add), (1, Some(FOLDER), folder), (2, None, clear)].into_iter().filter(|b| if b.0 < 2 { !running } else { clear_on }).collect();
        let widths: Vec<f32> = shown.iter().map(|b| button_width(ui, b.2, b.1)).collect();
        let all = widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32;
        let mut at = r.at_right(all, 32.0);
        for ((i, icon, text), w) in shown.into_iter().zip(widths) {
            if button(ui, ID.at(10 + i), at.at_left(w, 32.0), text, icon, if n == 0 && i == 0 { Look::Accent } else { Look::Normal }) { used = Some(i); }
            at = at.cut_left(w + 8.0);
        }
        rest = r.cut_right(all + 16.0);
    });
    if one {
        let files = format!("{} ({n})", l.tr("Files", "Tệp"));
        let views = [files.as_str(), l.tr("Options", "Tùy chọn")];
        let w = views.iter().map(|v| ui.text.measure(v, Style::Strong, f32::INFINITY).0 + 20.0).sum::<f32>().ceil();
        if let Some(i) = segmented(ui, ID.at(13), rest.at_left(w, 32.0), l.tr("View", "Phần xem"), &views, s.options as usize) { s.options = i == 1; }
    } else if app.images.dragged && n > 0 {
        label(ui, rest, l.tr("Release to add", "Thả để thêm"), Style::Strong, Align::Left, Overflow::End, t.accent);
    } else if app.images.is_adding() {
        label(ui, rest, l.tr("Adding…", "Đang thêm…"), Style::Body, Align::Left, Overflow::End, t.text2);
    } else if n == 0 {
        label(ui, rest, l.tr("No images yet", "Chưa có ảnh"), Style::Body, Align::Left, Overflow::End, t.text2);
    } else {
        let count = images(n, l);
        let w = ui.text.measure(&count, Style::Strong, f32::INFINITY).0;
        label(ui, rest.at_left(w, 32.0), &count, Style::Strong, Align::Left, Overflow::End, t.text);
        label(ui, rest.cut_left(w), &format!(", {}", l.size(app.images.bytes())), Style::Body, Align::Left, Overflow::End, t.text);
    }
    match used {
        Some(0) => app.later(Command::Choose(Choose::Images)),
        Some(1) => app.later(Command::Choose(Choose::Folder)),
        Some(_) => app.images.clear(),
        None => {}
    }
}

/// A line of the accent colour round what takes the dragged files.
fn drop_edge(ui: &mut Ui, app: &App, r: Rect) {
    let accent = ui.theme.accent;
    ui.tag(app.images.dragged);
    if let Some(c) = ui.canvas().filter(|_| app.images.dragged) { c.stroke(r, 8.0, 2.0, accent); }
}

fn empty(ui: &mut Ui, app: &App, r: Rect) {
    let (l, t) = (ui.lang, ui.theme);
    let text = if app.images.dragged { l.tr("Release to add", "Thả để thêm") } else { l.tr("Drop images or folders here", "Thả ảnh hoặc thư mục vào đây") };
    ui.within(r, &mut |ui| ui.card(ID.at(20), &mut |ui| {
        let inside = ui.row(r.h - 2.0);
        ui.within(inside.inset(16.0, ((inside.h - 68.0) / 2.0).max(0.0)), &mut |ui| {
            let icon = ui.row(20.0);
            ui.draw_text(ICON.encode_utf8(&mut [0; 4]), Style::IconL, icon, Align::Center, Overflow::End, t.text);
            ui.space(12.0);
            let line = ui.row(20.0);
            label(ui, line, text, Style::Strong, Align::Center, Overflow::End, t.text);
            drop_edge(ui, app, r);
            ui.space(4.0);
            let line = ui.row(32.0);
            label(ui, line.inset(((line.w - 340.0) / 2.0).max(0.0), 0.0), "JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI, SVG", Style::Caption, Align::Center, Overflow::Wrap, t.text2);
        });
    }));
}

// ---- the preview

fn preview(s: &mut State, ui: &mut Ui, app: &mut App, r: Rect) {
    let (l, t) = (ui.lang, ui.theme);
    let area = Rect { x: r.x + 1.0, y: r.y + 1.0, w: r.w - 2.0, h: r.h - STRIP - 2.0 };
    let chosen = app.images.selected.and_then(|i| app.images.rows.get(i)).map(|r| r.path.to_path_buf());
    if let Some(path) = chosen.clone().filter(|_| ui.is_enabled() && ui.canvas().is_none()) {
        let px = |v: f32, most: u32| ((v * ui.scale) as u32).clamp(1, most);
        let request = Request { path, settings: app.image_settings(), area: (px(area.w, crate::ipc::MAX_AREA.0), px(area.h, crate::ipc::MAX_AREA.1)) };
        app.images.preview.show(request);
    }
    let p = &app.images.preview;
    let shown = p.shown.as_ref().filter(|_| chosen.is_some());
    let has_result = shown.is_some_and(|s| s.result.is_some());
    ui.within(r, &mut |ui| ui.card(ID.at(30), &mut |ui| {
        ui.row(area.h);
        if let Some(shown) = shown {
            let before = format!("{}, {}", l.tr("Original", "Bản gốc"), l.size(shown.original.bytes));
            match &shown.result {
                None => { compare(ui, ID.at(31), area, (&shown.original.pixels, &before), None, 1.0); }
                Some((_, result)) => {
                    let mut after = format!("{}, {}", l.tr("Result", "Kết quả"), l.size(result.bytes));
                    let long = format!("{after}, {}", change(shown.original.bytes, result.bytes, l));
                    // Each badge may take half of the picture.
                    if ui.text.measure(&long, Style::Caption, f32::INFINITY).0 + 32.0 <= area.w / 2.0 { after = long; }
                    if s.compare { s.split = compare(ui, ID.at(31), area, (&shown.original.pixels, &before), Some((&result.pixels, &after)), s.split); }
                    else { compare(ui, ID.at(31), area, (&result.pixels, &after), None, 1.0); }
                }
            }
            ui.tag(p.version);
        } else {
            let text = match (&chosen, &p.error) {
                (None, _) => l.tr("Select an image to preview it", "Chọn một ảnh để xem trước").to_string(),
                (_, Some(e)) => format!("{}: {}", l.tr("Preview unavailable", "Không xem trước được"), reason(e, l)),
                _ => String::new(),
            };
            let h = ui.text.measure(&text, Style::Body, area.w - 48.0).1.min(area.h);
            if !text.is_empty() { label(ui, area.inset(24.0, (area.h - h) / 2.0), &text, Style::Body, Align::Center, Overflow::Wrap, t.text2); }
        }
        let strip = ui.row(STRIP).inset(12.0, 0.0);
        let Some(path) = &chosen else { return };
        let text = l.tr("Compare", "So sánh");
        let w = ui.text.measure(text, Style::Caption, f32::INFINITY).0.ceil();
        let right = strip.at_right(w + 8.0 + SWITCH, STRIP);
        let more = match (p.is_busy(), &p.error, shown) {
            (true, ..) => l.tr("Updating…", "Đang cập nhật…").into(),
            (_, Some(e), Some(_)) => format!("{}: {}", l.tr("Preview unavailable", "Không xem trước được"), reason(e, l)),
            (.., Some(s)) => {
                let size = |p: &Picture| format!("{} × {}", p.size.0, p.size.1);
                s.result.as_ref().map_or(size(&s.original), |r| format!("{} → {}", size(&s.original), size(&r.1)))
            }
            _ => String::new(),
        };
        let more = if more.is_empty() { more } else { format!(", {more}") };
        // The end stays readable; a long name gives way.
        let left = strip.cut_right(right.w + 12.0);
        let more_w = ui.text.measure(&more, Style::Caption, f32::INFINITY).0.min(left.w * 0.7);
        let name_w = ui.text.measure(&name(path), Style::Caption, f32::INFINITY).0.min(left.w - more_w).ceil();
        label(ui, left.at_left(name_w, 16.0), &name(path), Style::Caption, Align::Left, Overflow::Middle, t.text);
        if !more.is_empty() { label(ui, left.cut_left(name_w).at_left(left.w - name_w, 16.0), &more, Style::Caption, Align::Left, Overflow::End, t.text); }
        label(ui, right.at_left(w, 16.0), text, Style::Caption, Align::Left, Overflow::End, t.text);
        ui.enabled(has_result, &mut |ui| if switch(ui, ID.at(32), right, text, s.compare) { s.compare = !s.compare; });
    }));
}

// ---- the list

fn list(ui: &mut Ui, app: &mut App, r: Rect) {
    let Images { rows, selected, .. } = &app.images;
    let (count, selected, running) = (rows.len(), *selected, app.images.is_running());
    let (mut listed, mut used) = (Listed::default(), None);
    let title = ui.lang.tr("Images to convert", "Ảnh cần chuyển đổi");
    ui.within(r, &mut |ui| ui.card(ID.at(40), &mut |ui| {
        let inside = ui.row(r.h - 2.0);
        listed = virtual_list(ui, LIST, inside, title, &List { count, height: ROW, selected }, &mut |ui, i, at, lit| if let Some(u) = row(ui, LIST.at(i), at, &rows[i], lit, running) { used = Some((i, u)); });
        drop_edge(ui, app, r);
    }));
    if listed.select.is_some() { app.images.selected = listed.select; }
    match used.or(listed.open.map(|i| (i, RowButton::Info))).or(listed.delete.map(|i| (i, RowButton::Remove))) {
        Some((i, RowButton::Info)) => { let path = app.images.rows[i].path.to_path_buf(); app.later(Command::Info(path)); }
        Some((i, RowButton::Remove)) => app.images.remove(i),
        None => {}
    }
}

/// The icon of a row, and what it says at its right in one or two lines.
pub fn state(r: &Row, l: Lang) -> (char, &str, String) {
    match &r.state {
        RowState::Waiting if r.scan == Some(Verdict::Suspicious) => (SHIELD, l.tr("Suspicious", "Đáng ngờ"), String::new()),
        RowState::Waiting => (ICON, l.tr("Waiting", "Đang chờ"), String::new()),
        RowState::Scanning => (ICON, l.tr("Scanning…", "Đang quét…"), String::new()),
        RowState::Working => (RUNS, l.tr("Processing…", "Đang xử lý…"), String::new()),
        RowState::Done { bytes } => (icon::CHECK, "", change(r.bytes, *bytes, l)),
        RowState::Failed(_) => (icon::FAILED, l.tr("Failed", "Lỗi"), String::new()),
        RowState::Skipped => (WAITS, l.tr("Skipped", "Bỏ qua"), String::new()),
    }
}

enum RowButton { Info, Remove }

/// The answer is the button that was used.
fn row(ui: &mut Ui, id: Id, r: Rect, row: &Row, lit: bool, running: bool) -> Option<RowButton> {
    let (l, t) = (ui.lang, ui.theme);
    let (icon, text, change) = state(row, l);
    let (color, kind) = match &row.state {
        RowState::Waiting if row.scan == Some(Verdict::Suspicious) => (t.warning, None),
        RowState::Failed(e) => (t.danger, Some(reason(e, l))),
        _ => (t.text, None),
    };
    let size = if let RowState::Done { bytes } = row.state { l.size(bytes) } else { String::new() };
    let text = if size.is_empty() { text } else { &size };
    ui.draw_text(icon.encode_utf8(&mut [0; 4]), Style::Icon, r.cut_left(16.0).at_left(16.0, 16.0), Align::Center, Overflow::End, color);
    let mut right = r.cut_right(16.0);
    let mut used = None;
    if lit {
        let bin = right.at_right(32.0, 32.0);
        ui.enabled(!running, &mut |ui| if icon_button(ui, id.at(1), bin, icon::CLOSE, l.tr("Remove from the list", "Bỏ khỏi danh sách")) { used = Some(RowButton::Remove); });
        ui.tip(l.tr("Remove from the list", "Bỏ khỏi danh sách"));
        if icon_button(ui, id.at(0), right.cut_right(44.0).at_right(32.0, 32.0), INFO, l.tr("File info", "Thông tin tệp")) { used = Some(RowButton::Info); }
        ui.tip(l.tr("File info", "Thông tin tệp"));
        right = right.cut_right(88.0);
    }
    let w = ui.text.measure(text, Style::Body, f32::INFINITY).0.max(ui.text.measure(&change, Style::Caption, f32::INFINITY).0).ceil();
    let state = right.at_right(w, ROW);
    let two = |r: Rect| (Rect { y: r.y + 6.0, h: 20.0, ..r }, Rect { y: r.y + 27.0, h: 16.0, ..r });
    let ((first, second), left) = (two(state), Rect { x: r.x + 44.0, w: (state.x - r.x - 44.0 - 12.0).max(0.0), ..r });
    if change.is_empty() { label(ui, state, text, Style::Body, Align::Right, Overflow::End, color); } else {
        label(ui, first, text, Style::Body, Align::Right, Overflow::End, color);
        label(ui, second, &change, Style::Caption, Align::Right, Overflow::End, t.text2);
    }
    let (first, second) = two(left);
    label(ui, first, &name(&row.path), Style::Body, Align::Left, Overflow::Middle, t.text);
    let color: Color = if kind.is_some() { t.danger } else { t.text2 };
    let kind = kind.unwrap_or_else(|| format!("{}, {}", row.path.extension().unwrap_or_default().to_string_lossy().to_uppercase().replace("JPEG", "JPG"), l.size(row.bytes)));
    label(ui, second, &kind, Style::Caption, Align::Left, Overflow::End, color);
    used
}

// ---- the options

/// Name, help under it, and a control of `width` that `f` draws in its box at the right.
fn option(ui: &mut Ui, name: &str, help: &str, width: f32, f: &mut dyn FnMut(&mut Ui, Rect)) {
    let t = ui.theme;
    let text = ui.area.w - width - 8.0;
    let h = if help.is_empty() { 0.0 } else { ui.text.measure(help, Style::Caption, text).1 };
    let r = ui.row(if help.is_empty() { 40.0 } else { 20.0 + h + 16.0 });
    let top = Rect { y: r.y + (r.h - 20.0 - h) / 2.0, w: text, h: 20.0, ..r };
    label(ui, top, name, Style::Body, Align::Left, Overflow::End, t.text);
    if h > 0.0 { label(ui, Rect { y: top.y + 20.0, h, ..top }, help, Style::Caption, Align::Left, Overflow::Wrap, t.text2); }
    f(ui, r.at_right(width, 32.0));
}

/// A name with its value above a slider, 52 high, and help under it. `drag`: the value while it is dragged. The answer is the value to save.
pub fn slide(ui: &mut Ui, id: Id, name: &str, help: &str, range: Range, value: u32, drag: &mut Option<f32>) -> Option<u32> {
    let t = ui.theme;
    let now = drag.unwrap_or(value as f32);
    let shown = format!("{now:.0}");
    ui.space(8.0);
    let head = ui.row(20.0);
    label(ui, head.cut_right(48.0), name, Style::Body, Align::Left, Overflow::End, t.text);
    label(ui, head.at_right(40.0, 20.0), &shown, Style::Strong, Align::Right, Overflow::End, t.text);
    let r = ui.row(32.0);
    let used = slider(ui, id, r, name, &shown, range, now);
    if !help.is_empty() { paragraph(ui, help, Style::Caption, t.text2); ui.space(8.0); }
    if !used.done { *drag = (used.value != now || drag.is_some()).then_some(used.value); return None; }
    *drag = None;
    (used.value as u32 != value).then_some(used.value as u32)
}

fn options(s: &mut State, ui: &mut Ui, app: &mut App) {
    ui.card(ID.at(50), &mut |ui| {
        ui.space(7.0);
        let inside = ui.area.inset(15.0, 0.0);
        let used = ui.within(Rect { h: f32::INFINITY, ..inside }, &mut |ui| what(s, ui, app));
        ui.space(used + 4.0);
        let line = Rect { h: 1.0, ..ui.area };
        ui.divider(line);
        if expander(ui, ID.at(60), ui.lang.tr("Advanced", "Nâng cao"), s.advanced) { s.advanced = !s.advanced; }
        if s.advanced {
            let used = ui.within(Rect { y: ui.area.y, h: f32::INFINITY, ..inside }, &mut |ui| advanced(s, ui, app));
            ui.space(used);
        }
        ui.space(7.0);
    });
}

fn what(s: &mut State, ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let now = app.image_settings();
    let formats: Vec<&str> = std::iter::once(l.tr("Keep format", "Giữ định dạng")).chain(OutputFormat::ALL.iter().map(|f| f.label())).collect();
    let chosen = OutputFormat::ALL.iter().position(|f| *f == now.format).map_or(0, |i| i + 1);
    let title = l.tr("Format", "Định dạng");
    option(ui, title, "", 168.0, &mut |ui, r| match drop_down(ui, ID.at(51), r, title, &formats, chosen) {
        Some(0) => app.set_image("keep_format", "1"),
        Some(i) => { app.set_image("keep_format", "0"); app.set_image("convert_format", OutputFormat::ALL[i - 1].extension()); }
        None => {}
    });
    preset(ui, app);

    ui.space(4.0);
    let mode = match now.compression { Compression::Balanced => 0, Compression::Smallest => 1, Compression::TargetKb(_) => 2 };
    let r = ui.row(32.0);
    let modes = [l.tr("Balanced", "Cân bằng"), l.tr("Smallest", "Nhỏ nhất"), l.tr("Target size", "Theo cỡ tệp")];
    if let Some(i) = segmented(ui, ID.at(54), r, l.tr("Compression", "Kiểu nén"), &modes, mode) { app.set_image("compression", ["b", "s", "200"][i]); }
    ui.space(4.0);

    // "Keep format" may meet both kinds of files.
    let lossy = now.format.lossy() || now.format == OutputFormat::Same;
    if let Compression::TargetKb(kb) = now.compression {
        ui.space(4.0);
        let title = l.tr("At most, per image", "Tối đa mỗi ảnh");
        option(ui, title, "", 104.0, &mut |ui, r| {
            let typed = field(ui, ID.at(55), r, &Field { name: title, value: &kb.to_string(), unit: "KB", ..Field::default() });
            if let Some(kb) = typed { app.set_image("compression", kb.trim()); }
        });
        paragraph(ui, l.tr("Gdra picks the best quality that fits.", "Gdra tự chọn chất lượng cao nhất vừa cỡ này."), Style::Caption, ui.theme.text2);
        ui.space(8.0);
    } else {
        let help = match now.format {
            _ if !lossy => l.tr("This format keeps full quality.", "Định dạng này giữ nguyên chất lượng."),
            OutputFormat::Jpeg => l.tr("Transparent areas become white.", "Vùng trong suốt sẽ thành màu trắng."),
            _ => "",
        };
        ui.enabled(lossy, &mut |ui| if let Some(q) = slide(ui, ID.at(56), l.tr("Quality", "Chất lượng"), help, Range { min: 1.0, max: 100.0, step: 1.0 }, now.quality as u32, &mut s.quality) { app.set_image("quality", &q.to_string()); });
    }
    limit(ui, app);
    output(s, ui, app);
}

fn preset(ui: &mut Ui, app: &mut App) {
    const PRESET: Id = ID.at(52);
    let l = ui.lang;
    let all = app.presets();
    let chosen = app.preset(&all);
    let shown = |p: &Preset| if p.name == "Archive" { l.tr("Archive", "Lưu trữ").to_string() } else { p.name.clone() };
    let title = l.tr("Preset", "Mẫu");
    option(ui, title, "", 168.0, &mut |ui, r| {
        let now = chosen.map_or(l.tr("Custom", "Tùy chỉnh").into(), |i| shown(&all[i]));
        if choice(ui, PRESET, r.cut_right(36.0), title, &now) {
            let mut items: Vec<String> = all.iter().map(shown).collect();
            // An empty text is a line.
            if !items.is_empty() { items.push(String::new()); }
            items.push(l.tr("Save current settings…", "Lưu cài đặt hiện tại…").into());
            ui.menu(PRESET, r.cut_right(36.0), &items.iter().map(String::as_str).collect::<Vec<_>>(), chosen.unwrap_or(usize::MAX));
        }
        match ui.picked(PRESET) {
            Some(i) if i < all.len() => app.use_preset(&all[i]),
            Some(_) => app.later(Command::SavePreset),
            None => {}
        }
        let (icon, name) = if chosen.is_some() { (BIN, l.tr("Delete this preset", "Xóa mẫu này")) } else { (SAVE, l.tr("Save current settings…", "Lưu cài đặt hiện tại…")) };
        if icon_button(ui, ID.at(53), r.at_right(32.0, 32.0), icon, name) { match chosen { Some(i) => app.delete_preset(i), None => app.later(Command::SavePreset) } }
        ui.tip(name);
    });
}

fn limit(ui: &mut Ui, app: &mut App) {
    let (l, t) = (ui.lang, ui.theme);
    let title = l.tr("Limit image size", "Giới hạn kích thước");
    let on = app.images.limit;
    option(ui, title, "", SWITCH, &mut |ui, r| if switch(ui, ID.at(57), r, title, on.is_some()) { app.images.limit = if on.is_some() { None } else { Some((1920, 1080)) }; app.images.ended = None; });
    let Some((w, h)) = on else { return };
    ui.columns(&[0.0, 0.0], 14.0, &mut |ui, i| {
        let (title, value) = [(l.tr("Max width", "Rộng tối đa"), w), (l.tr("Max height", "Cao tối đa"), h)][i];
        paragraph(ui, title, Style::Caption, t.text2);
        ui.space(4.0);
        let r = ui.row(32.0);
        let typed = field(ui, ID.at(58).at(i), r, &Field { name: title, value: &value.to_string(), unit: "px", ..Field::default() });
        if let Some(v) = typed.and_then(|v| v.trim().parse().ok()).filter(|v| (1..=100_000).contains(v)) { app.images.limit = Some(if i == 0 { (v, h) } else { (w, v) }); }
    });
    ui.space(8.0);
}

/// Where the results of the selected image go, else of the first, and whether that folder is there. Asked anew only for
/// another folder and after a job, because a network drive may take its time.
fn target(s: &mut State, app: &App) -> Option<(PathBuf, bool)> {
    let input = app.images.rows.get(app.images.selected.unwrap_or(0)).map(|r| &*r.path);
    let folder = app.images.folder.clone().or_else(|| Some(app.image_settings().folder(input?)))?;
    let ended = app.images.ended.is_some();
    if s.target.as_ref().is_none_or(|t| (&t.0, t.1) != (&folder, ended)) { let there = folder.is_dir(); s.target = Some((folder, ended, there)); }
    s.target.as_ref().map(|t| (t.0.clone(), t.2))
}

fn output(s: &mut State, ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let target = target(s, app);
    let open = |ui: &mut Ui, app: &mut App, r: Rect| {
        let text = l.tr("Open folder", "Mở thư mục");
        ui.enabled(target.as_ref().is_some_and(|t| t.1), &mut |ui| if icon_button(ui, ID.at(66), r, FOLDER, text) && let Some((f, _)) = &target { app.later(Command::Open(f.clone())); });
        ui.tip(text);
    };
    let folder = app.images.folder.as_ref().map(|f| f.display().to_string());
    let help = folder.as_deref().unwrap_or(l.tr("“converted”, next to each image", "“converted”, cạnh mỗi ảnh"));
    let (change, reset) = (l.tr("Change…", "Đổi…"), l.tr("Reset", "Đặt lại"));
    let widths = [button_width(ui, change, None), button_width(ui, reset, None)];
    let title = l.tr("Output folder", "Thư mục kết quả");
    // With two buttons the path needs a line of its own.
    let (above, w) = if folder.is_some() { ("", widths[0] + 8.0 + widths[1]) } else { (help, 32.0 + 8.0 + widths[0]) };
    option(ui, title, above, w, &mut |ui, r| {
        if folder.is_none() { open(ui, app, r.at_left(32.0, 32.0)); }
        let change_at = if folder.is_some() { r.at_left(widths[0], 32.0) } else { r.at_right(widths[0], 32.0) };
        if button(ui, ID.at(59), change_at, change, None, Look::Normal) { app.later(Command::Choose(Choose::Output)); }
        if folder.is_some() && button(ui, ID.at(61), r.at_right(widths[1], 32.0), reset, None, Look::Normal) { app.set_output(None); }
    });
    if folder.is_some() {
        let w = ui.area.w - 40.0;
        let h = ui.text.measure(help, Style::Caption, w).1;
        let r = ui.row(h.max(32.0));
        label(ui, r.at_left(w, h), help, Style::Caption, Align::Left, Overflow::Wrap, ui.theme.text2);
        open(ui, app, r.at_right(32.0, 32.0));
        ui.space(4.0);
    }
}

fn advanced(s: &mut State, ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let now = app.image_settings();
    let used = matches!(now.format, OutputFormat::Avif | OutputFormat::Same);
    ui.enabled(used, &mut |ui| {
        let help = l.tr("Lower is slower and gives a smaller file.", "Số nhỏ: chậm hơn, tệp nhỏ hơn.");
        if let Some(v) = slide(ui, ID.at(62), l.tr("AVIF speed", "Tốc độ AVIF"), help, Range { min: 1.0, max: 10.0, step: 1.0 }, now.avif_speed as u32, &mut s.speed) { app.set_image("avif_speed", &v.to_string()); }
    });
    for (i, (key, title, help)) in [
        ("replace_results", l.tr("Replace earlier results", "Thay kết quả cũ"), l.tr("The old file goes to the Recycle Bin. Off: the new one is named (2).", "Tệp cũ vào Thùng rác. Tắt: tệp mới có thêm (2).")),
        ("recursive", l.tr("Include subfolders", "Gồm cả thư mục con"), l.tr("When you add a folder.", "Khi bạn thêm một thư mục.")),
    ].into_iter().enumerate() {
        let on = app.store.settings().flag(key);
        option(ui, title, help, SWITCH, &mut |ui, r| if switch(ui, ID.at(63 + i), r, title, on) { app.set_flag(key, !on); });
    }
    ui.space(4.0);
    paragraph(ui, l.tr("Results do not keep photo metadata (EXIF).", "Kết quả không giữ metadata của ảnh (EXIF)."), Style::Caption, ui.theme.text2);
    ui.space(8.0);
}

// ---- the bar

fn finished(e: &Ended, l: Lang) -> (String, String) {
    let done = if e.good == e.total { match l { Lang::En => format!("{} done", images(e.good, l)), Lang::Vi => format!("Xong {}", images(e.good, l)) } }
        else { match l { Lang::En => format!("{} images done", part(e.good, e.total, l)), Lang::Vi => format!("Xong {} ảnh", part(e.good, e.total, l)) } };
    let saved = match e.saved { 0 => String::new(), s if s > 0 => format!("{} {}", l.size(s as u64), l.tr("saved", "")), s => format!("{} {}", l.size(s.unsigned_abs()), l.tr("larger", "")) };
    let saved = match (l, e.saved.signum()) { (Lang::Vi, 1) => format!("tiết kiệm {}", saved.trim()), (Lang::Vi, -1) => format!("lớn hơn {}", saved.trim()), _ => saved };
    let why = if e.good == e.total { "" } else { l.tr("The list shows what happened to the others.", "Danh sách cho biết lý do của các ảnh còn lại.") };
    (if saved.is_empty() { done } else { format!("{done}, {saved}") }, why.into())
}

fn action_bar(ui: &mut Ui, app: &mut App, r: Rect, one: bool) {
    let (l, t, n) = (ui.lang, ui.theme, app.images.rows.len());
    ui.divider(r);
    let texts = |ui: &mut Ui, r: Rect, title: &str, more: &str| {
        let more = if one { "" } else { more };
        let top = Rect { y: r.y + if more.is_empty() { 18.0 } else { 10.0 }, h: 20.0, ..r };
        label(ui, top, title, Style::Strong, Align::Left, Overflow::End, t.text);
        if !more.is_empty() { label(ui, Rect { y: top.y + 20.0, h: 16.0, ..top }, more, Style::Caption, Align::Left, Overflow::End, t.text2); }
    };
    if let Some(job) = app.images.job().and_then(|id| app.jobs.list.iter().find(|j| j.id == id)) {
        let cancel = l.tr("Cancel", "Hủy");
        let w = button_width(ui, cancel, None);
        let title = format!("{} {}", l.tr("Converting", "Đang chuyển đổi"), part(job.items.len(), job.total, l));
        let bar = r.cut_right(w + 24.0).at_right(if one { 160.0 } else { 240.0 }, 4.0);
        texts(ui, Rect { w: bar.x - r.x - 16.0, ..r }, &title, &job.current.as_deref().map(name).unwrap_or_default());
        progress(ui, bar, &title, job.progress());
        let id = job.id;
        if button(ui, ID.at(70), r.at_right(w, 32.0), cancel, None, Look::Normal) { app.later(Command::Do(crate::app::Act::Cancel(id))); }
        return;
    }
    let scanning = app.scanning();
    let settings = app.image_settings();
    let keep = settings.format == OutputFormat::Same;
    let mut main = l.tr(if keep { "Compress" } else { "Convert" }, if keep { "Nén" } else { "Chuyển đổi" }).to_string();
    if n > 0 { main = format!("{main} {}", images(n, l)); }
    let ended = app.images.ended.clone().filter(|_| n > 0);
    let folder = ended.as_ref().and_then(|e| e.folder.clone());
    let second = if folder.is_some() { l.tr("Open output folder", "Mở thư mục kết quả") } else { l.tr("Selected only", "Chỉ ảnh đang chọn") };
    let widths = [button_width(ui, &main, None), button_width(ui, second, None)];
    let buttons = r.at_right(widths[0] + 8.0 + widths[1], 32.0);
    let (title, more) = match (&ended, app.images.estimate(&settings)) {
        _ if scanning.is_some() => (scanning.map_or(String::new(), |s| super::scan::progress_text(s, l)), l.tr("Converting can start after the scan", "Có thể chuyển đổi sau khi quét xong").into()),
        _ if n == 0 => (String::new(), l.tr("Add images to start", "Thêm ảnh để bắt đầu").into()),
        (Some(e), _) => finished(e, l),
        (_, Some((before, after))) => {
            let about = format!("{} {}", l.tr("About", "Khoảng"), l.size(after));
            (if one { about } else { format!("{about}, {}", change(before, after, l)) }, l.tr("Estimate based on the previewed image", "Ước tính theo ảnh đang xem trước").into())
        }
        _ => (String::new(), if app.images.selected.is_some() { String::new() } else { l.tr("Select an image to see an estimate", "Chọn một ảnh để xem ước tính").into() }),
    };
    let left = Rect { w: (buttons.x - r.x - 16.0).max(0.0), ..r };
    if title.is_empty() { if !more.is_empty() { label(ui, left, &more, Style::Caption, Align::Left, Overflow::End, t.text2); } } else { texts(ui, left, &title, &more); }
    ui.enabled(n > 0 && scanning.is_none(), &mut |ui| if button(ui, ID.at(71), buttons.at_left(widths[0], 32.0), &main, None, Look::Accent) { app.later(Command::Convert { only_selected: false }); });
    let on = folder.is_some() || app.images.selected.is_some() && scanning.is_none();
    ui.enabled(on, &mut |ui| if button(ui, ID.at(72), buttons.at_right(widths[1], 32.0), second, None, Look::Normal) {
        app.later(match &folder { Some(f) => Command::Open(Path::to_path_buf(f)), None => Command::Convert { only_selected: true } });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_said_in_words() {
        let both = |a, b| [Lang::En, Lang::Vi].map(|l| change(a, b, l));
        assert_eq!(both(1000, 150), ["85% smaller", "nhỏ hơn 85%"]);
        assert_eq!(both(1000, 1210), ["21% larger", "lớn hơn 21%"]);
        assert_eq!(both(1000, 1004), ["same size", "cùng cỡ"]);
        assert_eq!(both(0, 0), ["same size", "cùng cỡ"]);
    }

    #[test]
    fn the_end_of_a_job_says_what_it_brought() {
        let both = |good, total, saved| [Lang::En, Lang::Vi].map(|l| finished(&Ended { good, total, saved, folder: None }, l).0);
        assert_eq!(both(12, 12, 42_886_758), ["12 images done, 40.9 MB saved", "Xong 12 ảnh, tiết kiệm 40,9 MB"]);
        assert_eq!(both(1, 1, -2048), ["1 image done, 2 KB larger", "Xong 1 ảnh, lớn hơn 2 KB"]);
        assert_eq!(both(3, 12, 0), ["3 of 12 images done", "Xong 3/12 ảnh"]);
    }
}
