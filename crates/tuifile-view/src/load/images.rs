//! Raster and SVG images.

use std::io::Cursor;

use eframe::egui::ColorImage;

use super::Kind;

/// The maximum number of pixels on one side of a decoded image.
pub const MAX_SIDE: u32 = 4096;
/// The maximum width or height of an image that the viewer decodes.
const MAX_DECODE_SIDE: u32 = 16_384;
/// The maximum number of bytes that a decoder can allocate.
const MAX_DECODE_ALLOC: u64 = 512 * 1024 * 1024;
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
            let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(MAX_DECODE_SIDE);
            limits.max_image_height = Some(MAX_DECODE_SIDE);
            limits.max_alloc = Some(MAX_DECODE_ALLOC);
            reader.limits(limits);
            let img = reader.decode().map_err(|e| e.to_string())?;
            let img = if matches!(
                format,
                image::ImageFormat::Jpeg | image::ImageFormat::Tiff | image::ImageFormat::WebP
            ) {
                apply_orientation(img, read_orientation(bytes))
            } else {
                img
            };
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

/// Read the EXIF Orientation tag. The value is 1 when the tag is
/// missing or has an unknown value.
pub fn read_orientation(bytes: &[u8]) -> u8 {
    exif::Reader::new()
        .read_from_container(&mut Cursor::new(bytes))
        .ok()
        .and_then(|e| {
            e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
                .and_then(|f| f.value.get_uint(0))
        })
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| (1..=8).contains(v))
        .unwrap_or(1)
}

/// Turn and flip an image as the EXIF Orientation value tells (1 to 8).
pub fn apply_orientation(mut img: image::DynamicImage, value: u8) -> image::DynamicImage {
    if let Some(orientation) = image::metadata::Orientation::from_exif(value) {
        img.apply_orientation(orientation);
    }
    img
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A 2 by 3 image. The pixels are 10, 20, 30, 40, 50 and 60 in the
    /// order of the rows.
    fn tiny() -> image::DynamicImage {
        let mut img = image::GrayImage::new(2, 3);
        for (i, p) in img.pixels_mut().enumerate() {
            p.0 = [(i as u8 + 1) * 10];
        }
        image::DynamicImage::ImageLuma8(img)
    }

    fn rows(img: &image::DynamicImage) -> Vec<Vec<u8>> {
        let g = img.to_luma8();
        (0..g.height())
            .map(|y| (0..g.width()).map(|x| g.get_pixel(x, y).0[0]).collect())
            .collect()
    }

    #[test]
    fn the_eight_orientations() {
        let expected: [(u8, Vec<Vec<u8>>); 8] = [
            (1, vec![vec![10, 20], vec![30, 40], vec![50, 60]]),
            (2, vec![vec![20, 10], vec![40, 30], vec![60, 50]]),
            (3, vec![vec![60, 50], vec![40, 30], vec![20, 10]]),
            (4, vec![vec![50, 60], vec![30, 40], vec![10, 20]]),
            (5, vec![vec![10, 30, 50], vec![20, 40, 60]]),
            (6, vec![vec![50, 30, 10], vec![60, 40, 20]]),
            (7, vec![vec![60, 40, 20], vec![50, 30, 10]]),
            (8, vec![vec![20, 40, 60], vec![10, 30, 50]]),
        ];
        for (value, want) in expected {
            assert_eq!(rows(&apply_orientation(tiny(), value)), want, "{value}");
        }
        assert_eq!(rows(&apply_orientation(tiny(), 0)), rows(&tiny()));
        assert_eq!(rows(&apply_orientation(tiny(), 9)), rows(&tiny()));
    }

    /// Add an EXIF segment with an Orientation tag after the SOI marker.
    fn jpeg_with_orientation(value: u16) -> Vec<u8> {
        let mut plain = Vec::new();
        image::DynamicImage::new_rgb8(16, 8)
            .write_to(&mut Cursor::new(&mut plain), image::ImageFormat::Jpeg)
            .unwrap();
        let mut tiff =
            b"MM\x00\x2A\x00\x00\x00\x08\x00\x01\x01\x12\x00\x03\x00\x00\x00\x01".to_vec();
        tiff.extend_from_slice(&value.to_be_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut segment = b"Exif\0\0".to_vec();
        segment.extend_from_slice(&tiff);
        let mut out = plain[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&(segment.len() as u16 + 2).to_be_bytes());
        out.extend_from_slice(&segment);
        out.extend_from_slice(&plain[2..]);
        out
    }

    #[test]
    fn the_tag_is_read_and_applied_to_a_jpeg() {
        for (value, swapped) in [(1u16, false), (3, false), (6, true), (8, true)] {
            let bytes = jpeg_with_orientation(value);
            assert_eq!(read_orientation(&bytes), value as u8);
            let doc = decode_image(&bytes, Kind::Raster(image::ImageFormat::Jpeg)).unwrap();
            let size = (doc.width, doc.height);
            assert_eq!(size, if swapped { (8, 16) } else { (16, 8) }, "{value}");
            assert_eq!(doc.pixels.size, [size.0 as usize, size.1 as usize]);
        }
    }

    #[test]
    fn a_missing_tag_means_no_change() {
        assert_eq!(read_orientation(b"not an image"), 1);
    }
}
