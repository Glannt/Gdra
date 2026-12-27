use anyhow::Result;
use image::RgbaImage;
use std::path::Path;
use crate::{domain::conversion::ConversionSettings, engine::{decoder, pipeline}};

/// Longest side of the images handed to the UI; keeps GPU textures small.
pub const MAX_SIDE: u32 = 1400;

pub struct PreviewOutput {
    pub original: RgbaImage,
    /// None if the encoded output could not be decoded back.
    pub compressed: Option<RgbaImage>,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub original_size: (u32, u32),
    pub output_size: (u32, u32),
}

/// Runs the real conversion pipeline up to the finished bytes, so size and quality match what "Compress" will
/// produce. Writes nothing.
pub fn render(input: &Path, settings: &ConversionSettings) -> Result<PreviewOutput> {
    let source = pipeline::load(input)?;
    let (w, h) = (source.image.width(), source.image.height());
    let original = source.image.thumbnail(MAX_SIDE, MAX_SIDE).to_rgba8();
    let input_bytes = source.bytes.len() as u64;
    let (format, bytes) = pipeline::encode(source, settings, None, true)?;
    let compressed = decoder::decode_bytes(&Path::new("preview").with_extension(format.extension()), &bytes).ok();
    let output_size = compressed.as_ref().map(|c| (c.width(), c.height()))
        .unwrap_or_else(|| fit_within(w, h, settings.max_width, settings.max_height));
    Ok(PreviewOutput {
        original,
        compressed: compressed.map(|c| c.thumbnail(MAX_SIDE, MAX_SIDE).to_rgba8()),
        input_bytes,
        output_bytes: bytes.len() as u64,
        original_size: (w, h),
        output_size,
    })
}

/// Size after `pipeline`'s optional downscale (aspect ratio kept, never upscaled).
pub fn fit_within(w: u32, h: u32, max_w: Option<u32>, max_h: Option<u32>) -> (u32, u32) {
    let (mw, mh) = (max_w.unwrap_or(u32::MAX), max_h.unwrap_or(u32::MAX));
    if w <= mw && h <= mh { return (w, h); }
    let scale = (mw as f64 / w as f64).min(mh as f64 / h as f64);
    (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1))
}
