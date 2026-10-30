//! Raster and SVG images.

use std::io::Cursor;

use eframe::egui::ColorImage;

use super::Kind;

/// The maximum number of pixels on one side of a decoded image.
pub const MAX_SIDE: u32 = 4096;
/// The maximum number of EXIF fields that the viewer shows.
const MAX_EXIF: usize = 40;

/// A decoded image.
pub struct ImageDoc {
    /// The pixels. A large image has a smaller copy here.
    pub pixels: ColorImage,
    /// The width of the file in pixels.
    pub width: u32,
    /// The height of the file in pixels.
    pub height: u32,
    /// The EXIF fields as name and value.
    pub exif: Vec<(String, String)>,
    /// The link to the PDF worker, when the image is a PDF page.
    pub pdf: Option<super::pdf::PdfHandle>,
    /// True when the pixels are a mask. The alpha value is the
    /// coverage. The viewer tints it with the text color.
    pub mask: bool,
}

impl std::fmt::Debug for ImageDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageDoc({}x{})", self.width, self.height)
    }
}

/// Decode an image. A large image gets a smaller copy.
pub fn decode_image(bytes: &[u8], kind: Kind) -> Result<ImageDoc, String> {
    match kind {
        Kind::Svg => decode_svg(bytes),
        Kind::Raster(format) => {
            let img =
                image::load_from_memory_with_format(bytes, format).map_err(|e| e.to_string())?;
            let (width, height) = (img.width(), img.height());
            let img = if width.max(height) > MAX_SIDE {
                img.thumbnail(MAX_SIDE, MAX_SIDE)
            } else {
                img
            };
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let exif = if matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Tiff) {
                read_exif(bytes)
            } else {
                Vec::new()
            };
            Ok(ImageDoc {
                pixels: ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
                width,
                height,
                exif,
                pdf: None,
                mask: false,
            })
        }
        _ => Err("not an image".to_string()),
    }
}

fn decode_svg(bytes: &[u8]) -> Result<ImageDoc, String> {
    use resvg::{tiny_skia, usvg};
    let tree =
        usvg::Tree::from_data(bytes, &usvg::Options::default()).map_err(|e| e.to_string())?;
    let size = tree.size();
    let (w, h) = (size.width().max(1.0), size.height().max(1.0));
    let longest = w.max(h);
    let scale = if longest < 1024.0 {
        1024.0 / longest
    } else {
        (MAX_SIDE as f32 / longest).min(1.0)
    };
    let pw = ((w * scale).round() as u32).clamp(1, MAX_SIDE);
    let ph = ((h * scale).round() as u32).clamp(1, MAX_SIDE);
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or("the image is too large")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h),
        &mut pixmap.as_mut(),
    );
    Ok(ImageDoc {
        pixels: ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], pixmap.data()),
        width: w.round() as u32,
        height: h.round() as u32,
        exif: Vec::new(),
        pdf: None,
        mask: false,
    })
}

/// Read the EXIF fields of a JPEG or TIFF file.
pub fn read_exif(bytes: &[u8]) -> Vec<(String, String)> {
    let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)) else {
        return Vec::new();
    };
    exif.fields()
        .filter(|f| f.ifd_num == exif::In::PRIMARY)
        .map(|f| {
            (
                f.tag.to_string(),
                f.display_value().with_unit(&exif).to_string(),
            )
        })
        .filter(|(_, v)| v.len() <= 200)
        .take(MAX_EXIF)
        .collect()
}
