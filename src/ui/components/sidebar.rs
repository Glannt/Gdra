use crate::ui::{i18n::Choice, theme::Mode};
use crate::ui::i18n::tr;
use eframe::egui::{self, Color32, ImageSource, Stroke};
use crate::ui::{icons, theme, widgets};

/// Returns the index of the nav item clicked this frame.
pub fn show(ui: &mut egui::Ui, active: usize, mode: &mut Mode, lang: &mut Choice) -> Option<usize> {
    let mut clicked = None;
    ui.style_mut().interaction.selectable_labels = false;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        egui::Frame::new().stroke(Stroke::new(1.5, theme::accent())).corner_radius(10).inner_margin(8)
            .show(ui, |ui| { widgets::icon(ui, icons::image(), 24.0, theme::accent_text()); });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(2.0);
            ui.label(theme::bold("Gdra", 18.0));
        });
    });
    ui.add_space(24.0);
    let items: [(fn() -> ImageSource<'static>, &str, &str); 5] = [
        (icons::compress, tr("Compress", "Nén ảnh"), tr("One image or whole folders", "Một ảnh hoặc cả thư mục")),
        (icons::convert, tr("Convert", "Chuyển đổi"), tr("Any format to any format", "Định dạng bất kỳ sang bất kỳ")),
        (icons::shield, tr("Security", "Bảo mật"), tr("Scan & quarantine", "Quét & cách ly")),
        (icons::layers, tr("Jobs", "Tác vụ"), tr("Wheel work, undo", "Việc từ vòng thao tác, hoàn tác")),
        (icons::settings, tr("Settings", "Cài đặt"), tr("Wheel, keys, privacy", "Vòng, phím tắt, riêng tư")),
    ];
    for (i, (icon, title, sub)) in items.into_iter().enumerate() {
        if nav(ui, icon(), title, sub, i, i == active) { clicked = Some(i); }
    }

    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        prefs(ui, mode, lang);
        ui.add_space(6.0);
        ui.label(theme::muted(concat!("Gdra v", env!("CARGO_PKG_VERSION")), 11.0));
    });
    clicked
}

fn nav(ui: &mut egui::Ui, icon: ImageSource<'static>, title: &str, sub: &str, index: usize, active: bool) -> bool {
    let (fill, stroke) = if active { (theme::accent_active(), Stroke::new(1.0, theme::accent())) } else { (Color32::TRANSPARENT, Stroke::NONE) };
    let resp = egui::Frame::new().fill(fill).stroke(stroke).corner_radius(10).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            widgets::icon_tile(ui, icon, if active { Color32::WHITE } else { theme::on_tile() },
                if active { Color32::from_rgba_unmultiplied(255, 255, 255, 30) } else { theme::tile(index) });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(theme::bold(title, 14.0).color(if active { Color32::WHITE } else { theme::fg() }));
                ui.label(theme::muted(sub, 11.0).color(if active { Color32::from_rgb(200, 235, 210) } else { theme::fg_muted() }));
            });
        });
    });
    ui.add_space(4.0);
    let resp = resp.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() && !active { ui.painter().rect_stroke(resp.rect, 10, Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside); }
    resp.clicked()
}

/// Theme switch (system → light → dark) and language picker, like the reference design's footer.
fn prefs(ui: &mut egui::Ui, mode: &mut Mode, lang: &mut Choice) {
    ui.horizontal(|ui| {
        let (icon, tip) = match *mode {
            Mode::System => (icons::monitor(), tr("Theme: follow system", "Giao diện: theo hệ thống")),
            Mode::Light => (icons::sun(), tr("Theme: light", "Giao diện: sáng")),
            Mode::Dark => (icons::moon(), tr("Theme: dark", "Giao diện: tối")),
        };
        if widgets::secondary_button(ui, icon, "", egui::vec2(40.0, 34.0), true).on_hover_text(tip).clicked() { *mode = mode.next(); }
        widgets::icon(ui, icons::globe(), 16.0, theme::fg_muted());
        egui::ComboBox::from_id_salt("language").selected_text(lang.label()).width(ui.available_width() - 8.0).show_ui(ui, |ui| {
            for c in [Choice::System, Choice::En, Choice::Vi] { ui.selectable_value(lang, c, c.label()); }
        });
    });
}
