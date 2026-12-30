//! Image scan: when images are scanned and by what, the result for the list, and the quarantine.
use super::flag_row;
use crate::{app::{App, Choose, Command, scan::Trouble}, ipc::Verdict, security::{EVIDENCE, NAMED, NO_EVIDENCE, UNREAD, quarantine::Entry}, ui::{canvas::Rect, core::{Id, Ui}, i18n::Lang, notice::{name, part, reason, tep}, widgets::*}};

pub use super::images::SHIELD as ICON;
const DEEP: char = '\u{E721}';
const SCANNERS: char = '\u{EBE8}';
const BIN: char = '\u{E74D}';
const ID: Id = Id::new("scan");

/// "Scanning 3 of 12"
pub fn progress_text((done, all): (usize, usize), l: Lang) -> String { format!("{} {}", l.tr("Scanning", "Đang quét"), part(done, all, l)) }

/// "12 images: 10 clean, 1 suspicious, 1 not scanned."
fn summary(all: &[Option<Verdict>], l: Lang) -> String {
    let count = |v: &[Option<Verdict>]| all.iter().filter(|s| v.contains(s)).count();
    let parts = [(count(&[Some(Verdict::Clean)]), l.tr("clean", "sạch")), (count(&[Some(Verdict::Suspicious)]), l.tr("suspicious", "đáng ngờ")), (count(&[Some(Verdict::Dangerous)]), l.tr("dangerous", "nguy hiểm")),
        (count(&[None, Some(Verdict::NotScanned)]), l.tr("not scanned", "chưa quét"))];
    let parts: Vec<String> = parts.iter().filter(|p| p.0 > 0).map(|p| format!("{} {}", p.0, p.1)).collect();
    format!("{} {}: {}.", all.len(), l.tr(if all.len() == 1 { "image" } else { "images" }, "ảnh"), parts.join(", "))
}

pub fn ui(ui: &mut Ui, app: &mut App) {
    if ui.canvas().is_none() { app.scan.show(); }
    let l = ui.lang;
    heading(ui, l.tr("Scan", "Quét"), false);
    ui.card(ID.at(0), &mut |ui| {
        let row = Row { icon: Some(ICON), name: l.tr("Scan images when added", "Quét ảnh khi thêm vào"),
            help: l.tr("Checks the real file type, metadata, attached data and your blocklist.", "Kiểm tra loại tệp thật, metadata, dữ liệu gắn kèm và danh sách chặn."), ..Row::default() };
        setting(ui, app, ID.at(1), &row, "auto_scan");
        let row = Row { icon: Some(DEEP), name: l.tr("Deep scan", "Quét sâu"), help: l.tr("Also decodes every image in isolation. Slower.", "Giải mã thử từng ảnh trong vùng cách ly. Chậm hơn."), ..Row::default() };
        setting(ui, app, ID.at(2), &row, "deep_scan");
        list(ui, app);
    });
    heading(ui, l.tr("Extra scanners", "Trình quét bổ sung"), false);
    ui.card(ID.at(10), &mut |ui| {
        let missing = l.tr("Not found on this PC.", "Không tìm thấy trên máy này.");
        for (i, name, help, key) in [(0, "Windows Defender", l.tr("One more check per image. Slower.", "Kiểm tra thêm từng ảnh. Chậm hơn."), "defender"), (1, "ClamAV", l.tr("One more check per image.", "Kiểm tra thêm từng ảnh."), "clamav")] {
            let there = app.scan.tools.map(|t| t[i]);
            let row = Row { icon: Some(SCANNERS), name, help: if there == Some(false) { missing } else { help }, ..Row::default() };
            ui.enabled(there == Some(true), &mut |ui| setting(ui, app, ID.at(11 + i), &row, key));
        }
    });
    quarantine(ui, app);
}

/// A switch for the setting `key`.
fn setting(ui: &mut Ui, app: &mut App, id: Id, row: &Row, key: &str) {
    let on = app.store.settings().flag(key);
    if flag_row(ui, id, row, on) { app.set_flag(key, !on); }
}

/// The images of the list, and what can be done with them.
fn list(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let scanning = app.scanning();
    let verdicts: Vec<_> = app.images.rows.iter().map(|r| r.scan).collect();
    let help = match scanning { Some(s) => progress_text(s, l), None if verdicts.is_empty() => l.tr("No images in the list.", "Chưa có ảnh trong danh sách.").into(), None => summary(&verdicts, l) };
    let row = Row { icon: Some(super::images::ICON), name: l.tr("Images list", "Danh sách ảnh"), help: &help, ..Row::default() };
    let texts: &[&str] = if scanning.is_some() { &[l.tr("Cancel", "Hủy")] } else if verdicts.is_empty() { &[l.tr("Add images", "Thêm ảnh"), l.tr("Add folder", "Thêm thư mục")] } else { &[l.tr("Scan now", "Quét ngay")] };
    let free = !app.images.is_running();
    match buttons_row(ui, ID.at(3), &row, texts, free) {
        Some(_) if scanning.is_some() => app.cancel_scan(),
        Some(i) if verdicts.is_empty() => app.later(Command::Choose(if i == 0 { Choose::Images } else { Choose::Folder })),
        Some(_) => app.scan_images(),
        None => {}
    }
}

/// A row with text buttons; the answer is the one that was clicked.
fn buttons_row(ui: &mut Ui, id: Id, row: &Row, texts: &[&str], on: bool) -> Option<usize> {
    let widths: Vec<f32> = texts.iter().map(|t| button_width(ui, t, None)).collect();
    let mut used = None;
    setting_row(ui, id, row, widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32, &mut |ui, r| used = buttons(ui, id, r, texts, &widths, on));
    used
}
fn buttons(ui: &mut Ui, id: Id, mut r: Rect, texts: &[&str], widths: &[f32], on: bool) -> Option<usize> {
    let mut used = None;
    for (i, (text, w)) in texts.iter().zip(widths).enumerate() {
        ui.enabled(on, &mut |ui| if button(ui, id.at(i), r.at_left(*w, 32.0), text, None, Look::Normal) { used = Some(i); });
        r = r.cut_left(w + 8.0);
    }
    used
}

fn quarantine(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let head = heading(ui, l.tr("Quarantine", "Khu cách ly"), true);
    let texts = [l.tr("Export CSV…", "Xuất CSV…"), l.tr("Open folder", "Mở thư mục")];
    let widths = texts.map(|t| button_width(ui, t, None));
    let there = !app.scan.entries.is_empty();
    match buttons(ui, ID.at(20), head.at_right(widths[0] + 8.0 + widths[1], 32.0), &texts, &widths, there || !app.images.rows.is_empty()) {
        Some(0) => app.later(Command::Choose(Choose::Report)),
        Some(_) => { let dir = app.scan.quarantine_dir(); if std::fs::create_dir_all(&dir).is_ok() { app.later(Command::Open(dir)); } }
        None => {}
    }
    let entries = std::mem::take(&mut app.scan.entries);
    ui.card(ID.at(21), &mut |ui| {
        if entries.is_empty() { setting_row(ui, ID.at(22), &Row { icon: Some(ICON), name: l.tr("No quarantined files.", "Không có tệp nào bị cách ly."), ..Row::default() }, 0.0, &mut |_, _| {}); }
        for (i, e) in entries.iter().enumerate() { entry(ui, app, ID.at(100 + i), e); }
    });
    app.scan.entries = entries;
}

/// Folder and reasons of a file in quarantine, or why it could not leave it; true when it is that.
fn about(e: &Entry, trouble: Option<&Trouble>, l: Lang) -> (String, bool) {
    if let Some(t) = trouble {
        return (match t {
            Trouble::NameTaken => l.tr("Not restored: a file with this name is already there.", "Chưa khôi phục: đã có tệp trùng tên ở đó.").into(),
            Trouble::NotRestored(why) => format!("{}: {}", l.tr("Not restored", "Chưa khôi phục"), reason(why, l)),
            Trouble::NotDeleted(why) => format!("{}: {}", l.tr("Not deleted", "Chưa xóa"), reason(why, l)),
        }, true);
    }
    let folder = e.original.parent().unwrap_or(std::path::Path::new("")).display().to_string();
    (std::iter::once(folder).chain(e.reasons.iter().map(|r| why(r, l))).collect::<Vec<_>>().join("\n"), false)
}

/// A reason of the scanner with its evidence.
pub fn why((en, vi, detail): &(String, String, String), l: Lang) -> String {
    let text = match l { Lang::En => en.clone(), Lang::Vi => tep(vi) };
    if en == UNREAD { return format!("{text}: {}", reason(detail, l)); }
    if detail.is_empty() || NO_EVIDENCE.contains(&en.as_str()) { return text; }
    let words = if l == Lang::En || NAMED.contains(&en.as_str()) { &[] } else { EVIDENCE };
    format!("{text}: {}", words.iter().fold(detail.clone(), |d, (en, vi)| d.replace(en, vi)))
}

/// A file in quarantine with its two buttons.
pub fn entry(ui: &mut Ui, app: &mut App, id: Id, e: &Entry) {
    with_row(ui, app, e, &mut |ui, app, row, w| {
        let l = ui.lang;
        setting_row(ui, id, row, w, &mut |ui, r| {
            let mut go = |delete| app.later(Command::TakeOut { stored: e.stored.clone(), delete });
            if button(ui, id.at(0), r.cut_right(40.0), l.tr("Restore…", "Khôi phục…"), None, Look::Normal) { go(false); }
            if icon_button(ui, id.at(1), r.at_right(32.0, 32.0), BIN, l.tr("Delete for good…", "Xóa vĩnh viễn…")) { go(true); }
            ui.tip(l.tr("Delete for good…", "Xóa vĩnh viễn…"));
        });
    });
}
/// How high that row is.
pub fn entry_height(ui: &mut Ui, app: &mut App, e: &Entry) -> f32 {
    let mut h = 0.0;
    with_row(ui, app, e, &mut |ui, _, row, w| h = setting_height(ui, row, w));
    h
}
fn with_row(ui: &mut Ui, app: &mut App, e: &Entry, f: &mut dyn FnMut(&mut Ui, &mut App, &Row, f32)) {
    let l = ui.lang;
    let trouble = app.scan.trouble.as_ref().filter(|t| t.0 == e.stored).map(|t| &t.1);
    let ((help, danger), name) = (about(e, trouble, l), name(&e.original));
    let w = button_width(ui, l.tr("Restore…", "Khôi phục…"), None) + 40.0;
    f(ui, app, &Row { icon: Some(ICON), name: &name, help: &help, danger, strong: true, ..Row::default() }, w);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_summed_up() {
        use Verdict::*;
        let mut all = vec![Some(Clean); 10];
        all.extend([Some(Suspicious), None]);
        assert_eq!([Lang::En, Lang::Vi].map(|l| summary(&all, l)), ["12 images: 10 clean, 1 suspicious, 1 not scanned.", "12 ảnh: 10 sạch, 1 đáng ngờ, 1 chưa quét."]);
        assert_eq!(summary(&[Some(NotScanned)], Lang::En), "1 image: 1 not scanned.");
        assert_eq!(progress_text((3, 12), Lang::Vi), "Đang quét 3/12");
    }

    #[test]
    fn a_quarantined_file_says_where_it_was_and_why() {
        let e = Entry { original: r"D:\Downloads\a.png".into(), stored: "q".into(), when: 0, sha256: String::new(), reasons: vec![("File name is odd".into(), "Tên file lạ".into(), "a".into()), ("Odd".into(), "File lạ".into(), String::new())] };
        assert_eq!(about(&e, None, Lang::En), ("D:\\Downloads\nFile name is odd: a\nOdd".into(), false));
        assert_eq!(about(&e, None, Lang::Vi).0, "D:\\Downloads\nTên tệp lạ: a\nTệp lạ");
        let why = |en: &str, vi: &str, detail: &str| why(&(en.into(), vi.into(), detail.into()), Lang::Vi);
        assert_eq!(why("File could not be read", "Không đọc được file", "The process cannot access the file. (os error 32)"), "Không đọc được tệp: Đang được chương trình khác dùng");
        assert_eq!(why("The image cannot be decoded", "Không giải mã được ảnh", r"Cannot decode D:\a.png: unexpected end of file"), "Không giải mã được ảnh");
        // Words of Gdra are translated, names and code are not.
        for (detail, shown) in [("Png saved as .jpg", "Png lưu với đuôi .jpg"), ("ZIP / JAR / Office archive, 123 bytes", "Tệp nén ZIP / JAR / Office, 123 byte"), ("5000 bytes, 5.9 bits/byte", "5000 byte, 5.9 bit/byte"),
            (":run.exe — Windows executable (PE)", ":run.exe — Tệp thực thi Windows (PE)"), ("zTXt expands beyond 1 MB", "zTXt bung ra hơn 1 MB"), ("1200 frames", "1200 khung hình"), ("eval(, <?php", "eval(, <?php")] {
            assert_eq!(why("Odd", "Lạ", detail), format!("Lạ: {shown}"));
        }
        assert_eq!(why("Executable file extension", "Đuôi file thực thi", "PDF document.pdf.exe"), "Đuôi tệp thực thi: PDF document.pdf.exe");
        assert_eq!(super::why(&("Odd".into(), "Lạ".into(), "123 bytes".into()), Lang::En), "Odd: 123 bytes");
        assert_eq!(about(&e, Some(&Trouble::NotDeleted("Access is denied. (os error 5)".into())), Lang::Vi).0, "Chưa xóa: Không có quyền đọc hoặc ghi ở đó");
        assert_eq!(about(&e, Some(&Trouble::NameTaken), Lang::Vi), ("Chưa khôi phục: đã có tệp trùng tên ở đó.".into(), true));
    }
}
