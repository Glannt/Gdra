use anyhow::{Context, Result};
use image::{metadata::Orientation, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ImageInfo { pub width: u32, pub height: u32, pub color_type: String }

fn has_ext(path: &Path, ext: &str) -> bool { path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) }

/// Format from the first bytes of the file, so a WebP saved as `.jpg` still opens. `None` when the bytes say nothing.
fn sniff(path: &Path) -> Option<ImageFormat> {
    use std::io::Read;
    let mut head = [0u8; 32];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    image::guess_format(&head[..n]).ok()
}

/// The `image` crate here has no AVIF/WebP decoder: libwebp and av1oxide decode those. The extension only decides
/// when the contents are not recognised.
fn special(path: &Path) -> Option<ImageFormat> {
    match sniff(path) {
        Some(f @ (ImageFormat::WebP | ImageFormat::Avif)) => Some(f),
        Some(_) => None,
        None if has_ext(path, "webp") => Some(ImageFormat::WebP),
        None if has_ext(path, "avif") => Some(ImageFormat::Avif),
        None => None,
    }
}

/// Pixels as the camera meant them: the EXIF orientation is applied, since outputs carry no EXIF to say "rotate me".
pub fn decode(path: &Path) -> Result<DynamicImage> {
    match special(path) {
        Some(ImageFormat::WebP) => {
            let bytes = std::fs::read(path).with_context(|| format!("Cannot open {}", path.display()))?;
            return webp::Decoder::new(&bytes).decode().map(|i| i.to_image()).with_context(|| format!("Cannot decode {}", path.display()));
        }
        Some(_) => {
            let bytes = std::fs::read(path).with_context(|| format!("Cannot open {}", path.display()))?;
            let d = av1oxide::avif::decode_rgba8(&bytes).map_err(|e| anyhow::anyhow!("Cannot decode {}: {e:?}", path.display()))?;
            return image::RgbaImage::from_raw(d.width, d.height, d.pixels).map(DynamicImage::ImageRgba8).context("Bad AVIF pixel buffer");
        }
        None => {}
    }
    let mut decoder = reader(path)?.into_decoder().with_context(|| format!("Cannot decode {}", path.display()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).with_context(|| format!("Cannot decode {}", path.display()))?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// Size of the decoded image (after EXIF orientation), read from the header where the format allows.
pub fn dimensions(path: &Path) -> Result<(u32, u32)> {
    match special(path) {
        Some(ImageFormat::Avif) => {
            let bytes = std::fs::read(path).with_context(|| format!("Cannot open {}", path.display()))?;
            let info = av1oxide::avif::parse_info(&bytes).map_err(|e| anyhow::anyhow!("Cannot read AVIF header: {e:?}"))?;
            return Ok((info.width, info.height));
        }
        Some(_) => { let i = decode(path)?; return Ok((i.width(), i.height())); }
        None => {}
    }
    let mut decoder = reader(path)?.into_decoder().with_context(|| format!("Cannot read dimensions for {}", path.display()))?;
    let (w, h) = decoder.dimensions();
    let turned = matches!(decoder.orientation(), Ok(Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH));
    Ok(if turned { (h, w) } else { (w, h) })
}

fn reader(path: &Path) -> Result<ImageReader<std::io::BufReader<std::fs::File>>> {
    ImageReader::open(path).with_context(|| format!("Cannot open {}", path.display()))?.with_guessed_format().context("Cannot detect image format")
}

pub fn inspect(path: &Path) -> Result<ImageInfo> {
    let image = decode(path)?;
    Ok(ImageInfo { width: image.width(), height: image.height(), color_type: format!("{:?}", image.color()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("gdra-decoder-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A 4×2 JPEG whose EXIF says "rotate 90° clockwise" (orientation 6), like a phone photo taken upright.
    fn rotated_jpeg() -> Vec<u8> {
        let mut jpg = Vec::new();
        DynamicImage::new_rgb8(4, 2).write_to(&mut std::io::Cursor::new(&mut jpg), ImageFormat::Jpeg).unwrap();
        // TIFF (little endian), one IFD entry: 0x0112 Orientation, SHORT, 1 value = 6.
        let tiff: [u8; 26] = [b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0];
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut out = jpg[..2].to_vec(); // SOI
        out.extend([0xFF, 0xE1]);
        out.extend(((app1.len() + 2) as u16).to_be_bytes());
        out.extend(app1);
        out.extend(&jpg[2..]);
        out
    }

    #[test]
    fn exif_orientation_is_applied() {
        let p = dir("exif").join("phone.jpg");
        std::fs::write(&p, rotated_jpeg()).unwrap();
        let img = decode(&p).unwrap();
        assert_eq!((img.width(), img.height()), (2, 4), "turned upright");
        assert_eq!(dimensions(&p).unwrap(), (2, 4));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn contents_win_over_extension() {
        let d = dir("sniff");
        let png = d.join("really-a-png.webp");
        DynamicImage::new_rgba8(3, 5).save_with_format(&png, ImageFormat::Png).unwrap();
        assert_eq!(dimensions(&png).unwrap(), (3, 5));
        assert_eq!(decode(&png).unwrap().width(), 3);
        let webp = d.join("really-a-webp.jpg");
        let px = vec![200u8; 6 * 4 * 4];
        std::fs::write(&webp, &*webp::Encoder::from_rgba(&px, 6, 4).encode_lossless()).unwrap();
        assert_eq!(decode(&webp).unwrap().height(), 4);
        let _ = std::fs::remove_dir_all(d);
    }
}
