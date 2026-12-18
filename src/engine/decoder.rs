use anyhow::{Context, Result};
use image::{DynamicImage, ImageReader};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ImageInfo { pub width: u32, pub height: u32, pub color_type: String }

fn has_ext(path: &Path, ext: &str) -> bool { path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) }
fn is_avif(path: &Path) -> bool { has_ext(path, "avif") }

pub fn decode(path: &Path) -> Result<DynamicImage> {
    // The `image` crate here has no AVIF/WebP decoder: av1oxide and libwebp decode those.
    if has_ext(path, "webp") {
        let bytes = std::fs::read(path).with_context(|| format!("Cannot open {}", path.display()))?;
        return webp::Decoder::new(&bytes).decode().map(|i| i.to_image()).with_context(|| format!("Cannot decode {}", path.display()));
    }
    if is_avif(path) {
        let bytes = std::fs::read(path).with_context(|| format!("Cannot open {}", path.display()))?;
        let d = av1oxide::avif::decode_rgba8(&bytes).map_err(|e| anyhow::anyhow!("Cannot decode {}: {e:?}", path.display()))?;
        return image::RgbaImage::from_raw(d.width, d.height, d.pixels).map(DynamicImage::ImageRgba8).context("Bad AVIF pixel buffer");
    }
    let reader = ImageReader::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
    let reader = reader.with_guessed_format().context("Cannot detect image format")?;
    reader.decode().with_context(|| format!("Cannot decode {}", path.display()))
}

pub fn dimensions(path: &Path) -> Result<(u32, u32)> {
    if is_avif(path) {
        let bytes = std::fs::read(path).with_context(|| format!("Cannot open {}", path.display()))?;
        let info = av1oxide::avif::parse_info(&bytes).map_err(|e| anyhow::anyhow!("Cannot read AVIF header: {e:?}"))?;
        return Ok((info.width, info.height));
    }
    let reader = ImageReader::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
    let reader = reader.with_guessed_format().context("Cannot detect image format")?;
    if has_ext(path, "webp") { let i = decode(path)?; return Ok((i.width(), i.height())); }
    reader.into_dimensions().with_context(|| format!("Cannot read dimensions for {}", path.display()))
}

pub fn inspect(path: &Path) -> Result<ImageInfo> {
    let image = decode(path)?;
    Ok(ImageInfo { width: image.width(), height: image.height(), color_type: format!("{:?}", image.color()) })
}
