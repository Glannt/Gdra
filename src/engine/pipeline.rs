//! The only path from image file to image file: read once, scan, decode, edit, encode, check, write to a temp file,
//! publish. No input is ever replaced (see `output::Replace`).
use super::{decoder, edit, encoder};
use crate::{domain::{conversion::{Compression, ConversionSettings, OutputFormat}, output::{Replace, Temp}, reason::Reason, registry::EditParams}, security::{self, Verdict}};
use anyhow::{anyhow, bail, ensure, Context, Error, Result};
use image::{DynamicImage, ImageError, ImageFormat};
use std::{borrow::Cow, io::ErrorKind, path::{Path, PathBuf}};

pub struct Plan<'a> {
    pub settings: &'a ConversionSettings,
    /// Rotate, resize and so on; the format and quality in here are not used, `settings` has them.
    pub edit: Option<&'a EditParams>,
    pub dir: &'a Path,
    /// Name of the result without extension; " (2)" is added when it is taken.
    pub stem: &'a str,
    /// The original bytes win when the same format came out larger (see `encode`).
    pub keep_smaller: bool,
    pub replace: Option<&'a Replace>,
    /// Called for each folder that was not there and is made, the highest first: 0 is `dir`, 1 the one above it, and so on.
    pub made: &'a dyn Fn(usize),
}

/// The result is the new file.
pub fn run(input: &Path, plan: &Plan) -> Result<PathBuf> {
    let source = load(input)?;
    let (format, bytes) = encode(source, plan.settings, plan.edit, plan.keep_smaller)?;
    check(&bytes, format)?;
    let missing = plan.dir.ancestors().take_while(|d| matches!(d.try_exists(), Ok(false))).count();
    for up in (0..missing).rev() {
        // Another file may have made it since.
        if plan.dir.ancestors().nth(up).is_some_and(|d| std::fs::create_dir(d).is_ok()) { (plan.made)(up); }
    }
    std::fs::create_dir_all(plan.dir).map_err(|e| {
        let text = format!("Cannot create {}: {e}", plan.dir.display());
        // A folder that is there is no error.
        anyhow!(if e.kind() == ErrorKind::AlreadyExists { Reason::FolderIsFile.text(&text) } else { text })
    })?;
    let temp = Temp::new(plan.dir)?;
    std::fs::write(temp.path(), &bytes)?;
    Ok(match plan.replace {
        Some(r) => temp.publish_replacing(plan.dir, plan.stem, format.extension(), r)?,
        None => temp.publish(plan.dir, plan.stem, format.extension())?,
    })
}

/// `run` as the Images page needs it: into the chosen folder, or `converted` next to the input, under the same name.
/// `made`: see `Plan`.
pub fn convert(input: &Path, settings: &ConversionSettings, replace: Option<&Replace>, made: &dyn Fn(usize)) -> Result<PathBuf> {
    let stem = input.file_stem().context("Input file has no file name")?.to_string_lossy();
    run(input, &Plan { settings, edit: None, dir: &settings.folder(input), stem: &stem, keep_smaller: true, replace, made })
}

/// An input that passed the scan, with its pixels.
pub struct Source<'a> {
    pub image: Cow<'a, DynamicImage>,
    pub bytes: Cow<'a, [u8]>,
    clean: bool,
    path: &'a Path,
}

/// The built-in scan runs on the bytes that are decoded: a file judged malicious never reaches a decoder.
pub fn load(input: &Path) -> Result<Source<'_>> {
    let cannot_read = || format!("Cannot read {}", input.display());
    ensure!(std::fs::metadata(input).with_context(cannot_read)?.len() <= security::MAX_BYTES, Reason::TooLarge.key());
    let bytes = std::fs::read(input).with_context(cannot_read)?;
    let report = security::scan_loaded(input, &bytes);
    if report.verdict == Verdict::Malicious {
        bail!(Reason::Blocked.text(&report.findings.iter().map(|f| f.en).collect::<Vec<_>>().join("; ")));
    }
    let image = decoder::decode_bytes(input, &bytes).map_err(|e| {
        let limit = e.chain().any(|c| matches!(c.downcast_ref(), Some(ImageError::Limits(_))));
        because(if limit { Reason::NoMemory } else { Reason::Damaged }, e)
    })?;
    Ok(Source { image: Cow::Owned(image), bytes: bytes.into(), clean: report.verdict == Verdict::Clean, path: input })
}

fn because(r: Reason, e: Error) -> Error { anyhow!(r.text(&format!("{e:#}"))) }

impl Source<'_> {
    /// For another `encode` of the same input.
    pub fn share(&self) -> Source<'_> {
        Source { image: Cow::Borrowed(&self.image), bytes: Cow::Borrowed(&self.bytes), clean: self.clean, path: self.path }
    }

    /// The file really holds this format, not only by its name (an SVG counts as PNG by name).
    fn is(&self, format: OutputFormat) -> bool {
        match image::guess_format(&self.bytes) {
            Ok(f) => f.extensions_str().contains(&format.extension()),
            Err(_) => self.path.extension().is_some_and(|e| e.eq_ignore_ascii_case(format.extension())),
        }
    }
}

/// The finished bytes and their format. With `keep_smaller`, compressing into the same format at the same size never
/// grows the file: the original bytes are returned instead. Only for files that scan clean, because the re-encoded
/// output is the safe (payload-free) copy. Pixels that are no longer needed are freed on the way.
pub fn encode<'a>(source: Source<'a>, settings: &ConversionSettings, edit: Option<&EditParams>, keep_smaller: bool) -> Result<(OutputFormat, Cow<'a, [u8]>)> {
    let mut settings = settings.clone();
    if settings.format == OutputFormat::Same { settings.format = OutputFormat::of_path(source.path); }
    // A size target never allows an output bigger than the input.
    if let Compression::TargetKb(kb) = settings.compression {
        settings.compression = Compression::TargetKb(kb.min((source.bytes.len() / 1024).max(1) as u32));
    }
    let may_keep = keep_smaller && source.clean && edit.is_none() && source.is(settings.format);
    let Source { mut image, bytes: original, .. } = source;
    let size = (image.width(), image.height());
    if let Some(p) = edit { image = Cow::Owned(edit::apply(image.into_owned(), p)); }
    let (max_w, max_h) = (settings.max_width.unwrap_or(u32::MAX), settings.max_height.unwrap_or(u32::MAX));
    if image.width() > max_w || image.height() > max_h { image = Cow::Owned(image.thumbnail(max_w, max_h)); }
    let max = settings.format.max_side();
    ensure!(image.width().max(image.height()) <= max, Reason::TooLargeForFormat.text(&format!("{} ≤ {max} px", settings.format.label())));
    let bytes = encoder::encode(&image, &settings).map_err(|e| because(Reason::ConversionFailed, e))?;
    let keep = may_keep && bytes.len() > original.len() && size == (image.width(), image.height());
    Ok((settings.format, if keep { original } else { bytes.into() }))
}

/// The result must open again before anything is published. Runs after the input pixels are freed.
fn check(bytes: &[u8], format: OutputFormat) -> Result<()> {
    let ok = match format {
        OutputFormat::WebP => webp::Decoder::new(bytes).decode().is_some(),
        OutputFormat::Avif => av1oxide::avif::parse_info(bytes).is_ok(),
        _ => ImageFormat::from_extension(format.extension()).is_some_and(|f| image::load_from_memory_with_format(bytes, f).is_ok()),
    };
    ensure!(ok, Reason::BadOutput.key());
    Ok(())
}
