//! White-stroke SVG icons from assets/icons, tinted at draw time.
use eframe::egui::{include_image, ImageSource};

macro_rules! icons {
    ($($name:ident => $file:literal),* $(,)?) => {
        $(pub fn $name() -> ImageSource<'static> { include_image!(concat!("../../assets/icons/", $file)) })*
    };
}

icons! {
    image => "image.svg", compress => "compress.svg", convert => "convert.svg", layers => "layers.svg",
    zap => "zap.svg", shield => "shield.svg", settings => "settings.svg", archive => "archive.svg", edit => "edit.svg",
    upload => "upload.svg", logo => "logo.svg", sliders => "sliders.svg", eye => "eye.svg",
    download => "download.svg", folder => "folder.svg", info => "info.svg", close => "close.svg",
    trash => "trash.svg", handle => "handle.svg", grip => "grip.svg", link => "link.svg",
    moon => "moon.svg", sun => "sun.svg", monitor => "monitor.svg",
}

/// The app icon (window, taskbar, tray) as RGBA pixels at `size` × `size`, scaled from `assets/app.png` (512 px).
pub fn app_icon_rgba(size: u32) -> Option<Vec<u8>> {
    let img = image::load_from_memory_with_format(include_bytes!("../../assets/app.png"), image::ImageFormat::Png).ok()?;
    Some(img.resize_exact(size, size, image::imageops::FilterType::Lanczos3).into_rgba8().into_raw())
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_icon_renders() {
        let px = super::app_icon_rgba(32).expect("app.png decodes");
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0, "transparent corner");
        assert!(px.chunks(4).any(|p| p[3] == 255 && p[0] > 240), "white tile");
        assert!(px.chunks(4).any(|p| p[3] == 255 && p[0] < 60), "dark logo");
    }

    /// Sizes in `assets/app.ico`: small ones as 32-bit bitmaps (every Windows draws them), 256 as PNG.
    const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

    /// Builds `assets/app.png` (512 px) from the logo artwork `assets/logo-source.png` (black on white):
    /// the drawing, cropped and kept dark with smooth edges, centred on a white rounded tile so it reads on
    /// dark and light taskbars alike.
    fn write_app_png() {
        let dir = env!("CARGO_MANIFEST_DIR");
        // Flatten onto white first: the artwork may be black on white or black on transparent.
        let rgba = image::open(format!("{dir}/assets/logo-source.png")).unwrap().into_rgba8();
        let src = image::GrayImage::from_fn(rgba.width(), rgba.height(), |x, y| {
            let p = rgba.get_pixel(x, y);
            let l = (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
            image::Luma([(255 - p[3] as u32 * (255 - l) / 255) as u8])
        });
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (x, y, p) in src.enumerate_pixels() {
            if p[0] < 215 { x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y); }
        }
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        const N: u32 = 512;
        let fit = N as f32 * 0.80 / w.max(h) as f32;
        let (gw, gh) = ((w as f32 * fit).round() as u32, (h as f32 * fit).round() as u32);
        let glyph = image::imageops::resize(&image::imageops::crop_imm(&src, x0, y0, w, h).to_image(), gw, gh, image::imageops::FilterType::Lanczos3);
        let (ox, oy) = ((N - gw) / 2, (N - gh) / 2);
        let r = N as f32 * 0.22;
        let mut out = image::RgbaImage::new(N, N);
        for (x, y, p) in out.enumerate_pixels_mut() {
            // Rounded-square coverage with a 1 px soft edge.
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (r - cx).max(cx - (N as f32 - r)).max(0.0);
            let dy = (r - cy).max(cy - (N as f32 - r)).max(0.0);
            let tile = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let inside = x >= ox && y >= oy && x < ox + gw && y < oy + gh;
            let v = if inside { glyph.get_pixel(x - ox, y - oy)[0].max(17) } else { 255 };
            *p = image::Rgba([v, v, v, (tile * 255.0).round() as u8]);
        }
        out.save(format!("{dir}/assets/app.png")).unwrap();
    }

    /// Writes `assets/app.png` and `assets/app.ico` (the .exe icon; build.rs embeds it) from `assets/logo-source.png`.
    /// Run after changing the artwork: `cargo test -- --ignored write_app_ico`, then build again.
    #[test]
    #[ignore]
    fn write_app_ico() {
        write_app_png();
        let images: Vec<Vec<u8>> = ICO_SIZES.iter().map(|&n| {
            // The PNG just written, not the copy compiled into this test binary.
            let rgba = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.png")).unwrap().resize_exact(n, n, image::imageops::FilterType::Lanczos3).into_rgba8().into_raw();
            if n == 256 {
                let mut png = Vec::new();
                image::RgbaImage::from_raw(n, n, rgba).unwrap().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
                return png;
            }
            // BITMAPINFOHEADER (height doubled for the AND mask), BGRA rows bottom-up, then an all-zero AND mask.
            let mut d = Vec::new();
            for v in [40u32, n, 2 * n] { d.extend(v.to_le_bytes()); }
            d.extend(1u16.to_le_bytes());
            d.extend(32u16.to_le_bytes());
            d.extend([0u8; 24]);
            for y in (0..n).rev() {
                for x in 0..n {
                    let p = &rgba[((y * n + x) * 4) as usize..][..4];
                    d.extend([p[2], p[1], p[0], p[3]]);
                }
            }
            d.extend(vec![0u8; (n.div_ceil(32) * 4 * n) as usize]);
            d
        }).collect();
        let mut ico = Vec::new();
        for v in [0u16, 1, images.len() as u16] { ico.extend(v.to_le_bytes()); }
        let mut offset = 6 + 16 * images.len() as u32;
        for (&n, img) in ICO_SIZES.iter().zip(&images) {
            let side = if n >= 256 { 0 } else { n as u8 };
            ico.extend([side, side, 0, 0]);
            ico.extend(1u16.to_le_bytes());
            ico.extend(32u16.to_le_bytes());
            ico.extend((img.len() as u32).to_le_bytes());
            ico.extend(offset.to_le_bytes());
            offset += img.len() as u32;
        }
        for img in &images { ico.extend(img); }
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.ico"), ico).unwrap();
    }

    #[test]
    fn app_ico_is_valid() {
        let ico = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.ico")).expect("assets/app.ico exists");
        let le16 = |o: usize| u16::from_le_bytes([ico[o], ico[o + 1]]);
        let le32 = |o: usize| u32::from_le_bytes(ico[o..o + 4].try_into().unwrap());
        assert_eq!((le16(0), le16(2), le16(4) as usize), (0, 1, ICO_SIZES.len()));
        for k in 0..ICO_SIZES.len() {
            let e = 6 + 16 * k;
            let (len, off) = (le32(e + 8) as usize, le32(e + 12) as usize);
            assert!(off + len <= ico.len(), "entry {k} inside the file");
        }
        let last = 6 + 16 * (ICO_SIZES.len() - 1);
        assert_eq!(&ico[le32(last + 12) as usize..][..4], b"\x89PNG", "256 px frame is PNG");
    }
}
