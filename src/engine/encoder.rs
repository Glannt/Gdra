use anyhow::{Context, Result};
use image::{codecs::png::{CompressionType, FilterType, PngEncoder}, DynamicImage, ImageEncoder, ImageFormat};
use std::path::Path;
use crate::models::conversion::{Compression, ConversionSettings, OutputFormat};

pub fn encode(image: &DynamicImage, output: &Path, settings: &ConversionSettings) -> Result<()> {
    if let Some(parent) = output.parent() { std::fs::create_dir_all(parent)?; }
    let bytes = match settings.compression {
        Compression::TargetKb(kb) => fit_target(image, settings, kb as usize * 1024)?,
        _ => encode_bytes(image, settings, settings.quality)?,
    };
    std::fs::write(output, &bytes).with_context(|| format!("Cannot write {}", output.display()))
}

/// Binary search for the highest quality whose output is at most `limit` bytes.
fn fit_target(image: &DynamicImage, settings: &ConversionSettings, limit: usize) -> Result<Vec<u8>> {
    // Lossless formats ignore quality: one encode is the answer.
    if !settings.format.lossy() { return encode_bytes(image, settings, 100); }
    let (mut lo, mut hi) = (1u8, 100u8);
    let mut best = encode_bytes(image, settings, 1)?;
    if best.len() > limit { return Ok(best); }
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let bytes = encode_bytes(image, settings, mid)?;
        if bytes.len() <= limit { best = bytes; lo = mid; } else { hi = mid - 1; }
    }
    Ok(best)
}

pub fn encode_bytes(image: &DynamicImage, settings: &ConversionSettings, quality: u8) -> Result<Vec<u8>> {
    let smallest = settings.compression == Compression::Smallest;
    match settings.format {
        OutputFormat::WebP => {
            // libwebp takes 8-bit RGB(A) only: 16-bit, grayscale and float images are flattened first.
            let flat = match image {
                DynamicImage::ImageRgb8(_) | DynamicImage::ImageRgba8(_) => std::borrow::Cow::Borrowed(image),
                _ if image.color().has_alpha() => std::borrow::Cow::Owned(DynamicImage::ImageRgba8(image.to_rgba8())),
                _ => std::borrow::Cow::Owned(DynamicImage::ImageRgb8(image.to_rgb8())),
            };
            let encoder = webp::Encoder::from_image(&flat).map_err(|e| anyhow::anyhow!("{e}"))?;
            let mut config = webp::WebPConfig::new().map_err(|_| anyhow::anyhow!("Cannot init WebP config"))?;
            config.quality = quality as f32;
            config.method = if smallest { 6 } else { 4 };
            let lossy = encoder.encode_advanced(&config).map_err(|e| anyhow::anyhow!("WebP encoding failed: {e:?}"))?.to_vec();
            // shortcut: lossless is only tried up to 8 MP (an 8K photo took ~170 s for no gain); use a content heuristic if graphics above that matter.
            if !smallest || image.width() as u64 * image.height() as u64 > 8_000_000 { return Ok(lossy); }
            // Graphics/screenshots often shrink more losslessly; keep whichever is smaller.
            config.lossless = 1; config.quality = 100.0;
            let lossless = encoder.encode_advanced(&config).map_err(|e| anyhow::anyhow!("WebP encoding failed: {e:?}"))?.to_vec();
            Ok(if lossless.len() < lossy.len() { lossless } else { lossy })
        }
        OutputFormat::Avif => {
            let mut out = Vec::new();
            let rgba = image.to_rgba8();
            // Speed 1 is several times slower than 2 for ~1-2% smaller files.
            let speed = if smallest { 2 } else { settings.avif_speed.clamp(1, 10) };
            image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut out, speed, quality.clamp(1, 100))
                .with_num_threads(None) // rayon: shares the batch worker pool, uses all cores for one big image
                .write_image(rgba.as_raw(), rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
                .context("AVIF encoding failed")?;
            Ok(out)
        }
        OutputFormat::Jpeg => {
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100))
                .encode_image(&on_white(image)).context("JPEG encoding failed")?;
            Ok(out)
        }
        OutputFormat::Png => {
            let mut out = Vec::new();
            let level = if smallest { CompressionType::Best } else { CompressionType::Default };
            image.write_with_encoder(PngEncoder::new_with_quality(&mut out, level, FilterType::Adaptive)).context("PNG encoding failed")?;
            Ok(out)
        }
        OutputFormat::Same => anyhow::bail!("Output format was not resolved"),
        other => {
            // ICO entries are at most 256 px; the other formats take any RGBA8 image.
            let rgba = DynamicImage::ImageRgba8(if other == OutputFormat::Ico { image.thumbnail(256, 256).to_rgba8() } else { image.to_rgba8() });
            let fmt = match other { OutputFormat::Bmp => ImageFormat::Bmp, OutputFormat::Tiff => ImageFormat::Tiff, OutputFormat::Gif => ImageFormat::Gif,
                OutputFormat::Ico => ImageFormat::Ico, OutputFormat::Tga => ImageFormat::Tga, _ => ImageFormat::Qoi };
            let mut out = std::io::Cursor::new(Vec::new());
            rgba.write_to(&mut out, fmt).with_context(|| format!("{} encoding failed", other.label()))?;
            Ok(out.into_inner())
        }
    }
}

/// JPEG has no alpha. Dropping it would show whatever colour hides under transparent pixels (often black), so
/// transparent areas are laid on white, like a page.
fn on_white(image: &DynamicImage) -> image::RgbImage {
    if !image.color().has_alpha() { return image.to_rgb8(); }
    let rgba = image.to_rgba8();
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y);
        let a = p[3] as u32;
        image::Rgb(std::array::from_fn(|i| ((p[i] as u32 * a + 255 * (255 - a) + 127) / 255) as u8))
    })
}

#[cfg(test)]
mod jpeg_tests {
    use super::*;

    #[test]
    fn transparent_becomes_white_in_jpeg() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 0, 0])));
        assert_eq!(on_white(&img).get_pixel(0, 0).0, [255, 255, 255]);
        let half = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 128])));
        assert_eq!(on_white(&half).get_pixel(0, 0).0, [127, 127, 127]);
    }
}
