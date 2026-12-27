//! Explorer menu: where it is and what is in it. The resident writes it when the switch of the page is turned.
use super::{audio, images, wheel};
use crate::{app::App, ui::{core::{Id, Ui}, notice::INFO, widgets::*}, win::system};

pub const ICON: char = '\u{E8FD}';
const ZIP: char = '\u{E7B8}';
const ID: Id = Id::new("menu");
/// The first build of Windows 11, which hides the entries of other programs one level deeper.
const WINDOWS_11: u32 = 22_000;

pub fn ui(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let (windows, how) = if system::build() >= WINDOWS_11 {
        ("Windows 11", l.tr("Right-click, then “Show more options”, or press Shift+F10.", "Bấm chuột phải, chọn “Show more options”, hoặc nhấn Shift+F10."))
    } else { ("Windows 10", l.tr("Right-click a file.", "Bấm chuột phải vào tệp.")) };
    heading(ui, l.tr("Where to find it", "Tìm ở đâu"), false);
    ui.card(ID.at(0), &mut |ui| for (i, icon, name, help) in [
        (1, ICON, windows, how),
        (2, INFO, l.tr("Up to 100 files at once", "Tối đa 100 tệp mỗi lần"), l.tr("With more files selected, Windows hides the menu. Use the wheel shortcut instead.", "Chọn nhiều hơn thì Windows ẩn menu. Khi đó hãy dùng phím tắt mở vòng thao tác.")),
    ] { setting_row(ui, ID.at(i), &Row { icon: Some(icon), name, help, ..Row::default() }, 0.0, &mut |_, _| {}); });

    heading(ui, l.tr("What it shows", "Có những mục nào"), false);
    // What a module adds is grey while that module is off.
    ui.card(ID.at(10), &mut |ui| for (i, module, icon, name, help) in [
        (11, "images", images::ICON, l.tr("Images", "Ảnh"), l.tr("Convert to PNG, JPG, WebP or AVIF; compress; edit", "Chuyển sang PNG, JPG, WebP, AVIF; nén; chỉnh sửa")),
        (12, "audio", audio::ICON, l.tr("Audio", "Âm thanh"), l.tr("Convert to MP3 or WAV", "Chuyển sang MP3 hoặc WAV")),
        (13, "files", ZIP, "ZIP", l.tr("Extract here", "Giải nén tại đây")),
        (14, "files", images::FOLDER, l.tr("Other files and folders", "Tệp khác và thư mục"), l.tr("Compress to ZIP", "Nén thành ZIP")),
        (15, "wheel", wheel::ICON, l.tr("Always", "Luôn có"), l.tr("All actions… opens the wheel for the selected files", "Tất cả thao tác… mở vòng thao tác cho các tệp đang chọn")),
    ] { let on = app.module_on(module); ui.enabled(on, &mut |ui| setting_row(ui, ID.at(i), &Row { icon: Some(icon), name, help, ..Row::default() }, 0.0, &mut |_, _| {})); });
}
