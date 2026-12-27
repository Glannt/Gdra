use anyhow::{Context, Result};
use image::{codecs::png::{CompressionType, FilterType, PngEncoder}, DynamicImage, ImageEncoder, ImageFormat};
use crate::models::conversion::{Compression, ConversionSettings, OutputFormat};

pub fn encode(image: &DynamicImage, settings: &ConversionSettings) -> Result<Vec<u8>> {
    match settings.compression {
        // Lossless formats ignore quality: one encode is the answer.
        Compression::TargetKb(kb) if settings.format.lossy() => fit_target(kb as usize * 1024, |q| encode_bytes(image, settings, q)),
        _ => encode_bytes(image, settings, settings.quality),
    }
}

/// The output of the highest quality that is at most `limit` bytes (of quality 1 when none is). File size grows
/// about exponentially with quality, so each guess lies on a straight line through log(size) of the nearest known
/// qualities; when that did not halve the range, the next guess does. A result within 1 % of the limit is taken:
/// that is at most one step of quality away.
fn fit_target(limit: usize, mut encode: impl FnMut(u8) -> Result<Vec<u8>>) -> Result<Vec<u8>> {
    /// Typical growth of log(size) per step of quality, used until both sides are known.
    const SLOPE: f64 = 0.035;
    let log = |n: usize| (n.max(1) as f64).ln();
    let goal = log(limit);
    // `lo` fits, `hi` does not: (quality, log(size)), the size unknown (None) for the ends nobody encoded.
    let (mut lo, mut hi) = ((0.0, None), (101.0, None));
    let (mut q, mut last_range) = (75.0, f64::INFINITY);
    let mut best = None;
    loop {
        let bytes = encode(q as u8)?;
        let (fits, size) = (bytes.len() <= limit, bytes.len());
        if fits { lo = (q, Some(log(size))); } else { hi = (q, Some(log(size))); }
        if fits || q == 1.0 { best = Some(bytes); }
        let range = hi.0 - lo.0;
        if let Some(best) = best.take_if(|_| range <= 1.0 || fits && size >= limit - limit / 100) { return Ok(best); }
        let guess = match (lo.1, hi.1) {
            _ if range > last_range / 2.0 => (lo.0 + hi.0) / 2.0,
            (Some(l), Some(h)) => lo.0 + (goal - l) / (h - l) * range,
            (Some(l), None) => lo.0 + (goal - l) / SLOPE,
            (None, h) => hi.0 - (h.unwrap_or(goal) - goal) / SLOPE,
        };
        last_range = range;
        q = guess.round().clamp(lo.0 + 1.0, hi.0 - 1.0);
    }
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
mod tests {
    use super::*;

    /// The quality found by trying every one, or one step less, in fewer encodes than the 8 of a binary search.
    #[test]
    fn target_size_finds_the_best_quality_quickly() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([(x * y / 40) as u8, (x + y) as u8, ((x / 9 * 6) ^ (y / 7 * 9)) as u8])));
        let (mut total, mut cases) = (0, 0);
        for format in [OutputFormat::WebP, OutputFormat::Jpeg] {
            let s = ConversionSettings { format, ..Default::default() };
            let all: Vec<Vec<u8>> = (1..=100).map(|q| encode_bytes(&img, &s, q).unwrap()).collect();
            let limits = (0..100).step_by(3).flat_map(|i| [all[i].len() - 1, all[i].len() + 20]).chain([10, all[99].len() * 2]);
            for limit in limits {
                let mut calls = 0;
                let out = fit_target(limit, |q| { calls += 1; Ok(all[q as usize - 1].clone()) }).unwrap();
                let best = all.iter().rposition(|b| b.len() <= limit).unwrap_or(0);
                assert!(out.len() <= limit || out == all[0], "{format:?} over {limit}");
                assert!(out.len() >= all[best.saturating_sub(1)].len().min(all[best].len()), "{format:?} under {limit}: {} bytes, quality {} has {}", out.len(), best + 1, all[best].len());
                assert!(calls <= 10, "{format:?} under {limit}: {calls} encodes");
                total += calls;
                cases += 1;
            }
        }
        assert!(total <= cases * 6, "{total} encodes for {cases} limits");
    }

    #[test]
    fn transparent_becomes_white_in_jpeg() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 0, 0])));
        assert_eq!(on_white(&img).get_pixel(0, 0).0, [255, 255, 255]);
        let half = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 128])));
        assert_eq!(on_white(&half).get_pixel(0, 0).0, [127, 127, 127]);
    }
}
