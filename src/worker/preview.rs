//! The preview of the Images page: the original, then what each set of settings makes of it, encoded by the same code as a
//! batch. The decoded original stays until nothing was asked for `IDLE`.
use crate::{domain::{conversion::ConversionSettings, pixels::Pixels, reason::Reason}, engine::{decoder, pipeline}, ipc::{FromWorker, MAX_AREA, Picture}};
use image::DynamicImage;
use std::{path::Path, sync::mpsc::Receiver, time::Duration};

const IDLE: Duration = Duration::from_secs(3);

/// Ends when `asked` is closed or silent. Every message in `asked` gets one answer; a file that cannot be read gets one in all.
pub fn run(path: &Path, area: (u32, u32), asked: &Receiver<ConversionSettings>, send: &dyn Fn(FromWorker)) {
    let failed = |e: anyhow::Error| {
        let text = format!("{e:#}");
        let (reason, detail) = Reason::parse(&text);
        send(FromWorker::Failed { item: 0, reason, detail: detail.into() });
    };
    let source = match pipeline::load(path) { Ok(s) => s, Err(e) => return failed(e) };
    // The result gets the size of the original on screen, so that the divider shows the same part of both.
    let shown = fit(source.image.width(), source.image.height(), area);
    let picture = |image: &DynamicImage, bytes: usize, result| {
        let small = image.thumbnail_exact(shown.0, shown.1).into_rgba8().into_raw();
        let pixels = Pixels::of_rgba(shown.0, shown.1, small).ok_or(anyhow::anyhow!(Reason::Internal.key()))?;
        send(FromWorker::Picture(Picture { result, size: (image.width(), image.height()), bytes: bytes as u64, pixels }));
        anyhow::Ok(())
    };
    if let Err(e) = picture(&source.image, source.bytes.len(), false) { return failed(e); }
    while let Ok(settings) = asked.recv_timeout(IDLE) {
        let result = pipeline::encode(source.share(), &settings, None, true).and_then(|(format, bytes)| {
            let image = decoder::decode_bytes(&Path::new("result").with_extension(format.extension()), &bytes).map_err(|_| anyhow::anyhow!(Reason::BadOutput.key()))?;
            picture(&image, bytes.len(), true)
        });
        if let Err(e) = result { failed(e); }
    }
}

/// The largest size of this shape in `area` (or in a frame); never larger than the image.
fn fit(w: u32, h: u32, area: (u32, u32)) -> (u32, u32) {
    let scale = (area.0.min(MAX_AREA.0) as f64 / w as f64).min(area.1.min(MAX_AREA.1) as f64 / h as f64).min(1.0);
    let side = |v: u32| ((v as f64 * scale).floor() as u32).max(1);
    (side(w), side(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_its_area_and_is_never_enlarged() {
        assert_eq!(fit(4000, 3000, (462, 195)), (260, 195));
        assert_eq!(fit(100, 50, (462, 195)), (100, 50));
        assert_eq!(fit(30_000, 2, (462, 195)), (462, 1));
        assert_eq!(fit(4000, 3000, (0, 0)), (1, 1));
        assert_eq!(fit(4000, 3000, (u32::MAX, u32::MAX)), (1440, 1080), "what a frame holds");
    }
}
