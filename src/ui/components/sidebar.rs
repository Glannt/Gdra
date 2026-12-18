use crate::ui::{i18n::Choice, theme::Mode};
use crate::ui::i18n::tr;
use eframe::egui::{self, ImageSource};
use crate::ui::{icons, theme, widgets};

/// Returns the index of the nav item clicked this frame.
pub fn show(ui: &mut egui::Ui, active: usize, mode: &mut Mode, lang: &mut Choice) -> Option<usize> {
    let mut clicked = None;
    ui.style_mut().interaction.selectable_labels = false;
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        widgets::icon(ui, icons::image(), 18.0, theme::accent_text());
        ui.label(theme::bold("Gdra", 15.0));
    });
    ui.add_space(14.0);
    let items: [(fn() -> ImageSource<'static>, &str, &str); 5] = [
        (icons::compress, tr("Compress", "Nén ảnh"), tr("One image or whole folders", "Một ảnh hoặc cả thư mục")),
        (icons::convert, tr("Convert", "Chuyển đổi"), tr("Any format to any format", "Định dạng bất kỳ sang bất kỳ")),
        (icons::shield, tr("Security", "Bảo mật"), tr("Scan & quarantine", "Quét & cách ly")),
        (icons::layers, tr("Jobs", "Tác vụ"), tr("Wheel work, undo", "Việc từ vòng thao tác, hoàn tác")),
        (icons::settings, tr("Settings", "Cài đặt"), tr("Wheel, keys, privacy", "Vòng, phím tắt, riêng tư")),
    ];
    ui.spacing_mut().item_spacing.y = 2.0;
    for (i, (icon, title, sub)) in items.into_iter().enumerate() {
        if nav(ui, icon(), title, sub, i == active) { clicked = Some(i); }
    }

    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        prefs(ui, mode, lang);
        ui.add_space(6.0);
        ui.label(theme::muted(concat!("Gdra v", env!("CARGO_PKG_VERSION")), 11.0));
    });
    clicked
}

/// One flat row: icon and name. Hover darkens the background; the current page gets a soft accent fill and a
/// short bar on the left. The old description is the tooltip.
fn nav(ui: &mut egui::Ui, icon: ImageSource<'static>, title: &str, sub: &str, active: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
    let resp = resp.on_hover_text(sub).on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1);
    let p = ui.painter();
    if active { p.rect_filled(rect, 6.0, theme::accent_soft()); }
    else if hover > 0.0 { p.rect_filled(rect, 6.0, theme::surface_alt().gamma_multiply(hover)); }
    if active { p.rect_filled(egui::Rect::from_min_size(rect.left_center() - egui::vec2(0.0, 8.0), egui::vec2(3.0, 16.0)), 2.0, theme::accent()); }
    let ink = if active { theme::accent_text() } else if resp.hovered() { theme::fg() } else { theme::fg_muted() };
    egui::Image::new(icon).tint(ink).paint_at(ui, egui::Rect::from_center_size(rect.left_center() + egui::vec2(20.0, 0.0), egui::Vec2::splat(16.0)));
    p.text(rect.left_center() + egui::vec2(38.0, 0.0), egui::Align2::LEFT_CENTER, title, theme::bold_font(13.0), if active { theme::accent_text() } else { theme::fg() });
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
        if widgets::ghost_icon(ui, icon, tip).clicked() { *mode = mode.next(); }
        egui::ComboBox::from_id_salt("language").selected_text(lang.label()).width(ui.available_width() - 8.0).show_ui(ui, |ui| {
            for c in [Choice::System, Choice::En, Choice::Vi] { ui.selectable_value(lang, c, c.label()); }
        });
    });
}
