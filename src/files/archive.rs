//! Zip and unzip.
use super::transfer::split_name;
use crate::domain::{context::{FileKind, Item}, output::{self, Temp}, reason::Reason};
use std::{collections::{HashMap, HashSet}, fs::File, io::{self, ErrorKind, Read, Seek, SeekFrom}, path::{Path, PathBuf}, sync::Arc};
use zip::{ZipArchive, ZipReadOptions, read::{Config, ZipArchiveMetadata, ZipFileEntry}, result::{ZipError, ZipResult}, unstable::read::ZipIterable};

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
        let names = entry_names(items);
        // All folders before all files: to Windows a file "x" and a folder "X" are one name, and `extract` can number only the file.
        for folders in [true, false] {
            for (item, name) in items.iter().zip(&names) { add_to_zip(&mut zip, &item.path, name, opts, folders).map_err(|e| e.to_string())?; }
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    temp.publish(dir, &stem, "zip").map_err(|e| e.to_string())
}

/// "a.png", "a (1).png" for the second of that name, "a (2).png", ...; never a name that another item has.
fn entry_names(items: &[Item]) -> Vec<String> {
    let chosen: HashSet<&str> = items.iter().map(|i| i.name.as_str()).collect();
    let (mut seen, mut given, mut numbers) = (HashSet::new(), HashSet::new(), HashMap::new());
    items.iter().map(|i| {
        if seen.insert(i.name.as_str()) { return i.name.clone(); }
        let (stem, ext) = numbered_parts(i);
        // The last number that a name of these parts was given.
        let n: &mut u32 = numbers.entry(output::candidate(&stem, &ext, 1)).or_default();
        loop {
            *n += 1;
            let name = numbered(&stem, &ext, *n);
            if !chosen.contains(name.as_str()) && given.insert(name.clone()) { return name; }
        }
    }).collect()
}

fn numbered(stem: &str, ext: &str, n: u32) -> String { output::candidate(&format!("{stem} ({n})"), ext, 1) }

/// Stem and extension for `numbered`. A long stem is cut, for every number at the same place: names that become the same
/// then share one count.
fn numbered_parts(item: &Item) -> (String, String) {
    // Windows takes 255 UTF-16 units; no job and no archive has more than 100,000 files.
    const ROOM: usize = 255 - " (100000)".len();
    let cut = |stem: &str, room: usize| {
        let mut units = 0;
        let end = stem.char_indices().find(|(_, c)| { units += c.len_utf16(); units > room }).map_or(stem.len(), |(at, _)| at);
        let (mut kept, rest) = stem.split_at(end);
        // Not between a letter and its accents ("e" and U+0301).
        if rest.starts_with(is_accent) { kept = kept.trim_end_matches(is_accent); kept = &kept[..kept.char_indices().next_back().map_or(0, |(at, _)| at)]; }
        kept.to_string()
    };
    let (stem, ext) = split_name(item);
    let short = cut(&stem, ROOM.saturating_sub(if ext.is_empty() { 0 } else { 1 + ext.encode_utf16().count() }));
    // So long an "extension" is none.
    if short.is_empty() { (cut(&item.name, ROOM), String::new()) } else { (short, ext) }
}

fn is_accent(c: char) -> bool { ('\u{300}'..='\u{36f}').contains(&c) }

/// Only the folders, or only the files.
fn add_to_zip(zip: &mut zip::ZipWriter<std::fs::File>, path: &Path, name: &str, opts: zip::write::SimpleFileOptions, folders: bool) -> zip::result::ZipResult<()> {
    let m = std::fs::symlink_metadata(path)?;
    let t = m.file_type();
    if t.is_dir() {
        if folders { zip.add_directory(format!("{name}/"), opts)?; }
        for e in std::fs::read_dir(path)? {
            let e = e?;
            add_to_zip(zip, &e.path(), &format!("{name}/{}", e.file_name().to_string_lossy()), opts, folders)?;
        }
    } else if t.is_file() && !folders {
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

/// The list of an archive.
enum List {
    Every(ZipIterable<File>),
    /// By `ZipArchive`, which also finds a list that the end record describes wrongly. Of several entries with the same name it
    /// knows only the last. The number: where the list begins.
    Unique(Arc<ZipArchiveMetadata>, u64),
}

impl List {
    fn entries(&mut self) -> ZipResult<Box<dyn Iterator<Item = ZipResult<ZipFileEntry<'_>>> + '_>> {
        #[allow(clippy::map_identity)] // it shortens the lifetime of the entries
        Ok(match self {
            Self::Every(zip) => Box::new(zip.files()?.map(|e| e)),
            Self::Unique(zip, _) => Box::new((0..zip.len()).map(|i| zip.entry(i))),
        })
    }

    /// The outer error: the list cannot be read. The inner one: the archive is refused.
    fn check(&mut self, archive: &mut File) -> ZipResult<Result<(), String>> {
        let len = match self { Self::Every(zip) => zip.len(), Self::Unique(zip, _) => zip.len() };
        if len > EXTRACT_MAX_ENTRIES { return Ok(Err(Reason::ZipTooManyEntries.key().into())); }
        let mut last = None;
        for entry in self.entries()? {
            let entry = entry?;
            if let Err(e) = place(&entry) { return Ok(Err(e)); }
            last = Some(entry.central_header_start());
        }
        if matches!(self, Self::Unique(zip, _) if zip.has_duplicate_names()) { return Ok(Err(Reason::ZipSameName.key().into())); }
        // The end record can count too few files; the others would be left out without a word.
        Ok(if self.goes_on(last, archive)? { Err(Reason::NotZip.text("More files than the end record counts")) } else { Ok(()) })
    }

    /// Another file follows in the list after the one whose header is at `last`. Without any, the library takes the place of the
    /// end record for that of the list; an empty zip has nothing before it.
    fn goes_on(&mut self, last: Option<u64>, archive: &mut File) -> ZipResult<bool> {
        let next = match (last, self) {
            (Some(at), _) => {
                let mut header = [0; 46];
                archive.seek(SeekFrom::Start(at))?;
                archive.read_exact(&mut header)?;
                // Behind it are the name, the extra field and the comment.
                [28, 30, 32].iter().fold(at + 46, |sum, i| sum + u16::from_le_bytes([header[*i], header[i + 1]]) as u64)
            }
            (None, Self::Every(zip)) => return Ok(zip.files()?.reader_mut().stream_position()? > 0),
            (None, Self::Unique(_, start)) => return Ok(*start > 0),
        };
        let mut mark = Vec::new();
        archive.seek(SeekFrom::Start(next))?;
        archive.take(4).read_to_end(&mut mark)?;
        Ok(mark == b"PK\x01\x02")
    }
}

fn unzip_into(archive: &Path, to: &Path) -> Result<(), String> {
    let open = || File::open(archive).map_err(|e| e.to_string());
    let mut content = open()?;
    let mut checked = |list: ZipResult<List>| list.and_then(|mut l| Ok((l.check(&mut content)?, l)));
    let (allowed, mut list) = match checked(ZipIterable::try_new(open()?, Config::default()).map(List::Every)) {
        Ok(l) => l,
        Err(e) => checked(ZipArchive::new(open()?).map(|z| List::Unique(z.metadata(), z.central_directory_start()))).map_err(|_| e.to_string())?,
    };
    // All names first: a refused archive has written nothing.
    allowed?;
    let (mut written, mut numbers) = (0u64, HashMap::new());
    for entry in list.entries().map_err(|e| e.to_string())? {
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
        let n = std::io::copy(&mut Read::take(&mut entry, left + 1), &mut f).map_err(|e| e.to_string())?;
        // Of the packed bytes the library reads all that were claimed, also when the content ended before.
        written = written.saturating_add(n.max(packed));
        if written > EXTRACT_MAX_BYTES { return Err(Reason::ZipTooLarge.key().into()); }
    }
    Ok(())
}

/// Where the name is that of a folder, some versions of Windows say "Access is denied".
fn taken(e: &io::Error, path: &Path) -> bool { e.kind() == ErrorKind::AlreadyExists || e.kind() == ErrorKind::PermissionDenied && path.is_dir() }

/// A new file in `dir`, never beside it. To Windows "a.png" and "A.PNG" are one name, and some zips have the same name twice: the
/// later file gets the next free number. `numbers` has the last one of each name, so 100,000 files of one name do not all start at 1.
fn create(dir: &Path, name: &str, numbers: &mut HashMap<String, u32>) -> io::Result<File> {
    let new = |name: &str| { let p = dir.join(name); File::create_new(&p).map_err(|e| if taken(&e, &p) { ErrorKind::AlreadyExists.into() } else { output::explain(e, &p) }) };
    let taken = |f: &io::Result<File>| f.as_ref().is_err_and(|e| e.kind() == ErrorKind::AlreadyExists);
    let mut file = new(name);
    if !taken(&file) { return file; }
    let (stem, ext) = numbered_parts(&Item { path: PathBuf::new(), name: name.into(), kind: FileKind::Other });
    let n = numbers.entry(dir.join(output::candidate(&stem, &ext, 1)).to_string_lossy().to_uppercase()).or_default();
    while taken(&file) {
        *n += 1;
        file = new(&numbered(&stem, &ext, *n));
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::context::FileContext;
    use std::{collections::BTreeMap, time::{Duration, Instant}};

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
        let mut zip = ZipArchive::new(std::fs::File::open(zip).unwrap()).unwrap();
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

    /// To Windows a file "x" and a folder "X" are one name.
    #[test]
    fn a_zip_made_here_is_extracted_whatever_was_chosen_first() {
        for (chosen, made) in [
            (&["x", "X/"][..], &[("x (1)", "0"), ("X/in.txt", "1")][..]),
            (&["X/", "x"], &[("X/in.txt", "0"), ("x (1)", "1")]),
            (&["x", "x/"], &[("x", "0"), ("x (1)/in.txt", "1")]),
            (&["x/", "x"], &[("x/in.txt", "0"), ("x (1)", "1")]),
            (&["x", "X/", "x", "X/"], &[("x (2)", "0"), ("X/in.txt", "1"), ("x (1) (1)", "2"), ("X (1)/in.txt", "3")]),
        ] {
            let d = crate::common::dir("zip-order");
            let made_zip = zip(&choose(&d, chosen)).unwrap();
            assert_eq!(files(&extract(&FileContext::new([made_zip]).items[0]).unwrap()), is(made), "{chosen:?}");
        }
        // The same inside two chosen folders.
        let d = crate::common::dir("zip-order-in");
        for at in ["1/x", "2/X/in"] { std::fs::create_dir_all(d.join(at)).unwrap(); }
        std::fs::write(d.join("1/x/in"), "file").unwrap();
        std::fs::write(d.join("2/X/in/a.txt"), "folder").unwrap();
        for chosen in [["1/x", "2/X"], ["2/X", "1/x"]] {
            let made = zip(&FileContext::new(chosen.map(|n| d.join(n))).items).unwrap();
            let out = files(&extract(&FileContext::new([made]).items[0]).unwrap());
            assert_eq!(out.into_values().collect::<Vec<_>>(), ["file", "folder"], "{chosen:?}");
        }
    }

    /// Windows Server 2025 answers so; the Windows of a newer PC says that the name exists.
    #[test]
    fn a_folder_that_denies_access_has_taken_the_name() {
        let d = crate::common::dir("zip-denied");
        std::fs::write(d.join("file"), "").unwrap();
        for (kind, path, is) in [(ErrorKind::PermissionDenied, d.join("."), true), (ErrorKind::PermissionDenied, d.join("file"), false),
            (ErrorKind::PermissionDenied, d.join("new"), false), (ErrorKind::AlreadyExists, d.join("file"), true)] {
            assert_eq!(taken(&kind.into(), &path), is, "{kind}, {}", path.display());
        }
    }

    /// Windows takes 255 UTF-16 units. The stem gives way, never by half a character.
    #[test]
    fn a_numbered_name_is_never_too_long() {
        let a = |n: usize| "a".repeat(n);
        let (emoji, long_ext) = ("\u{1f600}", format!(".{}", a(244)));
        // Also characters of two units and of two code points, and an "extension" that leaves no room for a stem.
        for (name, ext) in [(a(251), ".png"), (a(255), ""), (a(250), ".png"), ("ộ".repeat(251), ".txt"), (a(1), &*long_ext),
            (emoji.repeat(125) + "a", ".txt"), (emoji.repeat(125), ".txt"), ("e\u{301}".repeat(125), ".txt"), ("ee\u{301}".repeat(83), ".txt"), (format!("a.{}", a(253)), "")] {
            let name = name + ext;
            let d = crate::common::dir("zip-long");
            let made = zip(&choose(&d, &[&name, &name, &name])).unwrap();
            let names: Vec<_> = entries(&made).into_iter().map(|e| e.0).collect();
            let out = files(&extract(&FileContext::new([made]).items[0]).unwrap());
            let mut texts: Vec<_> = out.values().map(String::as_str).collect();
            texts.sort();
            assert_eq!((texts, names[0].as_str()), (vec!["0", "1", "2"], name.as_str()));
            for (n, numbered) in names[1..].iter().enumerate() {
                assert!(numbered.encode_utf16().count() <= 255, "{numbered}");
                let end = format!(" ({}){ext}", n + 1);
                let stem = numbered.strip_suffix(&end).unwrap_or_else(|| panic!("{numbered} does not end in {end}"));
                let next = name.strip_prefix(stem).unwrap().chars().next();
                assert!(!stem.is_empty() && next != Some('\u{301}'), "{numbered}");
            }
        }
        // Different names that are the same when they are shortened, chosen and in a foreign zip; also in one case only.
        let d = crate::common::dir("zip-long-same");
        let (x, y) = (a(250) + "x.txt", a(250) + "y.txt");
        let made = zip(&choose(&d, &[&x, &y, &x, &y])).unwrap();
        assert_eq!(files(&extract(&FileContext::new([made]).items[0]).unwrap()).len(), 4);
        let upper = y.to_uppercase();
        let zip = foreign(d.join("foreign.zip"), &[(&x, "1"), (&y, "2"), (&y, "3"), (&x, "4"), (&upper, "5")]);
        assert_eq!(files(&extract(&zip).unwrap()).into_values().collect::<HashSet<_>>().len(), 5);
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

    /// Real programs do not write such a zip, but others open it.
    #[test]
    fn a_zip_with_a_wrong_end_record_is_extracted_under_the_same_rules() {
        type Change<'a> = &'a dyn Fn(&mut Vec<u8>);
        const END: &[u8] = b"PK\x05\x06";
        let size = |bytes: &mut Vec<u8>, size: u32| { let end = bytes.windows(4).rposition(|b| b == END).unwrap(); bytes[end + 12..end + 16].copy_from_slice(&size.to_le_bytes()); };
        // A second end record in the comment: 50 files that are not there.
        let comment = |bytes: &mut Vec<u8>| {
            let fake = [END, &[0; 4], &[50, 0, 50, 0], &(50 * 46_u32).to_le_bytes(), &[0; 6]].concat();
            bytes.resize(bytes.len() + 3000, b' '); // room for so long a list
            let end = bytes.len() - 3000 - 22;
            bytes[end + 20..end + 22].copy_from_slice(&(3000 + fake.len() as u16).to_le_bytes());
            bytes.extend(fake);
        };
        let wrong: [Change; 3] = [&|b| size(b, 0), &|b| size(b, 50), &comment];
        for (i, wrong) in wrong.iter().enumerate() {
            let made = |names: &[(&str, &str)], change: Change| {
                let d = crate::common::dir(&format!("zip-end-{i}"));
                let zip = foreign(d.join("z.zip"), names);
                let mut bytes = std::fs::read(&zip.path).unwrap();
                change(&mut bytes);
                wrong(&mut bytes);
                std::fs::write(&zip.path, bytes).unwrap();
                assert!(ZipIterable::try_new(File::open(&zip.path).unwrap(), Config::default()).and_then(|mut z| z.files()?.collect::<Result<Vec<_>, _>>()).is_err(), "{i}: the first reader takes it");
                let out = extract(&zip).map(|out| files(&out));
                (out, std::fs::read_dir(&d).unwrap().count())
            };
            let good = [("s/a.txt", "1"), ("s/A.txt", "2"), ("b.txt", "3")];
            assert_eq!(made(&good, &|_| {}), (Ok(is(&[("s/a.txt", "1"), ("s/A (1).txt", "2"), ("b.txt", "3")])), 2), "{i}");
            let refused = |names: &[(&str, &str)], change: Change| { let (out, left) = made(names, change); assert_eq!(left, 1, "{i}: nothing is left"); Reason::parse(&out.unwrap_err()).0 };
            // This reader knows only the last of them.
            assert_eq!(refused(&[("a.txt", "1"), ("a.txt", "2"), ("b.txt", "3")], &|_| {}), Reason::ZipSameName, "{i}");
            for name in ["../a.txt", ".", "x/..", "/c:"] { assert_eq!(refused(&[("a.txt", "1"), (name, "evil"), ("b.txt", "3")], &|_| {}), Reason::UnsafeZip, "{i}: {name}"); }
            let list = |b: &[u8]| b.windows(4).position(|b| b == b"PK\x01\x02").unwrap();
            assert_eq!(refused(&good, &|b| { let at = list(b); b[at + 16] ^= 1; }), Reason::NotZip, "{i}: wrong CRC");
            assert_eq!(refused(&good, &|b| for at in list(b)..b.len() - 4 { if b[at..].starts_with(b"PK\x01\x02") { b[at + 20..at + 24].copy_from_slice(&(u32::MAX - 1).to_le_bytes()); } }), Reason::ZipTooLarge, "{i}");
        }
    }

    /// The count of the end record is changed, also together with its size, which decides who reads the list, and with a comment
    /// behind the last file.
    #[test]
    fn a_zip_with_more_files_than_it_counts_is_refused() {
        let all = [("a.txt", "1"), ("s/b.txt", "2"), ("c.txt", "3")];
        for count in 0..=3_u16 {
            for (size, comment) in [(None, false), (Some(0), false), (Some(50), false), (None, true), (Some(0), true)] {
                let d = crate::common::dir("zip-count");
                let zip = foreign(d.join("z.zip"), &all);
                let mut bytes = std::fs::read(&zip.path).unwrap();
                if comment {
                    // Of every file, so that the last one that is counted has one, too.
                    let mut at = bytes.windows(4).position(|b| b == b"PK\x01\x02").unwrap();
                    while bytes[at..].starts_with(b"PK\x01\x02") {
                        let end = at + 46 + bytes[at + 28] as usize + bytes[at + 30] as usize;
                        bytes[at + 32] = 5;
                        bytes.splice(end..end, *b"hello");
                        at = end + 5;
                    }
                    bytes[at + 12] += 15;
                }
                let end = bytes.windows(4).rposition(|b| b == b"PK\x05\x06").unwrap();
                for at in [8, 10] { bytes[end + at..end + at + 2].copy_from_slice(&count.to_le_bytes()); }
                if let Some(size) = size { bytes[end + 12..end + 16].copy_from_slice(&u32::to_le_bytes(size)); }
                std::fs::write(&zip.path, bytes).unwrap();
                let (out, left) = (extract(&zip), std::fs::read_dir(&d).unwrap().count());
                let what = format!("{count} files, size {size:?}, comment: {comment}: {out:?}");
                if count == 3 { assert_eq!(files(&out.expect(&what)), is(&all), "{what}"); continue; }
                assert_eq!((Reason::parse(&out.expect_err(&what)).0, left), (Reason::NotZip, 1), "{what}");
            }
        }
        // An end record without files in the comment of a zip with files.
        let d = crate::common::dir("zip-count-comment");
        let zip = foreign(d.join("z.zip"), &all);
        let mut bytes = std::fs::read(&zip.path).unwrap();
        let end = bytes.len() - 22;
        bytes[end + 20] = 22;
        bytes.extend([b"PK\x05\x06".as_slice(), &[0; 18]].concat());
        std::fs::write(&zip.path, bytes).unwrap();
        assert_eq!((Reason::parse(&extract(&zip).unwrap_err()).0, std::fs::read_dir(&d).unwrap().count()), (Reason::NotZip, 1));
        // No file at all is no damage.
        let d = crate::common::dir("zip-none");
        assert!(files(&extract(&foreign(d.join("z.zip"), &[])).unwrap()).is_empty());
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
        // Many names that are one when they are shortened.
        let long: Vec<_> = (0..1500).map(|i| format!("{}{i:04}", "a".repeat(251))).flat_map(|n| [n.clone(), n]).collect();
        let many = foreign(d.join("long.zip"), &long.iter().map(|n| (n.as_str(), "")).collect::<Vec<_>>());
        let t = Instant::now();
        assert_eq!(std::fs::read_dir(extract(&many).unwrap()).unwrap().count(), 3000);
        assert!(t.elapsed() < Duration::from_secs(20), "long: {:?}", t.elapsed());
        let chosen: Vec<_> = (0..50_000).map(|i| format!("{}{i:05}", "a".repeat(250))).flat_map(|name| { let i = Item { path: PathBuf::new(), name, kind: FileKind::Other }; [i.clone(), i] }).collect();
        let t = Instant::now();
        assert_eq!(entry_names(&chosen).into_iter().collect::<HashSet<_>>().len(), 100_000);
        assert!(t.elapsed() < Duration::from_secs(20), "long, zip: {:?}", t.elapsed());
    }
}
