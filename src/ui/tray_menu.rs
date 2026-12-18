//! Tray menu drawn by the app, so it follows the theme (a native Win32 menu cannot).
use crate::{platform, ui::{i18n::tr, icons, theme}};
use eframe::egui::{self, vec2, Sense, Stroke};
use std::time::Duration;

const TITLE: &str = "Gdra menu";
const WIDTH: f32 = 200.0;
const ROW: f32 = 34.0;
const PAD: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice { Open, TogglePause, Exit }

#[derive(Default)]
pub struct TrayMenu { at: Option<(i32, i32)> }

impl TrayMenu {
    pub fn open(&mut self, x: i32, y: i32) { self.at = Some((x, y)); }

    pub fn show(&mut self, root: &egui::Context, paused: bool) -> Option<Choice> {
        let (x, y) = self.at?;
        let height = PAD * 2.0 + ROW * 3.0;
        let builder = egui::ViewportBuilder::default().with_title(TITLE).with_inner_size([WIDTH, height]).with_decorations(false)
            .with_resizable(false).with_always_on_top().with_taskbar(false).with_transparent(true).with_position([-4000.0, -4000.0]);
        let mut picked = None;
        let mut close = false;
        root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-tray-menu"), builder, |ui, _| {
            platform::place_menu(TITLE, x, y, WIDTH);
            let ctx = ui.ctx().clone();
            if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) || platform::clicked_outside(TITLE) { close = true; }
            let rect = ui.max_rect();
            ui.painter().rect(rect.shrink(0.5), 8.0, theme::surface(), Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
            // Only the action that applies now: running → Pause, paused → Resume.
            let rows = [
                (Choice::Open, icons::monitor(), tr("Open Gdra", "Mở Gdra")),
                (Choice::TogglePause, icons::sliders(), if paused { tr("Resume wheel", "Bật lại vòng") } else { tr("Pause wheel", "Tạm dừng vòng") }),
                (Choice::Exit, icons::close(), tr("Exit", "Thoát")),
            ];
            for (k, (choice, icon, label)) in rows.into_iter().enumerate() {
                let r = egui::Rect::from_min_size(rect.min + vec2(PAD, PAD + k as f32 * ROW), vec2(WIDTH - PAD * 2.0, ROW));
                let resp = ui.interact(r, egui::Id::unique(("tray-row", k)), Sense::click());
                if resp.hovered() { ui.painter().rect_filled(r, 6.0, theme::surface_alt()); }
                let ink = if resp.hovered() { theme::fg() } else { theme::fg_muted() };
                egui::Image::new(icon).tint(ink).paint_at(ui, egui::Rect::from_center_size(r.left_center() + vec2(18.0, 0.0), vec2(16.0, 16.0)));
                ui.painter().text(r.left_center() + vec2(38.0, 0.0), egui::Align2::LEFT_CENTER, label, theme::bold_font(13.0), ink);
                if resp.clicked() { picked = Some(choice); }
            }
        });
        if close || picked.is_some() { self.at = None; } else { root.request_repaint_after(Duration::from_millis(30)); }
        picked
    }
}
