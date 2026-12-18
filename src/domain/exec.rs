//! What each operation does to one item (or to the whole selection for Zip). Every new file goes
//! through `output::Temp` (written, validated, then published without replacing anything).
use super::{context::{FileKind, Item}, output::{self, Temp}, registry::Op};
use crate::{engine::{decoder, encoder}, models::conversion::{ConversionSettings, OutputFormat}};
use image::DynamicImage;
use std::{io::Write, path::{Path, PathBuf}, time::SystemTime};

/// Enough to undo safely later: the file must still be exactly what we produced.
#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    /// A file or folder we created: goes to the Recycle Bin.
    Created { path: PathBuf, size: u64, modified: Option<SystemTime> },
    /// A move we made: goes back to `from` if that name is still free.
    Moved { from: PathBuf, to: PathBuf, size: u64, modified: Option<SystemTime> },
}

impl Undo {
    pub fn created(path: &Path) -> Self {
        let m = std::fs::metadata(path).ok();
        Self::Created { path: path.to_path_buf(), size: m.as_ref().map_or(0, |m| m.len()), modified: m.and_then(|m| m.modified().ok()) }
    }
}

pub type Outcome = Result<(PathBuf, Undo), String>;

/// Per-file operations. `dest` is the folder picked for Copy to / Move to; `suffix` names tool outputs
/// ("photo-rotated.png"), already in the UI language.
pub fn run(op: Op, item: &Item, dest: Option<&Path>, suffix: &str) -> Outcome {
    let dir = item.path.parent().ok_or("No parent folder")?;
    let stem = item.path.file_stem().map_or_else(|| item.name.clone(), |s| s.to_string_lossy().into_owned());
    match op {
        Op::Convert(f) => image_op(&item.path, dir, &stem, f, 90, |i| i),
        Op::Rotate(deg) => same_format(item, dir, &format!("{stem}-{suffix}"), 90, move |i| match deg { 90 => i.rotate90(), 180 => i.rotate180(), _ => i.rotate270() }),
        Op::Flip(h) => same_format(item, dir, &format!("{stem}-{suffix}"), 90, move |i| if h { i.fliph() } else { i.flipv() }),
        Op::Grayscale => same_format(item, dir, &format!("{stem}-{suffix}"), 90, |i| DynamicImage::ImageLuma8(i.to_luma8())),
        Op::Compress(q) => same_format(item, dir, &format!("{stem}-{suffix}"), q, |i| i),
        Op::CopyTo => copy_to(item, dest.ok_or("No destination")?),
        Op::MoveTo => move_to(item, dest.ok_or("No destination")?),
        Op::Reveal | Op::CopyPath | Op::CopyName | Op::Terminal | Op::Zip => Err("Not a per-file job".into()),
    }
}

fn same_format(item: &Item, dir: &Path, stem: &str, quality: u8, f: impl FnOnce(DynamicImage) -> DynamicImage) -> Outcome {
    image_op(&item.path, dir, stem, OutputFormat::of_path(&item.path), quality, f)
}

fn image_op(input: &Path, dir: &Path, stem: &str, format: OutputFormat, quality: u8, f: impl FnOnce(DynamicImage) -> DynamicImage) -> Outcome {
    // Same static scan as the Security tab: a file judged malicious is never handed to a decoder.
    let report = crate::security::scan(input, &Default::default());
    if report.verdict == crate::security::Verdict::Malicious {
        return Err(format!("Blocked: {}", report.findings.iter().map(|f| f.en).collect::<Vec<_>>().join("; ")));
    }
    let img = f(decoder::decode(input).map_err(|e| format!("{e:#}"))?);
    let settings = ConversionSettings { format, quality, ..Default::default() };
    let bytes = encoder::encode_bytes(&img, &settings, quality).map_err(|e| format!("{e:#}"))?;
    validate(&bytes, format)?;
    let temp = Temp::new(dir).map_err(|e| e.to_string())?;
    std::fs::write(temp.path(), &bytes).map_err(|e| e.to_string())?;
    let out = temp.publish(dir, stem, format.extension()).map_err(|e| e.to_string())?;
    Ok((out.clone(), Undo::created(&out)))
}

/// OUTPUT_VALIDATION_FAILED: the encoded bytes must decode again before anything is published.
fn validate(bytes: &[u8], format: OutputFormat) -> Result<(), String> {
    let ok = match format {
        OutputFormat::WebP => webp::Decoder::new(bytes).decode().is_some(),
        OutputFormat::Avif => av1oxide::avif::parse_info(bytes).is_ok(),
        _ => image::load_from_memory(bytes).is_ok(),
    };
    if ok { Ok(()) } else { Err("Output failed validation".into()) }
}

fn split_name(item: &Item) -> (String, String) {
    if item.kind == FileKind::Folder { return (item.name.clone(), String::new()); }
    let p = Path::new(&item.name);
    (p.file_stem().map_or_else(|| item.name.clone(), |s| s.to_string_lossy().into_owned()),
     p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default())
}

fn copy_to(item: &Item, dest: &Path) -> Outcome {
    let (stem, ext) = split_name(item);
    // Copy into a temp name in the destination, then publish: a half-copied file never shows under the real name.
    let temp = dest.join(format!(".gdra-copy-{}-{}", std::process::id(), item.name));
    let copied = if item.kind == FileKind::Folder { copy_dir(&item.path, &temp) } else { std::fs::copy(&item.path, &temp).map(|_| ()) };
    if let Err(e) = copied { let _ = remove_any(&temp); return Err(e.to_string()); }
    match output::publish_free(&temp, dest, &stem, &ext) {
        Ok(out) => Ok((out.clone(), Undo::created(&out))),
        Err(e) => { let _ = remove_any(&temp); Err(e.to_string()) }
    }
}

fn move_to(item: &Item, dest: &Path) -> Outcome {
    let (stem, ext) = split_name(item);
    if item.path.parent() == Some(dest) { return Err("Already in that folder".into()); }
    let out = output::publish_free(&item.path, dest, &stem, &ext).map_err(|e| e.to_string())?;
    let m = std::fs::metadata(&out).ok();
    Ok((out.clone(), Undo::Moved { from: item.path.clone(), to: out, size: m.as_ref().map_or(0, |m| m.len()), modified: m.and_then(|m| m.modified().ok()) }))
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        // Links are skipped: following them could copy data from outside the folder the user picked.
        let t = e.file_type()?;
        if t.is_dir() { copy_dir(&e.path(), &to.join(e.file_name()))?; } else if t.is_file() { std::fs::copy(e.path(), to.join(e.file_name()))?; }
    }
    Ok(())
}

fn remove_any(p: &Path) -> std::io::Result<()> { if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) } }

/// All items into one .zip next to the first item (Aggregate, ordered as selected).
pub fn zip(items: &[Item]) -> Outcome {
    let first = items.first().ok_or("No files")?;
    let dir = first.path.parent().ok_or("No parent folder")?;
    let stem = if items.len() == 1 { split_name(first).0 } else { "Archive".to_string() };
    let temp = Temp::new(dir).map_err(|e| e.to_string())?;
    {
        let file = std::fs::File::create(temp.path()).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for item in items { add_to_zip(&mut zip, &item.path, &item.name, opts).map_err(|e| e.to_string())?; }
        zip.finish().map_err(|e| e.to_string())?;
    }
    let out = temp.publish(dir, &stem, "zip").map_err(|e| e.to_string())?;
    Ok((out.clone(), Undo::created(&out)))
}

fn add_to_zip(zip: &mut zip::ZipWriter<std::fs::File>, path: &Path, name: &str, opts: zip::write::SimpleFileOptions) -> zip::result::ZipResult<()> {
    let t = std::fs::symlink_metadata(path)?.file_type();
    if t.is_dir() {
        zip.add_directory(format!("{name}/"), opts)?;
        for e in std::fs::read_dir(path)? {
            let e = e?;
            add_to_zip(zip, &e.path(), &format!("{name}/{}", e.file_name().to_string_lossy()), opts)?;
        }
    } else if t.is_file() {
        zip.start_file(name, opts)?;
        zip.write_all(&std::fs::read(path)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::context::FileContext;

    #[test]
    fn convert_keeps_source_and_names_safely() {
        let dir = std::env::temp_dir().join(format!("gdra-exec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("pic.png");
        image::RgbImage::from_pixel(8, 6, image::Rgb([200, 10, 10])).save(&src).unwrap();
        std::fs::write(dir.join("pic.jpg"), b"someone else's file").unwrap();
        let before = std::fs::read(&src).unwrap();
        let ctx = FileContext::new([src.clone()]);
        let (out, undo) = run(Op::Convert(OutputFormat::Jpeg), &ctx.items[0], None, "").unwrap();
        assert_eq!(out, dir.join("pic (2).jpg"));
        assert_eq!(std::fs::read(&src).unwrap(), before, "source unchanged");
        assert_eq!(std::fs::read(dir.join("pic.jpg")).unwrap(), b"someone else's file");
        assert!(matches!(undo, Undo::Created { .. }));
        let (rot, _) = run(Op::Rotate(90), &ctx.items[0], None, "rotated").unwrap();
        assert_eq!(image::image_dimensions(&rot).unwrap(), (6, 8));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_image_fails_without_output() {
        let dir = std::env::temp_dir().join(format!("gdra-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bad.png"), b"\x89PNG\r\n\x1a\nnope").unwrap();
        let ctx = FileContext::new([dir.join("bad.png")]);
        assert!(run(Op::Convert(OutputFormat::Jpeg), &ctx.items[0], None, "").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp or partial file left");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
