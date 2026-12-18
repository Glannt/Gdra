use anyhow::Result;
use image::RgbaImage;
use std::path::Path;
use crate::{engine::{decoder, processor}, models::conversion::ConversionSettings};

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

/// Runs the real conversion pipeline into `scratch` so size and quality match what "Compress" will produce.
pub fn render(input: &Path, settings: &ConversionSettings, scratch: &Path) -> Result<PreviewOutput> {
    // shortcut: the input is decoded twice (here and in convert_one); fine for one selected image.
    let original = decoder::decode(input)?;
    let mut s = settings.clone();
    s.output_dir = Some(scratch.to_path_buf());
    s.overwrite = true;
    let result = processor::convert_one(input, &s);
    let compressed = result.as_ref().ok().and_then(|r| decoder::decode(&r.output_path).ok());
    let _ = std::fs::remove_dir_all(scratch);
    let result = result?;
    let (w, h) = (original.width(), original.height());
    let output_size = compressed.as_ref().map(|c| (c.width(), c.height()))
        .unwrap_or_else(|| fit_within(w, h, settings.max_width, settings.max_height));
    Ok(PreviewOutput {
        original: original.thumbnail(MAX_SIDE, MAX_SIDE).to_rgba8(),
        compressed: compressed.map(|c| c.thumbnail(MAX_SIDE, MAX_SIDE).to_rgba8()),
        input_bytes: result.input_bytes,
        output_bytes: result.output_bytes,
        original_size: (w, h),
        output_size,
    })
}

/// Size after `processor`'s optional downscale (aspect ratio kept, never upscaled).
pub fn fit_within(w: u32, h: u32, max_w: Option<u32>, max_h: Option<u32>) -> (u32, u32) {
    let (mw, mh) = (max_w.unwrap_or(u32::MAX), max_h.unwrap_or(u32::MAX));
    if w <= mw && h <= mh { return (w, h); }
    let scale = (mw as f64 / w as f64).min(mh as f64 / h as f64);
    (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1))
}
