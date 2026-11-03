//! Painting of a grid: colors and runs of cells.

use eframe::egui::Color32;
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier},
};
use unicode_width::UnicodeWidthStr;

/// The default colors of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// The color of text with the color `Reset`.
    pub fg: Color32,
    /// The color of the background.
    pub bg: Color32,
}

/// A group of cells in one row that have the same style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The column of the first cell.
    pub col: u16,
    /// The number of columns that the run covers.
    pub cols: u16,
    /// The text of the cells.
    pub text: String,
    /// The color of the text.
    pub fg: Color32,
    /// The color of the background. `None` is the default background.
    pub bg: Option<Color32>,
    /// True for a run of one character that is not ASCII. The glyph can
    /// come from a fallback font with a different width. Thus the next
    /// run starts at its own cell.
    pub wide: bool,
    /// True when the text has a line under it.
    pub underline: bool,
}

/// The standard colors of a terminal for the 16 named colors.
const NAMED: [(u8, u8, u8); 16] = [
    (0x00, 0x00, 0x00),
    (0xcd, 0x31, 0x31),
    (0x0d, 0xbc, 0x79),
    (0xe5, 0xe5, 0x10),
    (0x24, 0x72, 0xc8),
    (0xbc, 0x3f, 0xbc),
    (0x11, 0xa8, 0xcd),
    (0xe5, 0xe5, 0xe5),
    (0x66, 0x66, 0x66),
    (0xf1, 0x4c, 0x4c),
    (0x23, 0xd1, 0x8b),
    (0xf5, 0xf5, 0x43),
    (0x3b, 0x8e, 0xea),
    (0xd6, 0x70, 0xd6),
    (0x29, 0xb8, 0xdb),
    (0xff, 0xff, 0xff),
];

fn rgb((r, g, b): (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The color of an index in the 256 color palette of xterm.
fn indexed(i: u8) -> Color32 {
    match i {
        0..=15 => rgb(NAMED[usize::from(i)]),
        16..=231 => {
            let n = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            Color32::from_rgb(level(n / 36), level((n / 6) % 6), level(n % 6))
        }
        232..=255 => {
            let v = 8 + 10 * (i - 232);
            Color32::from_rgb(v, v, v)
        }
    }
}

/// Convert a color of ratatui. `Reset` gives `None`.
pub fn convert_color(color: Color) -> Option<Color32> {
    Some(match color {
        Color::Reset => return None,
        Color::Black => rgb(NAMED[0]),
        Color::Red => rgb(NAMED[1]),
        Color::Green => rgb(NAMED[2]),
        Color::Yellow => rgb(NAMED[3]),
        Color::Blue => rgb(NAMED[4]),
        Color::Magenta => rgb(NAMED[5]),
        Color::Cyan => rgb(NAMED[6]),
        Color::Gray => rgb(NAMED[7]),
        Color::DarkGray => rgb(NAMED[8]),
        Color::LightRed => rgb(NAMED[9]),
        Color::LightGreen => rgb(NAMED[10]),
        Color::LightYellow => rgb(NAMED[11]),
        Color::LightBlue => rgb(NAMED[12]),
        Color::LightMagenta => rgb(NAMED[13]),
        Color::LightCyan => rgb(NAMED[14]),
        Color::White => rgb(NAMED[15]),
        Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        Color::Indexed(i) => indexed(i),
    })
}

/// The text color and the background color of a cell.
fn cell_colors(
    fg: Color,
    bg: Color,
    modifier: Modifier,
    palette: Palette,
) -> (Color32, Option<Color32>) {
    let fg = convert_color(fg).unwrap_or(palette.fg);
    let bg = convert_color(bg);
    if modifier.contains(Modifier::REVERSED) {
        (bg.unwrap_or(palette.bg), Some(fg))
    } else {
        (fg, bg)
    }
}

/// Split row `y` of `buffer` into runs.
///
/// A run has cells with the same colors. A character that is not ASCII
/// is a run of its own. The function skips the cells after a wide
/// character. A background run keeps its text, so that the caller can
/// find spaces.
pub fn row_runs(buffer: &Buffer, y: u16, palette: Palette) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut x = 0;
    let width = buffer.area.width;
    while x < width {
        let cell = &buffer[(x, y)];
        if cell.skip {
            x += 1;
            continue;
        }
        let symbol = cell.symbol();
        let w = symbol.width().max(1) as u16;
        let (fg, bg) = cell_colors(cell.fg, cell.bg, cell.modifier, palette);
        let underline = cell.modifier.contains(Modifier::UNDERLINED);
        if w >= 2 || !symbol.is_ascii() {
            runs.push(Run {
                col: x,
                cols: w,
                text: symbol.to_string(),
                fg,
                bg,
                wide: true,
                underline,
            });
        } else {
            match runs.last_mut() {
                Some(r)
                    if !r.wide
                        && r.fg == fg
                        && r.bg == bg
                        && r.underline == underline
                        && r.col + r.cols == x =>
                {
                    r.text.push_str(symbol);
                    r.cols += 1;
                }
                _ => runs.push(Run {
                    col: x,
                    cols: 1,
                    text: symbol.to_string(),
                    fg,
                    bg,
                    wide: false,
                    underline,
                }),
            }
        }
        x += w;
    }
    runs
}

/// Split the text of an ASCII run into words. Each item has the column
/// offset of the word in the run and the word.
///
/// The caller draws each word at its own cell. Thus the error of the
/// glyph advance does not move the next column of the list.
pub fn run_words(text: &str) -> impl Iterator<Item = (u16, &str)> {
    text.split(' ')
        .scan(0usize, |at, w| {
            let col = *at;
            *at += w.len() + 1;
            Some((col, w))
        })
        .filter(|(_, w)| !w.is_empty())
        .map(|(col, w)| (u16::try_from(col).unwrap_or(u16::MAX), w))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    #[test]
    fn run_words_keep_their_column() {
        let got: Vec<_> = run_words("name  123 2026-01-01 ").collect();
        assert_eq!(got, [(0, "name"), (6, "123"), (10, "2026-01-01")]);
    }

    use ratatui::{layout::Rect, style::Style};

    use super::*;

    #[test]
    fn underline_splits_runs() {
        let mut b = Buffer::empty(Rect::new(0, 0, 3, 1));
        b.set_string(0, 0, "a", Style::default());
        b.set_string(
            1,
            0,
            "b",
            Style::default().add_modifier(Modifier::UNDERLINED),
        );
        b.set_string(2, 0, "c", Style::default());
        let runs = row_runs(&b, 0, PALETTE);
        assert_eq!(runs.len(), 3);
        assert!(!runs[0].underline && runs[1].underline && !runs[2].underline);
    }

    const PALETTE: Palette = Palette {
        fg: Color32::from_rgb(0xc4, 0xf5, 0xd2),
        bg: Color32::from_rgb(0x05, 0x0a, 0x07),
    };

    #[test]
    fn colors() {
        assert_eq!(convert_color(Color::Reset), None);
        assert_eq!(
            convert_color(Color::Rgb(1, 2, 3)),
            Some(Color32::from_rgb(1, 2, 3))
        );
        assert_eq!(
            convert_color(Color::Red),
            Some(Color32::from_rgb(0xcd, 0x31, 0x31))
        );
        assert_eq!(convert_color(Color::Indexed(1)), convert_color(Color::Red));
        assert_eq!(
            convert_color(Color::Indexed(16)),
            Some(Color32::from_rgb(0, 0, 0))
        );
        assert_eq!(
            convert_color(Color::Indexed(231)),
            Some(Color32::from_rgb(255, 255, 255))
        );
        assert_eq!(
            convert_color(Color::Indexed(232)),
            Some(Color32::from_rgb(8, 8, 8))
        );
    }

    #[test]
    fn runs_group_by_style() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 1));
        buf.set_string(0, 0, "ab", Style::default().fg(Color::Red));
        buf.set_string(2, 0, "cd", Style::default().fg(Color::Red));
        buf.set_string(
            4,
            0,
            "ef",
            Style::default().fg(Color::Green).bg(Color::Blue),
        );
        let runs = row_runs(&buf, 0, PALETTE);
        assert_eq!(runs[0].text, "abcd");
        assert_eq!((runs[0].col, runs[0].cols), (0, 4));
        assert_eq!(runs[1].text, "ef");
        assert_eq!(runs[1].bg, convert_color(Color::Blue));
        assert_eq!(runs[2].fg, PALETTE.fg);
        assert_eq!(runs[2].bg, None);
        assert_eq!(runs.iter().map(|r| r.cols).sum::<u16>(), 10);
    }

    #[test]
    fn wide_characters_keep_their_column() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 1));
        buf.set_string(0, 0, "a世b", Style::default());
        let runs = row_runs(&buf, 0, PALETTE);
        assert_eq!(runs[0].text, "a");
        assert!(runs[1].wide);
        assert_eq!((runs[1].col, runs[1].cols), (1, 2));
        assert_eq!(runs[1].text, "世");
        assert_eq!(runs[2].col, 3);
        assert!(runs[2].text.starts_with('b'));
    }

    #[test]
    fn narrow_symbols_that_are_not_ascii_keep_their_column() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 1));
        buf.set_string(0, 0, "a\u{f1c7} b…c", Style::default());
        let runs = row_runs(&buf, 0, PALETTE);
        let cols: Vec<_> = runs.iter().map(|r| (r.col, r.text.as_str())).collect();
        assert_eq!(
            &cols[..5],
            [(0, "a"), (1, "\u{f1c7}"), (2, " b"), (4, "…"), (5, "c  ")]
        );
    }

    #[test]
    fn reversed_swaps_colors() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 3, 1));
        buf.set_string(
            0,
            0,
            "x",
            Style::default()
                .fg(Color::Red)
                .add_modifier(Modifier::REVERSED),
        );
        let r = &row_runs(&buf, 0, PALETTE)[0];
        assert_eq!(r.fg, PALETTE.bg);
        assert_eq!(r.bg, convert_color(Color::Red));
    }
}
