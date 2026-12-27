//! The image editor: size, rotation, mirroring, colour and format for one or more images, with a preview of the first.
//! The worker sends that picture once; what is turned or made grey after that is done here.
use super::{canvas::Rect, core::{Id, Key, Ui}, i18n::Lang, notice::{name, reason}, pages::images::slide, text::{Align, Overflow, Style}, widgets::*, window::{Kind, Spec, View}};
use crate::{app::{Act, App, Command, watch::Watch}, domain::{context::FileContext, conversion::OutputFormat, pixels::Pixels, registry::{self, EditParams, Op, Text}}, engine::edit::size, ipc::{FromWorker, Picture}};
use std::ops::RangeInclusive;

const ID: Id = Id::new("editor");
const PAD: f32 = 24.0;
const FOOT: f32 = 64.0;
const OPTIONS: f32 = 304.0;
const PICTURE: f32 = 362.0;
const PERCENT: RangeInclusive<u32> = 1..=400;
const SIDE: RangeInclusive<u32> = 16..=30_000;

pub struct Editor {
    files: FileContext,
    /// All but the size, which is in the next three.
    pub(super) params: EditParams,
    pub(super) by_side: bool,
    /// As typed.
    pub(super) percent: String,
    side: String,
    quality: Option<f32>,
    reading: Option<Watch>,
    started: bool,
    pub(super) original: Option<Picture>,
    /// The original with these changes.
    shown: Option<(EditParams, Pixels)>,
    /// Why there is no preview.
    error: Option<String>,
}

impl Editor {
    pub fn new(files: FileContext) -> Self {
        Self { files, params: EditParams::NONE, by_side: false, percent: "100".into(), side: "1920".into(), quality: None, reading: None, started: false, original: None, shown: None, error: None }
    }
    pub fn spec() -> Spec { Spec { key: "editor", kind: Kind::Tool { resizable: false }, size: (760.0, 500.0), min: (760.0, 500.0), saved: None } }

    /// What Apply would do, or what is wrong with the size.
    fn params(&self) -> Result<EditParams, Text> {
        let read = |s: &str, range: RangeInclusive<u32>| s.trim().parse().ok().filter(|v| range.contains(v));
        if self.by_side { read(&self.side, SIDE).map(|v| EditParams { max_side: v, ..self.params }).ok_or(("Use 16 to 30000", "Nhập từ 16 đến 30000")) }
        else { read(&self.percent, PERCENT).map(|v| EditParams { scale_pct: v as u16, ..self.params }).ok_or(("Use 1 to 400", "Nhập từ 1 đến 400")) }
    }

    fn poll(&mut self, app: &App, scale: f32) {
        if !std::mem::replace(&mut self.started, true) {
            // As wide as high, because it may be turned.
            let side = ((PICTURE - 24.0) * scale) as u32;
            self.reading = Watch::picture(app, self.files.items[0].path.clone(), (side.min(crate::ipc::MAX_AREA.0), side.min(crate::ipc::MAX_AREA.1)));
        }
        let Some(w) = &mut self.reading else { return };
        match w.answer() {
            Some(FromWorker::Picture(p)) => self.original = Some(p),
            Some(FromWorker::Failed { reason, detail, .. }) => self.error = Some(reason.text(&detail)),
            _ => match w.ended { Some(Err(why)) => self.error = Some(why.key().into()), _ => return },
        }
        // It would keep the decoded photo for more.
        self.reading = None;
    }

    /// Follows rotation, mirroring and colour.
    fn turn(&mut self) {
        let Some(o) = &self.original else { return };
        if self.shown.as_ref().is_none_or(|s| s.0 != self.params) { self.shown = Some((self.params, o.pixels.edited(&self.params))); }
    }

    fn left(&self, ui: &mut Ui) {
        let (l, t, n) = (ui.lang, ui.theme, self.files.items.len());
        let head = ui.row(20.0);
        let title = if n == 1 { name(&self.files.items[0].path) } else { format!("{n} {}", l.tr("images, first one shown", "ảnh, đang xem ảnh đầu")) };
        label(ui, head, &title, Style::Strong, Align::Left, Overflow::Middle, t.text);
        ui.space(8.0);
        let card = Rect { h: PICTURE, ..ui.area };
        ui.card(ID.at(1), &mut |ui| {
            let r = ui.row(PICTURE - 2.0);
            if let Some((params, pixels)) = &self.shown {
                compare(ui, ID.at(2), card.inset(12.0, 12.0), (pixels, ""), None, 1.0);
                return ui.tag((params.rotate, params.flip_h, params.flip_v, params.gray));
            }
            let text = match &self.error {
                None => l.tr("Loading preview…", "Đang tải bản xem trước…").to_string(),
                Some(e) => format!("{}\n{}", l.tr("No preview for this file", "Không xem trước được tệp này"), reason(e, l)),
            };
            let h = ui.text.measure(&text, Style::Body, r.w - 48.0).1;
            label(ui, r.inset(24.0, (r.h - h) / 2.0), &text, Style::Body, Align::Center, Overflow::Wrap, t.text2);
        });
        ui.space(8.0);
        let line = ui.row(20.0);
        if let (Some(o), Ok(p)) = (&self.original, self.params()) {
            let ((w, h), (to_w, to_h)) = (o.size, size(o.size.0, o.size.1, &p));
            label(ui, line, &format!("{w} × {h} → {to_w} × {to_h} px"), Style::Body, Align::Left, Overflow::End, t.text2);
        }
    }

    fn options(&mut self, ui: &mut Ui) {
        let (l, t) = (ui.lang, ui.theme);
        let row = |ui: &mut Ui, title: &str| { let r = ui.row(20.0); label(ui, r, title, Style::Body, Align::Left, Overflow::End, t.text); ui.space(4.0); ui.row(32.0) };
        let title = l.tr("Size", "Kích thước");
        let r = row(ui, title);
        if let Some(i) = segmented(ui, ID.at(10), r, title, &[l.tr("Percent", "Phần trăm"), l.tr("Longest side", "Cạnh dài nhất")], self.by_side as usize) { self.by_side = i == 1; }
        ui.space(8.0);
        let r = ui.row(32.0);
        let error = self.params().err();
        let (value, unit) = if self.by_side { (&mut self.side, "px") } else { (&mut self.percent, "%") };
        if let Some(v) = field(ui, ID.at(11).at(self.by_side as usize), r.at_left(104.0, 32.0), &Field { name: title, value, unit, invalid: error.is_some(), ..Field::default() }) { *value = v; }
        let (text, color) = match error { Some(e) => (l.pick(e), t.danger), None if self.by_side => (l.tr("Never enlarges", "Không phóng to"), t.text2), None => ("", t.text2) };
        if !text.is_empty() { label(ui, r.cut_left(112.0).at_left(r.w - 112.0, 16.0), text, Style::Caption, Align::Left, Overflow::End, color); }
        ui.space(12.0);

        let title = l.tr("Rotate", "Xoay");
        let r = row(ui, title);
        if let Some(i) = segmented(ui, ID.at(12), r, title, &["0°", "90°", "180°", "270°"], self.params.rotate as usize / 90) { self.params.rotate = i as u16 * 90; }
        ui.space(12.0);
        let r = ui.row(32.0);
        let p = &mut self.params;
        let mut x = r;
        for (i, text, on) in [(0, l.tr("Flip horizontally", "Lật ngang"), &mut p.flip_h), (1, l.tr("Flip vertically", "Lật dọc"), &mut p.flip_v), (2, l.tr("Grayscale", "Ảnh xám"), &mut p.gray)] {
            if i == 2 { x = ui.row(32.0); }
            let w = 28.0 + ui.text.measure(text, Style::Body, f32::INFINITY).0.ceil();
            if check_box(ui, ID.at(13 + i), x.at_left(w, 32.0), text, text, *on) { *on = !*on; }
            x = x.cut_left(w + 20.0);
        }
        ui.space(12.0);

        let title = l.tr("Format", "Định dạng");
        let r = row(ui, title);
        let formats: Vec<&str> = std::iter::once(l.tr("Keep format", "Giữ định dạng")).chain(OutputFormat::ALL.iter().map(|f| f.label())).collect();
        let chosen = OutputFormat::ALL.iter().position(|f| *f == p.format).map_or(0, |i| i + 1);
        if let Some(i) = drop_down(ui, ID.at(16), r, title, &formats, chosen) { p.format = if i == 0 { OutputFormat::Same } else { OutputFormat::ALL[i - 1] }; }
        // "Keep format" may meet both kinds of files.
        let lossy = p.format.lossy() || p.format == OutputFormat::Same;
        ui.enabled(lossy, &mut |ui| if let Some(q) = slide(ui, ID.at(17), l.tr("Quality", "Chất lượng"), "", Range { min: 1.0, max: 100.0, step: 1.0 }, p.quality as u32, &mut self.quality) { p.quality = q as u8; });
    }
}

impl View for Editor {
    fn title(&self, l: Lang) -> String { l.tr("Edit image", "Chỉnh sửa ảnh").into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        if ui.canvas().is_none() { self.poll(app, ui.scale); }
        let (l, t, all) = (ui.lang, ui.theme, ui.area);
        let body = all.inset(PAD, 0.0).cut_top(4.0);
        ui.within(body.at_right(OPTIONS, body.h), &mut |ui| self.options(ui));
        self.turn();
        ui.within(body.cut_right(OPTIONS + 16.0), &mut |ui| self.left(ui));

        let foot = Rect { y: all.bottom() - FOOT, h: FOOT, ..all };
        ui.divider(foot);
        let n = self.files.items.len();
        let (cancel, apply) = (l.tr("Cancel", "Hủy"), if n == 1 { l.tr("Apply", "Áp dụng").into() } else { format!("{} {n} {}", l.tr("Apply to", "Áp dụng cho"), l.tr("images", "ảnh")) });
        let widths = [button_width(ui, &apply, None), button_width(ui, cancel, None)];
        let right = foot.inset(PAD, 0.0);
        let caption = right.cut_right(widths[0] + widths[1] + 24.0);
        let (en, vi) = registry::suffix(Op::Edit(EditParams::NONE));
        let suffix = if l == Lang::En || app.store.settings().flag("english_suffix") { en } else { vi };
        let text = match l { Lang::En => format!("Saves a new file named “-{suffix}” next to the original."), Lang::Vi => format!("Lưu tệp mới có đuôi “-{suffix}” cạnh ảnh gốc.") };
        label(ui, caption.at_left(caption.w, 16.0), &text, Style::Caption, Align::Left, Overflow::End, t.text2);
        let ready = self.params().ok().filter(|p| !p.is_noop());
        ui.enabled(ready.is_some(), &mut |ui| if button(ui, ID.at(20), right.cut_right(widths[1] + 8.0).at_right(widths[0], 32.0), &apply, None, Look::Accent) && let Some(p) = ready {
            app.later(Command::Do(Act::Start(Op::Edit(p), self.files.clone())));
            ui.close();
        });
        if button(ui, ID.at(21), right.at_right(widths[1], 32.0), cancel, None, Look::Normal) || ui.take_key(Key::Escape) { ui.close(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::context::{FileKind, Item};

    #[test]
    fn a_size_that_cannot_be_is_refused_with_a_reason() {
        let mut e = Editor::new(FileContext { items: vec![Item { path: "a.png".into(), name: "a.png".into(), kind: FileKind::Image }] });
        assert!(e.params().unwrap().is_noop());
        for bad in ["0", "401", "", "x", "-5", "50.5"] { e.percent = bad.into(); assert_eq!(e.params().unwrap_err().1, "Nhập từ 1 đến 400", "{bad}"); }
        e.percent = " 50 ".into();
        assert_eq!(e.params(), Ok(EditParams { scale_pct: 50, ..EditParams::NONE }));
        e.by_side = true;
        assert_eq!(e.params(), Ok(EditParams { max_side: 1920, ..EditParams::NONE }), "the percents no longer count");
        for bad in ["15", "30001"] { e.side = bad.into(); assert_eq!(e.params().unwrap_err().0, "Use 16 to 30000"); }
        e.side = "30000".into();
        e.params.rotate = 90;
        assert!(e.params().unwrap().validate().is_ok());
    }
}
