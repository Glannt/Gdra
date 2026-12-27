//! Nothing the user owns is ever lost: inputs are never replaced, files that already exist are kept or go to the
//! Recycle Bin, and two dangerous files with the same content both survive quarantine.
use image_converter::{domain::{context::FileContext, conversion::{ConversionSettings, OutputFormat}, output::Replace, reason::Reason}, ipc::{FromWorker, Work}, security::{self, quarantine}, worker::batch};
use std::{path::{Path, PathBuf}, sync::Mutex};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gdra-loss-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A picture that every encoder changes, so an overwritten source shows up as different bytes.
fn picture(p: &Path, shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([(x * 4) as u8, (y * 5) as u8 ^ shade, (x * y) as u8]));
    img.save(p).unwrap();
    std::fs::read(p).unwrap()
}

/// Runs one job of the Images page; results in input order.
fn job(inputs: &[PathBuf], format: OutputFormat, out: &Path, replace: bool) -> Vec<Result<PathBuf, String>> {
    let settings = ConversionSettings { format, quality: 40, output_dir: Some(out.to_path_buf()), ..Default::default() };
    let (kept, done) = (replace.then(|| Replace::new(inputs).unwrap()), Mutex::new(vec![None; inputs.len()]));
    batch::run(&Work::Images { settings, replace }, &FileContext::new(inputs.to_vec()).items, kept.as_ref(), &false.into(), &|m| match m {
        FromWorker::Done { item, output } => done.lock().unwrap()[item as usize] = Some(Ok(output)),
        FromWorker::Failed { item, reason, detail } => done.lock().unwrap()[item as usize] = Some(Err(Reason::text(reason, &detail))),
        _ => {}
    });
    done.into_inner().unwrap().into_iter().map(|r| r.expect("every input is answered")).collect()
}

fn no_temp_in(d: &Path) -> bool { std::fs::read_dir(d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".gdra")) }

#[test]
fn source_is_never_replaced_when_the_output_folder_is_its_own() {
    for (name, replace) in [("a.jpg", true), ("a.jpg", false), ("a.png", true)] {
        let d = dir("self");
        let src = d.join(name);
        let before = picture(&src, 0);
        let out = job(std::slice::from_ref(&src), OutputFormat::Same, &d, replace).remove(0).expect("converted");
        assert_eq!(std::fs::read(&src).unwrap(), before, "{name}, replace {replace}: source bytes");
        assert_eq!(out.file_stem().unwrap(), "a (2)");
        assert!(out.exists() && no_temp_in(&d));
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn source_is_never_replaced_through_another_spelling_of_its_path() {
    let d = dir("Spelling");
    let src = d.join("Photo.JPG");
    let before = picture(&src, 0);
    let folder = PathBuf::from(d.to_string_lossy().to_uppercase());
    job(&[d.join("PHOTO.jpg")], OutputFormat::Same, &folder, true).remove(0).expect("converted");
    assert_eq!(std::fs::read(&src).unwrap(), before);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn source_is_never_replaced_through_a_hard_link() {
    let (d, out) = (dir("link"), dir("link-out"));
    let src = d.join("a.jpg");
    let before = picture(&src, 0);
    std::fs::hard_link(&src, out.join("a.jpg")).unwrap();
    let made = job(std::slice::from_ref(&src), OutputFormat::Same, &out, true).remove(0).expect("converted");
    assert_eq!(made, out.join("a (2).jpg"));
    assert_eq!(std::fs::read(&src).unwrap(), before);
    assert_eq!(std::fs::read(out.join("a.jpg")).unwrap(), before);
    let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(out));
}

/// One input of a job must not be replaced by the result of another one.
#[test]
fn another_input_of_the_job_is_never_replaced() {
    let d = dir("other");
    let (png, jpg) = (d.join("a.png"), d.join("a.jpg"));
    let before = (picture(&png, 0), picture(&jpg, 90));
    for r in job(&[png.clone(), jpg.clone()], OutputFormat::Jpeg, &d, true) { r.expect("converted"); }
    assert_eq!((std::fs::read(&png).unwrap(), std::fs::read(&jpg).unwrap()), before);
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 4, "two inputs, two results");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn inputs_with_the_same_name_give_two_results() {
    for replace in [false, true] {
        let (d, out) = (dir("same"), dir("same-out"));
        let inputs = [d.join("a.png"), d.join("a.jpg"), d.join("b.v1.png"), d.join("b.v2.png")];
        for (i, p) in inputs.iter().enumerate() { picture(p, i as u8 * 40); }
        let made: std::collections::HashSet<_> = job(&inputs, OutputFormat::WebP, &out, replace).into_iter().map(|r| r.expect("converted")).collect();
        assert_eq!(made.len(), 4, "replace {replace}: {made:?}");
        let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(out));
    }
}

#[test]
fn equal_dangerous_files_both_survive_quarantine() {
    let d = dir("quarantine");
    // Harmless marker payload: a PNG with a ZIP appended (polyglot).
    let mut bytes = picture(&d.join("x.png"), 0);
    std::fs::remove_file(d.join("x.png")).unwrap();
    bytes.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x05\0\0\0a.txtPIXELFORGE-TEST");
    let paths = ["one.png", "two.png", "three.png"].map(|n| d.join(n));
    for p in &paths { std::fs::write(p, &bytes).unwrap(); }
    let store = d.join("quarantine");
    for p in &paths { quarantine::quarantine(p, &security::scan(p, &Default::default()), &store).unwrap(); }
    let listed = quarantine::list(&store);
    assert_eq!(listed.len(), 3, "each file has its own record");
    for e in &listed { quarantine::restore(e).unwrap(); }
    for p in &paths { assert_eq!(std::fs::read(p).unwrap(), bytes, "{} is back", p.display()); }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn replacing_keeps_one_result_and_recycles_the_old_one() {
    let (d, out) = (dir("again"), dir("again-out"));
    let inputs = [d.join("a.png"), d.join("a.jpg")];
    for (i, p) in inputs.iter().enumerate() { picture(p, i as u8 * 90); }
    std::fs::create_dir(out.join("a (2).webp")).unwrap(); // a folder is never replaced
    let names = || { let mut v: Vec<_> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name()).collect(); v.sort(); v };
    for r in job(&inputs, OutputFormat::WebP, &out, true) { r.expect("first run"); }
    let first = names();
    assert_eq!(first, ["a (2).webp", "a (3).webp", "a.webp"]);
    std::fs::write(out.join("a.webp"), b"PIXELFORGE-TEST earlier result").unwrap();
    for r in job(&inputs, OutputFormat::WebP, &out, true) { r.expect("second run"); }
    assert_eq!(names(), first, "same names again, no temp files");
    assert!(image::guess_format(&std::fs::read(out.join("a.webp")).unwrap()).is_ok(), "the new result has the name");
    let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(out));
}

/// Without a Recycle Bin the earlier file would be gone for good, so it stays. A held-open file cannot go there.
#[test]
fn a_file_that_cannot_be_recycled_stays() {
    use std::os::windows::fs::OpenOptionsExt;
    let (d, out) = (dir("held"), dir("held-out"));
    let src = d.join("a.png");
    picture(&src, 0);
    std::fs::write(out.join("a.webp"), b"PIXELFORGE-TEST").unwrap();
    let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(out.join("a.webp")).unwrap();
    let made = job(&[src], OutputFormat::WebP, &out, true).remove(0).expect("converted");
    assert_eq!(made, out.join("a (2).webp"));
    drop(held);
    assert_eq!(std::fs::read(out.join("a.webp")).unwrap(), b"PIXELFORGE-TEST");
    let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(out));
}

#[test]
fn without_replace_an_existing_file_is_kept() {
    let (d, out) = (dir("keep"), dir("keep-out"));
    let src = d.join("a.png");
    picture(&src, 0);
    std::fs::write(out.join("a.webp"), b"PIXELFORGE-TEST").unwrap();
    assert_eq!(job(&[src], OutputFormat::WebP, &out, false).remove(0).unwrap(), out.join("a (2).webp"));
    assert_eq!(std::fs::read(out.join("a.webp")).unwrap(), b"PIXELFORGE-TEST");
    let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(out));
}
