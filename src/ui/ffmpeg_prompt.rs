//! "Audio needs FFmpeg" prompt and the one download in flight, shared by the prompt and Settings › Advanced › Media.
use crate::media::install::{self, Progress, State};
use crate::ui::{i18n::tr, icons, theme, widgets};
use eframe::egui::{self, Stroke};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};

/// `by_prompt`: started from the prompt, so closing the prompt cancels it (a Settings download keeps going).
pub struct Download { progress: Arc<Mutex<Progress>>, cancel: Arc<AtomicBool>, by_prompt: bool }

#[derive(Default)]
pub struct FfmpegPrompt {
    pub open: bool,
    download: Option<Download>,
    /// Why the last download or remove failed; cleared by the next download.
    pub error: Option<String>,
}

pub enum Reply { Installed, Dismissed }

impl FfmpegPrompt {
    pub fn busy(&self) -> bool { self.download.is_some() }

    /// Starts the download unless one is already running.
    pub fn download(&mut self) {
        if self.busy() { return; }
        let cancel = Arc::new(AtomicBool::new(false));
        self.error = None;
        self.download = Some(Download { progress: install::start(cancel.clone()), cancel, by_prompt: false });
    }

    /// Debug screenshots (`GDRA_DEMO_PROMPT`): opens the prompt as `idle`, `downloading` (frozen at 40 %) or `failed`.
    /// No curl, no network: the progress is a fixed value; a stand-in thread only answers Cancel.
    #[cfg(debug_assertions)]
    pub fn demo(&mut self, state: &str) {
        self.open = true;
        match state {
            "downloading" => {
                let progress = Arc::new(Mutex::new(Progress { got: install::BUILD.size * 2 / 5, total: install::BUILD.size, state: State::Downloading }));
                let cancel = Arc::new(AtomicBool::new(false));
                // Stands in for the download thread: only answers Cancel, so the bar goes away like a real one.
                let (p, c) = (progress.clone(), cancel.clone());
                std::thread::spawn(move || {
                    while !c.load(Ordering::Relaxed) { std::thread::sleep(std::time::Duration::from_millis(100)); }
                    p.lock().unwrap_or_else(|e| e.into_inner()).state = State::Cancelled;
                });
                self.download = Some(Download { progress, cancel, by_prompt: true });
            }
            "failed" => self.error = Some(format!("{}: curl: (28) Failed to connect to github.com port 443 after 20002 ms: Could not connect to server",
                tr("Download failed", "Tải về thất bại"))),
            _ => {}
        }
    }

    pub fn cancel(&self) { if let Some(d) = &self.download { d.cancel.store(true, Ordering::Relaxed); } }

    /// Draws a progress bar for the running download, if any.
    pub fn progress_ui(&self, ui: &mut egui::Ui) {
        let Some(d) = &self.download else { return };
        let p = d.progress.lock().unwrap_or_else(|e| e.into_inner());
        let (frac, text) = match p.state {
            State::Downloading => (p.got as f32 / p.total.max(1) as f32, format!("{} {} / {} MB", tr("Downloading", "Đang tải"), p.got / 1_000_000, p.total / 1_000_000)),
            State::Verifying => (1.0, tr("Checking…", "Đang kiểm tra…").to_string()),
            _ => (1.0, tr("Unpacking…", "Đang giải nén…").to_string()),
        };
        ui.add(egui::ProgressBar::new(frac).fill(theme::accent()).text(text));
    }

    /// Call once per frame: follows the download and draws the prompt when open.
    /// `Installed` once the tools are ready; `Dismissed` when the user closes the prompt without them.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Reply> {
        let state = self.download.as_ref().map(|d| d.progress.lock().unwrap_or_else(|e| e.into_inner()).state.clone());
        let mut reply = None;
        match state {
            Some(State::Done(_)) => {
                self.download = None;
                self.open = false;
                crate::media::ffmpeg::forget();
                reply = Some(Reply::Installed);
            }
            Some(State::Failed(e)) => { self.download = None; self.error = Some(format!("{}: {e}", tr("Download failed", "Tải về thất bại"))); }
            Some(State::Cancelled) => self.download = None,
            Some(_) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None => {}
        }
        if !self.open { return reply; }
        let frame = egui::Frame::new().fill(theme::surface()).stroke(Stroke::new(1.0, theme::border())).corner_radius(14).inner_margin(20);
        let mut close = false;
        let resp = egui::Modal::new(egui::Id::unique("ffmpeg-prompt")).frame(frame).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.horizontal(|ui| {
                widgets::icon_tile(ui, icons::download(), theme::accent(), theme::surface_alt());
                ui.label(theme::bold(tr("Audio needs FFmpeg", "Âm thanh cần FFmpeg"), 17.0));
            });
            ui.label(theme::muted(tr("FFmpeg is about 83 MB (LGPL). Download it now?", "FFmpeg nặng khoảng 83 MB (LGPL). Tải về ngay?"), 13.0));
            ui.label(theme::muted(format!("FFmpeg {}, {} — {}", install::BUILD.version, install::BUILD.licence, install::BUILD.source), 11.0));
            if let Some(e) = &self.error { ui.colored_label(theme::danger(), e); }
            ui.add_space(8.0);
            self.progress_ui(ui);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, icons::download(), tr("Download", "Tải về"), egui::vec2(140.0, 30.0), !self.busy()).clicked() {
                    self.download();
                    if let Some(d) = &mut self.download { d.by_prompt = true; }
                }
                if widgets::secondary_button(ui, icons::close(), tr("Cancel", "Huỷ"), egui::vec2(120.0, 30.0), true).clicked() { close = true; }
            });
        });
        if close || resp.should_close() {
            if self.download.as_ref().is_some_and(|d| d.by_prompt) { self.cancel(); }
            self.open = false;
            reply = Some(Reply::Dismissed);
        }
        reply
    }
}
