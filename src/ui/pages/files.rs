//! Files and clipboard.
use super::{flag_row, shortcut_row};
use crate::{app::App, ui::{core::{Id, Ui}, widgets::*}, win::keys::Shortcut};

pub const ICON: char = '\u{E77F}';
const ID: Id = Id::new("files");

pub fn ui(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    heading(ui, "Clipboard", false);
    ui.card(ID.at(0), &mut |ui| {
        let row = Row { icon: Some(ICON), name: l.tr("Save clipboard as a file", "Lưu clipboard thành tệp"),
            help: l.tr("Saves the copied image or text in the Explorer folder in front.", "Lưu ảnh hoặc chữ đã sao chép vào thư mục Explorer đang mở."), ..Row::default() };
        shortcut_row(ui, ID.at(1), &row, app, Shortcut::Clipboard);
    });
    heading(ui, l.tr("Names of new files", "Tên tệp mới"), false);
    ui.card(ID.at(2), &mut |ui| {
        let on = app.store.settings().flag("english_suffix");
        let row = Row { icon: Some('\u{E8AC}'), name: l.tr("English name endings", "Đuôi tên bằng tiếng Anh"),
            help: l.tr("photo-rotated.png in every language. If a name is taken, Gdra adds (2).", "Luôn là photo-rotated.png thay vì photo-xoay.png. Trùng tên thì thêm (2)."), ..Row::default() };
        if flag_row(ui, ID.at(3), &row, on) { app.set_flag("english_suffix", !on); }
    });
    heading(ui, l.tr("Includes", "Bao gồm"), false);
    ui.card(ID.at(4), &mut |ui| {
        let row = Row { icon: Some('\u{E7C9}'), name: l.tr("On the wheel", "Trên vòng thao tác"),
            help: l.tr("Show in folder, copy path or name, open a terminal, copy to, move to, ZIP, extract, file info.",
                "Hiện trong thư mục, sao chép đường dẫn hoặc tên, mở terminal, sao chép tới, di chuyển tới, nén ZIP, giải nén, thông tin tệp."), ..Row::default() };
        setting_row(ui, ID.at(5), &row, 0.0, &mut |_, _| {});
    });
}
