//! Colors of the user interface.

use ratatui::style::Color;
use tuifile_core::icon::IconGroup;
use tuifile_core::theme::{ColumnColor, Rgb, Theme as CoreTheme};

/// A set of colors.
#[derive(Debug, Clone)]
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
    /// The background of a marked row: the mark color mixed with the
    /// background.
    pub marked_bg: Color,
    /// Directories.
    pub dir: Color,
    /// Executable files.
    pub exec: Color,
    /// Symbolic links.
    pub symlink: Color,
    /// The border of the inactive panel.
    pub panel_inactive: Color,
    icon_colors: [Color; IconGroup::ALL.len()],
    column_colors: [Color; ColumnColor::ALL.len()],
}

impl Theme {
    /// The default theme, `phosphor`.
    pub fn phosphor() -> Self {
        Self::from(&CoreTheme::phosphor())
    }

    /// The color of an icon group.
    pub fn icon_color(&self, group: IconGroup) -> Color {
        self.icon_colors[group as usize]
    }

    /// The color of a column of the lsd style.
    pub fn column_color(&self, color: ColumnColor) -> Color {
        self.column_colors[color as usize]
    }
}

fn color(c: Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

/// Mix `a` into `b`. The weight of `a` is `w`.
fn mix(a: Rgb, b: Rgb, w: f32) -> Rgb {
    let m = |x: u8, y: u8| (f32::from(x) * w + f32::from(y) * (1.0 - w)).round() as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

impl From<&CoreTheme> for Theme {
    fn from(t: &CoreTheme) -> Self {
        Self {
            fg: color(t.fg),
            muted: color(t.muted),
            dim: color(t.dim),
            border: color(t.border),
            accent: color(t.accent),
            accent2: color(t.accent2),
            ok: color(t.ok),
            warn: color(t.warn),
            crit: color(t.crit),
            bg: t.bg.map(color),
            cursor: color(t.cursor),
            marked: color(t.marked),
            marked_bg: color(mix(t.marked, t.bg.unwrap_or(Rgb(0, 0, 0)), 0.3)),
            dir: color(t.dir),
            exec: color(t.exec),
            symlink: color(t.symlink),
            panel_inactive: color(t.panel_inactive),
            icon_colors: IconGroup::ALL.map(|g| color(t.icon_color(g))),
            column_colors: ColumnColor::ALL.map(|c| color(t.column_color(c))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_background_mixes_mark_color() {
        let core = CoreTheme::phosphor();
        let t = Theme::from(&core);
        assert_ne!(t.marked_bg, t.marked);
        assert_eq!(mix(Rgb(100, 0, 200), Rgb(0, 0, 0), 0.3), Rgb(30, 0, 60));
    }

    #[test]
    fn converts_core_colors() {
        let t = Theme::phosphor();
        assert_eq!(t.fg, Color::Rgb(0xc4, 0xf5, 0xd2));
        assert_eq!(t.cursor, Color::Rgb(0x1e, 0x5a, 0x37));
        assert_eq!(t.bg, None);
        let core = CoreTheme::phosphor();
        let c = core.column_color(ColumnColor::GitNew);
        assert_eq!(
            t.column_color(ColumnColor::GitNew),
            Color::Rgb(c.0, c.1, c.2)
        );
    }
}
