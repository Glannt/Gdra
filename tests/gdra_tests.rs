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
fn op(id: &str) -> registry::Descriptor { registry::all().into_iter().find(|d| d.id == id).unwrap() }
fn wait(jobs: &mut Jobs, id: u64) -> Status {
    let t = Instant::now();
    loop {
        jobs.poll();
        let j = jobs.list.iter().find(|j| j.id == id).unwrap();
        if j.status != Status::Running { return j.status; }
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
    assert!(registry::available(Mode::Convert, &ctx).is_empty());
    assert!(registry::available(Mode::Tools, &ctx).is_empty());
    let actions: Vec<_> = registry::available(Mode::Actions, &ctx).iter().map(|d| d.id).collect();
    assert!(actions.contains(&"action.zip") && !actions.contains(&"action.reveal"), "{actions:?}"); // reveal is single-only
    let png_only = FileContext::new([d.join("a.png")]);
    assert!(!registry::available(Mode::Convert, &png_only).iter().any(|d| d.id == "convert.image.png"), "no PNG to PNG");
}

#[test]
fn t011_one_corrupt_file_does_not_stop_the_batch() {
    let d = dir("batch");
    png(&d.join("good.png"));
    std::fs::write(d.join("bad.png"), b"not an image").unwrap();
    let ctx = FileContext::new([d.join("good.png"), d.join("bad.png")]);
    let mut jobs = Jobs::new(Arc::new(|| {}));
    let id = jobs.submit(op("convert.image.jpg"), &ctx, None);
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
    let id = jobs.submit(op("tool.image.grayscale"), &ctx, None);
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    let out = d.join("a-gray.png");
    std::fs::write(&out, b"user edited this").unwrap();
    assert!(jobs.undo(id).is_err());
    assert!(out.exists(), "modified output is left alone");
    let id2 = jobs.submit(op("tool.image.flip.h"), &FileContext::new([d.join("b.png")]), None);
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
    let id = jobs.submit(op("action.move_to"), &FileContext::new([src.join("r.txt")]), Some(dst.clone()));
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
    let id = jobs.submit(op("action.zip"), &FileContext::new([d.join("f"), d.join("p.png")]), None);
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    let z = zip::ZipArchive::new(std::fs::File::open(d.join("Archive.zip")).unwrap()).unwrap();
    let names: Vec<_> = z.file_names().collect();
    assert!(names.contains(&"f/x.txt") && names.contains(&"p.png"), "{names:?}");
    let out = dir("copy-dst");
    let id = jobs.submit(op("action.copy_to"), &FileContext::new([d.join("f")]), Some(out.clone()));
    assert_eq!(wait(&mut jobs, id), Status::Succeeded);
    assert_eq!(std::fs::read_to_string(out.join("f").join("x.txt")).unwrap(), "x");
    assert!(d.join("f").join("x.txt").exists(), "copy keeps the source");
}
