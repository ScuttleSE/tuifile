//! Colors of the user interface.

use ratatui::style::Color;

/// A set of colors.
#[derive(Debug, Clone)]
#[allow(dead_code)] // Later steps use all colors.
pub struct Theme {
    /// Normal text.
    pub fg: Color,
    /// Less important text.
    pub muted: Color,
    /// The least important text.
    pub dim: Color,
    /// The border of the active panel.
    pub border: Color,
    /// The main accent color.
    pub accent: Color,
    /// The second accent color.
    pub accent2: Color,
    /// The color for success.
    pub ok: Color,
    /// The color for a warning.
    pub warn: Color,
    /// The color for an error.
    pub crit: Color,
    /// The background. `None` uses the background of the terminal.
    pub bg: Option<Color>,
    /// The background of the cursor line.
    pub cursor: Color,
    /// Marked entries.
    pub marked: Color,
    /// Directories.
    pub dir: Color,
    /// Executable files.
    pub exec: Color,
    /// Symbolic links.
    pub symlink: Color,
    /// The border of the inactive panel.
    pub panel_inactive: Color,
}

impl Theme {
    /// The default theme, `phosphor`.
    pub fn phosphor() -> Self {
        let rgb = |r, g, b| Color::Rgb(r, g, b);
        let border = rgb(0x1e, 0x5a, 0x37);
        let accent = rgb(0x39, 0xff, 0x88);
        let accent2 = rgb(0x00, 0xd0, 0xff);
        let dim = rgb(0x3c, 0x6a, 0x4c);
        let ok = accent;
        let warn = rgb(0xff, 0xb0, 0x00);
        Self {
            fg: rgb(0xc4, 0xf5, 0xd2),
            muted: rgb(0x7f, 0xb5, 0x92),
            dim,
            border,
            accent,
            accent2,
            ok,
            warn,
            crit: rgb(0xff, 0x38, 0x60),
            bg: None,
            cursor: border,
            marked: warn,
            dir: accent,
            exec: ok,
            symlink: accent2,
            panel_inactive: dim,
        }
    }
}
