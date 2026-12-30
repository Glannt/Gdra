//! Audio: whether FFmpeg is there, its download and removal, and what it is used for.
use crate::{app::{App, Command, ffmpeg::State}, media::{ffmpeg::own_dir, install::BUILD},
    ui::{canvas::Rect, core::{Id, Ui}, ffmpeg::{failed, progress_of, source}, notice::{INFO, reason}, widgets::*}};

pub const ICON: char = '\u{E8D6}';
const DOWNLOAD: char = '\u{E896}';
const ID: Id = Id::new("audio");
/// Height of the bar under a download.
const BAR: f32 = 16.0;

#[derive(Clone, Copy)]
enum Do { Download, Cancel, Remove }

pub fn ui(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let there = app.ffmpeg.folder().is_some();
    // Also when a copy that was there is gone.
    if ui.canvas().is_none() && ui.is_enabled() && (app.ffmpeg.state == State::Unknown || !there && matches!(app.ffmpeg.state, State::Own(_) | State::OnPath(_))) { app.ffmpeg.look(); }
    let missing = l.tr("FFmpeg is not installed", "Chưa cài FFmpeg");
    let ready = l.tr("is ready", "đã sẵn sàng");
    let normal = |text, what| (text, Look::Normal, true, what);
    let (icon, name, help, danger, action) = match &app.ffmpeg.state {
        State::Unknown | State::Looking => (DOWNLOAD, "FFmpeg".into(), l.tr("Checking…", "Đang kiểm tra…").into(), false, None),
        State::Missing => {
            let error = app.ffmpeg.error.as_ref().map(|e| failed(e, l));
            let text = if error.is_some() { l.tr("Download again", "Tải lại") } else { l.tr("Download", "Tải về") };
            let help = l.tr("Free tool, about 83 MB, LGPL licence. Gdra downloads it only when you ask.", "Công cụ miễn phí, khoảng 83 MB, giấy phép LGPL. Gdra chỉ tải khi bạn yêu cầu.");
            (DOWNLOAD, missing.into(), error.clone().unwrap_or(help.into()), error.is_some(), Some((text, Look::Accent, true, Do::Download)))
        }
        State::Getting(step) => (DOWNLOAD, l.tr("Downloading FFmpeg", "Đang tải FFmpeg").into(), progress_of(*step, l).0, false, Some(normal(l.tr("Cancel", "Hủy"), Do::Cancel))),
        State::Own(_) => {
            let free = app.can_remove_ffmpeg();
            let help = match &app.ffmpeg.not_removed {
                Some(e) => format!("{}: {}", l.tr("Not removed", "Chưa gỡ được"), reason(e, l)),
                None if free => l.tr("Downloaded by Gdra", "Do Gdra tải về").into(),
                None => l.tr("Wait until running jobs finish.", "Chờ các việc đang chạy xong.").into(),
            };
            (icon::CHECK, format!("FFmpeg {} {ready}", BUILD.version), help, app.ffmpeg.not_removed.is_some(), Some((l.tr("Remove", "Gỡ bỏ"), Look::Normal, free, Do::Remove)))
        }
        State::OnPath(folder) => (icon::CHECK, format!("FFmpeg {ready}"), format!("{}: {}", l.tr("Found on this PC (PATH)", "Có sẵn trên máy (PATH)"), folder.display()), false, None),
    };
    heading(ui, "FFmpeg", false);
    let mut used = None;
    ui.card(ID.at(0), &mut |ui| {
        let w = action.map_or(0.0, |b| button_width(ui, b.0, None));
        let row = Row { icon: Some(icon), name: &name, help: &help, danger, ..Row::default() };
        setting_row(ui, ID.at(1), &row, w, &mut |ui, r| if let Some((text, look, on, what)) = action { ui.enabled(on, &mut |ui| if button(ui, ID.at(2), r, text, None, look) { used = Some(what); }); });
        if let State::Getting(step) = app.ffmpeg.state {
            let r = ui.row(BAR).cut_left(52.0).cut_right(16.0);
            progress(ui, Rect { h: 4.0, ..r }, &name, progress_of(step, l).1);
        }
        if !matches!(app.ffmpeg.state, State::OnPath(_)) { version(ui, app); }
    });
    match used { Some(Do::Download) => app.ffmpeg.download(), Some(Do::Cancel) => app.ffmpeg.cancel(), Some(Do::Remove) => app.remove_ffmpeg(), None => {} }

    heading(ui, l.tr("Includes", "Bao gồm"), false);
    ui.card(ID.at(10), &mut |ui| for (i, icon, name, help) in [
        (11, ICON, l.tr("Convert to MP3 or WAV", "Chuyển sang MP3 hoặc WAV"), l.tr("From the wheel and the Explorer menu.", "Từ vòng thao tác và menu Explorer.")),
        (12, INFO, l.tr("Streams in File info", "Luồng trong Thông tin tệp"), l.tr("Codec, bit rate, duration and tags of audio and video.", "Codec, bitrate, thời lượng và nhãn của âm thanh, video.")),
    ] { setting_row(ui, ID.at(i), &Row { icon: Some(icon), name, help, ..Row::default() }, 0.0, &mut |_, _| {}); });
}

fn version(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let (licence, page) = (l.tr("Licence", "Giấy phép"), l.tr("Open source page", "Mở trang nguồn"));
    let widths = [licence, page].map(|t| button_width(ui, t, None));
    let help = format!("FFmpeg {}, {}", BUILD.version, source());
    let row = Row { name: l.tr("Version and source", "Phiên bản và nguồn"), help: &help, ..Row::default() };
    setting_row(ui, ID.at(3), &row, widths[0] + 8.0 + widths[1], &mut |ui, r| {
        let own = matches!(app.ffmpeg.state, State::Own(_));
        ui.enabled(own, &mut |ui| if button(ui, ID.at(4), r.at_left(widths[0], 32.0), licence, None, Look::Normal) { app.later(Command::Open(own_dir().join("LICENSE.txt"))); });
        if button(ui, ID.at(5), r.at_right(widths[1], 32.0), page, None, Look::Normal) { app.later(Command::Open(BUILD.source.into())); }
    });
}
