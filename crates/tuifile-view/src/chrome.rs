//! The top bar, the function key bar and the search dialog. They look
//! like the terminal viewer of tuifile and use a grid of character cells.

use eframe::egui::{self, Align2, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::colors::Palette;
use crate::views::font_size;

/// The text above the input line of the search dialog.
pub const SEARCH_PROMPT: &str = " Text to find. Upper case letters make the case important:";
/// The labels of the buttons of the search dialog.
pub const SEARCH_BUTTONS: [&str; 2] = ["OK", "Cancel"];
/// The number of columns of the search dialog, with the border.
const DIALOG_COLS: usize = 62;
/// The number of rows of the search dialog, with the border.
const DIALOG_ROWS: usize = 6;
/// The number of columns of the encoding menu, with the border.
const MENU_COLS: usize = 26;

/// The size of a character cell in points.
#[derive(Debug, Clone, Copy)]
pub struct Cell {
    pub w: f32,
    pub h: f32,
}

impl Cell {
    /// Measure the cell of the main font.
    pub fn measure(ctx: &egui::Context) -> Cell {
        let font = FontId::monospace(font_size());
        let ppp = ctx.pixels_per_point();
        let (w, h) = ctx.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        Cell {
            w,
            h: (h * ppp).ceil() / ppp,
        }
    }

    /// The number of whole columns in a width.
    pub fn cols(&self, width: f32) -> usize {
        (width / self.w).floor().max(0.0) as usize
    }
}

/// Keep the first `width` characters of a text.
pub fn fit(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}

/// Keep the last `width` characters of a text. A "…" replaces the
/// characters that the function removes.
pub fn fit_left(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let tail: String = text.chars().skip(count - (width - 1)).collect();
    format!("…{tail}")
}

/// The first and the end column of a cell of the key bar.
pub fn key_cell(total: usize, index: usize) -> (usize, usize) {
    (total * index / 10, total * (index + 1) / 10)
}

/// The index of the key bar cell at a column.
pub fn key_cell_at(total: usize, column: usize) -> Option<usize> {
    (0..10).find(|&i| {
        let (start, end) = key_cell(total, i);
        column >= start && column < end
    })
}

/// The first column of each button and the width of each button.
pub fn button_columns(inner_cols: usize) -> [(usize, usize); 2] {
    let widths = SEARCH_BUTTONS.map(|b| b.chars().count() + 4);
    let total = widths[0] + widths[1] + 2;
    let first = inner_cols.saturating_sub(total) / 2;
    [(first, widths[0]), (first + widths[0] + 2, widths[1])]
}

/// The place of the search dialog in a rectangle.
pub fn dialog_rect(area: Rect, cell: Cell) -> Rect {
    sized_rect(area, cell, DIALOG_COLS, DIALOG_ROWS)
}

/// The place of the encoding menu in a rectangle.
pub fn menu_rect(area: Rect, cell: Cell, entries: usize) -> Rect {
    sized_rect(area, cell, MENU_COLS, entries + 2)
}

/// The number of entry rows that fit in the menu, and the first entry
/// that the menu shows when `selected` is the selected entry.
pub fn menu_window(rect: Rect, cell: Cell, selected: usize) -> (usize, usize) {
    let rows = ((rect.height() / cell.h).floor() as usize).saturating_sub(2);
    (rows, (selected + 1).saturating_sub(rows))
}

fn sized_rect(area: Rect, cell: Cell, max_cols: usize, max_rows: usize) -> Rect {
    let cols = max_cols.min(cell.cols(area.width()));
    let rows = max_rows.min((area.height() / cell.h).floor().max(0.0) as usize);
    let size = Vec2::new(cols as f32 * cell.w, rows as f32 * cell.h);
    let min = Pos2::new(
        area.min.x + ((area.width() - size.x) / 2.0 / cell.w).floor() * cell.w,
        area.min.y + ((area.height() - size.y) / 2.0 / cell.h).floor() * cell.h,
    );
    Rect::from_min_size(min, size)
}

fn put(painter: &egui::Painter, x: f32, y: f32, text: &str, color: egui::Color32) {
    painter.text(
        Pos2::new(x, y),
        Align2::LEFT_TOP,
        text,
        FontId::monospace(font_size()),
        color,
    );
}

/// What the top bar shows.
pub struct TopBar<'a> {
    pub location: &'a str,
    pub message: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub size: Option<&'a str>,
    pub note: Option<&'a str>,
    pub percent: Option<usize>,
}

/// Draw the top bar in one row.
pub fn draw_top_bar(painter: &egui::Painter, rect: Rect, cell: Cell, p: Palette, bar: &TopBar) {
    painter.rect_filled(rect, CornerRadius::ZERO, p.border);
    let cols = cell.cols(rect.width());
    let mut parts: Vec<String> = Vec::new();
    if let Some(kind) = bar.kind {
        parts.push(kind.to_string());
    }
    if let Some(size) = bar.size {
        parts.push(size.to_string());
    }
    if let Some(percent) = bar.percent {
        parts.push(format!("{percent:>3}%"));
    }
    let mut right = parts.join(" │ ");
    if let Some(note) = bar.note {
        parts.insert(usize::from(bar.kind.is_some()), note.to_string());
        let with_note = parts.join(" │ ");
        if with_note.chars().count() + 24 <= cols {
            right = with_note;
        }
    }
    right.push(' ');
    let right_cols = right.chars().count();
    let left_cols = cols.saturating_sub(right_cols + 1);
    let (left, color) = match bar.message {
        Some(m) => (format!(" {}", fit(m, left_cols.saturating_sub(1))), p.crit),
        None => (
            format!(" {}", fit_left(bar.location, left_cols.saturating_sub(1))),
            p.accent,
        ),
    };
    put(painter, rect.min.x, rect.min.y, &left, color);
    let x = rect.min.x + cols.saturating_sub(right_cols) as f32 * cell.w;
    put(painter, x, rect.min.y, &right, p.muted);
}

/// Draw the function key bar. A label of `None` is an unused key.
pub fn draw_key_bar(
    painter: &egui::Painter,
    rect: Rect,
    cell: Cell,
    p: Palette,
    labels: &[&str; 10],
) {
    painter.rect_filled(rect, CornerRadius::ZERO, p.bg);
    let total = cell.cols(rect.width());
    for (i, label) in labels.iter().enumerate() {
        let (start, end) = key_cell(total, i);
        let width = end - start;
        let number = (i + 1).to_string();
        let number = if width > number.len() + 1 {
            number
        } else {
            String::new()
        };
        let x = rect.min.x + start as f32 * cell.w;
        put(painter, x, rect.min.y, &number, p.accent);
        let color = if label.is_empty() { p.dim } else { p.muted };
        let label = fit(label, width.saturating_sub(number.len()));
        put(
            painter,
            x + number.len() as f32 * cell.w,
            rect.min.y,
            &label,
            color,
        );
    }
}

/// The state that the search dialog shows.
pub struct SearchView<'a> {
    pub text: &'a str,
    pub fresh: bool,
    pub button: usize,
}

/// Draw the search dialog in the middle of `area`.
pub fn draw_search_dialog(
    painter: &egui::Painter,
    area: Rect,
    cell: Cell,
    p: Palette,
    view: &SearchView,
) {
    let rect = dialog_rect(area, cell);
    painter.rect_filled(rect, CornerRadius::ZERO, p.bg);
    let line = Rect::from_min_max(
        rect.min + Vec2::new(cell.w / 2.0, cell.h / 2.0),
        rect.max - Vec2::new(cell.w / 2.0, cell.h / 2.0),
    );
    painter.rect_stroke(
        line,
        CornerRadius::ZERO,
        Stroke::new(1.0, p.accent),
        StrokeKind::Middle,
    );
    let title = " Search ";
    let title_x = rect.min.x + 2.0 * cell.w;
    let title_w = title.chars().count() as f32 * cell.w;
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(title_x, rect.min.y), Vec2::new(title_w, cell.h)),
        CornerRadius::ZERO,
        p.bg,
    );
    put(painter, title_x, rect.min.y, title, p.accent);

    let inner = rect.shrink2(Vec2::new(cell.w, cell.h));
    let inner_cols = cell.cols(inner.width());
    let y0 = inner.min.y;
    put(
        painter,
        inner.min.x,
        y0,
        &fit(SEARCH_PROMPT, inner_cols),
        p.fg,
    );

    let field_cols = inner_cols.saturating_sub(2);
    let y1 = y0 + cell.h;
    let field_x = inner.min.x + cell.w;
    let field = Rect::from_min_size(
        Pos2::new(field_x, y1),
        Vec2::new(field_cols as f32 * cell.w, cell.h),
    );
    painter.rect_filled(field, CornerRadius::ZERO, p.border);
    let chars: Vec<char> = view.text.chars().collect();
    let visible = field_cols.saturating_sub(1);
    let shown: String = chars[chars.len().saturating_sub(visible)..]
        .iter()
        .collect();
    let shown_cols = shown.chars().count();
    if view.fresh && shown_cols > 0 {
        painter.rect_filled(
            Rect::from_min_size(field.min, Vec2::new(shown_cols as f32 * cell.w, cell.h)),
            CornerRadius::ZERO,
            p.accent.gamma_multiply(0.4),
        );
    }
    put(painter, field_x, y1, &shown, p.fg);
    let cursor = Rect::from_min_size(
        Pos2::new(field_x + shown_cols as f32 * cell.w, y1),
        Vec2::new(cell.w, cell.h),
    );
    painter.rect_filled(cursor, CornerRadius::ZERO, p.fg);

    let y3 = y0 + 3.0 * cell.h;
    for (i, ((start, width), label)) in button_columns(inner_cols)
        .into_iter()
        .zip(SEARCH_BUTTONS)
        .enumerate()
    {
        let x = inner.min.x + start as f32 * cell.w;
        let text = format!("[ {label} ]");
        let color = if i == view.button {
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, y3), Vec2::new(width as f32 * cell.w, cell.h)),
                CornerRadius::ZERO,
                p.accent,
            );
            p.bg
        } else {
            p.fg
        };
        put(painter, x, y3, &text, color);
    }
}

/// Draw the encoding menu. `selected` is the index of the selected entry.
pub fn draw_encoding_menu(
    painter: &egui::Painter,
    area: Rect,
    cell: Cell,
    p: Palette,
    entries: &[&str],
    selected: usize,
) {
    let rect = menu_rect(area, cell, entries.len());
    painter.rect_filled(rect, CornerRadius::ZERO, p.bg);
    let line = Rect::from_min_max(
        rect.min + Vec2::new(cell.w / 2.0, cell.h / 2.0),
        rect.max - Vec2::new(cell.w / 2.0, cell.h / 2.0),
    );
    painter.rect_stroke(
        line,
        CornerRadius::ZERO,
        Stroke::new(1.0, p.accent),
        StrokeKind::Middle,
    );
    let title = " Encoding ";
    let title_x = rect.min.x + 2.0 * cell.w;
    let title_w = title.chars().count() as f32 * cell.w;
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(title_x, rect.min.y), Vec2::new(title_w, cell.h)),
        CornerRadius::ZERO,
        p.bg,
    );
    put(painter, title_x, rect.min.y, title, p.accent);
    let inner = rect.shrink2(Vec2::new(cell.w, cell.h));
    let inner_cols = cell.cols(inner.width());
    let (rows, first) = menu_window(rect, cell, selected);
    for (row, entry) in entries.iter().enumerate().skip(first).take(rows) {
        let y = inner.min.y + (row - first) as f32 * cell.h;
        let text = format!(" {}", fit(entry, inner_cols.saturating_sub(1)));
        let color = if row == selected {
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(inner.min.x, y),
                    Vec2::new(inner_cols as f32 * cell.w, cell.h),
                ),
                CornerRadius::ZERO,
                p.accent,
            );
            p.bg
        } else {
            p.fg
        };
        put(painter, inner.min.x, y, &text, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_cells_cover_the_width() {
        for total in [10, 37, 80, 101] {
            let mut next = 0;
            for i in 0..10 {
                let (start, end) = key_cell(total, i);
                assert_eq!(start, next);
                next = end;
            }
            assert_eq!(next, total);
        }
    }

    #[test]
    fn key_cell_from_column() {
        assert_eq!(key_cell_at(80, 0), Some(0));
        assert_eq!(key_cell_at(80, 7), Some(0));
        assert_eq!(key_cell_at(80, 8), Some(1));
        assert_eq!(key_cell_at(80, 79), Some(9));
        assert_eq!(key_cell_at(80, 80), None);
    }

    #[test]
    fn left_truncation() {
        assert_eq!(fit_left("/a/b/c", 10), "/a/b/c");
        assert_eq!(fit_left("/aaaa/bbbb", 6), "…/bbbb");
        assert_eq!(fit_left("abc", 0), "");
        assert_eq!(fit_left("abc", 1), "…");
    }

    #[test]
    fn buttons_are_centered() {
        let [(a, aw), (b, bw)] = button_columns(60);
        assert_eq!((aw, bw), (6, 10));
        assert_eq!(b, a + aw + 2);
        assert_eq!(a, (60 - 18) / 2);
    }
}
