//! SPEC §16.2 test matrix items that run without a GUI.
use image_converter::domain::{context::FileContext, jobs::{Jobs, Status}, registry::{self, Mode}};
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gdra-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn png(p: &PathBuf) { image::RgbImage::from_pixel(10, 4, image::Rgb([1, 2, 3])).save(p).unwrap(); }
fn op(id: &str) -> registry::Descriptor { registry::all().find(|d| d.id == id).unwrap() }
fn wait(jobs: &mut Jobs, id: u64) -> Status {
    let t = Instant::now();
    loop {
        jobs.poll();
        let j = jobs.list.iter().find(|j| j.id == id).unwrap();
        if !j.status.active() { return j.status; }
        assert!(t.elapsed() < Duration::from_secs(30), "job hung");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn t002_mixed_selection_offers_only_common_operations() {
    let d = dir("mixed");
    png(&d.join("a.png"));
    std::fs::write(d.join("notes.txt"), "x").unwrap();
    let ctx = FileContext::new([d.join("a.png"), d.join("notes.txt")]);
    assert!(registry::available(registry::all(), Mode::Convert, &ctx).is_empty());
    assert!(registry::available(registry::all(), Mode::Tools, &ctx).is_empty());
    let actions: Vec<_> = registry::available(registry::all(), Mode::Actions, &ctx).iter().map(|d| d.id).collect();
    assert!(actions.contains(&"action.zip") && !actions.contains(&"action.reveal"), "{actions:?}"); // reveal is single-only
    let png_only = FileContext::new([d.join("a.png")]);
    assert!(!registry::available(registry::all(), Mode::Convert, &png_only).iter().any(|d| d.id == "convert.image.png"), "no PNG to PNG");
}

#[test]
fn t011_one_corrupt_file_does_not_stop_the_batch() {
    let d = dir("batch");
    png(&d.join("good.png"));
    std::fs::write(d.join("bad.png"), b"not an image").unwrap();
    let ctx = FileContext::new([d.join("good.png"), d.join("bad.png")]);
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let id = jobs.submit(op("convert.image.jpg"), &ctx, None, String::new());
    assert_eq!(wait(&mut jobs, id), Status::Partial);
    assert!(d.join("good.jpg").exists() && !d.join("bad.jpg").exists());
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 3, "no temp files left");
}

#[test]
fn t017_undo_refuses_modified_output_and_runs_once() {
    let d = dir("undo");
    png(&d.join("a.png"));
    png(&d.join("b.png"));
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let ctx = FileContext::new([d.join("a.png")]);
    let id = jobs.submit(op("tool.image.grayscale"), &ctx, None, "gray".into());
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    let out = d.join("a-gray.png");
    std::fs::write(&out, b"user edited this").unwrap();
    assert!(jobs.undo(id).is_err());
    assert!(out.exists(), "modified output is left alone");
    let id2 = jobs.submit(op("tool.image.flip.h"), &FileContext::new([d.join("b.png")]), None, "flipped".into());
    assert_eq!(wait(&mut jobs, id2), Status::Succeeded);
    assert_eq!(jobs.undo(id2), Ok(1));
    assert!(!d.join("b-flipped.png").exists(), "sent to the Recycle Bin");
    assert!(jobs.undo(id2).is_err(), "second undo refused");
}

#[test]
fn t015_move_never_overwrites_and_undo_moves_back() {
    let (src, dst) = (dir("mv-src"), dir("mv-dst"));
    std::fs::write(src.join("r.txt"), "mine").unwrap();
    std::fs::write(dst.join("r.txt"), "theirs").unwrap();
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let id = jobs.submit(op("action.move_to"), &FileContext::new([src.join("r.txt")]), Some(dst.clone()), String::new());
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    assert_eq!(std::fs::read_to_string(dst.join("r.txt")).unwrap(), "theirs");
    assert_eq!(std::fs::read_to_string(dst.join("r (2).txt")).unwrap(), "mine");
    assert_eq!(jobs.undo(id), Ok(1));
    assert_eq!(std::fs::read_to_string(src.join("r.txt")).unwrap(), "mine");
}

#[test]
fn zip_and_copy_folder() {
    let d = dir("zip");
    std::fs::create_dir(d.join("f")).unwrap();
    std::fs::write(d.join("f").join("x.txt"), "x").unwrap();
    png(&d.join("p.png"));
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let id = jobs.submit(op("action.zip"), &FileContext::new([d.join("f"), d.join("p.png")]), None, String::new());
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    let z = zip::ZipArchive::new(std::fs::File::open(d.join("Archive.zip")).unwrap()).unwrap();
    let names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
    assert!(names.iter().any(|n| n == "f/x.txt") && names.iter().any(|n| n == "p.png"), "{names:?}");
    let out = dir("copy-dst");
    let id = jobs.submit(op("action.copy_to"), &FileContext::new([d.join("f")]), Some(out.clone()), String::new());
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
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
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let id = jobs.submit(op("convert.image.jpg"), &FileContext::new([p.clone()]), None, String::new());
    assert_eq!(wait(&mut jobs, id), Status::Failed);
    assert!(!d.join("cat.jpg").exists());
    // The Images page goes through the same check, also when "scan on add" is off.
    use image_converter::{domain::conversion::ConversionSettings, engine::pipeline};
    let e = pipeline::convert(&p, &ConversionSettings::default(), None).unwrap_err();
    assert!(e.to_string().starts_with("Blocked: "), "{e}");
}

#[test]
fn every_image_format_works_from_the_wheel() {
    let d = dir("formats");
    png(&d.join("a.png"));
    image::open(d.join("a.png")).unwrap().save(d.join("b.jpg")).unwrap();
    let mut jobs = Jobs::new(Arc::new(|| {}));
    for o in registry::all().filter(|o| matches!(o.op, registry::Op::Convert(_))) {
        let id = jobs.submit(o, &FileContext::new([d.join("b.jpg")]), None, String::new());
        let status = wait(&mut jobs, id);
        assert_eq!(status, Status::Succeeded, "{}: {:?}", o.id, jobs.list.last().unwrap().items);
    }
}

#[test]
fn history_survives_restart() {
    let d = dir("hist");
    png(&d.join("h.png"));
    let file = d.join("jobs.tsv");
    let mut jobs = Jobs::new(Arc::new(|| {}));
    jobs.load_history(file.clone(), 30);
    let id = jobs.submit(op("convert.image.bmp"), &FileContext::new([d.join("h.png")]), None, String::new());
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    let mut again = Jobs::new(Arc::new(|| {}));
    again.load_history(file, 30);
    assert_eq!(again.list.len(), 1);
    assert_eq!(again.list[0].status, Status::Succeeded);
    assert_eq!(again.list[0].items[0].output.as_ref().unwrap(), &d.join("h.bmp"));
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
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let id = jobs.submit(op("action.extract"), &FileContext::new([d.join("pack.zip")]), None, String::new());
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    assert_eq!(std::fs::read(d.join("pack").join("a.txt")).unwrap(), b"PIXELFORGE-TEST");
    assert!(d.join("pack").join("sub").join("b.txt").exists());

    // An entry escaping the folder fails the job and leaves nothing behind (no temp folder, no escaped file).
    make_zip(&d.join("evil.zip"), &[("ok.txt", b"1"), ("../escaped.txt", b"PIXELFORGE-TEST")]);
    let id = jobs.submit(op("action.extract"), &FileContext::new([d.join("evil.zip")]), None, String::new());
    assert_eq!(wait(&mut jobs, id), Status::Failed);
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
    let before = image_converter::domain::info::read(&d.join("gps.jpg"));
    assert!(before.iter().any(|f| f.1 == "Location (GPS)" && f.2 == "Present"));
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let id = jobs.submit(op("tool.image.strip_metadata"), &FileContext::new([d.join("gps.jpg")]), None, "clean".into());
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    let after = image_converter::domain::info::read(&d.join("gps-clean.jpg"));
    assert!(after.iter().any(|f| f.1 == "EXIF block" && f.2 == "None"), "{after:?}");
    assert_eq!(std::fs::read(d.join("gps.jpg")).unwrap(), jpg, "original untouched");
}

#[test]
fn editor_params_resize_rotate_and_reject_bad_values() {
    use image_converter::domain::registry::{EditParams, Op};
    let d = dir("edit");
    png(&d.join("e.png")); // 10 × 4
    let base = op("tool.image.edit");
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let p = EditParams { max_side: 5, rotate: 90, ..Default::default() };
    let id = jobs.submit(registry::Descriptor { op: Op::Edit(p), ..base }, &FileContext::new([d.join("e.png")]), None, "edited".into());
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    assert_eq!(image::image_dimensions(d.join("e-edited.png")).unwrap(), (2, 5), "fit 5 px, then turned");
    let bad = EditParams { scale_pct: 0, ..Default::default() };
    let id = jobs.submit(registry::Descriptor { op: Op::Edit(bad), ..base }, &FileContext::new([d.join("e.png")]), None, "edited".into());
    assert_eq!(wait(&mut jobs, id), Status::Failed);
}

#[test]
fn clipboard_text_and_image_become_new_files() {
    use image_converter::domain::exec;
    let d = dir("clip");
    let (a, _) = exec::save_clipboard_text("PIXELFORGE-TEST xin chào", &d).unwrap();
    let (b, _) = exec::save_clipboard_text("again", &d).unwrap();
    assert_eq!(a.file_name().unwrap(), "Clipboard text.txt");
    assert_eq!(b.file_name().unwrap(), "Clipboard text (2).txt");
    assert!(std::fs::read_to_string(&a).unwrap().ends_with("xin chào"));
    let (i, _) = exec::save_clipboard_image(&image::RgbaImage::new(3, 2), &d).unwrap();
    assert_eq!(image::image_dimensions(i).unwrap(), (3, 2));
}

#[test]
fn v030_stale_files_are_skipped_and_failures_can_be_retried() {
    let d = dir("retry");
    png(&d.join("good.png"));
    png(&d.join("gone.png"));
    std::fs::write(d.join("bad.png"), b"PIXELFORGE-TEST not an image").unwrap();
    let ctx = FileContext::new([d.join("good.png"), d.join("gone.png"), d.join("bad.png")]);
    std::fs::remove_file(d.join("gone.png")).unwrap(); // deleted after it was picked
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let id = jobs.submit(op("convert.image.jpg"), &ctx, None, String::new());
    assert_eq!(wait(&mut jobs, id), Status::Partial);
    let job = jobs.list.iter().find(|j| j.id == id).unwrap();
    assert!(job.items.iter().any(|i| i.output.as_ref().is_err_and(|e| e.contains("missing"))), "stale file reported");
    assert_eq!(jobs.retryable(id).len(), 2);
    // Fix the broken file, then retry: only the failed ones run again.
    png(&d.join("bad.png"));
    let again = jobs.retry(id).expect("retry starts a job");
    assert_eq!(wait(&mut jobs, again), Status::Succeeded, "gone.png no longer exists and is dropped from the retry");
    assert!(d.join("bad.jpg").exists());
}

#[test]
fn v030_jobs_wait_their_turn() {
    let d = dir("queue");
    let files: Vec<_> = (0..6).map(|i| { let p = d.join(format!("{i}.png")); png(&p); p }).collect();
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let a = jobs.submit(op("convert.image.webp"), &FileContext::new(files.clone()), None, String::new());
    let b = jobs.submit(op("convert.image.bmp"), &FileContext::new(files), None, String::new());
    assert_eq!(jobs.list.iter().find(|j| j.id == b).unwrap().status, Status::Queued, "starts queued");
    assert_eq!(wait(&mut jobs, a), Status::Succeeded);
    assert_eq!(wait(&mut jobs, b), Status::Succeeded);
}
