use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use crate::{engine::{decoder, encoder}, models::conversion::{Compression, ConversionSettings, OutputFormat}};

#[derive(Debug, Clone)]
pub struct ConversionResult { pub output_path: PathBuf, pub input_bytes: u64, pub output_bytes: u64, pub width: u32, pub height: u32 }

pub fn convert_one(input: &Path, settings: &ConversionSettings) -> Result<ConversionResult> {
    let input_meta = std::fs::metadata(input).with_context(|| format!("Cannot read {}", input.display()))?;
    let mut decoded = decoder::decode(input)?;
    let width = decoded.width(); let height = decoded.height();
    if settings.max_width.is_some() || settings.max_height.is_some() {
        let max_w = settings.max_width.unwrap_or(u32::MAX);
        let max_h = settings.max_height.unwrap_or(u32::MAX);
        if width > max_w || height > max_h { decoded = decoded.thumbnail(max_w, max_h); }
    }
    // A size target never allows an output bigger than the input.
    let mut settings = settings.clone();
    let input_format = OutputFormat::of_path(input);
    if settings.format == OutputFormat::Same { settings.format = input_format; }
    if let Compression::TargetKb(kb) = settings.compression {
        settings.compression = Compression::TargetKb(kb.min((input_meta.len() / 1024).max(1) as u32));
    }
    let settings = &settings;
    let output = output_path(input, settings)?;
    if output.exists() && !settings.overwrite { bail!("Output already exists: {}", output.display()); }
    encoder::encode(&decoded, &output, settings)?;
    let mut output_bytes = std::fs::metadata(&output)?.len();
    // Compressing into the same format must never grow the file: keep the original bytes instead.
    // Only for files that scan clean: the re-encoded output is the safe (payload-free) copy.
    if settings.format == input_format && output_bytes > input_meta.len() && (width, height) == (decoded.width(), decoded.height())
        && crate::security::scan(input, &Default::default()).verdict == crate::security::Verdict::Clean {
        std::fs::copy(input, &output).with_context(|| format!("Cannot write {}", output.display()))?;
        output_bytes = input_meta.len();
    }
    Ok(ConversionResult { output_path: output, input_bytes: input_meta.len(), output_bytes, width, height })
}

fn output_path(input: &Path, settings: &ConversionSettings) -> Result<PathBuf> {
    let parent = settings.output_dir.as_ref().map(PathBuf::from)
        .or_else(|| input.parent().map(|p| p.join("converted")))
        .unwrap_or_else(|| PathBuf::from("converted"));
    let stem = input.file_stem().context("Input file has no file name")?;
    Ok(parent.join(stem).with_extension(settings.format.extension()))
}
