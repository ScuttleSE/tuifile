//! TrueType and OpenType fonts.
//!
//! The loader draws a sample text with `ab_glyph`. The image is a mask:
//! each pixel is white and the alpha value is the coverage. The viewer
//! tints the mask with the text color of the theme. Thus a change of
//! theme needs no new render.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use eframe::egui::ColorImage;

use super::images::{ImageDoc, MAX_SIDE};
use super::{LoadError, check};

/// The maximum size of a font file that the viewer reads.
pub const MAX_FONT: usize = 64 * 1024 * 1024;
/// The sizes of the pangram in pixels.
pub const PANGRAM_SIZES: [f32; 6] = [12.0, 18.0, 24.0, 36.0, 48.0, 72.0];
const PANGRAM: &str = "The quick brown fox jumps over the lazy dog";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const DIGITS: &str = "0123456789";
const PUNCTUATION: &str = "! \" # $ % & ' ( ) * + , - . / : ; < = > ? @ [ \\ ] ^ _ { | } ~";
const TITLE_SIZE: f32 = 48.0;
const ALPHABET_SIZE: f32 = 36.0;
const MARGIN: u32 = 24;
const LINE_PAD: u32 = 8;

/// Information about a font.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontInfo {
    /// The family name.
    pub family: String,
    /// The style name, for example `Bold Italic`.
    pub style: String,
    /// The number of glyphs.
    pub glyphs: u16,
    /// The format: `TrueType`, `OpenType` or `TrueType collection`.
    pub format: &'static str,
}

impl FontInfo {
    /// The text for the top bar.
    pub fn summary(&self) -> String {
        format!("{}, {}, {} glyphs", self.family, self.style, self.glyphs)
    }

    /// The name that the sample shows.
    pub fn title(&self) -> String {
        format!("{} {}", self.family, self.style)
    }
}

/// Return true when the bytes and the name are of a font file.
///
/// Woff and woff2 files are not available. They need a decoder.
pub fn has_magic(head: &[u8], name: &OsStr) -> bool {
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "otc") {
        return false;
    }
    head.starts_with(&[0, 1, 0, 0])
        || head.starts_with(b"true")
        || head.starts_with(b"OTTO")
        || head.starts_with(b"ttcf")
}

fn format_of(head: &[u8]) -> &'static str {
    if head.starts_with(b"OTTO") {
        "OpenType"
    } else if head.starts_with(b"ttcf") {
        "TrueType collection"
    } else {
        "TrueType"
    }
}

/// Read the names and the glyph count of the first font of the file.
pub fn read_info(data: &[u8]) -> Result<FontInfo, String> {
    let face = ttf_parser::Face::parse(data, 0).map_err(|e| e.to_string())?;
    let name = |ids: &[u16]| {
        ids.iter().find_map(|&id| {
            face.names()
                .into_iter()
                .filter(|n| n.name_id == id)
                .find_map(|n| n.to_string())
                .filter(|s| !s.trim().is_empty())
        })
    };
    let family = name(&[
        ttf_parser::name_id::TYPOGRAPHIC_FAMILY,
        ttf_parser::name_id::FAMILY,
        ttf_parser::name_id::FULL_NAME,
    ])
    .unwrap_or_else(|| "unnamed".to_string());
    let style = name(&[
        ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY,
        ttf_parser::name_id::SUBFAMILY,
    ])
    .unwrap_or_else(|| "Regular".to_string());
    Ok(FontInfo {
        family,
        style,
        glyphs: face.number_of_glyphs(),
        format: format_of(data),
    })
}

/// The lines of the sample as text and size in pixels.
pub fn sample_lines(info: &FontInfo) -> Vec<(String, f32)> {
    let mut lines = vec![
        (info.title(), TITLE_SIZE),
        (UPPER.to_string(), ALPHABET_SIZE),
        (LOWER.to_string(), ALPHABET_SIZE),
        (DIGITS.to_string(), ALPHABET_SIZE),
        (PUNCTUATION.to_string(), ALPHABET_SIZE),
    ];
    lines.extend(PANGRAM_SIZES.iter().map(|&s| (PANGRAM.to_string(), s)));
    lines
}

/// Find the y position of each line and the total height. A line is
/// `heights[i]` pixels high.
pub fn stack(heights: &[u32]) -> (Vec<u32>, u32) {
    let mut y = MARGIN;
    let mut tops = Vec::with_capacity(heights.len());
    for h in heights {
        tops.push(y);
        y += h + LINE_PAD;
    }
    (tops, y.saturating_sub(LINE_PAD) + MARGIN)
}

fn text_width<F: Font>(font: &impl ScaleFont<F>, text: &str) -> f32 {
    let mut x = 0.0;
    let mut previous = None;
    for c in text.chars() {
        let id = font.glyph_id(c);
        if let Some(p) = previous {
            x += font.kern(p, id);
        }
        x += font.h_advance(id);
        previous = Some(id);
    }
    x
}

fn line_height<F: Font>(font: &impl ScaleFont<F>) -> u32 {
    (font.ascent() - font.descent() + font.line_gap())
        .ceil()
        .max(1.0) as u32
}

/// Render the sample of a font to a mask image.
pub fn render_sample(data: &[u8], cancel: &AtomicBool) -> Result<(ImageDoc, FontInfo), LoadError> {
    let failed = |e: String| LoadError::Failed(e);
    let info = read_info(data).map_err(failed)?;
    let font =
        FontRef::try_from_slice_and_index(data, 0).map_err(|e| LoadError::Failed(e.to_string()))?;
    let lines = sample_lines(&info);
    let heights: Vec<u32> = lines
        .iter()
        .map(|(_, size)| line_height(&font.as_scaled(PxScale::from(*size))))
        .collect();
    let (tops, total) = stack(&heights);
    let widest = lines
        .iter()
        .map(|(text, size)| text_width(&font.as_scaled(PxScale::from(*size)), text).ceil() as u32)
        .max()
        .unwrap_or(0);
    let width = (widest + 2 * MARGIN).clamp(2 * MARGIN, MAX_SIDE);
    let height = total.min(MAX_SIDE);
    let mut alpha = vec![0u8; (width * height) as usize];
    for ((text, size), top) in lines.iter().zip(&tops) {
        check(cancel)?;
        let scaled = font.as_scaled(PxScale::from(*size));
        let baseline = *top as f32 + scaled.ascent();
        let mut x = MARGIN as f32;
        let mut previous = None;
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            if let Some(p) = previous {
                x += scaled.kern(p, id);
            }
            previous = Some(id);
            let advance = scaled.h_advance(id);
            if id.0 == 0 && c != ' ' {
                x += advance;
                continue;
            }
            let glyph = id.with_scale_and_position(PxScale::from(*size), point(x, baseline));
            x += advance;
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i64 + i64::from(gx);
                let py = bounds.min.y as i64 + i64::from(gy);
                if px >= 0 && py >= 0 && (px as u32) < width && (py as u32) < height {
                    let cell = &mut alpha[(py as u32 * width + px as u32) as usize];
                    let value = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
                    *cell = (*cell).max(value);
                }
            });
        }
    }
    let mut rgba = Vec::with_capacity(alpha.len() * 4);
    for a in alpha {
        rgba.extend_from_slice(&[255, 255, 255, a]);
    }
    let size = [width as usize, height as usize];
    let doc = ImageDoc {
        pixels: ColorImage::from_rgba_unmultiplied(size, &rgba),
        width,
        height,
        exif: Vec::new(),
        pdf: None,
        mask: true,
    };
    Ok((doc, info))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Find a TrueType or OpenType font on the system.
    fn system_font() -> Option<Vec<u8>> {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let id = db.faces().find(|f| f.index == 0).map(|f| f.id)?;
        db.with_face_data(id, |data, _| data.to_vec())
    }

    #[test]
    fn detect_by_extension_and_magic() {
        assert!(has_magic(&[0, 1, 0, 0, 9], OsStr::new("a.TTF")));
        assert!(has_magic(b"OTTO....", OsStr::new("a.otf")));
        assert!(has_magic(b"ttcf....", OsStr::new("a.ttc")));
        assert!(has_magic(b"true....", OsStr::new("a.ttf")));
        assert!(!has_magic(b"wOF2....", OsStr::new("a.woff2")));
        assert!(!has_magic(b"OTTO....", OsStr::new("a.txt")));
        assert!(!has_magic(b"hello", OsStr::new("a.ttf")));
        assert_eq!(format_of(b"OTTO"), "OpenType");
        assert_eq!(format_of(b"ttcf"), "TrueType collection");
        assert_eq!(format_of(&[0, 1, 0, 0]), "TrueType");
    }

    #[test]
    fn stack_adds_margins_and_gaps() {
        let (tops, total) = stack(&[10, 20]);
        assert_eq!(tops, [MARGIN, MARGIN + 10 + LINE_PAD]);
        assert_eq!(total, MARGIN + 10 + LINE_PAD + 20 + MARGIN);
        assert_eq!(stack(&[]).0, Vec::<u32>::new());
    }

    #[test]
    fn sample_has_all_sizes() {
        let info = FontInfo {
            family: "Test".into(),
            style: "Bold".into(),
            glyphs: 5,
            format: "TrueType",
        };
        let lines = sample_lines(&info);
        assert_eq!(lines[0].0, "Test Bold");
        let sizes: Vec<f32> = lines.iter().skip(5).map(|l| l.1).collect();
        assert_eq!(sizes, PANGRAM_SIZES);
        assert_eq!(info.summary(), "Test, Bold, 5 glyphs");
    }

    #[test]
    fn bad_font_data_fails() {
        let cancel = AtomicBool::new(false);
        assert!(read_info(b"not a font").is_err());
        assert!(render_sample(b"not a font", &cancel).is_err());
    }

    #[test]
    fn render_sample_of_a_system_font() {
        let Some(data) = system_font() else {
            eprintln!("skipped: no font found");
            return;
        };
        let cancel = AtomicBool::new(false);
        let (doc, info) = render_sample(&data, &cancel).unwrap();
        assert!(info.glyphs > 0);
        assert!(!info.family.is_empty());
        assert!(doc.mask);
        assert_eq!(doc.pixels.size, [doc.width as usize, doc.height as usize]);
        assert!(doc.pixels.pixels.iter().any(|p| p.a() > 200));
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            render_sample(&data, &cancelled).unwrap_err(),
            LoadError::Cancelled
        );
    }
}
