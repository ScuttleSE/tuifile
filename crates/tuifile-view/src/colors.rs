//! The colors of the viewer.

use eframe::egui::{self, Color32};
use tuifile_core::ipc::ViewerColors;

/// The colors as egui colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub fg: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub bg: Color32,
    pub cursor: Color32,
    pub dir: Color32,
    pub crit: Color32,
    pub border: Color32,
    pub dim: Color32,
    pub warn: Color32,
}

impl Default for Palette {
    fn default() -> Self {
        Palette {
            fg: Color32::from_rgb(0xc8, 0xd8, 0xc8),
            muted: Color32::from_rgb(0x6a, 0x80, 0x6a),
            accent: Color32::from_rgb(0x4a, 0xe0, 0x7a),
            bg: Color32::from_rgb(0x05, 0x0a, 0x07),
            cursor: Color32::from_rgb(0x12, 0x2a, 0x1a),
            dir: Color32::from_rgb(0x60, 0xb0, 0xff),
            crit: Color32::from_rgb(0xff, 0x60, 0x60),
            border: Color32::from_rgb(0x1e, 0x50, 0x30),
            dim: Color32::from_rgb(0x3a, 0x4a, 0x3a),
            warn: Color32::from_rgb(0xff, 0xc0, 0x40),
        }
    }
}

/// Read a color of the form `#rrggbb`.
pub fn parse_hex(text: &str) -> Option<Color32> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

impl Palette {
    /// Make a palette from the colors of a message. A color that is not
    /// valid keeps the value of `self`.
    pub fn with_colors(self, c: &ViewerColors) -> Palette {
        let p = |text: &str, old: Color32| parse_hex(text).unwrap_or(old);
        Palette {
            fg: p(&c.fg, self.fg),
            muted: p(&c.muted, self.muted),
            accent: p(&c.accent, self.accent),
            bg: p(&c.bg, self.bg),
            cursor: p(&c.cursor, self.cursor),
            dir: p(&c.dir, self.dir),
            crit: p(&c.crit, self.crit),
            border: p(&c.border, self.border),
            dim: p(&c.dim, self.dim),
            warn: p(&c.warn, self.warn),
        }
    }

    /// True when the background is dark.
    pub fn is_dark(&self) -> bool {
        let [r, g, b, _] = self.bg.to_array();
        let luminance = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        luminance < 128.0
    }

    /// Make the egui visuals for the palette.
    pub fn visuals(&self) -> egui::Visuals {
        let mut v = if self.is_dark() {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.panel_fill = self.bg;
        v.window_fill = self.bg;
        v.extreme_bg_color = self.cursor;
        v.override_text_color = Some(self.fg);
        v.selection.bg_fill = self.accent.gamma_multiply(0.4);
        v.selection.stroke = egui::Stroke::new(1.0, self.accent);
        v.hyperlink_color = self.accent;
        v.window_corner_radius = egui::CornerRadius::ZERO;
        v.menu_corner_radius = egui::CornerRadius::ZERO;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::NONE;
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.widgets.noninteractive.corner_radius = egui::CornerRadius::ZERO;
        v.widgets.inactive.corner_radius = egui::CornerRadius::ZERO;
        v.widgets.hovered.corner_radius = egui::CornerRadius::ZERO;
        v.widgets.active.corner_radius = egui::CornerRadius::ZERO;
        v.widgets.open.corner_radius = egui::CornerRadius::ZERO;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_colors() {
        assert_eq!(parse_hex("#102030"), Some(Color32::from_rgb(16, 32, 48)));
        assert_eq!(parse_hex("102030"), None);
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#gg0000"), None);
    }

    #[test]
    fn dark_or_light() {
        assert!(Palette::default().is_dark());
        let light = Palette {
            bg: Color32::WHITE,
            ..Palette::default()
        };
        assert!(!light.is_dark());
    }
}
