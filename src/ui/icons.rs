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
    trash => "trash.svg", handle => "handle.svg", link => "link.svg",
    moon => "moon.svg", sun => "sun.svg", monitor => "monitor.svg", globe => "globe.svg",
}

/// The app icon (window, taskbar, tray) as RGBA pixels, rendered from `assets/app.svg` at `size` × `size`.
pub fn app_icon_rgba(size: u32) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_data(include_bytes!("../../assets/app.svg"), &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let s = size as f32 / tree.size().width();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pixmap.as_mut());
    // tiny-skia stores premultiplied alpha; icons want straight alpha.
    Some(pixmap.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_icon_renders() {
        let px = super::app_icon_rgba(32).expect("app.svg renders");
        assert_eq!(px.len(), 32 * 32 * 4);
        assert!(px.chunks(4).any(|p| p == [255, 255, 255, 255]), "white logo strokes");
        assert!(px.chunks(4).any(|p| p[3] == 255 && p[1] > p[0]), "green tile");
    }

    /// Sizes in `assets/app.ico`: small ones as 32-bit bitmaps (every Windows draws them), 256 as PNG.
    const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

    /// Writes `assets/app.ico` from `assets/app.svg` (the .exe icon; build.rs embeds it).
    /// Run after changing the SVG: `cargo test -- --ignored write_app_ico`.
    #[test]
    #[ignore]
    fn write_app_ico() {
        let images: Vec<Vec<u8>> = ICO_SIZES.iter().map(|&n| {
            let rgba = super::app_icon_rgba(n).unwrap();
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
