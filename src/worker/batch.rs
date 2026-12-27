//! Runs one operation over many files: as many at once as fit in memory, and one failure never stops the others.
use crate::{domain::{context::Item, conversion::{ConversionSettings, OutputFormat}, output::Replace, reason::Reason, registry::{EditParams, Op}},
    engine::{decoder, edit, pipeline::{self, Plan}}, files::{archive, transfer}, ipc::{FromWorker, Work}, media::{audio, ffmpeg}, security::sandbox::job::ram};
use std::{path::{Path, PathBuf}, sync::{Condvar, Mutex, atomic::{AtomicBool, Ordering}}};

const MB: u64 = 1 << 20;

/// `replace`: set when earlier results may be replaced.
pub fn run(work: &Work, items: &[Item], replace: Option<&Replace>, cancel: &AtomicBool, send: &(impl Fn(FromWorker) + Sync)) {
    let answer = |item: usize, result: Result<PathBuf, String>| {
        let item = item as u32;
        send(match result {
            Ok(output) => FromWorker::Done { item, output },
            Err(e) => { let (reason, detail) = Reason::parse(&e); FromWorker::Failed { item, reason, detail: detail.into() } }
        });
    };
    if work.is_aggregate() {
        send(FromWorker::Started(0));
        return answer(0, archive::zip(items));
    }
    let threads = set_threads();
    // The job object allows 8 processes, and an FFmpeg behind a shim takes 2.
    let limit = if matches!(work, Work::Op { op: Op::Audio(_), .. }) { threads.min(3) } else { threads };
    let budget = (512 * MB).min(ram().1 / 4);
    let (load, ended) = (Mutex::new(Load::default()), Condvar::new());
    let lock = || load.lock().unwrap_or_else(|e| e.into_inner());
    let (answer, lock, ended) = (&answer, &lock, &ended);
    rayon::in_place_scope(|s| for (i, item) in items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) { break; }
        send(FromWorker::Started(i as u32)); // before the header is read: that may be what crashes
        if !item.is_current() { answer(i, Err(Reason::Changed.key().into())); continue; }
        let need = need(work, item);
        let mut now = lock();
        let fits = loop {
            let (total, free) = ram();
            match now.admit(need, limit, budget, free.min(total / 2)) { // the job object ends a worker at half of all
                Admission::Start => break true,
                Admission::Refuse => break false,
                Admission::Wait => now = ended.wait(now).unwrap_or_else(|e| e.into_inner()),
            }
        };
        if !fits { drop(now); answer(i, Err(Reason::NoMemory.key().into())); continue; }
        now.running += 1;
        now.used += need;
        drop(now);
        s.spawn(move |_| {
            #[cfg(debug_assertions)]
            misbehave(item);
            answer(i, match work {
                Work::Op { op, dest, suffix } => apply(*op, item, dest.as_deref(), suffix, cancel),
                Work::Images { settings, .. } => pipeline::convert(&item.path, settings, replace).map(|d| d.output_path).map_err(|e| format!("{e:#}")),
            });
            let mut now = lock();
            now.running -= 1;
            now.used -= need;
            ended.notify_one();
        });
    });
}

/// Half of the logical cores, shared by the files and by the AVIF encoder inside one file.
pub fn set_threads() -> usize {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2));
    // Deep stacks: while a thread waits for its part of an AVIF it may take the next file.
    let _ = rayon::ThreadPoolBuilder::new().num_threads(threads).stack_size(8 << 20).build_global();
    threads
}

/// Files being worked on and the memory they were given.
#[derive(Default)]
struct Load { running: usize, used: u64 }

#[derive(Debug, PartialEq)]
enum Admission { Start, Wait, Refuse }

impl Load {
    /// Files share `budget`; one that needs more runs alone, unless it needs more than is `free`.
    fn admit(&self, need: u64, limit: usize, budget: u64, free: u64) -> Admission {
        match self.running {
            0 if need > free => Admission::Refuse,
            0 => Admission::Start,
            n if n < limit && self.used.saturating_add(need) <= budget => Admission::Start,
            _ => Admission::Wait,
        }
    }
}

/// Bytes one file may take at its peak; 0 when no picture is decoded.
fn need(work: &Work, item: &Item) -> u64 {
    let (edit, format) = match work {
        Work::Images { settings, .. } => (EditParams::NONE, settings.format),
        Work::Op { op, .. } => match changes(*op) { Some(p) => (p, p.format), None => return 0 },
    };
    let format = if format == OutputFormat::Same { OutputFormat::of_path(&item.path) } else { format };
    let file = std::fs::metadata(&item.path).map_or(0, |m| m.len());
    let svg = item.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    // Without a readable header the decoder refuses the file too, and says why.
    decoder::header(&item.path).map_or(file + 20 * MB, |size| estimate(size, file, svg, format, &edit))
}

/// From measured peaks (02-architecture, 2.3) with P = the pixels at 4 bytes, or 8 for 16-bit colour.
fn estimate((w, h, pixel): (u32, u32, u32), file: u64, svg: bool, format: OutputFormat, p: &EditParams) -> u64 {
    let area = |w: u32, h: u32| w as u64 * h as u64;
    let (new_w, new_h) = edit::size(w, h, &EditParams { rotate: 0, ..*p });
    let mut pixels = area(w, h).saturating_mul(pixel as u64).max(area(new_w, new_h).saturating_mul(4));
    // Lanczos works in f32: 16 bytes for each pixel of the half-scaled picture.
    if (new_w, new_h) != (w, h) { pixels = pixels.saturating_add(area(w, new_h).saturating_mul(16)); }
    match format {
        OutputFormat::Avif => pixels.saturating_mul(7).saturating_add(20 * MB),
        _ => (pixels / 2).saturating_mul(5).saturating_add(file + if svg { 40 } else { 20 } * MB), // SVG loads the system fonts
    }
}

/// What an image operation changes, `None` for the other operations.
fn changes(op: Op) -> Option<EditParams> {
    let same = EditParams::NONE;
    Some(match op {
        Op::Convert(format) => EditParams { format, ..same },
        Op::Rotate(rotate) => EditParams { rotate, ..same },
        Op::Flip(h) => EditParams { flip_h: h, flip_v: !h, ..same },
        Op::Grayscale => EditParams { gray: true, ..same },
        Op::Compress(quality) => EditParams { quality, ..same },
        // Decoding then encoding keeps pixels only: EXIF (incl. GPS), XMP, ICC and PNG text chunks are not written back.
        Op::StripMetadata => EditParams { quality: 95, ..same },
        Op::Edit(p) => p,
        _ => return None,
    })
}

/// One operation on one file. `dest` is the folder picked for Copy to / Move to; `suffix` names tool outputs
/// ("photo-rotated.png"), already in the UI language.
pub fn apply(op: Op, item: &Item, dest: Option<&Path>, suffix: &str, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let dir = item.path.parent().ok_or("No parent folder")?;
    let stem = item.path.file_stem().map_or_else(|| item.name.clone(), |s| s.to_string_lossy().into_owned());
    if let Some(p) = changes(op) {
        p.validate()?;
        let settings = ConversionSettings { format: p.format, quality: p.quality, ..Default::default() };
        let stem = if matches!(op, Op::Convert(_)) || suffix.is_empty() { stem } else { format!("{stem}-{suffix}") };
        let plan = Plan { settings: &settings, edit: Some(&p), dir, stem: &stem, keep_smaller: false, replace: None };
        return pipeline::run(&item.path, &plan).map(|d| d.output_path).map_err(|e| format!("{e:#}"));
    }
    match op {
        Op::Audio(f) => audio::convert(&ffmpeg::cached().ok_or(Reason::NeedsFfmpeg.key())?, &item.path, dir, &stem, f, cancel),
        Op::Extract => archive::extract(item),
        Op::CopyTo => transfer::copy_to(item, dest.ok_or("No destination")?),
        Op::MoveTo => transfer::move_to(item, dest.ok_or("No destination")?),
        _ => Err("Not a per-file job".into()),
    }
}

/// Debug builds with `GDRA_WORKER_TEST` set: a file named after a fault has it, so the resident's answer can be tested.
#[cfg(debug_assertions)]
pub fn misbehave(item: &Item) {
    use std::{io::Write, time::Duration};
    if std::env::var_os("GDRA_WORKER_TEST").is_none() { return; }
    match item.name.split('.').next() {
        Some("crash") => std::process::abort(),
        Some("panic") => panic!("test"),
        Some("garbage") => { let _ = std::io::stdout().write_all(&[0xFF; 64]).and_then(|()| std::io::stdout().flush()); }
        Some("hang") => {}
        Some("slow") => return std::thread::sleep(Duration::from_secs(2)),
        _ => return,
    }
    // As in the middle of writing a result.
    std::mem::forget(item.path.parent().map(crate::domain::output::Temp::new));
    std::thread::sleep(Duration::from_secs(3600));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::context::FileContext;

    #[test]
    fn admission() {
        let load = |running, used| Load { running, used };
        let admit = |l: Load, need| l.admit(need, 4, 100, 1000);
        assert_eq!(admit(load(0, 0), 60), Admission::Start);
        assert_eq!(admit(load(1, 60), 40), Admission::Start, "exactly full");
        assert_eq!(admit(load(1, 60), 41), Admission::Wait);
        assert_eq!(admit(load(0, 0), 900), Admission::Start, "over the budget, but alone");
        assert_eq!(admit(load(1, 900), 0), Admission::Wait, "and nothing joins it");
        assert_eq!(admit(load(0, 0), 1001), Admission::Refuse);
        assert_eq!(admit(load(1, 10), 1001), Admission::Wait, "judged when the others have given their memory back");
        assert_eq!(admit(load(4, 0), 0), Admission::Wait, "one file for each thread");
        assert_eq!(admit(load(1, 10), u64::MAX), Admission::Wait);
    }

    #[test]
    fn estimates_match_the_measured_peaks() {
        let mb = |size, file: u64, svg, format, p: EditParams| estimate(size, file * MB, svg, format, &p) / MB;
        let (photo, none) = ((4000, 3000, 4), EditParams::NONE);
        assert_eq!(mb(photo, 23, false, OutputFormat::WebP, none), 157, "measured 155");
        assert_eq!(mb(photo, 23, false, OutputFormat::Avif, none), 340, "measured 314");
        assert_eq!(mb((1024, 1024, 4), 0, true, OutputFormat::Png, none), 50, "measured 37");
        assert_eq!(mb((4000, 3000, 8), 0, false, OutputFormat::Png, none), 248, "16-bit");
        assert!(mb(photo, 0, false, OutputFormat::Png, EditParams { scale_pct: 200, ..none }) > 4 * 114, "an enlarged result counts");
        assert_eq!(estimate((u32::MAX, u32::MAX, 16), 0, false, OutputFormat::Avif, &none), u64::MAX, "a lying header does not wrap");
    }

    #[test]
    fn convert_keeps_source_and_names_safely() {
        let dir = std::env::temp_dir().join(format!("gdra-exec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("pic.png");
        image::RgbImage::from_pixel(8, 6, image::Rgb([200, 10, 10])).save(&src).unwrap();
        std::fs::write(dir.join("pic.jpg"), b"someone else's file").unwrap();
        let before = std::fs::read(&src).unwrap();
        let ctx = FileContext::new([src.clone()]);
        let out = apply(Op::Convert(OutputFormat::Jpeg), &ctx.items[0], None, "", &AtomicBool::new(false)).unwrap();
        assert_eq!(out, dir.join("pic (2).jpg"));
        assert_eq!(std::fs::read(&src).unwrap(), before, "source unchanged");
        assert_eq!(std::fs::read(dir.join("pic.jpg")).unwrap(), b"someone else's file");
        let rot = apply(Op::Rotate(90), &ctx.items[0], None, "rotated", &AtomicBool::new(false)).unwrap();
        assert_eq!(image::image_dimensions(&rot).unwrap(), (6, 8));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_image_fails_without_output() {
        let dir = std::env::temp_dir().join(format!("gdra-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bad.png"), b"\x89PNG\r\n\x1a\nnope").unwrap();
        let ctx = FileContext::new([dir.join("bad.png")]);
        assert!(apply(Op::Convert(OutputFormat::Jpeg), &ctx.items[0], None, "", &AtomicBool::new(false)).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp or partial file left");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
