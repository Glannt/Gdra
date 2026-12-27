//! Copy, move and "save the clipboard". A result has its name only once it is whole.
use crate::domain::{context::{FileKind, Item}, output::{self, Temp}, reason::Reason};
use std::path::{Path, PathBuf};

/// Name and extension; a folder's dots are part of its name.
pub fn split_name(item: &Item) -> (String, String) {
    if item.kind == FileKind::Folder { return (item.name.clone(), String::new()); }
    let p = Path::new(&item.name);
    (p.file_stem().map_or_else(|| item.name.clone(), |s| s.to_string_lossy().into_owned()),
     p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default())
}

pub fn copy_to(item: &Item, dest: &Path) -> Result<PathBuf, String> {
    let (stem, ext) = split_name(item);
    let copy = || {
        let temp = if item.kind == FileKind::Folder { Temp::folder(dest)? } else { Temp::new(dest)? };
        if item.kind == FileKind::Folder { copy_dir(&item.path, temp.path())?; } else { std::fs::copy(&item.path, temp.path())?; }
        temp.publish(dest, &stem, &ext)
    };
    copy().map_err(|e| e.to_string())
}

pub fn move_to(item: &Item, dest: &Path) -> Result<PathBuf, String> {
    let (stem, ext) = split_name(item);
    if item.path.parent() == Some(dest) { return Err(Reason::SameFolder.key().into()); }
    output::publish_free(&item.path, dest, &stem, &ext).map_err(|e| e.to_string())
}

/// Fills the empty folder `to`.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    for e in std::fs::read_dir(from)? {
        let e = e?;
        // The copy in progress, when the destination is inside the folder: it would copy itself for ever.
        if e.file_name().to_string_lossy().starts_with(&output::temp_prefix(std::process::id())) { continue; }
        // Links are skipped: following them could copy data from outside the folder the user picked.
        let t = e.file_type()?;
        let to = to.join(e.file_name());
        if t.is_dir() { std::fs::create_dir(&to)?; copy_dir(&e.path(), &to)?; } else if t.is_file() { std::fs::copy(e.path(), to)?; }
    }
    Ok(())
}

/// Clipboard image (PNG) or text (.txt) as a new file in `dir` (S18), published under a free name.
pub fn save_clipboard_image(img: &image::RgbaImage, dir: &Path) -> Result<PathBuf, String> {
    let mut bytes = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    save_bytes(&bytes, dir, "Clipboard image", "png")
}

pub fn save_clipboard_text(text: &str, dir: &Path) -> Result<PathBuf, String> {
    // BOM so Notepad and older tools read UTF-8 (Vietnamese) correctly.
    save_bytes(&[b"\xEF\xBB\xBF".as_slice(), text.as_bytes()].concat(), dir, "Clipboard text", "txt")
}

fn save_bytes(bytes: &[u8], dir: &Path, stem: &str, ext: &str) -> Result<PathBuf, String> {
    let temp = Temp::new(dir).map_err(|e| e.to_string())?;
    std::fs::write(temp.path(), bytes).map_err(|e| e.to_string())?;
    temp.publish(dir, stem, ext).map_err(|e| e.to_string())
}
