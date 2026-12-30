//! The question that comes when an audio action needs FFmpeg, and what the Audio page says about it in the same words.
use super::{canvas::Rect, core::Ui, core::Key, dialog::{self, Choice, frame}, i18n::Lang, notice::reason, text::{Align, Overflow, Style}, widgets::*, window::{Kind, Spec, View}};
use crate::{app::{App, ffmpeg::State}, domain::settings::Window, media::install::{BUILD, DAMAGED, Step}};

/// "github.com/BtbN/FFmpeg-Builds"
pub fn source() -> &'static str { BUILD.source.trim_start_matches("https://") }
fn mb(bytes: u64) -> u64 { (bytes as f64 / 1e6).round() as u64 }

/// What the download does, and its part from 0 to 1.
pub fn progress_of(step: Step, l: Lang) -> (String, f32) {
    match step {
        Step::Downloading(got) => (format!("{}{}{} MB", mb(got), l.tr(" of ", "/"), mb(BUILD.size)), got as f32 / BUILD.size as f32),
        Step::Verifying => (l.tr("Checking…", "Đang kiểm tra…").into(), 1.0),
        Step::Extracting => (l.tr("Unpacking…", "Đang giải nén…").into(), 1.0),
    }
}

/// "Download failed: no connection. ..." `why`: a text of `install`.
pub fn failed(why: &str, l: Lang) -> String {
    let vi = match why {
        "No connection. Check the network and try again." => "không có kết nối. Kiểm tra mạng rồi thử lại.",
        "The connection timed out. Try again." => "kết nối quá thời gian. Hãy thử lại.",
        "The server refused the download. Try again later." => "máy chủ từ chối tải. Hãy thử lại sau.",
        "A secure connection could not be made." => "không tạo được kết nối bảo mật.",
        "The file is larger than expected." => "tệp lớn hơn dự kiến.",
        "The download took too long. Try again." => "tải quá lâu. Hãy thử lại.",
        "The downloaded FFmpeg does not run" => "FFmpeg vừa tải không chạy được.",
        DAMAGED => "tệp bị hỏng khi tải. Hãy thử lại.",
        _ => match why.strip_prefix("Download failed (code ").and_then(|w| w.strip_suffix(").")) {
            Some(code) => return format!("{} ({} {code}).", l.tr("Download failed", "Tải về thất bại"), l.tr("code", "mã")),
            None => return format!("{}: {}", l.tr("Download failed", "Tải về thất bại"), reason(why, l)),
        },
    };
    let en = if why == DAMAGED { "the file was damaged on the way. Try again.".into() } else { let mut c = why.chars(); c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect()) };
    format!("{}: {}", l.tr("Download failed", "Tải về thất bại"), l.tr(&en, vi))
}

/// It goes away by itself when FFmpeg is there or no job waits for it. Closed before that, the jobs are cancelled.
#[derive(Default)]
pub struct Prompt { /** The download was started here. */ mine: bool }

impl Prompt {
    pub const KEY: &str = "ffmpeg";
    pub fn spec() -> Spec { Spec { kind: Kind::Prompt, ..dialog::spec(Self::KEY) } }
}

impl View for Prompt {
    fn title(&self, _: Lang) -> String { "Gdra".into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let (l, t) = (ui.lang, ui.theme);
        let cancel = Choice { text: l.tr("Cancel", "Hủy"), main: false, on: true };
        if let State::Getting(step) = app.ffmpeg.state {
            let (text, done) = progress_of(step, l);
            let title = l.tr("Downloading FFmpeg", "Đang tải FFmpeg");
            if frame(ui, title, &text, &[cancel], &mut |ui| {
                ui.space(12.0);
                let r = ui.row(4.0);
                progress(ui, r, title, done);
                ui.space(12.0);
                paragraph(ui, l.tr("Next: check the file, unpack, start your job.", "Tiếp theo: kiểm tra tệp, giải nén, chạy việc của bạn."), Style::Caption, t.text2);
            }).is_some() { ui.close(); }
        } else {
            let error = app.ffmpeg.error.as_ref().map(|e| failed(e, l));
            let text = l.tr("FFmpeg is a free tool, about 83 MB. Your job starts by itself when it is ready.", "FFmpeg là công cụ miễn phí, khoảng 83 MB. Việc của bạn sẽ tự chạy khi tải xong.");
            let go = Choice { text: if error.is_some() { l.tr("Download again", "Tải lại") } else { l.tr("Download", "Tải về") }, main: true, on: true };
            match frame(ui, l.tr("Audio needs FFmpeg", "Âm thanh cần FFmpeg"), if error.is_some() { "" } else { text }, &[go, cancel], &mut |ui| {
                if let Some(e) = &error { paragraph(ui, e, Style::Body, t.danger); }
                ui.space(12.0);
                paragraph(ui, &format!("FFmpeg {}, LGPL", BUILD.version), Style::Caption, t.text2);
                let r: Rect = ui.row(16.0);
                label(ui, r, source(), Style::Caption, Align::Left, Overflow::End, t.text2);
            }) {
                Some(0) => { self.mine = true; app.ffmpeg.download(); }
                Some(_) => ui.close(),
                None => {}
            }
        }
        if ui.take_key(Key::Escape) || ui.canvas().is_none() && !app.needs_ffmpeg() { ui.close(); }
    }

    fn closed(&mut self, app: &mut App, _: Window) {
        app.give_up_ffmpeg();
        if self.mine { app.ffmpeg.cancel(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::install::curl_reason;

    #[test]
    fn a_failed_download_says_why_in_the_language_of_the_user() {
        assert_eq!(failed(DAMAGED, Lang::En), "Download failed: the file was damaged on the way. Try again.");
        assert_eq!(failed(DAMAGED, Lang::Vi), "Tải về thất bại: tệp bị hỏng khi tải. Hãy thử lại.");
        assert_eq!(failed(&curl_reason("curl: (56)"), Lang::Vi), "Tải về thất bại (mã 56).");
        // All the texts of `curl_reason` are known here.
        for code in [6, 22, 28, 35, 63] { let e = curl_reason(&format!("curl: ({code}) x")); assert!(!failed(&e, Lang::Vi).contains(&e), "{e}"); }
        assert_eq!(failed("There is not enough space on the disk. (os error 112)", Lang::Vi), "Tải về thất bại: Không đủ dung lượng đĩa");
        assert!(!failed(&curl_reason("Timed out after 900 s"), Lang::Vi).contains("took"));
    }

    #[test]
    fn progress_is_in_millions_of_bytes_as_the_size_of_the_download() {
        assert_eq!(progress_of(Step::Downloading(33_050_702), Lang::Vi), ("33/83 MB".into(), 0.4));
        assert_eq!(progress_of(Step::Downloading(BUILD.size), Lang::En).0, "83 of 83 MB");
    }
}
