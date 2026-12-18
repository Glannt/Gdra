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
}
