//! Zip and unzip.
use super::transfer::split_name;
use crate::domain::{context::Item, output::Temp, reason::Reason};
use std::{collections::HashSet, io::{self, ErrorKind}, path::{Path, PathBuf}};
use zip::result::ZipError;

/// All items into one .zip next to the first item (Aggregate, ordered as selected).
pub fn zip(items: &[Item]) -> Result<PathBuf, String> {
    let first = items.first().ok_or("No files")?;
    let dir = first.path.parent().ok_or("No parent folder")?;
    let stem = if items.len() == 1 { split_name(first).0 } else { "Archive".to_string() };
    let temp = Temp::new(dir).map_err(|e| e.to_string())?;
    {
        let file = std::fs::File::create(temp.path()).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut names = HashSet::new();
        for item in items {
            // To Windows "a.png" and "A.PNG" are one name, so the zip could not be extracted.
            if !names.insert(item.name.to_lowercase()) { return Err(Reason::ZipSameName.text(&item.name)); }
            add_to_zip(&mut zip, &item.path, &item.name, opts).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    temp.publish(dir, &stem, "zip").map_err(|e| e.to_string())
}

fn add_to_zip(zip: &mut zip::ZipWriter<std::fs::File>, path: &Path, name: &str, opts: zip::write::SimpleFileOptions) -> zip::result::ZipResult<()> {
    let m = std::fs::symlink_metadata(path)?;
    let t = m.file_type();
    if t.is_dir() {
        zip.add_directory(format!("{name}/"), opts)?;
        for e in std::fs::read_dir(path)? {
            let e = e?;
            add_to_zip(zip, &e.path(), &format!("{name}/{}", e.file_name().to_string_lossy()), opts)?;
        }
    } else if t.is_file() {
        zip.start_file(name, opts.large_file(m.len() > u32::MAX as u64))?;
        std::io::copy(&mut std::fs::File::open(path)?, zip)?;
    }
    Ok(())
}

/// Hard limits for one archive: a crafted zip must not fill the disk (zip bomb) or the folder table.
const EXTRACT_MAX_BYTES: u64 = 8 << 30;
const EXTRACT_MAX_ENTRIES: usize = 100_000;

/// .zip into a new folder named after it, next to it. Extracted into a temp folder first, then published under
/// a free name, so a failed or refused archive leaves nothing behind.
pub fn extract(item: &Item) -> Result<PathBuf, String> {
    let dir = item.path.parent().ok_or("No parent folder")?;
    let temp = Temp::folder(dir).map_err(|e| e.to_string())?;
    // Without a number of Windows it is the archive that is wrong.
    unzip_into(&item.path, temp.path()).map_err(|e| if Reason::parse(&e).0 == Reason::Internal { Reason::NotZip.text(&e) } else { e })?;
    temp.publish(dir, &split_name(item).0, "").map_err(|e| e.to_string())
}

fn unzip_into(archive: &Path, to: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    if zip.len() > EXTRACT_MAX_ENTRIES { return Err(Reason::ZipTooManyEntries.key().into()); }
    let mut written = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| match e {
            ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Reason::ZipPassword.key().into(),
            e => e.to_string(),
        })?;
        let name = entry.name().unwrap_or_default().into_owned();
        // Zip-slip: names with "..", drive letters or absolute paths are refused, not cleaned up.
        let Some(rel) = entry.enclosed_name() else { return Err(Reason::UnsafeZip.text(&name)); };
        if entry.is_symlink() { continue; } // a link could point outside the folder
        let out = to.join(rel);
        // `to` was empty: what is in the way came from this archive.
        let why = |e: io::Error| if e.kind() == ErrorKind::AlreadyExists { Reason::ZipSameName.text(&name) } else { e.to_string() };
        if entry.is_dir() { std::fs::create_dir_all(&out).map_err(why)?; continue; }
        if let Some(p) = out.parent() { std::fs::create_dir_all(p).map_err(why)?; }
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&out).map_err(why)?;
        // Count real bytes, not the header's claim, and stop at the limit.
        let left = EXTRACT_MAX_BYTES - written;
        let n = std::io::copy(&mut std::io::Read::take(&mut entry, left + 1), &mut f).map_err(|e| e.to_string())?;
        written += n;
        if written > EXTRACT_MAX_BYTES { return Err(Reason::ZipTooLarge.key().into()); }
    }
    Ok(())
}
