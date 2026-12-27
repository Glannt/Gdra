//! Every control in every state on one page, for `--shot gallery`. Its upper half has the layout of "Controls, every
//! state" in the mockup, so that the two pictures can be laid over each other.
use crate::domain::pixels::Pixels;
use super::{canvas::Rect, core::{Id, Ui, UiState}, i18n::Lang, text::{Align, Overflow, Style}, widgets::*, window::{Kind, Spec, View}};
use crate::app::App;

pub const SIZE: (f32, f32) = (838.0, 1392.0);

const ID: Id = Id::new("gallery");
/// All widgets of a column have the id of the column, so one `UiState` can show them all hovered, pressed or focused.
const COLUMN: [Id; 5] = [ID.at(0), ID.at(1), ID.at(2), ID.at(3), ID.at(4)];
const STATES: [&str; 5] = ["rest", "hover", "pressed", "focus", "disabled"];
const FOCUS: usize = 3;
const DISABLED: usize = 4;

const AUDIO: char = '\u{E8D6}';
const PALETTE: char = '\u{E790}';
const KEYBOARD: char = '\u{E765}';
const CLOCK: char = '\u{E916}';
const PICTURE: char = '\u{EB9F}';
const INFO: char = '\u{E946}';
const ADD: char = '\u{E710}';

pub struct Gallery { before: Pixels, after: Pixels, typed: String }

/// As a window, for what only a real one shows: the text box on Mica.
pub fn spec(app: &App) -> Spec { Spec { key: "gallery", kind: Kind::Main, size: (870.0, 700.0), min: (300.0, 200.0), saved: app.store.settings().window() } }
impl View for Gallery {
    fn title(&self, _: Lang) -> String { "Gdra gallery".into() }
    fn ui(&mut self, ui: &mut Ui, _: &mut App) {
        let r = ui.row(48.0);
        let field = Field { name: "Live", value: &self.typed, unit: "px", ..Field::default() };
        if let Some(s) = super::widgets::field(ui, ID.at(90), r.at_left(240.0, 32.0), &field) { self.typed = s; }
        Gallery::ui(self, ui);
    }
}

impl Default for Gallery {
    fn default() -> Self { Self { before: hills(1), after: hills(24), typed: "1920, Việt Ấ".into() } }
}

impl Gallery {
    pub fn pose(state: &mut UiState) { state.pose(COLUMN[1], COLUMN[2], COLUMN[FOCUS]); }

    pub fn ui(&self, ui: &mut Ui) {
        ui.within(Rect::new(24.0, 16.0, 790.0, SIZE.1), &mut |ui| {
            controls(ui);
            ui.space(12.0);
            self.rows(ui);
        });
    }

    fn rows(&self, ui: &mut Ui) {
        let (l, t) = (ui.lang, ui.theme);
        info_bar(ui, ID.at(20), l.tr("The settings file was damaged, so Gdra started with default settings. A copy of the old file was kept.", "Tệp cài đặt bị hỏng nên Gdra dùng cài đặt mặc định. Bản cũ vẫn được giữ lại."), l.tr("Open folder", "Mở thư mục"), false);
        let line = heading(ui, l.tr("Opening", "Cách mở"), true);
        let reset = l.tr("Reset", "Đặt lại");
        let w = button_width(ui, reset, None);
        ui.enabled(false, &mut |ui| { button(ui, ID.at(21), line.at_right(w, 32.0), reset, None, Look::Normal); });
        ui.card(ID.at(22), &mut |ui| {
            let caps = ["Ctrl", "Alt", "Space"];
            let row = Row { icon: Some(KEYBOARD), name: l.tr("For selected files", "Cho tệp đang chọn"), help: l.tr("Nothing selected: uses the files you copied.", "Chưa chọn gì thì dùng tệp vừa sao chép."), ..Row::default() };
            let w = key_caps_width(ui, &caps);
            setting_row(ui, ID.at(23), &row, w + 8.0 + 32.0, &mut |ui, r| {
                key_caps(ui, r, &caps);
                icon_button(ui, ID.at(24), r.at_right(32.0, 32.0), icon::EDIT, l.tr("Edit shortcut", "Sửa phím tắt"));
            });
            let name = l.tr("Delay before a group opens", "Thời gian chờ mở nhóm");
            let row = Row { icon: Some(CLOCK), name, help: l.tr("How long you hold over a group while dragging.", "Giữ trên nhóm bao lâu thì nhóm mở."), ..Row::default() };
            setting_row(ui, ID.at(25), &row, 160.0 + 8.0 + 60.0, &mut |ui, r| {
                let shown = format!("{}{}", l.number(1.0, 1), l.tr(" s", " giây"));
                label(ui, r.cut_right(168.0), &shown, Style::Strong, Align::Right, Overflow::End, t.text);
                slider(ui, ID.at(26), r.at_right(160.0, 32.0), name, &shown, Range { min: 0.2, max: 2.0, step: 0.05 }, 1.0);
            });
            let name = l.tr("Seasonal look", "Theo mùa");
            let row = Row { icon: Some(PALETTE), name, help: l.tr("Auto follows the calendar of your region.", "Tự động theo lịch của vùng bạn."), ..Row::default() };
            setting_row(ui, ID.at(27), &row, 160.0, &mut |ui, r| { choice(ui, ID.at(28), r, name, l.tr("Auto", "Tự động")); });
            let name = l.tr("Start in the tray", "Mở ẩn ở khay hệ thống");
            let help = l.tr("Download failed: no connection. Check the network and try again.", "Tải về thất bại: không có kết nối. Kiểm tra mạng rồi thử lại.");
            setting_row(ui, ID.at(29), &Row { name, help, danger: true, ..Row::default() }, 100.0, &mut |ui, r| { labelled_switch(ui, ID.at(30), r, name, true); });
        });
        ui.space(16.0);
        ui.columns(&[0.0, 336.0], 16.0, &mut |ui, i| if i == 0 { self.queue(ui) } else { options(ui) });
    }

    fn queue(&self, ui: &mut Ui) {
        let l = ui.lang;
        let r = ui.row(170.0);
        compare(ui, ID.at(40), r, (&self.before, &format!("{}, {} MB", l.tr("Original", "Bản gốc"), l.number(4.1, 1))), Some((&self.after, l.tr("Result, 612 KB", "Kết quả, 612 KB"))), 0.5);
        ui.space(8.0);
        ui.card(ID.at(41), &mut |ui| {
            let r = ui.row(206.0);
            let names = ["DSC_0417.png", "ảnh bìa mùa hè – bản cuối cùng gửi in cho nhà xuất bản, tháng tám.jpg", r"D:\Ảnh\Đà Lạt 2026\Ngày thứ hai\Buổi sáng\DSC_0417.png"];
            virtual_list(ui, ID.at(42), r, l.tr("Images", "Ảnh"), &List { count: 12, height: 48.0, selected: Some(0) }, &mut |ui, i, r, lit| queue_row(ui, names[i % 3], i, r, lit));
        });
    }
}

fn queue_row(ui: &mut Ui, name: &str, i: usize, r: Rect, lit: bool) {
    let (l, t) = (ui.lang, ui.theme);
    let inner = r.inset(16.0, 0.0);
    label(ui, inner.at_left(16.0, 16.0), &PICTURE.to_string(), Style::Icon, Align::Left, Overflow::End, t.text);
    let mut rest = inner.cut_left(28.0);
    if lit {
        icon_button(ui, ID.at(100 + i), rest.at_right(32.0, 32.0), icon::CLOSE, l.tr("Remove", "Bỏ khỏi danh sách"));
        icon_button(ui, ID.at(200 + i), rest.cut_right(44.0).at_right(32.0, 32.0), INFO, l.tr("File info", "Thông tin tệp"));
        rest = rest.cut_right(44.0 + 44.0);
    }
    let state = l.tr("Waiting", "Đang chờ");
    let w = ui.text.measure(state, Style::Body, f32::INFINITY).0;
    label(ui, rest.at_right(w, 20.0), state, Style::Body, Align::Right, Overflow::End, t.text);
    let text = rest.cut_right(w + 12.0);
    let overflow = if name.contains('\\') { Overflow::Middle } else { Overflow::End };
    label(ui, Rect { y: r.y + 6.0, h: 20.0, ..text }, name, Style::Body, Align::Left, overflow, t.text);
    label(ui, Rect { y: r.y + 26.0, h: 16.0, ..text }, &format!("PNG, {} MB", l.number(4.1, 1)), Style::Caption, Align::Left, Overflow::End, t.text2);
}

fn options(ui: &mut Ui) {
    let (l, t) = (ui.lang, ui.theme);
    ui.card(ID.at(50), &mut |ui| {
        let area = ui.area.inset(16.0, 0.0);
        ui.space(8.0);
        let used = ui.within(Rect { y: ui.area.y, ..area }, &mut |ui| {
            for (i, (name, value)) in [(l.tr("Format", "Định dạng"), "WebP"), (l.tr("Preset", "Mẫu"), l.tr("Custom", "Tùy chỉnh"))].into_iter().enumerate() {
                let r = ui.row(40.0);
                label(ui, r.cut_right(176.0), name, Style::Body, Align::Left, Overflow::End, t.text);
                choice(ui, ID.at(51 + i), r.at_right(168.0, 32.0), name, value);
            }
            ui.space(4.0);
            let r = ui.row(32.0);
            segmented(ui, ID.at(55), r, l.tr("Compression", "Kiểu nén"), &[l.tr("Balanced", "Cân bằng"), l.tr("Smallest", "Nhỏ nhất"), l.tr("Target size", "Theo cỡ tệp")], 2);
            ui.space(8.0);
            for (i, (name, on)) in [(l.tr("Flip horizontally", "Lật ngang"), true), (l.tr("Grayscale", "Ảnh xám"), false)].into_iter().enumerate() {
                let r = ui.row(32.0);
                check_box(ui, ID.at(60 + i), r.at_left(200.0, 32.0), name, name, on);
            }
            let r = ui.row(40.0);
            field(ui, ID.at(63), r.at_left(104.0, 32.0), &Field { name: l.tr("Percent", "Phần trăm"), value: "0", unit: "%", invalid: true, ..Field::default() });
            label(ui, r.cut_left(112.0), l.tr("Use 1 to 400", "Nhập từ 1 đến 400"), Style::Caption, Align::Left, Overflow::End, t.danger);
            ui.space(4.0);
            paragraph(ui, l.tr("The old file goes to the Recycle Bin. Off: the new one is named (2).", "Tệp cũ vào Thùng rác. Tắt: tệp mới có thêm (2)."), Style::Caption, t.text2);
            ui.space(8.0);
            let r = ui.row(32.0);
            let add = l.tr("Add images", "Thêm ảnh");
            let w = button_width(ui, add, Some(ADD));
            button(ui, ID.at(64), r.at_left(w, 32.0), add, Some(ADD), Look::Normal);
            button(ui, ID.at(65), r.cut_left(w + 8.0).at_left(w, 32.0), add, Some(ADD), Look::Accent);
        });
        ui.space(used + 8.0);
        expander(ui, ID.at(66), l.tr("Advanced", "Nâng cao"), false);
    });
}

fn controls(ui: &mut Ui) {
    let (l, t) = (ui.lang, ui.theme);
    let head = ui.row(16.0);
    for (i, s) in STATES.iter().enumerate() { label(ui, cell(head, i), s, Style::Caption, Align::Left, Overflow::End, t.text2); }
    let (show, download, audio) = (l.tr("Show", "Hiện tệp"), l.tr("Download", "Tải về"), l.tr("Audio", "Âm thanh"));
    line(ui, "Button", &mut |ui, i, r| { let w = button_width(ui, show, None); button(ui, COLUMN[i], r.at_left(w, 32.0), show, None, Look::Normal); });
    line(ui, "Accent button", &mut |ui, i, r| { let w = button_width(ui, download, None); button(ui, COLUMN[i], r.at_left(w, 32.0), download, None, Look::Accent); });
    line(ui, "Icon button", &mut |ui, i, r| { icon_button(ui, COLUMN[i], r.at_left(32.0, 32.0), icon::EDIT, "Edit"); });
    line(ui, "Switch on", &mut |ui, i, r| { switch(ui, COLUMN[i], r.at_left(SWITCH, 20.0), "Switch", true); });
    line(ui, "Switch off", &mut |ui, i, r| { switch(ui, COLUMN[i], r.at_left(SWITCH, 20.0), "Switch", false); });
    line(ui, "Check box", &mut |ui, i, r| {
        check_box(ui, COLUMN[i], r.at_left(20.0, 32.0), "Check box", "", true);
        check_box(ui, COLUMN[i], r.cut_left(32.0).at_left(20.0, 32.0), "Check box", "", false);
    });
    line(ui, "Slider", &mut |ui, i, r| { slider(ui, COLUMN[i], r.at_left(108.0, 32.0), "Slider", "60", Range { min: 0.0, max: 100.0, step: 1.0 }, 60.0); });
    line(ui, "Choice", &mut |ui, i, r| { choice(ui, COLUMN[i], r.at_left(108.0, 32.0), "Choice", "WebP"); });
    line(ui, "Field (focus = editing)", &mut |ui, i, r| { field(ui, COLUMN[i], r.at_left(108.0, 32.0), &Field { name: "Field", value: "1920", unit: "px", ..Field::default() }); });
    line(ui, "Nav item", &mut |ui, i, r| { nav_item(ui, COLUMN[i], r.at_left(116.0, 36.0), &Nav { icon: AUDIO, name: audio, selected: false, off: i == DISABLED }); });
    let r = ui.row(44.0);
    row_name(ui, r, "Segmented");
    segmented(ui, ID.at(10), cell(r, 0).at_left(304.0, 32.0), "Segmented", &[l.tr("Balanced", "Cân bằng"), l.tr("Smallest", "Nhỏ nhất"), l.tr("Target size", "Theo cỡ tệp")], 0);
    let r = ui.row(44.0);
    row_name(ui, r, "Key caps");
    key_caps(ui, cell(r, 0).at_left(300.0, 24.0), &["Win", "Ctrl", "Shift", "F12"]);
    let r = ui.row(44.0);
    row_name(ui, r, "Progress");
    progress(ui, cell(r, 0).at_left(304.0, 4.0), "Progress", 0.4);
}

fn row_name(ui: &mut Ui, r: Rect, name: &str) { label(ui, r.at_left(150.0, 20.0), name, Style::Body, Align::Left, Overflow::End, ui.theme.text); }
fn cell(row: Rect, i: usize) -> Rect { Rect { x: row.x + 150.0 + i as f32 * 128.0, w: 128.0, ..row } }

fn line(ui: &mut Ui, name: &str, f: &mut dyn FnMut(&mut Ui, usize, Rect)) {
    let r = ui.row(44.0);
    row_name(ui, r, name);
    // A nav item is not disabled: its module is off.
    for i in 0..STATES.len() { ui.enabled(i != DISABLED || name == "Nav item", &mut |ui| f(ui, i, cell(r, i))); }
}

/// A made-up picture; `coarse` rounds its colours like strong compression does.
pub(super) fn hills(coarse: u8) -> Pixels {
    let (w, h) = (640_u32, 400_u32);
    let data = (0..h).flat_map(|y| (0..w).flat_map(move |x| {
        let (x, y) = (x as f32 / w as f32, y as f32 / h as f32);
        let hill = 0.55 + 0.12 * (x * 9.0).sin();
        let [b, g, r] = if y < hill { [230.0 - 60.0 * y, 190.0 - 40.0 * y, 120.0 + 90.0 * y] } else { [100.0 - 60.0 * (y - hill), 110.0 - 90.0 * (y - hill), 60.0] };
        let round = |v: f32| v as u8 / coarse * coarse;
        [round(b), round(g), round(r), 255]
    })).collect();
    Pixels::new(w, h, data).expect("the size fits")
}
