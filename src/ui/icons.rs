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
    upload => "upload.svg", sliders => "sliders.svg", eye => "eye.svg",
    download => "download.svg", folder => "folder.svg", info => "info.svg", close => "close.svg",
    trash => "trash.svg", handle => "handle.svg", link => "link.svg",
    moon => "moon.svg", sun => "sun.svg", monitor => "monitor.svg", globe => "globe.svg",
}
