//! Tray menu drawn by the app, so it follows the theme (a native Win32 menu cannot). SPEC S17.
use crate::{platform, ui::{i18n::tr, icons, theme}};
use eframe::egui::{self, vec2, ImageSource, Sense, Stroke};
use std::time::{Duration, Instant};

const TITLE: &str = "Gdra menu";
const WIDTH: f32 = 220.0;
const ROW: f32 = 34.0;
const HEAD: f32 = 38.0;
const PAD: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice { Open, Settings, Jobs, Guide, TogglePause, Exit }

#[derive(Default)]
pub struct TrayMenu { at: Option<(i32, i32)>, closed_at: Option<Instant> }

impl TrayMenu {
    /// Right-click on the tray icon: opens the menu, or closes it when it is already open. The press that
    /// closed it (it counts as a click outside) arrives just before this release, so that case is not a reopen.
    pub fn toggle(&mut self, x: i32, y: i32) {
        let just_closed = self.closed_at.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
        if self.at.is_some() { self.close(); } else if !just_closed { self.at = Some((x, y)); }
    }
    fn close(&mut self) { self.at = None; self.closed_at = Some(Instant::now()); }

    pub fn show(&mut self, root: &egui::Context, paused: bool) -> Option<Choice> {
        let (x, y) = self.at?;
        let rows: [(Choice, ImageSource<'static>, &str); 6] = [
            (Choice::Open, icons::monitor(), tr("Open Gdra", "Mở Gdra")),
            (Choice::Settings, icons::settings(), tr("Settings", "Cài đặt")),
            (Choice::Jobs, icons::layers(), tr("Job history", "Lịch sử tác vụ")),
            (Choice::Guide, icons::info(), tr("How to use", "Cách dùng")),
            // Only the action that applies now.
            (Choice::TogglePause, icons::zap(), if paused { tr("Resume wheel", "Bật lại vòng") } else { tr("Pause wheel", "Tạm dừng vòng") }),
            (Choice::Exit, icons::close(), tr("Exit", "Thoát")),
        ];
        let height = PAD * 2.0 + HEAD + ROW * rows.len() as f32;
        let builder = egui::ViewportBuilder::default().with_title(TITLE).with_inner_size([WIDTH, height]).with_decorations(false)
            .with_resizable(false).with_always_on_top().with_taskbar(false).with_transparent(true).with_position([-4000.0, -4000.0]);
        let (mut picked, mut close) = (None, false);
        root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-tray-menu"), builder, |ui, _| {
            platform::place_menu(TITLE, x, y, WIDTH);
            if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) || platform::clicked_outside(TITLE) { close = true; }
            let rect = ui.max_rect();
            let p = ui.painter().clone();
            p.rect(rect.shrink(0.5), 10.0, theme::surface(), Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
            // Status line: what the resident app is doing.
            let head = egui::Rect::from_min_size(rect.min + vec2(PAD, PAD), vec2(WIDTH - PAD * 2.0, HEAD));
            p.circle_filled(head.left_center() + vec2(14.0, 0.0), 4.0, if paused { theme::fg_muted() } else { theme::accent() });
            p.text(head.left_center() + vec2(26.0, 0.0), egui::Align2::LEFT_CENTER, "Gdra", theme::bold_font(13.5), theme::fg());
            p.text(head.right_center() - vec2(10.0, 0.0), egui::Align2::RIGHT_CENTER, if paused { tr("Paused", "Đang tạm dừng") } else { tr("Ready", "Sẵn sàng") },
                egui::FontId::proportional(12.0), theme::fg_muted());
            for (k, (choice, icon, label)) in rows.iter().cloned().enumerate() {
                let r = egui::Rect::from_min_size(rect.min + vec2(PAD, PAD + HEAD + k as f32 * ROW), vec2(WIDTH - PAD * 2.0, ROW));
                let resp = ui.interact(r, egui::Id::unique(("tray-row", k)), Sense::click());
                if resp.hovered() { p.rect_filled(r, 6.0, theme::surface_alt()); }
                let ink = if resp.hovered() { theme::fg() } else { theme::fg_muted() };
                egui::Image::new(icon).tint(ink).paint_at(ui, egui::Rect::from_center_size(r.left_center() + vec2(18.0, 0.0), vec2(16.0, 16.0)));
                p.text(r.left_center() + vec2(38.0, 0.0), egui::Align2::LEFT_CENTER, label, theme::bold_font(13.0), ink);
                if resp.clicked() { picked = Some(choice); }
            }
        });
        if close || picked.is_some() { self.close(); } else { root.request_repaint_after(Duration::from_millis(30)); }
        picked
    }
}
