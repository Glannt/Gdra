use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, RichText, Stroke, Visuals};
use std::sync::{Arc, atomic::{AtomicU32, Ordering}};

// Tokens from psh-release (app/ui/theme.slint): charcoal (dark) / ice-cream (light).
// Buttons keep the green accent of the reference design instead of psh's pink accent.

/// 0 = charcoal, 1 = ice-cream; eased while the theme animates.
static LIGHTNESS: AtomicU32 = AtomicU32::new(0);

const BOLD: &str = "bold";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode { System, Light, Dark }

impl Mode {
    pub fn key(self) -> &'static str { match self { Self::System => "system", Self::Light => "light", Self::Dark => "dark" } }
    pub fn from_key(k: &str) -> Self { match k { "light" => Self::Light, "dark" => Self::Dark, _ => Self::System } }
    pub fn next(self) -> Self { match self { Self::System => Self::Light, Self::Light => Self::Dark, Self::Dark => Self::System } }
}

/// Sets the light/dark mix (0..=1, already animated) used by every token below.
pub fn set_lightness(t: f32) { let e = t * t * (3.0 - 2.0 * t); LIGHTNESS.store(e.to_bits(), Ordering::Relaxed); }
pub fn lightness() -> f32 { f32::from_bits(LIGHTNESS.load(Ordering::Relaxed)) }
pub fn is_light() -> bool { lightness() > 0.5 }

fn mix(dark: u32, light: u32) -> Color32 {
    let e = lightness();
    let ch = |c: u32, s: u32| ((c >> s) & 0xFF) as f32;
    let m = |s| (ch(dark, s) + (ch(light, s) - ch(dark, s)) * e).round() as u8;
    Color32::from_rgb(m(16), m(8), m(0))
}

pub fn bg() -> Color32 { mix(0x1C1D21, 0xFFF6EC) }
pub fn sidebar() -> Color32 { mix(0x212226, 0xFFF0E0) }

/// Opacity of the main window background over the Windows 11 Acrylic backdrop; 255 = solid (backdrop off,
/// unsupported, or window inactive).
static GLASS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);
pub fn set_glass(alpha: u8) { GLASS.store(alpha, std::sync::atomic::Ordering::Relaxed); }
fn glass(c: Color32) -> Color32 { Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), GLASS.load(std::sync::atomic::Ordering::Relaxed)) }
/// Main window background: one tinted layer over the backdrop (no extra layers, no noise texture).
pub fn window_bg() -> Color32 { glass(bg()) }
pub fn sidebar_bg() -> Color32 { glass(sidebar()) }
/// Cards over the Acrylic: a little more opaque than the window so text stays sharp, still see-through.
pub fn card_bg() -> Color32 {
    let a = GLASS.load(std::sync::atomic::Ordering::Relaxed) as u32;
    let c = surface();
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a + (255 - a) / 3) as u8)
}
/// psh `glass-fill-opaque`.
pub fn surface() -> Color32 { mix(0x26272C, 0xFFFDF8) }
pub fn surface_alt() -> Color32 { mix(0x303137, 0xF7EDE3) }
/// psh `glass-border` flattened onto the surface (white 12% on dark; warm line on light so it stays visible).
pub fn border() -> Color32 { mix(0x3E3F44, 0xE8DCD0) }
pub fn fg() -> Color32 { mix(0xECEAE6, 0x3A2E2A) }
pub fn fg_muted() -> Color32 { mix(0xA3A09A, 0x7A6A62) }
pub fn danger() -> Color32 { mix(0xF59E7B, 0xC2410C) }
pub fn warning() -> Color32 { mix(0xEBB24B, 0xB45309) }
// Brand accent. Every accent colour in the app comes from these four tokens: change the brand here only.
pub fn accent() -> Color32 { Color32::from_rgb(34, 163, 79) }
pub fn accent_active() -> Color32 { mix(0x1E693A, 0x1F9447) }
/// Background of a hovered neutral control.
pub fn hover() -> Color32 { mix(0x3C3D44, 0xF0E3D6) }
pub fn accent_soft() -> Color32 { mix(0x1C3A27, 0xDCF3E2) }
pub fn accent_text() -> Color32 { mix(0x4ADE80, 0x15803D) }
/// Text and icons drawn on an `accent` fill.
pub fn on_accent() -> Color32 { Color32::WHITE }
/// psh `tile-hues`; 20% fainter on dark like psh.
pub fn tile(i: usize) -> Color32 {
    const HUES: [u32; 6] = [0xF8C8DC, 0xBDE7D6, 0xD9CCF5, 0xFFE1A8, 0xBFD8F7, 0xF6D1C1];
    let h = HUES[i % HUES.len()];
    let c = Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
    c.gamma_multiply(1.0 - 0.2 * (1.0 - lightness()))
}
/// Icon colour on a `tile`.
pub fn on_tile() -> Color32 { Color32::from_rgb(0x3A, 0x2E, 0x2A) }

pub fn apply(ctx: &egui::Context) {
    let mut v = if is_light() { Visuals::light() } else { Visuals::dark() };
    v.panel_fill = bg();
    v.window_fill = surface();
    v.window_stroke = Stroke::new(1.0, border());
    v.extreme_bg_color = surface_alt();
    v.faint_bg_color = surface_alt();
    v.override_text_color = Some(fg());
    v.selection.bg_fill = accent();
    v.selection.stroke = Stroke::new(1.0, accent_text());
    v.slider_trailing_fill = true;
    v.hyperlink_color = accent_text();
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(8);
        w.fg_stroke.color = fg();
    }
    let hover = hover();
    v.widgets.noninteractive.bg_fill = surface();
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border());
    v.widgets.inactive.bg_fill = surface_alt();
    v.widgets.inactive.weak_bg_fill = surface_alt();
    v.widgets.hovered.bg_fill = hover;
    v.widgets.hovered.weak_bg_fill = hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, mix(0x5A5B62, 0xD8C8BA));
    v.widgets.active.bg_fill = accent();
    // Hover and press change the background only; egui grows widgets by 1 px by default.
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] { w.expansion = 0.0; }
    v.widgets.hovered.bg_stroke = v.widgets.inactive.bg_stroke;
    v.window_corner_radius = CornerRadius::same(10);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
    });
}

/// Uses Segoe UI when present (Windows) for a cleaner look and a real bold face; falls back to egui's fonts.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let defaults = fonts.families[&FontFamily::Proportional].clone();
    let mut bold = defaults.clone();
    let dir = std::path::Path::new("C:/Windows/Fonts");
    if let Ok(bytes) = std::fs::read(dir.join("segoeui.ttf")) {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "segoe".into());
    }
    if let Ok(bytes) = std::fs::read(dir.join("segoeuib.ttf")) {
        fonts.font_data.insert("segoe-bold".into(), Arc::new(FontData::from_owned(bytes)));
        bold.insert(0, "segoe-bold".into());
    }
    fonts.families.insert(FontFamily::Name(BOLD.into()), bold);
    ctx.set_fonts(fonts);
}

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(FontFamily::Name(BOLD.into())).size(size).color(fg())
}

pub fn muted(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).size(size).color(fg_muted())
}

pub fn bold_font(size: f32) -> egui::FontId { egui::FontId::new(size, FontFamily::Name(BOLD.into())) }
