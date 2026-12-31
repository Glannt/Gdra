//! SPEC §16.2 test matrix items that run without a GUI.
use image_converter::{app::{history::History, jobs::{self, News, Status}}, domain::{context::FileContext, registry::{self, Mode, Op}}, ipc::Work};
use std::{path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};

mod common;
use common::dir;

fn png(p: &PathBuf) { image::RgbImage::from_pixel(10, 4, image::Rgb([1, 2, 3])).save(p).unwrap(); }
fn op(id: &str) -> Op { registry::all().find(|d| d.id == id).unwrap().op }

fn available(mode: Mode, ctx: &FileContext) -> Vec<registry::Descriptor> { registry::all().filter(|d| d.mode == mode && registry::can_apply(d, ctx).is_ok()).collect() }

/// The queue of Gdra with its real worker processes; the history is in `dir`.
struct Jobs(jobs::Jobs);
impl Jobs {
    fn new(dir: &Path) -> Self { Self(jobs::Jobs::new(env!("CARGO_BIN_EXE_gdra").into(), History::open(dir.join("jobs.tsv"), 30, 0), Arc::new(|| {}))) }
    /// Runs one job to its end.
    fn run(&mut self, op: Op, files: &FileContext, dest: Option<PathBuf>, suffix: &str) -> (u64, Status) {
        let id = self.0.submit(Work::Op { op, dest, suffix: suffix.into() }, files.clone()).unwrap();
        let t = Instant::now();
        while !self.0.poll().contains(&News::Ended(id)) {
            assert!(t.elapsed() < Duration::from_secs(60), "job hung");
            std::thread::sleep(Duration::from_millis(5));
        }
        (id, self.0.list.iter().find(|j| j.id == id).unwrap().status)
    }
    /// Results taken back, and whether some were not.
    fn undo(&mut self, id: u64) -> (usize, bool) {
        assert!(self.0.undo(id));
        let t = Instant::now();
        loop {
            for n in self.0.poll() { if let News::Undone(u) = n { return (u.count, u.refused.is_some()); } }
            assert!(t.elapsed() < Duration::from_secs(30), "undo hung");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn the_folder_of_a_failed_test_goes_too() {
    let at = std::sync::Mutex::new(PathBuf::new());
    let failed = std::panic::catch_unwind(|| { let d = dir("fails"); png(&d.join("a.png")); *at.lock().unwrap() = d.to_path_buf(); assert!(!d.exists(), "on purpose"); });
    let at = at.into_inner().unwrap();
    assert!(failed.is_err() && at.is_absolute() && !at.exists());
}

#[test]
fn t002_mixed_selection_offers_only_common_operations() {
    let d = dir("mixed");
    png(&d.join("a.png"));
    std::fs::write(d.join("notes.txt"), "x").unwrap();
    let ctx = FileContext::new([d.join("a.png"), d.join("notes.txt")]);
    assert!(available(Mode::Convert, &ctx).is_empty());
    assert!(available(Mode::Tools, &ctx).is_empty());
    let actions: Vec<_> = available(Mode::Actions, &ctx).iter().map(|d| d.id).collect();
    assert!(actions.contains(&"action.zip") && !actions.contains(&"action.reveal"), "{actions:?}"); // reveal is single-only
    let png_only = FileContext::new([d.join("a.png")]);
    assert!(!available(Mode::Convert, &png_only).iter().any(|d| d.id == "convert.image.png"), "no PNG to PNG");
}

#[test]
fn t011_one_corrupt_file_does_not_stop_the_batch() {
    let (d, h) = (dir("batch"), dir("batch-history"));
    png(&d.join("good.png"));
    std::fs::write(d.join("bad.png"), b"not an image").unwrap();
    let ctx = FileContext::new([d.join("good.png"), d.join("bad.png")]);
    assert_eq!(Jobs::new(&h).run(op("convert.image.jpg"), &ctx, None, "").1, Status::Partial);
    assert!(d.join("good.jpg").exists() && !d.join("bad.jpg").exists());
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 3, "no temp files left");
}

#[test]
fn t017_undo_refuses_modified_output_and_runs_once() {
    let d = dir("undo");
    png(&d.join("a.png"));
    png(&d.join("b.png"));
    let mut jobs = Jobs::new(&d);
    let ctx = FileContext::new([d.join("a.png")]);
    let (id, status) = jobs.run(op("tool.image.grayscale"), &ctx, None, "gray");
    assert_eq!(status, Status::Succeeded);
    let out = d.join("a-gray.png");
    std::fs::write(&out, b"user edited this").unwrap();
    assert_eq!(jobs.undo(id), (0, true));
    assert!(out.exists(), "modified output is left alone");
    let (id, status) = jobs.run(op("tool.image.flip.h"), &FileContext::new([d.join("b.png")]), None, "flipped");
    assert_eq!(status, Status::Succeeded);
    assert_eq!(jobs.undo(id), (1, false));
    assert!(!d.join("b-flipped.png").exists(), "sent to the Recycle Bin");
    assert!(!jobs.0.undo(id), "second undo refused");
}

#[test]
fn t015_move_never_overwrites_and_undo_moves_back() {
    let (src, dst) = (dir("mv-src"), dir("mv-dst"));
    std::fs::write(src.join("r.txt"), "mine").unwrap();
    std::fs::write(dst.join("r.txt"), "theirs").unwrap();
    let mut jobs = Jobs::new(&src);
    let (id, status) = jobs.run(op("action.move_to"), &FileContext::new([src.join("r.txt")]), Some(dst.clone()), "");
    assert_eq!(status, Status::Succeeded);
    assert_eq!(std::fs::read_to_string(dst.join("r.txt")).unwrap(), "theirs");
    assert_eq!(std::fs::read_to_string(dst.join("r (2).txt")).unwrap(), "mine");
    assert_eq!(jobs.undo(id), (1, false));
    assert_eq!(std::fs::read_to_string(src.join("r.txt")).unwrap(), "mine");
}

#[test]
fn zip_and_copy_folder() {
    let d = dir("zip");
    std::fs::create_dir(d.join("f")).unwrap();
    std::fs::write(d.join("f").join("x.txt"), "x").unwrap();
    png(&d.join("p.png"));
    let mut jobs = Jobs::new(&d);
    assert_eq!(jobs.run(op("action.zip"), &FileContext::new([d.join("f"), d.join("p.png")]), None, "").1, Status::Succeeded);
    let z = zip::ZipArchive::new(std::fs::File::open(d.join("Archive.zip")).unwrap()).unwrap();
    let names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
    assert!(names.iter().any(|n| n == "f/x.txt") && names.iter().any(|n| n == "p.png"), "{names:?}");
    let out = dir("copy-dst");
    assert_eq!(jobs.run(op("action.copy_to"), &FileContext::new([d.join("f")]), Some(out.clone()), "").1, Status::Succeeded);
    assert_eq!(std::fs::read_to_string(out.join("f").join("x.txt")).unwrap(), "x");
    assert!(d.join("f").join("x.txt").exists(), "copy keeps the source");
}

#[test]
fn malicious_input_is_never_processed() {
    // Harmless marker payload (SPEC §11 of the threat doc): a PNG with a ZIP appended (polyglot).
    let d = dir("evil");
    let p = d.join("cat.png");
    png(&p);
    let mut bytes = std::fs::read(&p).unwrap();
    bytes.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x05\0\0\0a.txtPIXELFORGE-TEST");
    std::fs::write(&p, bytes).unwrap();
    let mut jobs = Jobs::new(&d);
    assert_eq!(jobs.run(op("convert.image.jpg"), &FileContext::new([p.clone()]), None, "").1, Status::Failed);
    assert!(!d.join("cat.jpg").exists());
    // The Images page goes through the same check, also when "scan on add" is off.
    use image_converter::{domain::conversion::ConversionSettings, engine::pipeline};
    let e = pipeline::convert(&p, &ConversionSettings::default(), None, &|_| ()).unwrap_err();
    assert!(e.to_string().starts_with("Blocked: "), "{e}");
}

#[test]
fn every_image_format_works_from_the_wheel() {
    let d = dir("formats");
    png(&d.join("a.png"));
    image::open(d.join("a.png")).unwrap().save(d.join("b.jpg")).unwrap();
    let mut jobs = Jobs::new(&d);
    for o in registry::all().filter(|o| matches!(o.op, Op::Convert(_))) {
        let (_, status) = jobs.run(o.op, &FileContext::new([d.join("b.jpg")]), None, "");
        assert_eq!(status, Status::Succeeded, "{}: {:?}", o.id, jobs.0.list.last().unwrap().items);
    }
}

#[test]
fn history_survives_restart() {
    let d = dir("hist");
    png(&d.join("h.png"));
    assert_eq!(Jobs::new(&d).run(op("convert.image.bmp"), &FileContext::new([d.join("h.png")]), None, "").1, Status::Succeeded);
    let again = Jobs::new(&d).0.history;
    assert_eq!((again.entries().len(), again.entries()[0].status), (1, Status::Succeeded));
    assert_eq!(again.items(&again.entries()[0]).unwrap()[0].output, Ok(d.join("h.bmp")));
}

fn make_zip(path: &PathBuf, entries: &[(&str, &[u8])]) {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, data) in entries {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn extract_into_new_folder_and_refuse_zip_slip() {
    let d = dir("extract");
    make_zip(&d.join("pack.zip"), &[("a.txt", b"PIXELFORGE-TEST"), ("sub/b.txt", b"x")]);
    let mut jobs = Jobs::new(&d);
    assert_eq!(jobs.run(op("action.extract"), &FileContext::new([d.join("pack.zip")]), None, "").1, Status::Succeeded);
    assert_eq!(std::fs::read(d.join("pack").join("a.txt")).unwrap(), b"PIXELFORGE-TEST");
    assert!(d.join("pack").join("sub").join("b.txt").exists());

    // An entry escaping the folder fails the job and leaves nothing behind (no temp folder, no escaped file).
    make_zip(&d.join("evil.zip"), &[("ok.txt", b"1"), ("../escaped.txt", b"PIXELFORGE-TEST")]);
    assert_eq!(jobs.run(op("action.extract"), &FileContext::new([d.join("evil.zip")]), None, "").1, Status::Failed);
    assert!(!d.join("escaped.txt").exists() && !d.join("evil").exists());
    assert!(std::fs::read_dir(&d).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".gdra")));
}

#[test]
fn remove_metadata_drops_exif() {
    let d = dir("strip");
    // JPEG with an APP1 Exif segment carrying a GPS pointer.
    let mut jpg = Vec::new();
    image::RgbImage::from_pixel(8, 8, image::Rgb([9, 9, 9])).write_to(&mut std::io::Cursor::new(&mut jpg), image::ImageFormat::Jpeg).unwrap();
    let mut tiff = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x25\x88\x04\0\x01\0\0\0\0\0\0\0".to_vec();
    tiff.extend_from_slice(&[0, 0, 0, 0]);
    let mut seg = vec![0xFF, 0xE1];
    seg.extend_from_slice(&((tiff.len() + 2) as u16).to_be_bytes());
    seg.extend_from_slice(&tiff);
    jpg.splice(2..2, seg);
    std::fs::write(d.join("gps.jpg"), &jpg).unwrap();
    let before = image_converter::media::info::read(&d.join("gps.jpg"));
    assert!(before.iter().any(|f| f.1 == "Location (GPS)" && f.2 == "Present"));
    let mut jobs = Jobs::new(&d);
    assert_eq!(jobs.run(op("tool.image.strip_metadata"), &FileContext::new([d.join("gps.jpg")]), None, "clean").1, Status::Succeeded);
    let after = image_converter::media::info::read(&d.join("gps-clean.jpg"));
    assert!(after.iter().any(|f| f.1 == "EXIF block" && f.2 == "None"), "{after:?}");
    assert_eq!(std::fs::read(d.join("gps.jpg")).unwrap(), jpg, "original untouched");
}

#[test]
fn editor_params_resize_rotate_and_reject_bad_values() {
    use registry::EditParams;
    let d = dir("edit");
    png(&d.join("e.png")); // 10 × 4
    let mut jobs = Jobs::new(&d);
    let p = EditParams { max_side: 5, rotate: 90, ..Default::default() };
    assert_eq!(jobs.run(Op::Edit(p), &FileContext::new([d.join("e.png")]), None, "edited").1, Status::Succeeded);
    assert_eq!(image::image_dimensions(d.join("e-edited.png")).unwrap(), (2, 5), "fit 5 px, then turned");
    let bad = EditParams { scale_pct: 0, ..Default::default() };
    assert_eq!(jobs.run(Op::Edit(bad), &FileContext::new([d.join("e.png")]), None, "edited").1, Status::Failed);
}

#[test]
fn clipboard_text_and_image_become_new_files() {
    use image_converter::files::transfer;
    let d = dir("clip");
    let a = transfer::save_clipboard_text("PIXELFORGE-TEST xin chào", &d).unwrap();
    let b = transfer::save_clipboard_text("again", &d).unwrap();
    assert_eq!(a.file_name().unwrap(), "Clipboard text.txt");
    assert_eq!(b.file_name().unwrap(), "Clipboard text (2).txt");
    assert!(std::fs::read_to_string(&a).unwrap().ends_with("xin chào"));
    let i = transfer::save_clipboard_image(&image::RgbaImage::new(3, 2), &d).unwrap();
    assert_eq!(image::image_dimensions(i).unwrap(), (3, 2));
}

