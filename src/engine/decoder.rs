use anyhow::{Context, Result};
use image::{metadata::Orientation, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::{io::Read, path::Path};

#[derive(Debug, Clone)]
pub struct ImageInfo { pub width: u32, pub height: u32, pub color_type: String }

fn has_ext(path: &Path, ext: &str) -> bool { path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) }

fn read(path: &Path) -> Result<Vec<u8>> { std::fs::read(path).with_context(|| format!("Cannot open {}", path.display())) }

/// The `image` crate here has no AVIF/WebP decoder: libwebp and av1oxide decode those. The contents decide (a WebP
/// saved as `.jpg` still opens); the extension only when `head`, the start of the file, is not recognised.
fn special(path: &Path, head: &[u8]) -> Option<ImageFormat> {
    match image::guess_format(head).ok() {
        Some(f @ (ImageFormat::WebP | ImageFormat::Avif)) => Some(f),
        Some(_) => None,
        None if has_ext(path, "webp") => Some(ImageFormat::WebP),
        None if has_ext(path, "avif") => Some(ImageFormat::Avif),
        None => None,
    }
}

pub fn decode(path: &Path) -> Result<DynamicImage> { decode_bytes(path, &read(path)?) }

/// Pixels as the camera meant them: the EXIF orientation is applied, since outputs carry no EXIF to say "rotate me".
/// `path` only supplies the extension and the name for error texts.
pub fn decode_bytes(path: &Path, bytes: &[u8]) -> Result<DynamicImage> {
    if has_ext(path, "svg") { return svg(path, bytes); }
    match special(path, bytes) {
        Some(ImageFormat::WebP) => {
            return webp::Decoder::new(bytes).decode().map(|i| i.to_image()).with_context(|| format!("Cannot decode {}", path.display()));
        }
        Some(_) => {
            let d = av1oxide::avif::decode_rgba8(bytes).map_err(|e| anyhow::anyhow!("Cannot decode {}: {e:?}", path.display()))?;
            return image::RgbaImage::from_raw(d.width, d.height, d.pixels).map(DynamicImage::ImageRgba8).context("Bad AVIF pixel buffer");
        }
        None => {}
    }
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes));
    if let Ok(f) = ImageFormat::from_path(path) { reader.set_format(f); } // for formats without a signature (TGA)
    let mut decoder = reader.with_guessed_format()?.into_decoder().with_context(|| format!("Cannot decode {}", path.display()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).with_context(|| format!("Cannot decode {}", path.display()))?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// Size of the decoded image (after EXIF orientation), read from the header where the format allows.
pub fn dimensions(path: &Path) -> Result<(u32, u32)> { header(path).map(|(w, h, _)| (w, h)) }

/// `dimensions`, and the bytes one decoded RGBA pixel takes: 4, or 8 and more for deep colours.
pub fn header(path: &Path) -> Result<(u32, u32, u32)> {
    if has_ext(path, "svg") { let s = svg_size(&svg_tree(path, &read(path)?)?); return Ok((s.0 as u32, s.1 as u32, 4)); }
    let mut head = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(4096).read_to_end(&mut head)).with_context(|| format!("Cannot open {}", path.display()))?;
    match special(path, &head) {
        Some(ImageFormat::Avif) => {
            let info = av1oxide::avif::parse_info(&read(path)?).map_err(|e| anyhow::anyhow!("Cannot read AVIF header: {e:?}"))?;
            return Ok((info.width, info.height, 4));
        }
        Some(_) => {
            let f = webp::BitstreamFeatures::new(&head).with_context(|| format!("Cannot read dimensions for {}", path.display()))?;
            return Ok((f.width(), f.height(), 4));
        }
        None => {}
    }
    let mut decoder = reader(path)?.into_decoder().with_context(|| format!("Cannot read dimensions for {}", path.display()))?;
    let (w, h) = decoder.dimensions();
    let color = decoder.color_type();
    let pixel = 4 * color.bytes_per_pixel() as u32 / color.channel_count() as u32;
    let turned = matches!(decoder.orientation(), Ok(Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH));
    Ok(if turned { (h, w, pixel) } else { (w, h, pixel) })
}

/// An SVG is drawn so its longer side is at least this many pixels (icons are often 24 px), and at most `SVG_MAX`.
const SVG_MIN: f32 = 1024.0;
const SVG_MAX: f32 = 8192.0;

fn svg_tree(path: &Path, data: &[u8]) -> Result<resvg::usvg::Tree> {
    use resvg::usvg;
    static FONTS: std::sync::OnceLock<std::sync::Arc<usvg::fontdb::Database>> = std::sync::OnceLock::new();
    let mut opt = usvg::Options::default();
    opt.fontdb = FONTS.get_or_init(|| { let mut db = usvg::fontdb::Database::new(); db.load_system_fonts(); std::sync::Arc::new(db) }).clone();
    // Only images embedded as data: URLs; an href to a local or remote file is never read.
    opt.image_href_resolver = usvg::ImageHrefResolver { resolve_data: usvg::ImageHrefResolver::default_data_resolver(), resolve_string: Box::new(|_, _| None) };
    usvg::Tree::from_data(data, &opt).map_err(|e| anyhow::anyhow!("Cannot read SVG {}: {e}", path.display()))
}

/// Raster size an SVG is drawn at: its own size scaled into `SVG_MIN..=SVG_MAX` on the longer side.
fn svg_size(tree: &resvg::usvg::Tree) -> (f32, f32) {
    let (w, h) = (tree.size().width(), tree.size().height());
    let s = (w.max(h).clamp(SVG_MIN, SVG_MAX)) / w.max(h);
    ((w * s).round().max(1.0), (h * s).round().max(1.0))
}

fn svg(path: &Path, data: &[u8]) -> Result<DynamicImage> {
    let tree = svg_tree(path, data)?;
    let (w, h) = svg_size(&tree);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w as u32, h as u32).context("SVG too large")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(w / tree.size().width(), h / tree.size().height()), &mut pixmap.as_mut());
    // tiny-skia stores premultiplied alpha; image wants straight alpha.
    let px = pixmap.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
    image::RgbaImage::from_raw(w as u32, h as u32, px).map(DynamicImage::ImageRgba8).context("Bad SVG pixel buffer")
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
    fn svg_is_drawn_at_a_useful_size() {
        let d = dir("svg");
        let p = d.join("icon.svg");
        std::fs::write(&p, r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="12"><rect width="24" height="12" fill="#ff0000"/><image href="C:/Windows/win.ini" width="5" height="5"/></svg>"##).unwrap();
        assert_eq!(dimensions(&p).unwrap(), (1024, 512));
        let img = decode(&p).unwrap().to_rgba8();
        assert_eq!((img.width(), img.height()), (1024, 512));
        assert_eq!(img.get_pixel(500, 300).0, [255, 0, 0, 255]);
        let _ = std::fs::remove_dir_all(d);
    }

    /// The size comes from the first bytes: the pixels are not there at all.
    #[test]
    fn webp_size_needs_only_the_header() {
        let d = dir("webp-head");
        for (name, alpha) in [("opaque.webp", 255u8), ("alpha.webp", 90)] {
            let px = [10, 20, 30, alpha].repeat(900 * 700);
            let mut bytes = webp::Encoder::from_rgba(&px, 900, 700).encode(80.0).to_vec();
            bytes.truncate(64);
            std::fs::write(d.join(name), bytes).unwrap();
            assert_eq!(dimensions(&d.join(name)).unwrap(), (900, 700), "{name}");
        }
        let _ = std::fs::remove_dir_all(d);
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
        assert_eq!(dimensions(&webp).unwrap(), (6, 4));
        let _ = std::fs::remove_dir_all(d);
    }
}
