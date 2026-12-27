//! How to use Gdra in four steps, with the keys the user has set. Shown once by itself, then only when asked for.
use super::{canvas::Rect, core::{Id, Key, Ui}, dialog::{self, Choice, frame}, i18n::Lang, text::{Align, Overflow, Style}, widgets::*, window::{Spec, View}};
use crate::{app::App, domain::settings::Window, win::keys::{self, Shortcut}};

pub const WIDTH: f32 = 520.0;
const ID: Id = Id::new("guide");
const KEYS: f32 = 132.0;
const UNDO: &str = "\u{E7A7}";

pub struct Guide;

impl Guide {
    pub fn spec() -> Spec { Spec { size: (WIDTH, 480.0), min: (WIDTH, 0.0), ..dialog::spec("guide") } }
}

impl View for Guide {
    fn title(&self, _: Lang) -> String { "Gdra".into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let l = ui.lang;
        let s = app.store.settings();
        let key = keys::name(s.int("trigger"));
        let shortcut = keys::parse(s.get("hotkeys"))[Shortcut::Wheel as usize].caps();
        let on = app.module_on("menu");
        let steps = [
            (vec![key.clone()], format!("{} {key}", l.tr("Drag a file, then tap", "Kéo một tệp rồi bấm")), l.tr("The wheel opens at the pointer. Drop the file on an action.", "Vòng thao tác mở tại con trỏ. Thả tệp vào thao tác bạn cần.")),
            (vec![key.clone()], match l { Lang::En => format!("Tap {key} again for more"), Lang::Vi => format!("Bấm {key} lần nữa để xem thêm") }, l.tr("Convert, Tools, Actions. Hold over a group to open it.", "Chuyển đổi, Công cụ, Thao tác tệp. Giữ chuột trên một nhóm để mở.")),
            (shortcut, l.tr("Or select files and press the shortcut", "Hoặc chọn tệp rồi nhấn phím tắt").into(), l.tr("Then click an action.", "Sau đó bấm vào thao tác.")),
            (Vec::new(), l.tr("Changed your mind? Undo", "Đổi ý? Hoàn tác").into(), l.tr("Every result has an Undo button for 10 seconds.", "Mỗi kết quả có nút Hoàn tác trong 10 giây.")),
        ];
        let mut turned = false;
        let used = frame(ui, l.tr("Gdra works inside Explorer", "Gdra làm việc ngay trong Explorer"), l.tr("It waits in the tray. Your originals never change.", "Gdra chờ sẵn ở khay hệ thống. Tệp gốc không bao giờ bị sửa."),
            &[Choice { text: l.tr("Got it", "Đã hiểu"), main: true, on: true }], &mut |ui| {
            for (i, (keys, title, text)) in steps.iter().enumerate() { step(ui, i, keys, title, text); }
            ui.space(20.0);
            let row = Row { name: l.tr("Add Gdra to the right-click menu", "Thêm Gdra vào menu chuột phải"), help: l.tr("You can change this later under Explorer menu.", "Có thể đổi sau trong mục Menu Explorer."), flush: true, ..Row::default() };
            ui.card(ID.at(0), &mut |ui| setting_row(ui, ID.at(1), &row, 100.0, &mut |ui, r| turned = labelled_switch(ui, ID.at(2), r, row.name, on)));
        });
        if turned { app.set_module("menu", !on); }
        if used.is_some() || ui.take_key(Key::Escape) { ui.close(); }
    }

    fn closed(&mut self, app: &mut App, _: Window) { app.set_flag("onboarded", true); }
}

/// Without keys the step has the sign of Undo, or says that the shortcut is off.
fn step(ui: &mut Ui, i: usize, keys: &[String], title: &str, text: &str) {
    let t = ui.theme;
    ui.space(16.0);
    let w = ui.area.w - KEYS - 16.0;
    let (above, below) = (ui.text.measure(title, Style::Strong, w).1, ui.text.measure(text, Style::Body, w).1);
    let r = ui.row(above + below);
    let left = Rect { w: KEYS, h: 24.0, y: r.y + 2.0, ..r };
    let caps: Vec<&str> = keys.iter().map(String::as_str).collect();
    if i == 3 { ui.draw_text(UNDO, Style::IconL, left.at_left(20.0, 20.0), Align::Center, Overflow::End, t.text); }
    else if caps.is_empty() { label(ui, left, ui.lang.tr("Off", "Tắt"), Style::Body, Align::Left, Overflow::End, t.text2); }
    else { key_caps(ui, left, &caps); }
    let right = r.cut_left(KEYS + 16.0);
    label(ui, Rect { h: above, ..right }, title, Style::Strong, Align::Left, Overflow::Wrap, t.text);
    label(ui, Rect { y: r.y + above, h: below, ..right }, text, Style::Body, Align::Left, Overflow::Wrap, t.text2);
}
