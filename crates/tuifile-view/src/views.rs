//! The drawing code of the viewer: text, hex, list and image views.

use std::borrow::Cow;
use std::hash::Hash;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use eframe::egui::{
    self, Align2, Color32, FontId, Rect, RichText, ScrollArea, Sense, TextFormat, Vec2,
    text::LayoutJob,
};

use crate::app::{Ready, ViewState};
use crate::colors::Palette;
use crate::load::{self, Content, ImageDoc, ListRow, TextDoc};
use crate::search::{self, Match};

/// The font size in points, as the bits of an `f32`. Zero is the default size.
use tuifile_core::config::DEFAULT_FONT_SIZE;

static FONT_SIZE: AtomicU32 = AtomicU32::new(0);

/// The font size in points.
pub fn font_size() -> f32 {
    Some(f32::from_bits(FONT_SIZE.load(Ordering::Relaxed)))
        .filter(|s| *s > 0.0)
        .unwrap_or(DEFAULT_FONT_SIZE)
}

/// Set the font size in points. The next frame uses it.
pub fn set_font_size(size: f32) {
    FONT_SIZE.store(size.to_bits(), Ordering::Relaxed);
}
/// A line is cut after this number of characters.
const MAX_LINE_CHARS: usize = 5000;

/// A command that moves the scroll position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollCmd {
    /// Move by a number of rows.
    Rows(f32),
    /// Move by a number of pages.
    Pages(f32),
    /// Go to the top.
    Home,
    /// Go to the end.
    End,
    /// Go to a position in points.
    To(f32),
}

/// The scroll position of the current view.
#[derive(Debug, Default)]
pub struct Scroller {
    pub y: f32,
    pub view_h: f32,
    pub total_h: f32,
    pub cmd: Option<ScrollCmd>,
}

impl Scroller {
    /// The scroll position in percent, as in the terminal viewer.
    pub fn percent(&self) -> usize {
        let last = (self.total_h - self.view_h).max(0.0);
        if last <= 0.0 {
            return 100;
        }
        ((self.y / last * 100.0).round() as usize).min(100)
    }

    fn resolve(&self, cmd: ScrollCmd, row_h: f32, total_h: f32) -> f32 {
        let max = (total_h - self.view_h).max(0.0);
        let y = match cmd {
            ScrollCmd::Rows(n) => self.y + n * row_h,
            ScrollCmd::Pages(n) => self.y + n * (self.view_h - row_h).max(row_h),
            ScrollCmd::Home => 0.0,
            ScrollCmd::End => max,
            ScrollCmd::To(y) => y,
        };
        y.clamp(0.0, max)
    }

    /// Show rows in a scroll area. Only the visible rows get drawn.
    fn run(
        &mut self,
        ui: &mut egui::Ui,
        salt: impl Hash + std::fmt::Debug,
        row_h: f32,
        total_rows: usize,
        both: bool,
        add: impl FnOnce(&mut egui::Ui, Range<usize>),
    ) {
        let mut area = if both {
            ScrollArea::both()
        } else {
            ScrollArea::vertical()
        };
        area = area.id_salt(salt).auto_shrink([false, false]);
        if let Some(cmd) = self.cmd.take() {
            area = area.vertical_scroll_offset(self.resolve(cmd, row_h, row_h * total_rows as f32));
        }
        self.total_h = row_h * total_rows as f32;
        let out = area.show_rows(ui, row_h, total_rows, add);
        self.y = out.state.clamped_offset().y;
        self.view_h = out.inner_rect.height();
    }
}

impl Scroller {
    /// Show free content in a vertical scroll area.
    fn run_free(
        &mut self,
        ui: &mut egui::Ui,
        salt: impl Hash + std::fmt::Debug,
        row_h: f32,
        add: impl FnOnce(&mut egui::Ui),
    ) {
        let mut area = ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink([false, false]);
        if let Some(cmd) = self.cmd.take() {
            area = area.vertical_scroll_offset(self.resolve(cmd, row_h, self.total_h));
        }
        let out = area.show(ui, add);
        self.total_h = out.content_size.y;
        self.y = out.state.clamped_offset().y;
        self.view_h = out.inner_rect.height();
    }
}

/// One screen row of a text. A row is a part of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowRef {
    pub line: u32,
    pub start: u32,
    pub end: u32,
}

/// The state of the text view.
#[derive(Default)]
pub struct TextState {
    /// The line at the top of the window.
    pub top_line: usize,
    /// A match that the view must scroll to.
    pub reveal: Option<Match>,
    /// The rows of the last wrap, with the load generation and the
    /// number of columns. A new document has a new generation.
    wrap_cache: Option<(u64, usize, Arc<Vec<RowRef>>)>,
}

impl TextState {
    /// The rows of `doc` at `cols` columns. The state keeps the rows of
    /// the last call. It uses them again only for the same load
    /// generation and the same width.
    fn wrapped_rows(&mut self, doc: &TextDoc, cols: usize, generation: u64) -> Arc<Vec<RowRef>> {
        if let Some((g, c, r)) = &self.wrap_cache
            && (*g, *c) == (generation, cols)
        {
            return Arc::clone(r);
        }
        let r = Arc::new(wrap_rows(doc, cols));
        self.wrap_cache = Some((generation, cols, Arc::clone(&r)));
        r
    }
}

/// Split the lines of a document in rows of `cols` characters.
pub fn wrap_rows(doc: &TextDoc, cols: usize) -> Vec<RowRef> {
    let cols = cols.max(1);
    let mut rows = Vec::with_capacity(doc.len());
    for i in 0..doc.len() {
        let line = doc.line(i);
        let mut start = 0;
        let mut count = 0;
        for (pos, _) in line.char_indices() {
            if count == cols {
                rows.push(RowRef {
                    line: i as u32,
                    start: start as u32,
                    end: pos as u32,
                });
                start = pos;
                count = 0;
            }
            count += 1;
        }
        rows.push(RowRef {
            line: i as u32,
            start: start as u32,
            end: line.len() as u32,
        });
    }
    rows
}

fn metrics(ui: &egui::Ui, font: &FontId) -> (f32, f32) {
    let ppp = ui.ctx().pixels_per_point();
    let (w, h) = ui
        .ctx()
        .fonts_mut(|f| (f.glyph_width(font, 'M'), f.row_height(font)));
    (w, (h * ppp).ceil() / ppp)
}

/// Show the content of a loaded file.
pub fn show(
    ui: &mut egui::Ui,
    ready: &Ready,
    view: &mut ViewState,
    sc: &mut Scroller,
    p: Palette,
    generation: u64,
) {
    let loaded = &ready.loaded;
    if view.hex && !loaded.bytes.is_empty() {
        return hex_view(ui, &loaded.bytes, sc, p, generation);
    }
    match &loaded.content {
        Content::Text(doc) => text_view(ui, doc, view, sc, p, generation),
        Content::Markdown(doc) if view.source => text_view(ui, doc, view, sc, p, generation),
        Content::Markdown(doc) => markdown_view(ui, &doc.text(), view, sc, p, generation),
        Content::Hex => hex_view(ui, &loaded.bytes, sc, p, generation),
        Content::Image(doc) => {
            if let Some(texture) = &ready.texture {
                image_view(ui, doc, texture, view, p);
            }
        }
        Content::Audio(doc) => {
            let cover = doc.cover.as_ref().zip(ready.texture.as_ref());
            media_view(ui, "audio", &doc.info, cover, view.turns, sc, p, generation);
        }
        Content::Video(doc) => {
            let thumb = doc.thumb.as_ref().zip(ready.texture.as_ref());
            media_view(ui, "video", &doc.info, thumb, view.turns, sc, p, generation);
        }
        Content::List { header, rows } => list_view(ui, header, rows, sc, p, generation),
    }
}

fn text_view(
    ui: &mut egui::Ui,
    doc: &TextDoc,
    view: &mut ViewState,
    sc: &mut Scroller,
    p: Palette,
    generation: u64,
) {
    let font = FontId::monospace(font_size());
    let (char_w, row_h) = metrics(ui, &font);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let digits = if view.line_numbers {
        doc.len().to_string().len().max(3)
    } else {
        0
    };
    let gutter = if view.line_numbers { digits + 2 } else { 0 };
    let avail_w = ui.available_width();
    let cols = (((avail_w - 16.0) / char_w).floor() as usize)
        .saturating_sub(gutter)
        .max(8);
    let wrap = view.wrap && !doc.large;
    let rows: Option<Arc<Vec<RowRef>>> =
        wrap.then(|| view.text.wrapped_rows(doc, cols, generation));
    let total = rows.as_ref().map_or(doc.len(), |r| r.len());

    if let Some(m) = view.text.reveal.take() {
        let row = match &rows {
            Some(r) => r
                .partition_point(|x| {
                    (x.line as usize) < m.line
                        || (x.line as usize == m.line && x.end as usize <= m.start)
                })
                .min(r.len().saturating_sub(1)),
            None => m.line,
        };
        let y = row as f32 * row_h - sc.view_h / 2.0 + row_h / 2.0;
        sc.cmd = Some(ScrollCmd::To(y));
    }

    let content_w = if wrap {
        avail_w
    } else {
        ((gutter + doc.max_cols.min(MAX_LINE_CHARS)) as f32 * char_w + 24.0).max(avail_w)
    };
    let needle = search::Needle::new(&view.query);
    let show_matches = view.current.is_some() && !needle.is_empty();
    let current = view.current;
    let rows_ref = rows.as_deref();
    sc.run(
        ui,
        ("text", generation, wrap),
        row_h,
        total,
        !wrap,
        |ui, range| {
            for i in range {
                let row = match rows_ref {
                    Some(r) => r[i],
                    None => {
                        let line = doc.source.line_clip(i, MAX_LINE_CHARS * 4);
                        let end = line
                            .char_indices()
                            .nth(MAX_LINE_CHARS)
                            .map_or(line.len(), |(pos, _)| pos);
                        RowRef {
                            line: i as u32,
                            start: 0,
                            end: end as u32,
                        }
                    }
                };
                let (rect, _) = ui.allocate_exact_size(Vec2::new(content_w, row_h), Sense::hover());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let line_no = row.line as usize;
                let line = row_line(doc, row, wrap);
                let matches = if show_matches {
                    row_matches(&line, row, &needle)
                } else {
                    Vec::new()
                };
                let cur = current
                    .filter(|m| m.line == line_no)
                    .map(|m| (m.start, m.end));
                let number = (row.start == 0 && view.line_numbers).then_some(line_no + 1);
                let job = build_job(doc, &line, row, number, digits, &font, p, &matches, cur);
                let galley = ui.painter().layout_job(job);
                ui.painter().galley(rect.min, galley, p.fg);
            }
        },
    );
    let top_row = (sc.y / row_h).floor().max(0.0) as usize;
    view.text.top_line = match rows_ref {
        Some(r) => r.get(top_row).map_or(0, |x| x.line as usize),
        None => top_row,
    };
}

/// The text of the line of `row`. The offsets of `row` are valid in it.
/// A wrapped row can start after the clip of a long line. Thus the
/// function returns the full line for a wrapped row.
fn row_line(doc: &TextDoc, row: RowRef, wrap: bool) -> Cow<'_, str> {
    if wrap {
        doc.line(row.line as usize)
    } else {
        doc.source.line_clip(row.line as usize, MAX_LINE_CHARS * 4)
    }
}

/// The matches of `needle` in `line` that can touch `row`. The function
/// examines only the row and a margin of the needle length on each side.
/// Thus the time does not increase with the length of the line.
fn row_matches(line: &str, row: RowRef, needle: &search::Needle) -> Vec<(usize, usize)> {
    let margin = needle.len() * 4;
    let mut a = (row.start as usize).saturating_sub(margin).min(line.len());
    while !line.is_char_boundary(a) {
        a -= 1;
    }
    let mut b = (row.end as usize).saturating_add(margin).min(line.len());
    while !line.is_char_boundary(b) {
        b += 1;
    }
    search::matches_in_line(&line[a..b], needle)
        .into_iter()
        .map(|(x, y)| (x + a, y + a))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn build_job(
    doc: &TextDoc,
    line: &str,
    row: RowRef,
    number: Option<usize>,
    digits: usize,
    font: &FontId,
    p: Palette,
    matches: &[(usize, usize)],
    current: Option<(usize, usize)>,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    if digits > 0 {
        let gutter = match number {
            Some(n) => format!("{n:>digits$}  "),
            None => " ".repeat(digits + 2),
        };
        job.append(&gutter, 0.0, TextFormat::simple(font.clone(), p.muted));
    }
    let (s, e) = (row.start as usize, (row.end as usize).min(line.len()));
    let spans = doc
        .spans
        .get(row.line as usize)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut cuts = vec![s, e];
    cuts.extend(spans.iter().map(|x| x.end as usize));
    for &(a, b) in matches {
        cuts.push(a);
        cuts.push(b);
    }
    cuts.retain(|&c| c >= s && c <= e);
    cuts.sort_unstable();
    cuts.dedup();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut color = spans
            .iter()
            .find(|x| x.end as usize > a)
            .map_or(p.fg, |x| Color32::from_rgb(x.rgb[0], x.rgb[1], x.rgb[2]));
        let mut background = Color32::TRANSPARENT;
        // The current match must also be a match in this text.
        if current.is_some_and(|(x, y)| a >= x && b <= y && matches.contains(&(x, y))) {
            background = p.accent;
            color = p.bg;
        } else if matches.iter().any(|&(x, y)| a >= x && b <= y) {
            background = p.accent.gamma_multiply(0.35);
        }
        let mut format = TextFormat::simple(font.clone(), color);
        format.background = background;
        let text = &line[a..b];
        if text.contains('\t') {
            job.append(&text.replace('\t', "    "), 0.0, format);
        } else {
            job.append(text, 0.0, format);
        }
    }
    job
}

fn markdown_view(
    ui: &mut egui::Ui,
    text: &str,
    view: &mut ViewState,
    sc: &mut Scroller,
    p: Palette,
    generation: u64,
) {
    let font = FontId::monospace(font_size());
    let (_, row_h) = metrics(ui, &font);
    let visuals = ui.visuals_mut();
    visuals.override_text_color = Some(p.fg);
    visuals.hyperlink_color = p.accent;
    visuals.code_bg_color = p.cursor;
    visuals.faint_bg_color = p.cursor;
    visuals.extreme_bg_color = p.cursor;
    visuals.widgets.noninteractive.bg_stroke.color = p.border;
    visuals.widgets.noninteractive.fg_stroke.color = p.fg;
    let markdown = &mut view.markdown;
    sc.run_free(ui, ("markdown", generation), row_h, |ui| {
        ui.add_space(row_h / 2.0);
        egui_commonmark::CommonMarkViewer::new().show(ui, markdown, text);
        ui.add_space(row_h / 2.0);
    });
}

fn hex_view(ui: &mut egui::Ui, bytes: &[u8], sc: &mut Scroller, p: Palette, generation: u64) {
    let font = FontId::monospace(font_size());
    let (_, row_h) = metrics(ui, &font);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let total = bytes.len().div_ceil(16);
    let width = ui.available_width();
    sc.run(ui, ("hex", generation), row_h, total, false, |ui, range| {
        for i in range {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());
            let from = i * 16;
            let chunk = &bytes[from..bytes.len().min(from + 16)];
            let row = load::hex_row(from, chunk);
            let mut job = LayoutJob::default();
            job.wrap.max_width = f32::INFINITY;
            job.append(&row[..8], 0.0, TextFormat::simple(font.clone(), p.muted));
            job.append(&row[8..], 0.0, TextFormat::simple(font.clone(), p.fg));
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(rect.min, galley, p.fg);
        }
    });
}

fn list_view(
    ui: &mut egui::Ui,
    header: &[String],
    rows: &[ListRow],
    sc: &mut Scroller,
    p: Palette,
    generation: u64,
) {
    for line in header {
        ui.label(line);
    }
    let font = FontId::monospace(font_size());
    let (_, row_h) = metrics(ui, &font);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let width = ui.available_width();
    sc.run(
        ui,
        ("list", generation),
        row_h,
        rows.len(),
        false,
        |ui, range| {
            for row in &rows[range] {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());
                let (text, color) = if row.is_dir {
                    (format!("{}/", row.text), p.dir)
                } else {
                    (row.text.clone(), p.fg)
                };
                let painter = ui.painter_at(rect);
                painter.text(rect.left_top(), Align2::LEFT_TOP, text, font.clone(), color);
                if let Some(size) = row.size {
                    painter.text(
                        rect.right_top() - Vec2::new(16.0, 0.0),
                        Align2::RIGHT_TOP,
                        load::format_size(size),
                        font.clone(),
                        p.muted,
                    );
                }
            }
        },
    );
}

/// Show a picture and a list of keys and values. Audio files and video
/// files use this view.
#[allow(clippy::too_many_arguments)]
fn media_view(
    ui: &mut egui::Ui,
    id: &'static str,
    info: &[(String, String)],
    cover: Option<(&ImageDoc, &egui::TextureHandle)>,
    turns: u8,
    sc: &mut Scroller,
    p: Palette,
    generation: u64,
) {
    const MARGIN: f32 = 12.0;
    let avail = ui.available_size();
    let layout = load::audio::layout(avail.x, avail.y, cover.is_some(), MARGIN);
    let (_, row_h) = metrics(ui, &FontId::monospace(font_size()));
    let draw_cover = |ui: &mut egui::Ui| {
        if let Some((doc, texture)) = cover {
            let natural = turned_size(Vec2::new(doc.width as f32, doc.height as f32), turns);
            let fit = (layout.cover_side / natural.x.max(1.0))
                .min(layout.cover_side / natural.y.max(1.0));
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(layout.cover_side), Sense::hover());
            let target = Rect::from_center_size(rect.center(), natural * fit);
            draw_turned(&ui.painter_at(rect), texture, target, turns, Color32::WHITE);
        }
    };
    let list = |ui: &mut egui::Ui| {
        egui::Grid::new((id, "grid"))
            .num_columns(2)
            .spacing([16.0, 4.0])
            .show(ui, |ui| {
                for (key, value) in info {
                    ui.label(RichText::new(key).color(p.muted));
                    ui.label(value);
                    ui.end_row();
                }
            });
    };
    sc.run_free(ui, (id, generation), row_h, |ui| {
        egui::Frame::new().inner_margin(MARGIN).show(ui, |ui| {
            if layout.stacked {
                ui.vertical(|ui| {
                    draw_cover(ui);
                    ui.add_space(MARGIN);
                    list(ui);
                });
            } else {
                ui.horizontal_top(|ui| {
                    draw_cover(ui);
                    ui.add_space(MARGIN);
                    list(ui);
                });
            }
        });
    });
}

fn image_view(
    ui: &mut egui::Ui,
    doc: &ImageDoc,
    texture: &egui::TextureHandle,
    view: &mut ViewState,
    p: Palette,
) {
    let avail = ui.available_size();
    let (rect, response) = ui.allocate_exact_size(avail, Sense::drag());
    if response.dragged() {
        view.pan += response.drag_delta();
    }
    let ppp = ui.ctx().pixels_per_point();
    let natural = turned_size(Vec2::new(doc.width as f32, doc.height as f32), view.turns) / ppp;
    let fit = (avail.x / natural.x.max(1.0))
        .min(avail.y / natural.y.max(1.0))
        .min(1.0);
    let size = natural * fit * view.zoom;
    let target = Rect::from_center_size(rect.center() + view.pan, size);
    draw_turned(
        &ui.painter_at(rect),
        texture,
        target,
        view.turns,
        if doc.mask { p.fg } else { Color32::WHITE },
    );
}

/// Turn the rotation by a quarter turn. The number of quarter turns
/// goes clockwise and has a value from 0 to 3.
pub fn turn(turns: u8, clockwise: bool) -> u8 {
    if clockwise {
        (turns + 1) % 4
    } else {
        (turns + 3) % 4
    }
}

/// The size of a picture after `turns` quarter turns.
fn turned_size(size: Vec2, turns: u8) -> Vec2 {
    if turns % 2 == 1 {
        Vec2::new(size.y, size.x)
    } else {
        size
    }
}

/// The texture coordinates of the corners after `turns` clockwise
/// quarter turns. The order of the corners is top left, top right,
/// bottom right and bottom left.
fn corner_uvs(turns: u8) -> [egui::Pos2; 4] {
    let base = [
        egui::pos2(0.0, 0.0),
        egui::pos2(1.0, 0.0),
        egui::pos2(1.0, 1.0),
        egui::pos2(0.0, 1.0),
    ];
    let k = (turns % 4) as usize;
    std::array::from_fn(|i| base[(i + 4 - k) % 4])
}

/// Draw a texture in `target` and turn it. The turn changes only the
/// drawing, not the texture or the file.
fn draw_turned(
    painter: &egui::Painter,
    texture: &egui::TextureHandle,
    target: Rect,
    turns: u8,
    tint: Color32,
) {
    let corners = [
        target.left_top(),
        target.right_top(),
        target.right_bottom(),
        target.left_bottom(),
    ];
    let uvs = corner_uvs(turns);
    let mut mesh = egui::Mesh::with_texture(texture.id());
    for (pos, uv) in corners.into_iter().zip(uvs) {
        mesh.vertices.push(egui::epaint::Vertex {
            pos,
            uv,
            color: tint,
        });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

/// Show the EXIF fields of an image under the image.
pub fn exif_panel(ui: &mut egui::Ui, doc: &ImageDoc, p: Palette) {
    egui::Panel::bottom("exif")
        .frame(egui::Frame::new().fill(p.cursor).inner_margin(6.0))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("exif-scroll")
                .max_height(140.0)
                .show(ui, |ui| {
                    egui::Grid::new("exif-grid").num_columns(2).show(ui, |ui| {
                        for (key, value) in &doc.exif {
                            ui.label(RichText::new(key).color(p.muted));
                            ui.label(value);
                            ui.end_row();
                        }
                    });
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_splits_long_lines() {
        let doc = TextDoc::new("abcdefg\n\nxy\n".to_string());
        let rows = wrap_rows(&doc, 3);
        let got: Vec<_> = rows.iter().map(|r| (r.line, r.start, r.end)).collect();
        assert_eq!(got, [(0, 0, 3), (0, 3, 6), (0, 6, 7), (1, 0, 0), (2, 0, 2)]);
    }

    #[test]
    fn wrap_rows_follow_a_new_document_at_the_same_width() {
        // F8 loads "éa" again as Windows-1252. The width stays the same.
        let utf8 = TextDoc::new("éa".to_string());
        let (cp1252, _) =
            crate::load::text::decode_text_with("éa".as_bytes(), Some(encoding_rs::WINDOWS_1252));
        assert_eq!(cp1252, "Ã©a");
        let cp1252 = TextDoc::new(cp1252);
        let mut state = TextState::default();
        let first = state.wrapped_rows(&utf8, 1, 1);
        assert_eq!(*first, wrap_rows(&utf8, 1));
        let rows = state.wrapped_rows(&cp1252, 1, 2);
        let got: Vec<_> = rows.iter().map(|r| (r.line, r.start, r.end)).collect();
        assert_eq!(got, [(0, 0, 2), (0, 2, 4), (0, 4, 5)]);
        let line = cp1252.line(0);
        let texts: Vec<_> = rows
            .iter()
            .map(|r| &line[r.start as usize..r.end as usize])
            .collect();
        assert_eq!(texts, ["Ã", "©", "a"]);
        // The same document at the same width uses the cache.
        assert!(Arc::ptr_eq(&rows, &state.wrapped_rows(&cp1252, 1, 2)));
    }

    #[test]
    fn wrapped_row_after_the_clip_shows_the_match() {
        let text = format!("{}MARKER", "a".repeat(25_000));
        let doc = TextDoc::new(text.clone());
        let rows = wrap_rows(&doc, 80);
        let last = rows[rows.len() - 1];
        assert!(last.start as usize > MAX_LINE_CHARS * 4);
        let needle = search::Needle::new("MARKER");
        let line = row_line(&doc, last, true);
        let matches = row_matches(&line, last, &needle);
        assert_eq!(matches, [(25_000, 25_006)]);
        let p = Palette::default();
        let font = FontId::monospace(12.0);
        let job = build_job(
            &doc,
            &line,
            last,
            None,
            0,
            &font,
            p,
            &matches,
            Some(matches[0]),
        );
        let expect = &text[last.start as usize..last.end as usize];
        assert_eq!(job.text, expect);
        assert!(job.text.ends_with("MARKER"));
        let marked: String = job
            .sections
            .iter()
            .filter(|s| s.format.background == p.accent)
            .map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0])
            .collect();
        assert_eq!(marked, "MARKER");
    }

    #[test]
    fn stale_current_match_gets_no_highlight() {
        // F8 changed "éééé12345678ABCDEFGH" to Windows-1252. The old
        // match [16, 24) now covers "12345678". The real match moved.
        let (text, _) = crate::load::text::decode_text_with(
            "éééé12345678ABCDEFGH".as_bytes(),
            Some(encoding_rs::WINDOWS_1252),
        );
        let doc = TextDoc::new(text.clone());
        let doc_rows = wrap_rows(&doc, 8);
        let line = row_line(&doc, doc_rows[0], true);
        let needle = search::Needle::new("ABCDEFGH");
        let p = Palette::default();
        let font = FontId::monospace(12.0);
        let mut marked = Vec::new();
        for &row in &doc_rows {
            let matches = row_matches(&line, row, &needle);
            let job = build_job(
                &doc,
                &line,
                row,
                None,
                0,
                &font,
                p,
                &matches,
                Some((16, 24)),
            );
            let current = job
                .sections
                .iter()
                .filter(|s| s.format.background == p.accent)
                .map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string());
            marked.extend(current);
        }
        assert_eq!(&line[16..24], "12345678");
        assert!(marked.is_empty(), "{marked:?}");
    }

    #[test]
    fn wrap_keeps_char_boundaries() {
        let doc = TextDoc::new("ééééé".to_string());
        let rows = wrap_rows(&doc, 2);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].start, 4);
    }
}

#[cfg(test)]
mod turn_tests {
    use super::*;
    use crate::load::images::apply_orientation;

    #[test]
    fn quarter_turns_compose() {
        assert_eq!(turn(0, true), 1);
        assert_eq!(turn(3, true), 0);
        assert_eq!(turn(0, false), 3);
        assert_eq!(turn(1, false), 0);
        let mut t = 0;
        for _ in 0..4 {
            t = turn(t, true);
        }
        assert_eq!(t, 0);
        assert_eq!(turn(turn(2, true), false), 2);
    }

    #[test]
    fn turned_size_swaps_for_odd_turns() {
        let s = Vec2::new(4.0, 2.0);
        assert_eq!(turned_size(s, 0), s);
        assert_eq!(turned_size(s, 1), Vec2::new(2.0, 4.0));
        assert_eq!(turned_size(s, 2), s);
        assert_eq!(turned_size(s, 3), Vec2::new(2.0, 4.0));
    }

    #[test]
    fn clockwise_turn_moves_the_corners() {
        let [a, b, c, d] = corner_uvs(0);
        assert_eq!(corner_uvs(1), [d, a, b, c]);
        assert_eq!(corner_uvs(2), [c, d, a, b]);
        assert_eq!(corner_uvs(3), [b, c, d, a]);
        assert_eq!(corner_uvs(4), corner_uvs(0));
    }

    #[test]
    fn user_turn_adds_to_the_exif_orientation() {
        // Orientation 6 turns the picture 90 degrees clockwise at load.
        // A user turn of 3 clockwise turns then gives the original.
        let mut img = image::RgbaImage::new(2, 1);
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        img.put_pixel(1, 0, image::Rgba([0, 0, 255, 255]));
        let img = image::DynamicImage::ImageRgba8(img);
        let oriented = apply_orientation(img.clone(), 6);
        assert_eq!((oriented.width(), oriented.height()), (1, 2));
        let size = turned_size(Vec2::new(1.0, 2.0), 1);
        assert_eq!(size, Vec2::new(2.0, 1.0));
        let back = oriented.rotate270();
        assert_eq!(back.to_rgba8(), img.to_rgba8());
        assert_eq!(turn(turn(turn(0, true), true), true), 3);
    }
}
