//! Messages between Gdra and its workers, over the worker's stdin and stdout. A frame is `u32 length | u8 tag | payload`
//! (little endian, the length counts the tag). A worker may have been taken over by a hostile file, so every length is
//! checked before memory is reserved, and anything odd is an error, never a panic.
use crate::domain::{context::{FileKind, Item}, conversion::{Compression, ConversionSettings, OutputFormat}, pixels::Pixels, reason::Reason, registry::{self, EditParams, Op}, undo::Undo};
use crate::media::install::Step;
use std::{ffi::OsString, io::{self, Read, Write}, os::windows::ffi::{OsStrExt, OsStringExt}, path::{Path, PathBuf}, time::{Duration, SystemTime}};

const MAX_FRAME: usize = 128 << 10;
/// The same for a picture: 1920 x 1080 and a little.
const MAX_PICTURE: usize = 9 << 20;
/// Tag of the only message that may be so large.
const PICTURE: u8 = 7;
/// Longest side of a preview; with the shapes a preview has it fits in a frame.
pub const MAX_AREA: (u32, u32) = (1920, 1080);
/// Characters kept of one text, such as an error detail or a metadata value.
const MAX_TEXT: usize = 500;
/// Files in one job.
pub const MAX_ITEMS: usize = 100_000;

/// What one worker process is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Task {
    Batch(Work),
    Info(PathBuf),
    Pick(Pick),
    /// Saves the picture or text on the clipboard as a new file in this folder.
    Clipboard(PathBuf),
    /// Takes back what follows as `ToWorker::Undo`, then removes each `ToWorker::Made` that is empty.
    Undo,
    /// Looks for hidden code in the images that follow; dangerous ones go to quarantine.
    Scan(Scan),
    /// Shows this file as it is and as each `ToWorker::Settings` makes it, in pictures of at most this size.
    Preview(PathBuf, (u32, u32)),
    /// Looks for FFmpeg; with `install` it is downloaded first.
    Ffmpeg { install: bool },
}

/// What a batch does to its files.
#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    /// `dest`: the folder picked for Copy to and Move to. `suffix`: for the names of tool results, already translated.
    Op { op: Op, dest: Option<PathBuf>, suffix: String },
    /// The Images page. `replace`: earlier results may go to the Recycle Bin.
    Images { settings: ConversionSettings, replace: bool },
}

impl Work {
    /// Where the result of `input` goes.
    pub fn folder(&self, input: &Path) -> Option<PathBuf> {
        match self {
            Self::Op { op: Op::CopyTo | Op::MoveTo, dest, .. } => dest.clone(),
            Self::Op { .. } => input.parent().map(Path::to_path_buf),
            Self::Images { settings, .. } => Some(settings.folder(input)),
        }
    }
    /// Its name in the job history.
    pub fn id(&self) -> &'static str { match self { Self::Op { op, .. } => registry::id_of(*op), Self::Images { .. } => "image.batch" } }
    /// All files give one result.
    pub fn is_aggregate(&self) -> bool { matches!(self, Self::Op { op: Op::Zip, .. }) }
}

/// `dir`: the data folder, with the blocklist and the quarantine.
#[derive(Debug, Clone, PartialEq)]
pub struct Scan { pub dir: PathBuf, pub defender: bool, pub clamav: bool, /** Decodes also what looks clean. */ pub deep: bool }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict { Clean, Suspicious, Dangerous, /** Says nothing about the file: it could not be read, or there was too little memory. */ NotScanned }

/// What a scan found out about one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub verdict: Verdict,
    pub score: u32,
    pub sha256: String,
    /// English, Vietnamese, evidence.
    pub reasons: Vec<(String, String, String)>,
    /// Where a dangerous file is now, when it could be moved to quarantine.
    pub stored: Option<PathBuf>,
}
/// With this many reasons of the greatest length and a path a message still fits in its frame.
const MAX_REASONS: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum PickKind { Folder, Images, /** A new file; this is the name to begin with. */ Save(String) }

/// A file dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick { pub kind: PickKind, pub title: String, /** Window handle the dialog belongs to. */ pub owner: u64 }

#[derive(Debug, Clone, PartialEq)]
pub enum ToWorker {
    Task(Task),
    /// A file that "replace earlier results" must leave alone.
    Keep(PathBuf),
    Item(PathBuf, FileKind),
    Undo(Undo),
    /// A folder that was made for the results.
    Made(PathBuf),
    /// No more input: start. From now on the end of stdin means "cancel".
    Go,
    /// For a preview, after `Go`.
    Settings(ConversionSettings),
}

/// The original of a preview or its result.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub result: bool,
    /// Of the whole image, of which `pixels` is a small copy.
    pub size: (u32, u32),
    /// Of the file.
    pub bytes: u64,
    pub pixels: Pixels,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FromWorker {
    /// Items are counted from 0 in the order they were sent.
    Started(u32),
    Done { item: u32, output: PathBuf },
    Failed { item: u32, reason: Reason, detail: String },
    /// The folder for the result of this item was not there; the worker has just made it. `up`: 0, or how far above it another one is that it had to make first.
    Made { item: u32, up: u32 },
    /// So many percent of this item are done.
    Part { item: u32, percent: u8 },
    /// One line of file information: section, name, value.
    Field([String; 3]),
    Picked(PathBuf),
    End,
    Picture(Picture),
    Scanned { item: u32, found: Found },
    Step(Step),
    /// FFmpeg works. `own`: Gdra downloaded it.
    Ffmpeg { own: bool, folder: PathBuf },
}

struct Out(Vec<u8>);

/// Most bytes in a frame with this tag.
fn most(tag: u8) -> usize { if tag == PICTURE { MAX_PICTURE } else { MAX_FRAME } }

impl Out {
    fn u8(&mut self, v: u8) { self.0.push(v); }
    fn u32(&mut self, v: u32) { self.0.extend(v.to_le_bytes()); }
    fn u64(&mut self, v: u64) { self.0.extend(v.to_le_bytes()); }
    fn text(&mut self, s: &str) {
        let end = s.char_indices().nth(MAX_TEXT).map_or(s.len(), |(i, _)| i);
        self.u32(end as u32);
        self.0.extend(&s.as_bytes()[..end]);
    }
    /// UTF-16 as Windows has it, so a name with half a surrogate pair survives.
    fn path(&mut self, p: &Path) {
        let at = self.0.len();
        self.u32(0);
        for c in p.as_os_str().encode_wide() { self.0.extend(c.to_le_bytes()); }
        let units = (self.0.len() - at - 4) as u32 / 2;
        self.0[at..at + 4].copy_from_slice(&units.to_le_bytes());
    }
    fn some<T>(&mut self, v: Option<T>, put: impl FnOnce(&mut Self, T)) {
        self.u8(v.is_some() as u8);
        if let Some(v) = v { put(self, v); }
    }
    fn send(mut self, w: &mut dyn Write) -> io::Result<()> {
        let len = self.0.len() - 4;
        if len > most(self.0[4]) { return Err(io::ErrorKind::InvalidInput.into()); }
        self.0[..4].copy_from_slice(&(len as u32).to_le_bytes());
        w.write_all(&self.0)
    }
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> { self.take(1).map(|b| b[0]) }
    fn flag(&mut self) -> Option<bool> { match self.u8()? { 0 => Some(false), 1 => Some(true), _ => None } }
    fn u32(&mut self) -> Option<u32> { Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?)) }
    fn u64(&mut self) -> Option<u64> { Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?)) }
    fn text(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        if n > MAX_TEXT * 4 { return None; }
        std::str::from_utf8(self.take(n)?).ok().map(str::to_string)
    }
    fn path(&mut self) -> Option<PathBuf> {
        let bytes = (self.u32()? as usize).checked_mul(2)?;
        let units: Vec<u16> = self.take(bytes)?.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        (!units.is_empty() && !units.contains(&0)).then(|| OsString::from_wide(&units).into())
    }
    fn some<T>(&mut self, get: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> {
        if self.flag()? { get(self).map(Some) } else { Some(None) }
    }
}

/// The next frame, `None` when the other side closed the pipe between two frames.
fn receive<T>(r: &mut impl Read, parse: impl FnOnce(u8, &mut In) -> Option<T>) -> io::Result<Option<T>> {
    let mut len = [0; 4];
    if r.read(&mut len[..1])? == 0 { return Ok(None); }
    r.read_exact(&mut len[1..])?;
    let len = u32::from_le_bytes(len) as usize;
    let bad = || io::Error::from(io::ErrorKind::InvalidData);
    if len == 0 || len > MAX_PICTURE { return Err(bad()); }
    let mut tag = [0];
    r.read_exact(&mut tag)?;
    if len > most(tag[0]) { return Err(bad()); }
    let mut frame = vec![0; len - 1];
    r.read_exact(&mut frame)?;
    let mut payload = In(&frame);
    let message = parse(tag[0], &mut payload).filter(|_| payload.0.is_empty());
    message.map(Some).ok_or_else(bad)
}

/// A frame to fill: room for the length, then the tag.
fn frame(tag: u8) -> Out { Out(vec![0, 0, 0, 0, tag]) }

impl ToWorker {
    pub fn write(&self, w: &mut dyn Write) -> io::Result<()> {
        let o = match self {
            Self::Task(Task::Batch(Work::Op { op, dest, suffix })) => {
                let mut o = frame(1);
                o.text(registry::id_of(*op));
                if let Op::Edit(p) = op { put_edit(&mut o, p); }
                o.some(dest.as_deref(), Out::path);
                o.text(suffix);
                o
            }
            Self::Task(Task::Batch(Work::Images { settings, replace })) => {
                let mut o = frame(2);
                put_settings(&mut o, settings);
                o.u8(*replace as u8);
                o
            }
            Self::Task(Task::Info(p)) => { let mut o = frame(3); o.path(p); o }
            Self::Task(Task::Pick(p)) => { let mut o = frame(4); o.some(match &p.kind { PickKind::Folder => Some(None), PickKind::Save(name) => Some(Some(name)), PickKind::Images => None }, |o, k| o.some(k, |o, n| o.text(n))); o.text(&p.title); o.u64(p.owner); o }
            Self::Keep(p) => { let mut o = frame(5); o.path(p); o }
            Self::Item(p, kind) => { let mut o = frame(6); o.path(p); o.u8(*kind as u8); o }
            Self::Made(p) => { let mut o = frame(15); o.path(p); o }
            Self::Go => frame(7),
            Self::Task(Task::Clipboard(folder)) => { let mut o = frame(8); o.path(folder); o }
            Self::Task(Task::Undo) => frame(9),
            Self::Task(Task::Scan(s)) => { let mut o = frame(13); o.path(&s.dir); for v in [s.defender, s.clamav, s.deep] { o.u8(v as u8); } o }
            Self::Task(Task::Preview(p, area)) => { let mut o = frame(11); o.path(p); o.u32(area.0); o.u32(area.1); o }
            Self::Task(Task::Ffmpeg { install }) => { let mut o = frame(14); o.u8(*install as u8); o }
            Self::Settings(s) => { let mut o = frame(12); put_settings(&mut o, s); o }
            Self::Undo(u) => {
                let mut o = frame(10);
                let (from, path, size, modified) = match u { Undo::Created { path, size, modified } => (None, path, size, modified), Undo::Moved { from, to, size, modified } => (Some(from), to, size, modified) };
                o.some(from, |o, p| o.path(p));
                o.path(path);
                o.u64(*size);
                o.some(modified.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()), |o, t| o.u64(t.as_nanos() as u64));
                o
            }
        };
        o.send(w)
    }

    pub fn read(r: &mut impl Read) -> io::Result<Option<Self>> {
        receive(r, |tag, i| Some(match tag {
            1 => {
                let id = i.text()?;
                let mut op = registry::all().find(|d| d.id == id)?.op;
                if let Op::Edit(p) = &mut op { *p = get_edit(i)?; }
                Self::Task(Task::Batch(Work::Op { op, dest: i.some(In::path)?, suffix: i.text()? }))
            }
            2 => Self::Task(Task::Batch(Work::Images { settings: get_settings(i)?, replace: i.flag()? })),
            3 => Self::Task(Task::Info(i.path()?)),
            4 => Self::Task(Task::Pick(Pick { kind: match i.some(|i| i.some(In::text))? { None => PickKind::Images, Some(None) => PickKind::Folder, Some(Some(name)) => PickKind::Save(name) }, title: i.text()?, owner: i.u64()? })),
            5 => Self::Keep(i.path()?),
            6 => { let p = i.path()?; let kind = i.u8()?; Self::Item(p, FileKind::ALL.into_iter().find(|k| *k as u8 == kind)?) }
            7 => Self::Go,
            8 => Self::Task(Task::Clipboard(i.path()?)),
            9 => Self::Task(Task::Undo),
            10 => {
                let (from, path, size) = (i.some(In::path)?, i.path()?, i.u64()?);
                let modified = i.some(In::u64)?.map(|t| SystemTime::UNIX_EPOCH + Duration::from_nanos(t));
                Self::Undo(match from { Some(from) => Undo::Moved { from, to: path, size, modified }, None => Undo::Created { path, size, modified } })
            }
            11 => Self::Task(Task::Preview(i.path()?, (i.u32()?, i.u32()?))),
            12 => Self::Settings(get_settings(i)?),
            13 => Self::Task(Task::Scan(Scan { dir: i.path()?, defender: i.flag()?, clamav: i.flag()?, deep: i.flag()? })),
            14 => Self::Task(Task::Ffmpeg { install: i.flag()? }),
            15 => Self::Made(i.path()?),
            _ => return None,
        }))
    }
}

impl FromWorker {
    pub fn write(&self, w: &mut dyn Write) -> io::Result<()> {
        let o = match self {
            Self::Started(n) => { let mut o = frame(1); o.u32(*n); o }
            Self::Done { item, output } => { let mut o = frame(2); o.u32(*item); o.path(output); o }
            Self::Failed { item, reason, detail } => { let mut o = frame(3); o.u32(*item); o.u8(*reason as u8); o.text(detail); o }
            Self::Made { item, up } => { let mut o = frame(11); o.u32(*item); o.u32(*up); o }
            Self::Part { item, percent } => { let mut o = frame(12); o.u32(*item); o.u8(*percent); o }
            Self::Field(f) => { let mut o = frame(4); for s in f { o.text(s); } o }
            Self::Picked(p) => { let mut o = frame(5); o.path(p); o }
            Self::End => frame(6),
            Self::Picture(p) => {
                let mut o = frame(PICTURE);
                o.0.reserve(p.pixels.data().len() + 25);
                o.u8(p.result as u8);
                for v in [p.size.0, p.size.1] { o.u32(v); }
                o.u64(p.bytes);
                for v in [p.pixels.width(), p.pixels.height()] { o.u32(v); }
                o.0.extend(p.pixels.data());
                o
            }
            Self::Scanned { item, found } => {
                let mut o = frame(8);
                o.u32(*item);
                o.u8(found.verdict as u8);
                o.u32(found.score);
                o.text(&found.sha256);
                o.some(found.stored.as_deref(), Out::path);
                for (en, vi, detail) in found.reasons.iter().take(MAX_REASONS) { for s in [en, vi, detail] { o.text(s); } }
                o
            }
            Self::Step(s) => { let mut o = frame(9); o.some(match s { Step::Downloading(got) => Some(*got), _ => None }, Out::u64); o.u8((*s == Step::Extracting) as u8); o }
            Self::Ffmpeg { own, folder } => { let mut o = frame(10); o.u8(*own as u8); o.path(folder); o }
        };
        o.send(w)
    }

    pub fn read(r: &mut impl Read) -> io::Result<Option<Self>> {
        receive(r, |tag, i| Some(match tag {
            1 => Self::Started(i.u32()?),
            2 => Self::Done { item: i.u32()?, output: i.path()? },
            3 => Self::Failed { item: i.u32()?, reason: Reason::from_code(i.u8()?)?, detail: i.text()? },
            4 => Self::Field([i.text()?, i.text()?, i.text()?]),
            5 => Self::Picked(i.path()?),
            6 => Self::End,
            PICTURE => Self::Picture(Picture { result: i.flag()?, size: (i.u32()?, i.u32()?), bytes: i.u64()?,
                pixels: { let (w, h) = (i.u32()?, i.u32()?); Pixels::new(w, h, i.take(i.0.len())?.to_vec())? } }),
            8 => Self::Scanned { item: i.u32()?, found: Found {
                verdict: { let v = i.u8()?; [Verdict::Clean, Verdict::Suspicious, Verdict::Dangerous, Verdict::NotScanned].into_iter().find(|k| *k as u8 == v)? },
                score: i.u32()?, sha256: i.text()?, stored: i.some(In::path)?,
                reasons: { let mut all = Vec::new(); while !i.0.is_empty() { if all.len() == MAX_REASONS { return None; } all.push((i.text()?, i.text()?, i.text()?)); } all },
            } },
            9 => Self::Step(match (i.some(In::u64)?, i.flag()?) { (Some(got), _) => Step::Downloading(got), (None, false) => Step::Verifying, (None, true) => Step::Extracting }),
            10 => Self::Ffmpeg { own: i.flag()?, folder: i.path()? },
            11 => Self::Made { item: i.u32()?, up: i.u32()? },
            12 => Self::Part { item: i.u32()?, percent: i.u8().filter(|p| *p <= 100)? },
            _ => return None,
        }))
    }
}

/// The input of a batch as the worker needs it.
pub fn item(path: PathBuf, kind: FileKind) -> Item {
    Item { name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path, kind }
}

fn put_edit(o: &mut Out, p: &EditParams) {
    for v in [p.scale_pct as u32, p.max_side, p.rotate as u32] { o.u32(v); }
    for v in [p.flip_h as u8, p.flip_v as u8, p.gray as u8, p.quality] { o.u8(v); }
    o.text(p.format.extension());
}

fn get_edit(i: &mut In) -> Option<EditParams> {
    Some(EditParams { scale_pct: i.u32()?.try_into().ok()?, max_side: i.u32()?, rotate: i.u32()?.try_into().ok()?,
        flip_h: i.flag()?, flip_v: i.flag()?, gray: i.flag()?, quality: i.u8()?, format: get_format(i)? })
}

fn get_format(i: &mut In) -> Option<OutputFormat> {
    let ext = i.text()?;
    std::iter::once(OutputFormat::Same).chain(OutputFormat::ALL).find(|f| f.extension() == ext)
}

fn put_settings(o: &mut Out, s: &ConversionSettings) {
    o.text(s.format.extension());
    o.u8(s.quality);
    o.u8(s.avif_speed);
    o.some(s.output_dir.as_deref(), Out::path);
    o.some(s.max_width, Out::u32);
    o.some(s.max_height, Out::u32);
    o.text(&s.compression.code());
}

fn get_settings(i: &mut In) -> Option<ConversionSettings> {
    Some(ConversionSettings { format: get_format(i)?, quality: i.u8()?, avif_speed: i.u8()?, output_dir: i.some(In::path)?,
        max_width: i.some(In::u32)?, max_height: i.some(In::u32)?, compression: Compression::from_code(&i.text()?)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> (Vec<ToWorker>, Vec<FromWorker>) {
        let odd: PathBuf = OsString::from_wide(&[0x43, 0x3A, 0x5C, 0xD800, 0x1EA3]).into(); // half a surrogate pair
        let work = |op, dest: Option<&str>| ToWorker::Task(Task::Batch(Work::Op { op, dest: dest.map(PathBuf::from), suffix: "xoay".into() }));
        let edit = EditParams { scale_pct: 250, max_side: 70_000, rotate: 270, flip_v: true, quality: 7, format: OutputFormat::WebP, ..Default::default() };
        let settings = ConversionSettings { format: OutputFormat::Avif, quality: 3, output_dir: Some(odd.clone()), max_width: Some(9), compression: Compression::TargetKb(300), ..Default::default() };
        let mut to: Vec<_> = registry::all().map(|d| work(d.op, None)).collect();
        to.extend([work(Op::MoveTo, Some("D:\\đích")), work(Op::Edit(edit), None),
            ToWorker::Task(Task::Batch(Work::Images { settings, replace: true })), ToWorker::Task(Task::Batch(Work::Images { settings: Default::default(), replace: false })),
            ToWorker::Task(Task::Info(odd.clone())), ToWorker::Task(Task::Pick(Pick { kind: PickKind::Folder, title: "Chọn".into(), owner: u64::MAX })),
            ToWorker::Task(Task::Pick(Pick { kind: PickKind::Images, title: String::new(), owner: 0 })), ToWorker::Task(Task::Pick(Pick { kind: PickKind::Save("a.csv".into()), title: "Lưu".into(), owner: 0 })),
            ToWorker::Task(Task::Scan(Scan { dir: odd.clone(), defender: true, clamav: false, deep: true })),
            ToWorker::Task(Task::Ffmpeg { install: true }), ToWorker::Task(Task::Ffmpeg { install: false }),
            ToWorker::Keep(odd.clone()), ToWorker::Made(odd.clone()), ToWorker::Item(odd.clone(), FileKind::Other), ToWorker::Go,
            ToWorker::Task(Task::Clipboard(odd.clone())), ToWorker::Task(Task::Undo),
            ToWorker::Task(Task::Preview(odd.clone(), (460, 195))), ToWorker::Settings(ConversionSettings { format: OutputFormat::Avif, max_height: Some(9), ..Default::default() }),
            ToWorker::Undo(Undo::Created { path: odd.clone(), size: u64::MAX, modified: None }),
            ToWorker::Undo(Undo::Moved { from: odd.clone(), to: "D:\\đích\\a".into(), size: 1, modified: Some(SystemTime::UNIX_EPOCH + Duration::from_nanos(1_790_000_000_123_456_700)) })]);
        let from = vec![FromWorker::Started(u32::MAX), FromWorker::Made { item: 7, up: 2 }, FromWorker::Part { item: 7, percent: 100 }, FromWorker::Done { item: 1, output: odd.clone() }, FromWorker::Failed { item: 2, reason: Reason::Windows, detail: "ổ đĩa đầy".into() },
            FromWorker::Field(["a".into(), String::new(), "c".into()]), FromWorker::Picked(odd.clone()), FromWorker::End,
            FromWorker::Step(Step::Downloading(1 << 40)), FromWorker::Step(Step::Verifying), FromWorker::Step(Step::Extracting), FromWorker::Ffmpeg { own: true, folder: odd.clone() },
            FromWorker::Scanned { item: 1, found: Found { verdict: Verdict::Dangerous, score: 100, sha256: "ab".into(), stored: Some(odd), reasons: vec![("a".into(), "ả".into(), String::new()); MAX_REASONS] } },
            FromWorker::Scanned { item: 0, found: Found { verdict: Verdict::NotScanned, score: 0, sha256: String::new(), stored: None, reasons: Vec::new() } },
            FromWorker::Picture(Picture { result: true, size: (4000, 3000), bytes: 1 << 40, pixels: Pixels::new(3, 2, vec![7; 24]).unwrap() })];
        (to, from)
    }

    fn bytes() -> (Vec<u8>, Vec<u8>) {
        let (to, from) = all();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for m in &to { m.write(&mut a).unwrap(); }
        for m in &from { m.write(&mut b).unwrap(); }
        (a, b)
    }

    #[test]
    fn every_message_reads_back() {
        let ((to, from), (a, b)) = (all(), bytes());
        let (mut a, mut b) = (&a[..], &b[..]);
        for m in &to { assert_eq!(ToWorker::read(&mut a).unwrap().as_ref(), Some(m)); }
        for m in &from { assert_eq!(FromWorker::read(&mut b).unwrap().as_ref(), Some(m)); }
        assert_eq!((ToWorker::read(&mut a).unwrap(), FromWorker::read(&mut b).unwrap()), (None, None), "a closed pipe is not an error");
    }

    #[test]
    fn long_texts_are_cut_and_long_paths_refused() {
        let mut b = Vec::new();
        FromWorker::Failed { item: 0, reason: Reason::Blocked, detail: "ả".repeat(200_000) }.write(&mut b).unwrap();
        assert!(matches!(FromWorker::read(&mut &b[..]).unwrap(), Some(FromWorker::Failed { detail, .. }) if detail == "ả".repeat(MAX_TEXT)));
        assert!(ToWorker::Keep("x".repeat(MAX_FRAME).into()).write(&mut Vec::new()).is_err());
        let long = "x".repeat(9999);
        let found = Found { verdict: Verdict::Dangerous, score: 1, sha256: long.clone(), stored: Some("ả".repeat(5000).into()), reasons: vec![(long.clone(), long.clone(), "ả".repeat(9999)); 99] };
        let mut b = Vec::new();
        FromWorker::Scanned { item: 0, found }.write(&mut b).unwrap();
        assert!(matches!(FromWorker::read(&mut &b[..]).unwrap(), Some(FromWorker::Scanned { found, .. }) if found.reasons.len() == MAX_REASONS));
    }

    /// A reader that fails the test when more is asked for than a frame may hold.
    struct Bounded<'a>(&'a [u8]);
    impl Read for Bounded<'_> {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { assert!(b.len() <= MAX_PICTURE, "{} bytes reserved", b.len()); self.0.read(b) }
    }

    #[test]
    fn a_picture_is_the_only_large_frame_and_must_be_whole() {
        let (w, h) = MAX_AREA;
        let picture = |w: u32, h: u32, len: usize| [&[1][..], &[0; 16], &w.to_le_bytes(), &h.to_le_bytes(), &vec![0; len]].concat();
        let read = |tag: u8, payload: &[u8]| FromWorker::read(&mut Bounded(&[&(payload.len() as u32 + 1).to_le_bytes()[..], &[tag], payload].concat())).map_err(|e| e.kind());
        let largest = picture(w, h, (w * h * 4) as usize);
        assert!(matches!(read(PICTURE, &largest), Ok(Some(FromWorker::Picture(p))) if (p.pixels.width(), p.pixels.height()) == MAX_AREA));
        assert_eq!(read(2, &largest), Err(io::ErrorKind::InvalidData), "refused before anything is reserved");
        for bad in [picture(2, 2, 15), picture(2, 2, 17), picture(0, 0, 0), picture(u32::MAX, u32::MAX, 4), picture(1, 1, 4)[..22].to_vec()] { assert_eq!(read(PICTURE, &bad), Err(io::ErrorKind::InvalidData)); }
        assert_eq!(read(PICTURE, &[&picture(1, 1, 0)[..], &[9, 9, 9, 0]].concat()), Err(io::ErrorKind::InvalidData), "colours above their alpha");
    }

    #[test]
    fn bad_frames_are_errors() {
        let read = |b: &[u8]| FromWorker::read(&mut Bounded(b)).map_err(|e| e.kind());
        let frame = |tag: u8, payload: &[u8]| [&(payload.len() as u32 + 1).to_le_bytes()[..], &[tag], payload].concat();
        assert_eq!(read(&[0xFF; 5]), Err(io::ErrorKind::InvalidData), "4 GB");
        assert_eq!(read(&(MAX_PICTURE as u32 + 1).to_le_bytes()), Err(io::ErrorKind::InvalidData));
        assert_eq!(read(&[0; 4]), Err(io::ErrorKind::InvalidData), "no tag");
        assert_eq!(read(&[9, 0]), Err(io::ErrorKind::UnexpectedEof), "cut off");
        for (tag, payload) in [(0, &b""[..]), (12, b"\0\0\0\0\x65"), (99, b""), (1, b"abc"), (6, b"x"), (3, b"\0\0\0\0\xFF\0\0\0\0"), (5, b"\0\0\0\0"), (5, b"\x01\0\0\0\0\0"),
            (5, b"\xFF\xFF\xFF\xFFab"), (4, b"\x01\0\0\0\xFF"), (4, b"\xFF\xFF\xFF\xFF")] {
            assert_eq!(read(&frame(tag, payload)), Err(io::ErrorKind::InvalidData), "{tag} {payload:?}");
        }
    }

    /// Changed, cut and random bytes give messages or errors, never a panic or a large reservation.
    #[test]
    fn fuzz() {
        let (a, b) = bytes();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed as usize % n };
        for round in 0..20_000 {
            let mut bytes = match round % 3 { 0 => a.clone(), 1 => b.clone(), _ => (0..rnd(200)).map(|_| rnd(256) as u8).collect() };
            for _ in 0..rnd(6) { if !bytes.is_empty() { let i = rnd(bytes.len()); bytes[i] = rnd(256) as u8; } }
            bytes.truncate(rnd(bytes.len() + 1));
            let (mut x, mut y) = (Bounded(&bytes), Bounded(&bytes));
            while let Ok(Some(_)) = ToWorker::read(&mut x) {}
            while let Ok(Some(_)) = FromWorker::read(&mut y) {}
        }
    }
}
