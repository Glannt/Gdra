//! Zip and unzip.
use super::transfer::split_name;
use crate::domain::{context::{FileKind, Item}, output::{self, Temp}, reason::Reason};
use std::{collections::{HashMap, HashSet}, fs::File, io::{self, ErrorKind}, path::{Path, PathBuf}};
use zip::{ZipReadOptions, read::{Config, ZipFileEntry}, result::ZipError, unstable::read::ZipIterable};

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
        for (item, name) in items.iter().zip(entry_names(items)) { add_to_zip(&mut zip, &item.path, &name, opts).map_err(|e| e.to_string())?; }
        zip.finish().map_err(|e| e.to_string())?;
    }
    temp.publish(dir, &stem, "zip").map_err(|e| e.to_string())
}

/// "a.png", "a (1).png" for the second of that name, "a (2).png", ...; never a name that another item has.
fn entry_names(items: &[Item]) -> Vec<String> {
    let chosen: HashSet<&str> = items.iter().map(|i| i.name.as_str()).collect();
    // For each name the last number it was given; none yet for the first item.
    let mut numbers: HashMap<&str, u32> = HashMap::new();
    let mut given = HashSet::new();
    items.iter().map(|i| {
        let Some(n) = numbers.get_mut(i.name.as_str()) else { numbers.insert(&i.name, 0); return i.name.clone() };
        loop {
            *n += 1;
            let name = numbered(i, *n);
            if !chosen.contains(name.as_str()) && given.insert(name.clone()) { return name; }
        }
    }).collect()
}

fn numbered(item: &Item, n: u32) -> String {
    let (stem, ext) = split_name(item);
    output::candidate(&format!("{stem} ({n})"), &ext, 1)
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

/// Where the entry goes in the folder. Zip-slip: a name with ".." out of the folder or one that Windows would change is
/// refused, not cleaned up; so is a file that would be the folder itself (".", "x/..").
fn place(entry: &ZipFileEntry) -> Result<PathBuf, String> {
    entry.enclosed_name().filter(|p| entry.is_dir() || p.file_name().is_some())
        .ok_or_else(|| Reason::UnsafeZip.text(&entry.name().unwrap_or_default()))
}

fn unzip_into(archive: &Path, to: &Path) -> Result<(), String> {
    let open = || File::open(archive).map_err(|e| e.to_string());
    // `ZipArchive` knows only the last of several entries with the same name.
    let mut zip = ZipIterable::try_new(open()?, Config::default()).map_err(|e| e.to_string())?;
    if zip.len() > EXTRACT_MAX_ENTRIES { return Err(Reason::ZipTooManyEntries.key().into()); }
    // All names first: a refused archive has written nothing.
    for entry in zip.files().map_err(|e| e.to_string())? { place(&entry.map_err(|e| e.to_string())?)?; }
    let (mut content, mut written, mut numbers) = (open()?, 0u64, HashMap::new());
    for entry in zip.files().map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.name().unwrap_or_default().into_owned();
        let rel = place(&entry)?;
        if entry.is_symlink() { continue; } // a link could point outside the folder
        let out = to.join(&rel);
        // `to` was empty: what is in the way came from this archive.
        let why = |e: io::Error| if e.kind() == ErrorKind::AlreadyExists { Reason::ZipSameName.text(&name) } else { e.to_string() };
        if entry.is_dir() { std::fs::create_dir_all(&out).map_err(why)?; continue; }
        let (Some(dir), Some(file)) = (out.parent(), rel.file_name()) else { return Err(Reason::UnsafeZip.text(&name)); };
        std::fs::create_dir_all(dir).map_err(why)?;
        let packed = entry.compressed_size();
        let mut entry = entry.with_reader(&mut content, ZipReadOptions::new()).map_err(|e| match e {
            ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Reason::ZipPassword.key().into(),
            e => e.to_string(),
        })?;
        let mut f = create(dir, &file.to_string_lossy(), &mut numbers).map_err(why)?;
        // Count real bytes, not the header's claim, and stop at the limit.
        let left = EXTRACT_MAX_BYTES - written;
        let n = std::io::copy(&mut std::io::Read::take(&mut entry, left + 1), &mut f).map_err(|e| e.to_string())?;
        // Of the packed bytes the library reads all that were claimed, also when the content ended before.
        written = written.saturating_add(n.max(packed));
        if written > EXTRACT_MAX_BYTES { return Err(Reason::ZipTooLarge.key().into()); }
    }
    Ok(())
}

/// A new file in `dir`, never beside it. To Windows "a.png" and "A.PNG" are one name, and some zips have the same name twice: the
/// later file gets the next free number. `numbers` has the last one of each name, so 100,000 files of one name do not all start at 1.
fn create(dir: &Path, name: &str, numbers: &mut HashMap<String, u32>) -> io::Result<File> {
    let new = |name: &str| { let p = dir.join(name); File::create_new(&p).map_err(|e| output::explain(e, &p)) };
    let taken = |f: &io::Result<File>| f.as_ref().is_err_and(|e| e.kind() == ErrorKind::AlreadyExists);
    let mut file = new(name);
    if !taken(&file) { return file; }
    let item = Item { path: dir.join(name), name: name.into(), kind: FileKind::Other };
    let n = numbers.entry(item.path.to_string_lossy().to_uppercase()).or_default();
    while taken(&file) {
        *n += 1;
        file = new(&numbered(&item, *n));
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::context::FileContext;
    use std::{collections::BTreeMap, io::Read, time::{Duration, Instant}};

    /// Every file under `dir` with its text.
    fn files(dir: &Path) -> BTreeMap<String, String> {
        let mut all = BTreeMap::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let (path, name) = { let e = e.unwrap(); (e.path(), e.file_name().into_string().unwrap()) };
            if path.is_dir() { all.extend(files(&path).into_iter().map(|(n, text)| (format!("{name}/{n}"), text))); } else { all.insert(name, std::fs::read_to_string(path).unwrap()); }
        }
        all
    }
    fn is(all: &[(&str, &str)]) -> BTreeMap<String, String> { all.iter().map(|(n, text)| (n.to_string(), text.to_string())).collect() }

    /// Each file is chosen from a folder of its own and holds the number of that folder. A name that ends in / is a folder.
    fn choose(d: &Path, names: &[&str]) -> Vec<Item> {
        FileContext::new(names.iter().enumerate().map(|(i, n)| {
            let path = d.join(i.to_string()).join(n.trim_end_matches('/'));
            std::fs::create_dir_all(if n.ends_with('/') { &path } else { path.parent().unwrap() }).unwrap();
            std::fs::write(if n.ends_with('/') { path.join("in.txt") } else { path.clone() }, i.to_string()).unwrap();
            path
        })).items
    }
    /// The names in the zip in their order, each with its text.
    fn entries(zip: &Path) -> Vec<(String, String)> {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(zip).unwrap()).unwrap();
        (0..zip.len()).map(|i| { let mut e = zip.by_index(i).unwrap(); let mut text = String::new(); e.read_to_string(&mut text).unwrap(); (e.name().unwrap().into_owned(), text) }).filter(|e| !e.0.ends_with('/')).collect()
    }

    #[test]
    fn a_zip_takes_every_name_and_numbers_only_equal_ones() {
        for (chosen, made) in [
            (&["a.png", "A.PNG"][..], &["a.png", "A.PNG"][..]),
            (&["a.png", "a.png", "a.png"], &["a.png", "a (1).png", "a (2).png"]),
            (&["a.png", "a.png", "a (1).png"], &["a.png", "a (2).png", "a (1).png"]),
            (&["a (1).png", "a.png", "a.png", "a (1).png"], &["a (1).png", "a.png", "a (2).png", "a (1) (1).png"]),
            (&["x.y/", "x.y/", "x.y"], &["x.y/in.txt", "x.y (1)/in.txt", "x (2).y"]),
        ] {
            let d = crate::common::dir("zip-names");
            let made: Vec<_> = made.iter().enumerate().map(|(i, n)| (n.to_string(), i.to_string())).collect();
            assert_eq!(entries(&zip(&choose(&d, chosen)).unwrap()), made, "{chosen:?}");
        }
    }

    /// A zip with these entries, also when two have the same name, which no library writes. The names are equally long.
    fn foreign(path: PathBuf, all: &[(&str, &str)]) -> Item {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let other = |i: usize, name: &str| if name.is_empty() { String::new() } else { format!("{i:0>w$}", w = name.len()) };
        for (i, (name, text)) in all.iter().enumerate() { z.start_file(other(i, name), zip::write::SimpleFileOptions::default()).unwrap(); io::Write::write_all(&mut z, text.as_bytes()).unwrap(); }
        z.finish().unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        // Name length and name, in the header of the entry and in the list at the end.
        let (mut at, mut seen) = (0, [0, 0]);
        while at + 4 <= bytes.len() {
            let (kind, start) = match &bytes[at..at + 4] { b"PK\x03\x04" => (0, 30), b"PK\x01\x02" => (1, 46), _ => { at += 1; continue } };
            let name = all[seen[kind]].0.as_bytes();
            bytes[at + start..at + start + name.len()].copy_from_slice(name);
            (seen[kind], at) = (seen[kind] + 1, at + start + name.len());
        }
        std::fs::write(&path, bytes).unwrap();
        FileContext::new([path]).items.remove(0)
    }

    #[test]
    fn names_that_are_one_file_to_windows_are_all_extracted() {
        let d = crate::common::dir("unzip-names");
        let made = zip(&choose(&d, &["a.png", "A.PNG", "x/", "X/"])).unwrap();
        let out = extract(&FileContext::new([made]).items[0]).unwrap();
        assert_eq!(files(&out), is(&[("a.png", "0"), ("A (1).PNG", "1"), ("x/in.txt", "2"), ("x/in (1).txt", "3")]));

        let twice = foreign(d.join("twice.zip"), &[("s/a.txt", "1"), ("s/a.txt", "2"), ("s/A.txt", "3"), ("a.txt", "4"), ("s/a (1).txt", "5"), ("Ơ", "6"), ("ơ", "7")]);
        assert_eq!(files(&extract(&twice).unwrap()), is(&[("s/a.txt", "1"), ("s/a (1).txt", "2"), ("s/A (2).txt", "3"), ("a.txt", "4"), ("s/a (1) (1).txt", "5"), ("Ơ", "6"), ("ơ (1)", "7")]));
        // The place of the file is needed for a folder.
        let e = extract(&foreign(d.join("under.zip"), &[("a", "1"), ("A/b.txt", "2")])).unwrap_err();
        assert_eq!(e, "The same name twice in the zip: A/b.txt");
        assert!(!d.join("under").exists());
    }

    /// A file cannot be the folder itself: its numbered name would be beside that folder.
    #[test]
    fn nothing_is_extracted_outside_the_folder() {
        let is_folder = [".", "x/..", "/c:", "", "./.", "..", ". ", "...", "x/...", ".. "];
        let mut zips: Vec<Vec<&str>> = is_folder.iter().map(|n| vec!["a.txt", n, "b.txt"]).collect();
        zips.extend([vec!["."], vec!["."; 3], vec!["a.txt", ".", "x/..", "/c:", ""]]);
        for names in zips {
            for bad_crc in [false, true] {
                let d = crate::common::dir("zip-outside");
                let zip = foreign(d.join("z.zip"), &names.iter().map(|n| (*n, "evil")).chain([("last.txt", "last")]).collect::<Vec<_>>());
                if bad_crc {
                    let mut bytes = std::fs::read(&zip.path).unwrap();
                    let last = bytes.windows(4).rposition(|b| b == b"PK\x01\x02").unwrap();
                    bytes[last + 16] ^= 1;
                    std::fs::write(&zip.path, bytes).unwrap();
                }
                let e = extract(&zip);
                let left: Vec<_> = std::fs::read_dir(&d).unwrap().map(|f| f.unwrap().file_name()).collect();
                assert_eq!(left, ["z.zip"], "{names:?}, wrong CRC: {bad_crc}, {e:?}");
                assert_eq!(Reason::parse(&e.unwrap_err()).0, Reason::UnsafeZip, "{names:?}");
            }
        }
        // Also when nobody looked at the name before.
        let d = crate::common::dir("zip-create");
        let to = d.join("to");
        std::fs::create_dir(&to).unwrap();
        for name in [".", ".", ". ", "..."] { create(&to, name, &mut HashMap::new()).unwrap(); }
        assert_eq!((std::fs::read_dir(&d).unwrap().count(), std::fs::read_dir(&to).unwrap().count()), (1, 4));
        // As a folder it does nothing; many archives begin with "./".
        let d = crate::common::dir("zip-inside");
        let out = extract(&foreign(d.join("z.zip"), &[("./", ""), ("x/../", ""), ("/", ""), ("./a.txt", "1")])).unwrap();
        assert_eq!((files(&out), std::fs::read_dir(&d).unwrap().count()), (is(&[("a.txt", "1")]), 2));
    }

    /// The bytes that are read count, also when the files stay small.
    #[test]
    fn an_archive_that_claims_the_same_bytes_again_and_again_is_refused() {
        let d = crate::common::dir("zip-claims");
        let zip = foreign(d.join("claims.zip"), &[("a", "1"), ("b", "2"), ("c", "3")]);
        let mut bytes = std::fs::read(&zip.path).unwrap();
        for at in 0..bytes.len() - 4 { if bytes[at..].starts_with(b"PK\x01\x02") { bytes[at + 20..at + 24].copy_from_slice(&(u32::MAX - 1).to_le_bytes()); } }
        std::fs::write(&zip.path, bytes).unwrap();
        assert_eq!(extract(&zip).unwrap_err(), Reason::ZipTooLarge.key());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "nothing is left");
    }

    /// From 1 for each file, this would take minutes.
    #[test]
    fn a_free_number_is_found_at_once() {
        let d = crate::common::dir("zip-many");
        let (one, t) = (choose(&d, &["a.txt"]).remove(0), Instant::now());
        assert_eq!(entry_names(&vec![one; 100_000]).last().unwrap(), "a (99999).txt");
        assert!(t.elapsed() < Duration::from_secs(20), "zip: {:?}", t.elapsed());
        let same = foreign(d.join("same.zip"), &vec![("same.txt", ""); 3000]);
        let t = Instant::now();
        assert!(extract(&same).unwrap().join("same (2999).txt").exists());
        assert!(t.elapsed() < Duration::from_secs(20), "extract: {:?}", t.elapsed());
    }
}
