//! `gdra --shot <view> <out.png> [--theme dark|light|hc] [--lang en|vi] [--scale 1.5] [--size 838x1200]`: draws a view
//! into a picture without making a window, and prints how long painting took and what memory the process holds.
use super::{canvas::{self, Canvas, Color}, core::{Env, Event, UiState}, gallery::{self, Gallery}, i18n::Lang, text::TextEngine, theme::{self, SysColors, Theme}};
use std::{ffi::OsString, time::Instant};
use windows::Win32::{Foundation::RECT, Graphics::Gdi::{CreateCompatibleDC, DeleteDC}, System::{ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2}, Threading::GetCurrentProcess}};

pub const ARG: &str = "--shot";

/// The exit code.
pub fn main(args: impl Iterator<Item = OsString>) -> i32 {
    match run(&args.filter_map(|a| a.into_string().ok()).collect::<Vec<_>>()) {
        Ok(()) => 0,
        Err(e) => { eprintln!("{e}"); 1 }
    }
}

fn run(args: &[String]) -> anyhow::Result<()> {
    let [view, out, ..] = args else { anyhow::bail!("--shot needs a view and a file") };
    anyhow::ensure!(view == "gallery", "unknown view {view}");
    let option = |name: &str, default: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map_or(default, |v| v).to_string();
    let theme = match option("--theme", "dark").as_str() { "light" => theme::LIGHT, "hc" => aquatic(), _ => theme::DARK };
    let lang = if option("--lang", "en") == "vi" { Lang::Vi } else { Lang::En };
    let scale: f32 = option("--scale", "1").parse()?;
    let size = match option("--size", "").split_once('x') { Some((w, h)) => (w.parse()?, h.parse()?), None => gallery::SIZE };

    let text = TextEngine::new()?;
    let env = Env { text: &text, theme: &theme, lang };
    let (gallery, mut state) = (Gallery::new(), UiState::default());
    state.handle(env, size, Event::None, &mut |ui| gallery.ui(ui));
    Gallery::pose(&mut state);
    let mut draw = |c: Canvas| state.draw(env, size, c, &mut |ui| gallery.ui(ui));

    let px = |v: f32| (v * scale).round() as i32;
    let (width, height) = (px(size.0), px(size.1));
    // SAFETY: a memory DC of its own; what is copied to it goes nowhere.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut time = |r: RECT, times: u32| {
            let start = Instant::now();
            for _ in 0..times { canvas::paint(dc, r, scale, theme.window, &text, &mut draw); }
            start.elapsed().as_secs_f64() * 1000.0 / times as f64
        };
        let full = RECT { left: 0, top: 0, right: width, bottom: height };
        let row = RECT { left: px(24.0), top: px(76.0), right: px(814.0), bottom: px(120.0) };
        let (first, full, row) = (time(full, 1), time(full, 20), time(row, 50));
        let _ = DeleteDC(dc);
        let (private_ws, private) = memory();
        println!("{width}x{height}: first paint {first:.1} ms, full {full:.1} ms, one row {row:.2} ms, private working set {private_ws:.1} MB, private bytes {private:.1} MB");
    }
    let mut buf = image((width, height), scale, theme.window, &text, &mut draw);
    for p in buf.as_chunks_mut::<4>().0 { p.swap(0, 2); }
    image::save_buffer(out, &buf, width as u32, height as u32, image::ExtendedColorType::Rgba8)?;
    Ok(())
}

/// The whole window as BGRA.
fn image((w, h): (i32, i32), scale: f32, clear: Color, text: &TextEngine, draw: &mut dyn FnMut(Canvas)) -> Vec<u8> {
    let mut buf = vec![0; (w * h * 4) as usize];
    canvas::fill_all(&mut buf, clear);
    draw(Canvas::new(&mut buf, w, (0, 0), scale, text));
    buf
}

/// Private working set and private bytes in MB.
fn memory() -> (f64, f64) {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    // SAFETY: `m` is as large as `cb` says.
    unsafe { let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb); }
    let mb = |bytes: usize| bytes as f64 / 1048576.0;
    (mb(m.PrivateWorkingSetSize), mb(m.PrivateUsage))
}

/// The colours of the Windows contrast theme "Aquatic", as in the mockup.
fn aquatic() -> Theme {
    let c = |rgb| Color::new(rgb, 100);
    Theme::high_contrast(&SysColors { window: c(0x202020), window_text: c(0xFFFFFF), gray_text: c(0xA6A6A6), button_face: c(0x202020), button_text: c(0xFFFFFF), highlight: c(0x8EE3F0), highlight_text: c(0x263B50) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws the gallery whole, and in bands put together.
    fn draw_both(lang: Lang, theme: &Theme, scale: f32) -> (TextEngine, Vec<u8>, Vec<u8>) {
        let text = TextEngine::new().unwrap();
        let env = Env { text: &text, theme, lang };
        let (gallery, mut state) = (Gallery::new(), UiState::default());
        state.handle(env, gallery::SIZE, Event::None, &mut |ui| gallery.ui(ui));
        let mut draw = |c: Canvas| state.draw(env, gallery::SIZE, c, &mut |ui| gallery.ui(ui));
        let (w, h) = ((gallery::SIZE.0 * scale) as i32, (gallery::SIZE.1 * scale) as i32);
        let whole = image((w, h), scale, theme.window, &text, &mut draw);
        let mut bands = vec![0; whole.len()];
        canvas::fill_all(&mut bands, theme.window);
        for (i, band) in bands.chunks_mut(w as usize * 4 * 37).enumerate() { draw(Canvas::new(band, w, (0, i as i32 * 37), scale, &text)); }
        (text, whole, bands)
    }

    #[test]
    fn bands_and_one_piece_give_the_same_picture() {
        for scale in [1.0, 1.25] {
            let (_, whole, bands) = draw_both(Lang::Vi, &theme::LIGHT, scale);
            // tiny-skia rounds the edge of a curve a little differently where a band cuts it: single pixels in corners.
            let off = whole.iter().zip(&bands).filter(|(a, b)| a.abs_diff(**b) > 48).count();
            assert_eq!(off, 0, "bytes that differ at {scale}");
        }
    }

    /// Only the texts that are too long on purpose may lose a part. A control whose text is cut is too narrow.
    #[test]
    fn every_text_fits_its_box_in_both_languages() {
        for lang in [Lang::En, Lang::Vi] {
            let (text, ..) = draw_both(lang, &theme::DARK, 1.0);
            let mut cut = text.cut.take();
            cut.retain(|s| !s.ends_with(".jpg") && !s.ends_with(".png"));
            // "Off" beside it leaves too little in a nav item of 116; the real one is 224 wide.
            assert_eq!(cut, [lang.tr("Audio", "Âm thanh")]);
        }
    }
}
