//! What each operation does to one item (or to the whole selection for Zip). Every new file goes
//! through `output::Temp` (written, validated, then published without replacing anything).
use super::{context::{FileKind, Item}, output::{self, Temp}, registry::{EditParams, Op}};
use crate::{engine::pipeline::{self, Plan}, models::conversion::ConversionSettings};
use std::{io::Write, path::{Path, PathBuf}, sync::atomic::AtomicBool, time::SystemTime};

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
pub fn run(op: Op, item: &Item, dest: Option<&Path>, suffix: &str, cancel: &AtomicBool) -> Outcome {
    let dir = item.path.parent().ok_or("No parent folder")?;
    let stem = item.path.file_stem().map_or_else(|| item.name.clone(), |s| s.to_string_lossy().into_owned());
    let image = |p: EditParams, suffix: &str| {
        let settings = ConversionSettings { format: p.format, quality: p.quality, ..Default::default() };
        let stem = if suffix.is_empty() { stem.clone() } else { format!("{stem}-{suffix}") };
        let plan = Plan { settings: &settings, edit: Some(&p), dir, stem: &stem, keep_smaller: false, replace: None };
        let out = pipeline::run(&item.path, &plan).map_err(|e| format!("{e:#}"))?.output_path;
        Ok((out.clone(), Undo::created(&out)))
    };
    let same = EditParams::default();
    match op {
        Op::Convert(format) => image(EditParams { format, ..same }, ""),
        Op::Audio(f) => {
            let t = crate::media::ffmpeg::cached().ok_or(super::registry::NEEDS_FFMPEG)?;
            let out = crate::media::audio::convert(&t, &item.path, dir, &stem, f, cancel)?;
            Ok((out.clone(), Undo::created(&out)))
        }
        Op::Rotate(rotate) => image(EditParams { rotate, ..same }, suffix),
        Op::Flip(h) => image(EditParams { flip_h: h, flip_v: !h, ..same }, suffix),
        Op::Grayscale => image(EditParams { gray: true, ..same }, suffix),
        Op::Compress(quality) => image(EditParams { quality, ..same }, suffix),
        // Decoding then encoding keeps pixels only: EXIF (incl. GPS), XMP, ICC and PNG text chunks are not written back.
        Op::StripMetadata => image(EditParams { quality: 95, ..same }, suffix),
        Op::Extract => extract(item, dir, &stem),
        Op::Edit(p) => { p.validate()?; image(p, suffix) }
        Op::CopyTo => copy_to(item, dest.ok_or("No destination")?),
        Op::MoveTo => move_to(item, dest.ok_or("No destination")?),
        Op::Reveal | Op::CopyPath | Op::CopyName | Op::Terminal | Op::Zip | Op::Info => Err("Not a per-file job".into()),
    }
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
    use crate::{domain::context::FileContext, models::conversion::OutputFormat};

    #[test]
    fn convert_keeps_source_and_names_safely() {
        let dir = std::env::temp_dir().join(format!("gdra-exec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("pic.png");
        image::RgbImage::from_pixel(8, 6, image::Rgb([200, 10, 10])).save(&src).unwrap();
        std::fs::write(dir.join("pic.jpg"), b"someone else's file").unwrap();
        let before = std::fs::read(&src).unwrap();
        let ctx = FileContext::new([src.clone()]);
        let (out, undo) = run(Op::Convert(OutputFormat::Jpeg), &ctx.items[0], None, "", &AtomicBool::new(false)).unwrap();
        assert_eq!(out, dir.join("pic (2).jpg"));
        assert_eq!(std::fs::read(&src).unwrap(), before, "source unchanged");
        assert_eq!(std::fs::read(dir.join("pic.jpg")).unwrap(), b"someone else's file");
        assert!(matches!(undo, Undo::Created { .. }));
        let (rot, _) = run(Op::Rotate(90), &ctx.items[0], None, "rotated", &AtomicBool::new(false)).unwrap();
        assert_eq!(image::image_dimensions(&rot).unwrap(), (6, 8));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_image_fails_without_output() {
        let dir = std::env::temp_dir().join(format!("gdra-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bad.png"), b"\x89PNG\r\n\x1a\nnope").unwrap();
        let ctx = FileContext::new([dir.join("bad.png")]);
        assert!(run(Op::Convert(OutputFormat::Jpeg), &ctx.items[0], None, "", &AtomicBool::new(false)).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp or partial file left");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Hard limits for one archive: a crafted zip must not fill the disk (zip bomb) or the folder table.
const EXTRACT_MAX_BYTES: u64 = 8 << 30;
const EXTRACT_MAX_ENTRIES: usize = 100_000;

/// .zip into a new folder named after it, next to it. Extracted into a temp folder first, then published under
/// a free name, so a failed or refused archive leaves nothing behind.
fn extract(item: &Item, dir: &Path, stem: &str) -> Outcome {
    let temp = dir.join(format!(".gdra-extract-{}-{}", std::process::id(), stem));
    let done = unzip_into(&item.path, &temp);
    if let Err(e) = done { let _ = std::fs::remove_dir_all(&temp); return Err(e); }
    match output::publish_free(&temp, dir, stem, "") {
        Ok(out) => Ok((out.clone(), Undo::created(&out))),
        Err(e) => { let _ = std::fs::remove_dir_all(&temp); Err(e.to_string()) }
    }
}

fn unzip_into(archive: &Path, to: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Not a readable zip: {e}"))?;
    if zip.len() > EXTRACT_MAX_ENTRIES { return Err("Too many entries".into()); }
    std::fs::create_dir(to).map_err(|e| e.to_string())?;
    let mut written = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        // Zip-slip: names with "..", drive letters or absolute paths are refused, not cleaned up.
        let Some(rel) = entry.enclosed_name() else { return Err(format!("Unsafe path in archive: {}", entry.name().unwrap_or_default())); };
        if entry.is_symlink() { continue; } // a link could point outside the folder
        let out = to.join(rel);
        if entry.is_dir() { std::fs::create_dir_all(&out).map_err(|e| e.to_string())?; continue; }
        if let Some(p) = out.parent() { std::fs::create_dir_all(p).map_err(|e| e.to_string())?; }
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&out).map_err(|e| e.to_string())?;
        // Count real bytes, not the header's claim, and stop at the limit.
        let left = EXTRACT_MAX_BYTES - written;
        let n = std::io::copy(&mut std::io::Read::take(&mut entry, left + 1), &mut f).map_err(|e| e.to_string())?;
        written += n;
        if written > EXTRACT_MAX_BYTES { return Err("Archive expands beyond 8 GB".into()); }
    }
    Ok(())
}

/// Clipboard image (PNG) or text (.txt) as a new file in `dir` (S18), published under a free name.
pub fn save_clipboard_image(img: &image::RgbaImage, dir: &Path) -> Outcome {
    let mut bytes = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    save_bytes(&bytes, dir, "Clipboard image", "png")
}

pub fn save_clipboard_text(text: &str, dir: &Path) -> Outcome {
    // BOM so Notepad and older tools read UTF-8 (Vietnamese) correctly.
    save_bytes(&[b"\xEF\xBB\xBF".as_slice(), text.as_bytes()].concat(), dir, "Clipboard text", "txt")
}

fn save_bytes(bytes: &[u8], dir: &Path, stem: &str, ext: &str) -> Outcome {
    let temp = Temp::new(dir).map_err(|e| e.to_string())?;
    std::fs::write(temp.path(), bytes).map_err(|e| e.to_string())?;
    let out = temp.publish(dir, stem, ext).map_err(|e| e.to_string())?;
    Ok((out.clone(), Undo::created(&out)))
}
