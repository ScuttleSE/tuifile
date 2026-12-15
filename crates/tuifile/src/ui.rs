//! Drawing. These functions only read the state.

use std::time::{Duration, SystemTime};

use crate::menu::{
    AssocMenu, ConnectMenu, DIR_MENU_WIDTH, DirMenu, DirMenuKind, MenuLayout, OpenMenu, ThemeMenu,
};
use chrono::{DateTime, Local};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use tuifile_core::columns::{self, DateAge, SizeClass};
use tuifile_core::config::{
    Column, Connection, DateFormat, PanelConfig, PanelStyle, PermissionsFormat, SizeFormat,
};
use tuifile_core::display::safe_name;
use tuifile_core::filegroup::{FileGroups, GroupColor, NameClass, name_class};
use tuifile_core::git::GitStatus;
use tuifile_core::icon;
use tuifile_core::owner;
use tuifile_core::theme::ColumnColor;
use tuifile_core::theme::Theme as CoreTheme;
use tuifile_core::{Entry, EntryKind, SortKey, SortOrder};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    app::{App, Severity},
    dialog::{Dialog, PROGRESS_BUTTONS, Purpose, Tone},
    help::{Help, HelpRow},
    joblist::JobList,
    lsd,
    menubar::MENUS,
    multi_rename::{self as mr, MultiRename},
    ops::{JobInfo, JobState},
    panel::{Panel, Row},
    preview::{Body, Preview},
    syncview::{self, SyncPreview},
    theme::Theme,
    viewer::{Content, HEX_WIDTH, ViewMode, Viewer, wrap_cells},
};

/// The number of lines outside the panels: the menu bar, the status
/// bar, the command line and the function key bar.
const RESERVED_LINES: u16 = 4;
/// The lines of the border of a panel.
const BORDER_LINES: u16 = 2;
/// The column header line at the top of a panel.
const HEADER_LINES: u16 = 1;
const EXT_WIDTH: usize = 5;
const SIZE_WIDTH: usize = 6;
const DATE_WIDTH: usize = 16;

/// The smallest terminal width that the layout supports.
pub const MIN_WIDTH: u16 = 40;
/// The smallest terminal height that the layout supports.
pub const MIN_HEIGHT: u16 = 8;
const TOO_SMALL: &str = "Terminal too small";

/// Show only a message. Center it when it fits, else use the top left.
fn draw_too_small(frame: &mut Frame, area: Rect, t: &Theme) {
    let len = TOO_SMALL.width() as u16;
    let rect = if area.width >= len && area.height > 0 {
        Rect::new(
            area.x + (area.width - len) / 2,
            area.y + area.height / 2,
            len,
            1,
        )
    } else {
        Rect::new(area.x, area.y, area.width, area.height.min(1))
    };
    frame.render_widget(
        Paragraph::new(TOO_SMALL).style(base_style(t).fg(t.warn)),
        rect,
    );
}

/// The number of rows that a panel can show in a terminal of `height` lines.
pub fn list_rows(height: u16) -> usize {
    usize::from(height.saturating_sub(RESERVED_LINES + BORDER_LINES + HEADER_LINES)).max(1)
}

/// The areas of the screen. The drawing code and the mouse code use them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Areas {
    /// The menu bar.
    pub menu: Rect,
    /// The two panels, with their borders. The left panel is first.
    pub panels: [Rect; 2],
    /// The column headers of the two panels.
    pub headers: [Rect; 2],
    /// The entry rows of the two panels.
    pub lists: [Rect; 2],
    /// The status bar.
    pub status: Rect,
    /// The command line.
    pub command: Rect,
    /// The function key bar.
    pub keys: Rect,
}

impl Areas {
    /// Calculate the areas for a screen. A screen that is too small gives `None`.
    pub fn new(area: Rect) -> Option<Self> {
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            return None;
        }
        let [menu, panels, status, command, keys] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                .areas(panels);
        let split = |r: Rect| {
            let inner = Block::default().borders(Borders::ALL).inner(r);
            let [h, l] = Layout::vertical([Constraint::Length(HEADER_LINES), Constraint::Min(0)])
                .areas(inner);
            (h, l)
        };
        let (lh, ll) = split(left);
        let (rh, rl) = split(right);
        Some(Self {
            menu,
            panels: [left, right],
            headers: [lh, rh],
            lists: [ll, rl],
            status,
            command,
            keys,
        })
    }
}

/// Draw the whole screen. Then replace each unsafe character in the buffer.
pub fn draw(frame: &mut Frame, app: &App) {
    draw_screen(frame, app);
    sanitize_buffer(frame.buffer_mut());
}

/// Replace each control character and each bidi character in the cells of `buf`.
fn sanitize_buffer(buf: &mut ratatui::buffer::Buffer) {
    for cell in &mut buf.content {
        let symbol = cell.symbol();
        if symbol.is_ascii() && !symbol.bytes().any(|b| b < 0x20 || b == 0x7f) {
            continue;
        }
        let safe = safe_name(symbol).into_owned();
        if safe != cell.symbol() {
            cell.set_symbol(&safe);
        }
    }
}

fn draw_screen(frame: &mut Frame, app: &App) {
    let t = &app.theme;
    let area = frame.area();
    if let Some(bg) = t.bg {
        frame.render_widget(Block::default().style(Style::default().bg(bg)), area);
    }
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        draw_too_small(frame, area, t);
        return;
    }
    if let Some(v) = &app.viewer {
        draw_viewer(frame, area, v, app.status_message.as_ref(), t);
        if let Some(d) = app.dialogs.last() {
            draw_dialog(frame, area, d, t);
        }
        return;
    }
    let Some(areas) = Areas::new(area) else {
        return;
    };
    let view = app.panel_view();
    for (id, rect) in areas.panels.into_iter().enumerate() {
        if app.preview.on && id != app.active {
            draw_preview(frame, rect, &app.preview, &view, t);
        } else {
            let hover = app
                .hover
                .filter(|h| h.panel == id)
                .map(|h| (h.row, h.since.elapsed()));
            draw_panel(
                frame,
                rect,
                &app.panels[id],
                id == app.active,
                &view,
                hover,
                app.inline_rename
                    .as_ref()
                    .filter(|r| r.panel == id)
                    .and_then(|r| r.dialog.input.as_ref()),
                t,
            );
        }
    }
    draw_status(frame, areas.status, app);
    draw_command_line(frame, areas.command, app);
    draw_key_bar(frame, areas.keys, &FUNCTION_KEYS, t);
    draw_menu_bar(frame, areas.menu, app);
    if let Some(m) = &app.multi_rename {
        draw_multi_rename(frame, area, m, t);
    }
    if let Some(v) = &app.syncview {
        draw_sync_view(frame, area, v, t);
    }
    draw_menu_bar_drop(frame, app);
    if let Some(m) = &app.theme_menu {
        draw_theme_menu(frame, area, m, &app.themes, t);
    }
    if let Some(m) = &app.dir_menu {
        draw_dir_menu(frame, area, m, t);
    }
    if let Some(m) = &app.connect_menu {
        draw_connect_menu(frame, area, m, &app.connections, t);
    }
    if let Some(m) = &app.open_menu {
        draw_open_menu(frame, area, m, t);
    }
    if let Some(m) = &app.assoc_menu {
        draw_assoc_menu(frame, area, m, &app.open_pairs, t);
    }
    if let Some(h) = &app.help {
        draw_help(frame, area, h, t);
    }
    if let Some(l) = &app.job_list {
        draw_job_list(frame, area, l, app.jobs.jobs(), t);
    }
    if let Some(d) = app.dialogs.last() {
        draw_dialog(frame, area, d, t);
    } else if app.progress_visible()
        && let Some(r) = app.jobs.running()
    {
        let others = app.jobs.jobs().len().saturating_sub(1);
        let d = progress_dialog(r, others, app.progress_selected);
        draw_dialog(frame, area, &d, t);
    }
}

/// The rows of the list of the sync preview: the area below the header
/// and above the two footer lines.
fn sync_rows_rect(screen: Rect) -> Rect {
    Rect {
        x: screen.x + 1,
        y: screen.y + 2,
        width: screen.width.saturating_sub(2),
        height: screen.height.saturating_sub(5),
    }
}

/// The number of rows that the sync preview shows.
pub fn sync_rows(screen: Rect) -> usize {
    usize::from(sync_rows_rect(screen).height).max(1)
}

/// The place in the list of the sync preview at a cell, if any. The
/// place counts from the first row that shows.
pub fn sync_row_at(screen: Rect, col: u16, row: u16) -> Option<usize> {
    let a = sync_rows_rect(screen);
    (col >= a.x && col < a.x + a.width && row >= a.y && row < a.y + a.height)
        .then(|| usize::from(row - a.y))
}

fn sync_action_color(a: syncview::SyncSymbol, t: &Theme) -> ratatui::style::Color {
    use syncview::SyncSymbol as S;
    match a {
        S::Right => t.accent,
        S::Left => t.accent2,
        S::Delete => t.crit,
        S::Conflict => t.warn,
        S::Equal => t.dim,
        S::None => t.muted,
    }
}

/// Draw the sync preview in place of the two panels.
fn draw_sync_view(frame: &mut Frame, screen: Rect, v: &SyncPreview, t: &Theme) {
    if screen.width < 20 || screen.height < 8 {
        return;
    }
    let base = base_style(t);
    let title = format!(
        " Synchronize: {}  ⇄  {} ",
        path_label(&v.left.path),
        path_label(&v.right.path)
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .title(Span::styled(
            fit_left(&title, usize::from(screen.width.saturating_sub(4))),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(base);
    frame.render_widget(Clear, screen);
    frame.render_widget(block, screen);
    let width = usize::from(screen.width.saturating_sub(2));
    let names = width.saturating_sub(SYNC_FIXED_WIDTH) / 2;
    let line_of = |left: [&str; 3], act: &str, right: [&str; 3]| {
        format!(
            "{} {} {} {} {} {} {}",
            fit(left[0], names),
            fit_right(left[1], 8),
            fit(left[2], 16),
            fit(act, 3),
            fit(right[2], 16),
            fit_right(right[1], 8),
            fit(right[0], names),
        )
    };
    let header = line_of(["Left", "Size", "Date"], "", ["Right", "Size", "Date"]);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            fit(&format!(" {header}"), width),
            Style::default().fg(t.muted),
        ))),
        Rect {
            x: screen.x + 1,
            y: screen.y + 1,
            width: screen.width.saturating_sub(2),
            height: 1,
        },
    );
    let list = sync_rows_rect(screen);
    let mut lines = Vec::new();
    for (place, &i) in v
        .visible()
        .iter()
        .enumerate()
        .skip(v.top())
        .take(usize::from(list.height))
    {
        let row = &v.plan.rows[i];
        let side = |e: &Option<Entry>| match e {
            Some(e) => {
                let size = match e.kind() {
                    EntryKind::Dir => "<DIR>".to_string(),
                    _ => human_size(e.size()),
                };
                (
                    safe_name(&row.path.to_string_lossy()).to_string(),
                    size,
                    syncview::time_text(e.mtime()),
                )
            }
            None => (String::new(), String::new(), String::new()),
        };
        let (ln, ls, lt) = side(&row.left);
        let (rn, rs, rt) = side(&row.right);
        let text = line_of([&ln, &ls, &lt], syncview::symbol(row), [&rn, &rs, &rt]);
        let mark = if v.is_marked(i) { '*' } else { ' ' };
        let cursor = place == v.cursor();
        let mut style = if v.is_marked(i) {
            base.fg(t.marked)
        } else if row.state == tuifile_core::sync::SyncState::Equal {
            base.fg(t.dim)
        } else {
            base
        };
        if cursor {
            style = Style::default().fg(t.fg).bg(t.cursor);
        }
        // The text has the action in the middle. Draw it in its own color.
        let before = names + 1 + 8 + 1 + 16 + 1;
        let (head, rest) = split_columns(&text, before);
        let (act, tail) = split_columns(&rest, 3);
        let mut act_style = Style::default().fg(sync_action_color(syncview::symbol_kind(row), t));
        if cursor {
            act_style = act_style.bg(t.cursor).add_modifier(Modifier::BOLD);
        }
        lines.push(Line::from(vec![
            Span::styled(mark.to_string(), style),
            Span::styled(head, style),
            Span::styled(act, act_style),
            Span::styled(tail, style),
        ]));
    }
    frame.render_widget(Paragraph::new(lines).style(base), list);
    let counts = v.counts();
    let flag = |i: usize, name: &str| {
        format!("{} {name}[{}]", i + 1, if v.filters[i] { 'x' } else { ' ' })
    };
    let status = if v.running {
        "The sync job runs.".to_string()
    } else {
        format!(
            "{} copies, {} deletes, {}  Rows {} of {}  Marked {}",
            counts.copies,
            counts.deletes,
            status_size(counts.bytes),
            v.visible().len(),
            v.plan.rows.len(),
            v.mark_count()
        )
    };
    let filters = format!(
        "{} {} {} {} {}",
        flag(0, "Equal"),
        flag(1, "→"),
        flag(2, "←"),
        flag(3, "Delete"),
        flag(4, "Other")
    );
    let footer = Rect {
        x: screen.x + 1,
        y: list.y + list.height,
        width: screen.width.saturating_sub(2),
        height: 2,
    };
    let hint = "→ Copy right  ← Copy left  Space None  Del Delete  Ins Mark  F5 Run  Esc Close";
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled(format!(" {status}  "), base),
                Span::styled(filters, Style::default().fg(t.muted)),
            ]),
            Line::from(Span::styled(
                format!(" {}", fit(hint, width.saturating_sub(1))),
                Style::default().fg(t.muted),
            )),
        ])
        .style(base),
        footer,
    );
}

/// The width of the columns of a row of the sync preview, without the
/// two names: the sizes, the times, the action and the spaces.
const SYNC_FIXED_WIDTH: usize = 8 + 16 + 3 + 16 + 8 + 6 + 1;

/// Split a string after `columns` display columns.
fn split_columns(s: &str, columns: usize) -> (String, String) {
    let mut used = 0;
    let mut cut = s.len();
    for (i, c) in s.char_indices() {
        let w = c.width().unwrap_or(0);
        if used + w > columns {
            cut = i;
            break;
        }
        used += w;
    }
    (s[..cut].to_string(), s[cut..].to_string())
}

/// The area of the job list. Its height follows the number of jobs.
fn job_list_area(screen: Rect, jobs: usize) -> Rect {
    let width = screen.width.saturating_sub(4).min(100);
    // The border, the header, the hint and one row for each job.
    let want = u16::try_from(jobs.max(1))
        .unwrap_or(u16::MAX)
        .saturating_add(4);
    let height = want.min(screen.height.saturating_sub(2));
    Rect {
        x: screen.x + (screen.width - width) / 2,
        y: screen.y + (screen.height - height) / 2,
        width,
        height,
    }
}

/// The index of the job at a cell of the job list, if any.
pub fn job_list_row(screen: Rect, jobs: usize, col: u16, row: u16) -> Option<usize> {
    let area = job_list_area(screen, jobs);
    let first = area.y + 2;
    let rows = area.height.saturating_sub(4);
    let inside = col > area.x && col + 1 < area.x + area.width;
    (inside && row >= first && row < first + rows)
        .then(|| usize::from(row - first))
        .filter(|&i| i < jobs)
}

/// The text of one row of the job list.
pub fn job_row_text(j: &JobInfo) -> (String, String) {
    let p = &j.progress;
    let name = p
        .current
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut left = format!(
        "{:>3}  {:<8} {:<16} {:<14}",
        j.id,
        j.placement.label(),
        j.state().label(),
        j.job.spec.title()
    );
    if j.is_started() {
        left.push_str(&format!(" {:>3}%", j.percent()));
        if p.bytes_total > 0 {
            left.push_str(&format!(
                "  {} of {}",
                human_size(p.bytes_done),
                human_size(p.bytes_total)
            ));
        }
    } else {
        left.push_str("     ");
    }
    (left, name)
}

/// Draw the job list: a header, one row for each job and a hint.
fn draw_job_list(frame: &mut Frame, screen: Rect, list: &JobList, jobs: &[JobInfo], t: &Theme) {
    let area = job_list_area(screen, jobs.len());
    let base = base_style(t);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .title(Span::styled(
            " Jobs ",
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(base);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let width = usize::from(area.width.saturating_sub(2));
    let rows = usize::from(area.height.saturating_sub(4)).max(1);
    let mut lines = vec![Line::from(Span::styled(
        fit(
            "  No.  Place    State            Job            Done  File",
            width,
        ),
        Style::default().fg(t.muted),
    ))];
    let selected = list.index(jobs);
    let top = selected.map_or(0, |i| i.saturating_sub(rows - 1));
    if jobs.is_empty() {
        lines.push(Line::from(Span::styled(
            fit("  No jobs.", width),
            Style::default().fg(t.muted),
        )));
    }
    for (i, j) in jobs.iter().enumerate().skip(top).take(rows) {
        let (left, name) = job_row_text(j);
        let left_width = left.width() + 2;
        let style = if Some(i) == selected {
            Style::default().fg(t.fg).bg(t.cursor)
        } else {
            match j.state() {
                JobState::Asks | JobState::Stopping => base.fg(t.warn),
                JobState::Paused | JobState::Waiting | JobState::Blocked => base.fg(t.muted),
                JobState::Running => base,
            }
        };
        lines.push(Line::from(Span::styled(
            fit(
                &format!(" {left} {}", fit(&name, width.saturating_sub(left_width))),
                width,
            ),
            style,
        )));
    }
    while lines.len() <= rows {
        lines.push(Line::default());
    }
    lines.push(Line::from(Span::styled(
        fit(
            " Space Pause/continue   Del Stop   Ctrl+↑↓ Order   Q Queue   Esc Close",
            width,
        ),
        Style::default().fg(t.muted),
    )));
    let inner = Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    };
    frame.render_widget(Paragraph::new(lines).style(base), inner);
}

/// The area of the help screen: the screen without a margin.
fn help_area(screen: Rect) -> Rect {
    let width = screen.width.saturating_sub(4).min(100);
    let height = screen.height.saturating_sub(2);
    Rect {
        x: screen.x + (screen.width - width) / 2,
        y: screen.y + (screen.height - height) / 2,
        width,
        height,
    }
}

/// The number of key rows that the help screen shows. The border, the
/// filter line and the hint line use the other rows.
pub fn help_rows(screen: Rect) -> usize {
    usize::from(help_area(screen).height.saturating_sub(4)).max(1)
}

/// Draw the help screen: the filter line, the list of keys and a hint.
fn draw_help(frame: &mut Frame, screen: Rect, help: &Help, t: &Theme) {
    let area = help_area(screen);
    let base = base_style(t);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .title(Span::styled(
            " Keys ",
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(base);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let width = usize::from(area.width.saturating_sub(2));
    let rows = help_rows(screen);
    let visible = help.visible();
    let key_width = visible
        .iter()
        .filter_map(|r| match r {
            HelpRow::Key { keys, .. } => Some(keys.width()),
            HelpRow::Header(_) => None,
        })
        .max()
        .unwrap_or(0)
        .min(width / 2);
    let mut lines = vec![Line::from(vec![
        Span::styled(" Filter: ", Style::default().fg(t.muted)),
        Span::styled(
            fit(&format!("{}▏", help.filter()), width.saturating_sub(9)),
            base,
        ),
    ])];
    for row in visible.iter().skip(help.top()).take(rows) {
        lines.push(match row {
            HelpRow::Header(name) => Line::from(Span::styled(
                fit(&format!(" {name}"), width),
                Style::default().fg(t.accent2).add_modifier(Modifier::BOLD),
            )),
            HelpRow::Key { keys, text } => Line::from(vec![
                Span::styled(
                    fit(&format!("  {keys}"), key_width + 4),
                    Style::default().fg(t.accent),
                ),
                Span::styled(fit(text, width.saturating_sub(key_width + 4)), base),
            ]),
        });
    }
    while lines.len() <= rows {
        lines.push(Line::default());
    }
    let shown = visible.len().min(help.top() + rows);
    lines.push(Line::from(Span::styled(
        fit(
            &format!(
                " ↑↓ Scroll   Type Filter   Esc Close   {shown}/{}",
                visible.len()
            ),
            width,
        ),
        Style::default().fg(t.muted),
    )));
    let inner = Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    };
    frame.render_widget(Paragraph::new(lines).style(base), inner);
}

/// Draw the menu bar: the titles of the menus. The first letter of a
/// title has the accent color. The open menu has the cursor background.
fn draw_menu_bar(frame: &mut Frame, rect: Rect, app: &App) {
    let t = &app.theme;
    let base = base_style(t);
    let mut spans = Vec::new();
    for (i, m) in MENUS.iter().enumerate() {
        let open = app.menu_bar.is_some_and(|b| b.menu == i);
        let style = if open { base.bg(t.cursor) } else { base };
        let (first, rest) = m
            .title
            .split_at(m.title.chars().next().map_or(0, char::len_utf8));
        spans.push(Span::styled(" ", style));
        spans.push(Span::styled(
            first.to_string(),
            style.fg(t.accent).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(format!("{rest} "), style));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(base), rect);
}

/// Draw the open menu of the menu bar. Each item shows the key of its action.
fn draw_menu_bar_drop(frame: &mut Frame, app: &App) {
    let (Some(bar), Some(layout)) = (&app.menu_bar, app.menu_bar_layout()) else {
        return;
    };
    let t = &app.theme;
    let base = base_style(t);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .style(base);
    frame.render_widget(Clear, layout.area);
    frame.render_widget(block, layout.area);
    let width = usize::from(layout.list.width);
    let lines: Vec<Line> = bar
        .current()
        .items
        .iter()
        .enumerate()
        .skip(layout.offset)
        .take(usize::from(layout.list.height))
        .map(|(i, item)| {
            let key = app.key_label(item.action);
            let selected = i == bar.item;
            let row = if selected {
                base.bg(t.cursor).add_modifier(Modifier::BOLD)
            } else {
                base
            };
            let key_style = if selected {
                row.fg(t.muted).remove_modifier(Modifier::BOLD)
            } else {
                base.fg(t.muted)
            };
            let room = width.saturating_sub(2);
            let label = truncate(item.label, room.saturating_sub(key.width()));
            let pad = room.saturating_sub(label.width() + key.width());
            Line::from(vec![
                Span::styled(" ", row),
                Span::styled(label, row),
                Span::styled(" ".repeat(pad), row),
                Span::styled(key, key_style),
                Span::styled(" ", row),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).style(base), layout.list);
}

/// The width of the label column of the multi-rename dialog.
const RENAME_LABEL_WIDTH: u16 = 14;
/// The column where the Case choice starts, relative to the inner area.
const RENAME_CASE_COLUMN: u16 = 23;
/// The columns where the step field and the digits field start.
const RENAME_STEP_COLUMN: u16 = 26;
const RENAME_DIGITS_COLUMN: u16 = 40;
/// The width of the fields of the counter.
const RENAME_COUNTER_WIDTH: usize = 6;
const RENAME_DIGITS_WIDTH: usize = 4;
/// The width of the buttons line: two buttons and the gap.
const RENAME_BUTTONS_WIDTH: u16 = 22;

/// The areas of the multi-rename dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenameAreas {
    /// The window with its border. It covers both panels.
    pub window: Rect,
    /// The inner area of the window.
    pub inner: Rect,
    /// The rows of the fields: pattern, search, replace, switches, counter.
    pub fields: [Rect; 5],
    /// The line with the error or the summary.
    pub message: Rect,
    /// The line with the buttons.
    pub buttons: Rect,
    /// The header of the list.
    pub header: Rect,
    /// The rows of the list.
    pub list: Rect,
}

impl RenameAreas {
    /// Calculate the areas for a screen. A screen that is too small gives `None`.
    pub fn new(screen: Rect) -> Option<Self> {
        let areas = Areas::new(screen)?;
        let window = areas.panels[0].union(areas.panels[1]);
        let inner = Block::default().borders(Borders::ALL).inner(window);
        let [f0, f1, f2, f3, f4, message, buttons, header, list] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(inner);
        Some(Self {
            window,
            inner,
            fields: [f0, f1, f2, f3, f4],
            message,
            buttons,
            header,
            list,
        })
    }

    /// The text area of a wide text field of the multi-rename dialog:
    /// the name pattern, search or replace. The area starts at the first
    /// cell of the text.
    pub fn text_area(&self, focus: usize) -> Option<Rect> {
        let row = match focus {
            mr::FOCUS_PATTERN => 0,
            mr::FOCUS_SEARCH => 1,
            mr::FOCUS_REPLACE => 2,
            _ => return None,
        };
        let f = self.fields[row];
        let x = f.x + RENAME_LABEL_WIDTH + 1;
        let width = self.inner.width.saturating_sub(RENAME_LABEL_WIDTH + 2);
        Some(Rect::new(x, f.y, width, 1))
    }

    /// The focus index of the field or the button at a cell.
    pub fn focus_at(&self, col: u16, row: u16) -> Option<usize> {
        let x = col.checked_sub(self.inner.x)?;
        let pos = ratatui::layout::Position::new(col, row);
        if self.buttons.contains(pos) {
            let start = self.inner.width.saturating_sub(RENAME_BUTTONS_WIDTH) / 2;
            return match x.checked_sub(start)? {
                0..10 => Some(mr::FOCUS_RENAME),
                12..22 => Some(mr::FOCUS_CANCEL),
                _ => None,
            };
        }
        let i = self.fields.iter().position(|r| r.contains(pos))?;
        Some(match i {
            0 => mr::FOCUS_PATTERN,
            1 => mr::FOCUS_SEARCH,
            2 => mr::FOCUS_REPLACE,
            3 if x < RENAME_CASE_COLUMN => mr::FOCUS_REGEX,
            3 => mr::FOCUS_CASE,
            _ if x < RENAME_STEP_COLUMN => mr::FOCUS_START,
            _ if x < RENAME_DIGITS_COLUMN => mr::FOCUS_STEP,
            _ => mr::FOCUS_DIGITS,
        })
    }
}

/// The number of rows of the list of the multi-rename dialog.
pub fn rename_list_rows(screen: Rect) -> usize {
    RenameAreas::new(screen).map_or(1, |a| usize::from(a.list.height).max(1))
}

/// A line with a label and a text input.
fn rename_field<'a>(
    label: &str,
    input: &crate::dialog::TextInput,
    width: usize,
    focused: bool,
    t: &Theme,
) -> Vec<Span<'a>> {
    let mut spans = vec![Span::styled(
        fit(&format!(" {label}"), usize::from(RENAME_LABEL_WIDTH)),
        Style::default().fg(t.muted),
    )];
    spans.extend(input_line(input, width, t, focused, false).spans);
    spans
}

/// The style of a switch or a choice in the multi-rename dialog.
fn rename_choice_style(focused: bool, t: &Theme) -> Style {
    if focused {
        Style::default()
            .fg(t.bg.unwrap_or(ratatui::style::Color::Black))
            .bg(t.accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(t.fg).bg(t.border)
    }
}

/// Draw the multi-rename dialog over the panels.
fn draw_multi_rename(frame: &mut Frame, screen: Rect, m: &MultiRename, t: &Theme) {
    let Some(a) = RenameAreas::new(screen) else {
        return;
    };
    let base = base_style(t);
    let title = format!(" Multi-rename: {} ", path_label(&m.dir));
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .title(Span::styled(
            fit_left(&title, usize::from(a.window.width.saturating_sub(4))),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(base);
    frame.render_widget(Clear, a.window);
    frame.render_widget(block, a.window);

    let text_width = usize::from(a.inner.width.saturating_sub(RENAME_LABEL_WIDTH + 2));
    let mut line = |i: usize, spans: Vec<Span<'static>>| {
        frame.render_widget(Paragraph::new(Line::from(spans)).style(base), a.fields[i]);
    };
    let text_field = |label: &str, focus: usize, width: usize| {
        let input = m.input(focus).cloned().unwrap_or_default();
        rename_field(label, &input, width, m.focus == focus, t)
    };
    line(0, text_field("Name pattern", mr::FOCUS_PATTERN, text_width));
    line(1, text_field("Search", mr::FOCUS_SEARCH, text_width));
    line(2, text_field("Replace", mr::FOCUS_REPLACE, text_width));
    let regex = format!("{:<9}", if m.regex { "[x] on" } else { "[ ] off" });
    let case = format!("‹ {:<11} ›", mr::case_text(m.case));
    line(
        3,
        vec![
            Span::styled(
                fit(" Regex", usize::from(RENAME_LABEL_WIDTH)),
                Style::default().fg(t.muted),
            ),
            Span::styled(regex, rename_choice_style(m.focus == mr::FOCUS_REGEX, t)),
            Span::styled(" Case ", Style::default().fg(t.muted)),
            Span::styled(case, rename_choice_style(m.focus == mr::FOCUS_CASE, t)),
        ],
    );
    let mut counter = text_field("Counter start", mr::FOCUS_START, RENAME_COUNTER_WIDTH);
    counter.push(Span::styled(" step", Style::default().fg(t.muted)));
    counter.extend(text_field("", mr::FOCUS_STEP, RENAME_COUNTER_WIDTH).split_off(1));
    counter.push(Span::styled(" digits", Style::default().fg(t.muted)));
    counter.extend(text_field("", mr::FOCUS_DIGITS, RENAME_DIGITS_WIDTH).split_off(1));
    line(4, counter);

    let width = usize::from(a.inner.width);
    let message = match m.error() {
        Some(e) => Span::styled(fit(&format!(" {e}"), width), base.fg(t.crit)),
        None => {
            let mut text = format!(" {} entries · {} change", m.len(), m.changed());
            if m.problems() > 0 {
                text.push_str(&format!(" · {} with a problem", m.problems()));
            }
            let color = if m.problems() > 0 { t.crit } else { t.muted };
            Span::styled(fit(&text, width), base.fg(color))
        }
    };
    frame.render_widget(Paragraph::new(Line::from(message)).style(base), a.message);

    let enabled = m.can_rename();
    let button = |label: &str, focus: usize, on: bool| {
        let style = if m.focus == focus {
            Style::default()
                .fg(t.bg.unwrap_or(ratatui::style::Color::Black))
                .bg(if on { t.accent } else { t.muted })
                .add_modifier(Modifier::BOLD)
        } else if on {
            Style::default().fg(t.fg)
        } else {
            Style::default().fg(t.dim)
        };
        Span::styled(format!("[ {label} ]"), style)
    };
    let pad = usize::from(a.inner.width.saturating_sub(RENAME_BUTTONS_WIDTH) / 2);
    let buttons = Line::from(vec![
        Span::raw(" ".repeat(pad)),
        button("Rename", mr::FOCUS_RENAME, enabled),
        Span::raw("  "),
        button("Cancel", mr::FOCUS_CANCEL, true),
    ]);
    frame.render_widget(Paragraph::new(buttons).style(base), a.buttons);

    let half = width.saturating_sub(5) / 2;
    let header = format!(
        " {}   {}",
        fit("Old name", half),
        fit("New name   (↑↓ PgUp PgDn scroll)", half)
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            fit(&header, width),
            Style::default().fg(t.muted),
        )))
        .style(base),
        a.header,
    );

    let rows = usize::from(a.list.height);
    let lines: Vec<Line> = m
        .planned()
        .iter()
        .skip(m.offset)
        .take(rows)
        .map(|p| {
            let old = p.old.to_string_lossy();
            let new = p.new.to_string_lossy();
            let (style, new_text) = match p.problem {
                Some(problem) => {
                    let reason = format!("  [{}]", mr::problem_text(problem));
                    let room = half.saturating_sub(reason.width());
                    (base.fg(t.crit), format!("{}{reason}", fit(&new, room)))
                }
                None if p.old == p.new => (base.fg(t.muted), fit(&new, half)),
                None => (base.fg(t.fg), fit(&new, half)),
            };
            Line::from(Span::styled(
                format!(" {} → {}", fit(&old, half), new_text),
                style,
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).style(base), a.list);
}

/// The largest width of a dialog.
const DIALOG_MAX_WIDTH: u16 = 76;
/// The smallest width of a dialog.
const DIALOG_MIN_WIDTH: u16 = 44;

/// Make the progress dialog of the running job.
pub fn progress_dialog(r: &JobInfo, others: usize, selected: usize) -> Dialog {
    let p = &r.progress;
    let secs = r.started.elapsed().as_secs_f64();
    let speed = if secs > 0.0 {
        (p.bytes_done as f64 / secs) as u64
    } else {
        0
    };
    let mut lines = vec![
        p.current
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
    ];
    let mut info = format!("{} of {} files", p.files_done, p.files_total);
    if p.bytes_total > 0 {
        info.push_str(&format!(
            "  ·  {} of {}  ·  {}/s",
            human_size(p.bytes_done),
            human_size(p.bytes_total),
            human_size(speed)
        ));
    }
    lines.push(info);
    if others > 0 {
        let jobs = if others == 1 { "job" } else { "jobs" };
        lines.push(format!("{others} more {jobs}. F12 shows the job list."));
    }
    let fraction = if p.bytes_total > 0 {
        p.bytes_done as f64 / p.bytes_total as f64
    } else if p.files_total > 0 {
        p.files_done as f64 / p.files_total as f64
    } else {
        0.0
    };
    let mut d = Dialog::confirm(
        r.job.spec.title(),
        lines,
        &PROGRESS_BUTTONS,
        Tone::Normal,
        Purpose::Progress,
    );
    d.gauge = Some(fraction.clamp(0.0, 1.0));
    d.selected = selected;
    d
}

/// The text of the progress of the running job for the status bar.
fn job_status(app: &App) -> Option<String> {
    let r = app.jobs.running()?;
    let mut s = format!("{} {}%", r.job.spec.title(), r.percent());
    if app.jobs.question().is_some() {
        s.push_str(" (waits)");
    }
    let others = app.jobs.jobs().len().saturating_sub(1);
    if others > 0 {
        s.push_str(&format!(" +{others}"));
    }
    if !app.progress_visible() {
        s.push_str(" · F12 shows");
    }
    Some(s)
}

/// The position of a dialog and of its buttons on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogLayout {
    /// The dialog with its border.
    pub rect: Rect,
    /// The lines of text after the wrap.
    pub wrapped: Vec<String>,
    /// The area of each button. A button that does not fit has an empty area.
    pub buttons: Vec<Rect>,
    /// The text area of the input line, or of each field of a form. The
    /// area starts at the first cell of the text.
    pub inputs: Vec<Rect>,
}

impl DialogLayout {
    /// Calculate the layout of a dialog in the center of `area`.
    pub fn new(area: Rect, d: &Dialog) -> Self {
        let buttons_width: usize = d.buttons.iter().map(|b| b.label.width() + 6).sum();
        let text_width = d.lines.iter().map(|l| l.width()).max().unwrap_or(0);
        let want = (text_width.max(buttons_width) + 4) as u16;
        let width = want
            .clamp(DIALOG_MIN_WIDTH, DIALOG_MAX_WIDTH)
            .min(area.width.saturating_sub(2));
        let wrapped: Vec<String> = d
            .lines
            .iter()
            .flat_map(|l| wrap(l, usize::from(width.saturating_sub(4)).max(1)))
            .collect();
        let text_lines = wrapped.len()
            + usize::from(d.gauge.is_some())
            + usize::from(d.input.is_some())
            + d.fields.iter().map(field_rows).sum::<usize>();
        let body = text_lines + 2;
        let height = (body as u16 + 2).min(area.height);
        let rect = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        let inner = Block::default().borders(Borders::ALL).inner(rect);
        let y = inner.y + text_lines as u16 + 1;
        let total: usize = d.buttons.iter().map(|b| b.label.width() + 4).sum::<usize>()
            + 2 * d.buttons.len().saturating_sub(1);
        let mut x = usize::from(inner.x) + usize::from(inner.width).saturating_sub(total) / 2;
        let mut buttons = Vec::with_capacity(d.buttons.len());
        for b in &d.buttons {
            let w = b.label.width() + 4;
            let r = Rect::new(x as u16, y, w as u16, 1).intersection(inner);
            buttons.push(if y < inner.bottom() {
                r
            } else {
                Rect::default()
            });
            x += w + 2;
        }
        let text_x = inner.x + 1;
        let text_w = inner.width.saturating_sub(2);
        let first = (wrapped.len() + usize::from(d.gauge.is_some())) as u16;
        let rows: Vec<u16> = if d.input.is_some() {
            vec![first]
        } else {
            let mut row = first;
            d.fields
                .iter()
                .map(|f| {
                    let n = field_rows(f) as u16;
                    row += n;
                    row - 1
                })
                .collect()
        };
        let inputs = rows
            .into_iter()
            .map(|r| Rect::new(text_x, inner.y + r, text_w, 1).intersection(inner))
            .collect();
        Self {
            rect,
            wrapped,
            buttons,
            inputs,
        }
    }

    /// The index of the input at a cell: 0 for the input line, or the
    /// index of a field of a form.
    pub fn input_at(&self, col: u16, row: u16) -> Option<usize> {
        let pos = ratatui::layout::Position::new(col, row);
        self.inputs.iter().position(|r| r.contains(pos))
    }

    /// The index of the button at a cell.
    pub fn button_at(&self, col: u16, row: u16) -> Option<usize> {
        let pos = ratatui::layout::Position::new(col, row);
        self.buttons.iter().position(|r| r.contains(pos))
    }
}

/// The index of the function key at column `col` of a bar of `width` columns.
///
/// The first key has the index 0.
pub fn function_key_at(col: u16, width: u16) -> Option<u8> {
    let (col, width) = (usize::from(col), usize::from(width));
    (0..10u8).find(|&i| {
        let i = usize::from(i);
        col >= width * i / 10 && col < width * (i + 1) / 10
    })
}

/// The sort key of the column at column `col` of a header of `width` columns.
///
/// The space between two columns gives `None`. In the lsd style, only the
/// columns `size`, `date` and `name` have a sort key.
pub fn column_at(col: u16, width: u16, cfg: &PanelConfig) -> Option<SortKey> {
    if cfg.has_columns() {
        return lsd::column_at(cfg, usize::from(col), usize::from(width));
    }
    let cols = Columns::new(usize::from(width));
    let col = usize::from(col);
    let mut start = 0;
    for (w, key) in [
        (cols.name, SortKey::Name),
        (cols.ext, SortKey::Extension),
        (cols.size, SortKey::Size),
        (cols.date, SortKey::Time),
    ] {
        if w == 0 {
            continue;
        }
        if col >= start && col < start + w {
            return Some(key);
        }
        start += w + 1;
    }
    None
}

/// The number of rows of a field of a form: a label and an input line,
/// or one row for a checkbox.
fn field_rows(f: &crate::dialog::Field) -> usize {
    if f.is_toggle() { 1 } else { 2 }
}

/// Draw a dialog in the center of `area`. All dialogs use this layout.
pub fn draw_dialog(frame: &mut Frame, area: Rect, d: &Dialog, t: &Theme) {
    let DialogLayout { rect, wrapped, .. } = DialogLayout::new(area, d);
    let border = match d.tone {
        Tone::Normal => t.accent,
        Tone::Warn => t.warn,
        Tone::Danger => t.crit,
    };
    let base = base_style(t);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border))
        .title(Span::styled(
            format!(" {} ", safe_name(&d.title)),
            Style::default().fg(border).add_modifier(Modifier::BOLD),
        ))
        .style(base);
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    let w = usize::from(inner.width.saturating_sub(2));
    let mut lines: Vec<Line> = wrapped
        .iter()
        .map(|l| Line::from(Span::styled(format!(" {}", fit(l, w)), base)))
        .collect();
    if let Some(g) = d.gauge {
        lines.push(gauge_line(g, w, t));
    }
    if let Some(input) = &d.input {
        lines.push(input_line(input, w, t, true, d.secret));
    }
    for (i, f) in d.fields.iter().enumerate() {
        if let Some(on) = f.check {
            let mark = if on { "[x]" } else { "[ ]" };
            let style = if d.focused_field() == Some(i) {
                Style::default()
                    .fg(t.bg.unwrap_or(ratatui::style::Color::Black))
                    .bg(t.accent)
            } else {
                base
            };
            lines.push(Line::from(vec![
                Span::styled(" ", base),
                Span::styled(fit(&format!("{mark} {}", f.label), w), style),
            ]));
            continue;
        }
        if let Some(option) = f.option_text() {
            let style = if d.focused_field() == Some(i) {
                Style::default()
                    .fg(t.bg.unwrap_or(ratatui::style::Color::Black))
                    .bg(t.accent)
            } else {
                base
            };
            lines.push(Line::from(vec![
                Span::styled(" ", base),
                Span::styled(fit(&format!("‹ {option} › {}", f.label), w), style),
            ]));
            continue;
        }
        lines.push(Line::from(Span::styled(
            format!(" {}", fit(&f.label, w)),
            Style::default().fg(t.muted),
        )));
        lines.push(input_line(
            &f.input,
            w,
            t,
            d.focused_field() == Some(i),
            f.secret,
        ));
    }
    lines.push(Line::default());
    lines.push(buttons_line(d, usize::from(inner.width), t));
    frame.render_widget(Paragraph::new(lines).style(base), inner);
}

/// The width of the theme name in the theme menu.
const MENU_NAME_WIDTH: usize = 14;

/// Draw the theme menu. Each row shows the name, a text sample in the
/// colors of the theme and the main colors of the theme.
fn draw_theme_menu(
    frame: &mut Frame,
    screen: Rect,
    menu: &ThemeMenu,
    themes: &[CoreTheme],
    t: &Theme,
) {
    let layout = MenuLayout::new(screen, menu);
    let base = base_style(t);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .title(Span::styled(
            " Theme ",
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(base);
    frame.render_widget(Clear, layout.area);
    frame.render_widget(block, layout.area);
    let rows = usize::from(layout.list.height);
    let width = usize::from(layout.list.width);
    let mut lines: Vec<Line> = themes
        .iter()
        .enumerate()
        .skip(layout.offset)
        .take(rows)
        .map(|(i, theme)| menu_row(theme, i == menu.selected, width, t))
        .collect();
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        fit(" ↑↓ Select   Enter Keep   Esc Cancel", width),
        Style::default().fg(t.muted),
    )));
    let inner = Rect {
        height: layout.area.height.saturating_sub(2),
        ..layout.list
    };
    frame.render_widget(Paragraph::new(lines).style(base), inner);
}

/// The text of a path for a menu. The home directory becomes `~`.
fn path_label(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Draw the history menu or the hotlist menu.
fn draw_dir_menu(frame: &mut Frame, screen: Rect, menu: &DirMenu, t: &Theme) {
    let layout = MenuLayout::with_width(screen, &menu.list, DIR_MENU_WIDTH);
    let base = base_style(t);
    let (title, keys, empty) = match menu.kind {
        DirMenuKind::History => (
            " History ",
            " ↑↓ Select   Enter Go   Esc Close",
            " The history is empty.",
        ),
        DirMenuKind::Hotlist => (
            " Hotlist ",
            " Enter Go   Ins Add   Del Remove   Esc Close",
            " The hotlist is empty. Push Insert to add this directory.",
        ),
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .title(Span::styled(
            title,
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(base);
    frame.render_widget(Clear, layout.area);
    frame.render_widget(block, layout.area);
    let rows = usize::from(layout.list.height);
    let width = usize::from(layout.list.width);
    let mut lines: Vec<Line> = if menu.items.is_empty() {
        vec![Line::from(Span::styled(
            fit(empty, width),
            Style::default().fg(t.muted),
        ))]
    } else {
        menu.items
            .iter()
            .enumerate()
            .skip(layout.offset)
            .take(rows)
            .map(|(i, path)| {
                let selected = i == menu.list.selected;
                let row = if selected {
                    Style::default()
                        .fg(t.fg)
                        .bg(t.cursor)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(t.fg)
                };
                let marker = if selected { " ▸ " } else { "   " };
                let room = width.saturating_sub(3);
                let mut text = fit_left(&path_label(path), room);
                text.extend(std::iter::repeat_n(' ', room.saturating_sub(text.width())));
                Line::from(vec![
                    Span::styled(marker, row.fg(t.accent)),
                    Span::styled(text, row),
                ])
            })
            .collect()
    };
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        fit(keys, width),
        Style::default().fg(t.muted),
    )));
    let inner = Rect {
        height: layout.area.height.saturating_sub(2),
        ..layout.list
    };
    frame.render_widget(Paragraph::new(lines).style(base), inner);
}

/// Draw the connection menu.
fn draw_connect_menu(
    frame: &mut Frame,
    screen: Rect,
    menu: &ConnectMenu,
    connections: &[Connection],
    t: &Theme,
) {
    let layout = MenuLayout::with_width(screen, &menu.list, DIR_MENU_WIDTH);
    let base = base_style(t);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .title(Span::styled(
            " Connect ",
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(base);
    frame.render_widget(Clear, layout.area);
    frame.render_widget(block, layout.area);
    let rows = usize::from(layout.list.height);
    let width = usize::from(layout.list.width);
    let room = width.saturating_sub(3);
    let mut lines: Vec<Line> = (0..menu.list.len)
        .skip(layout.offset)
        .take(rows)
        .map(|i| {
            let selected = i == menu.list.selected;
            let row = if selected {
                Style::default()
                    .fg(t.fg)
                    .bg(t.cursor)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(t.fg)
            };
            let marker = if selected { " ▸ " } else { "   " };
            let (name, url) = match i.checked_sub(1).and_then(|c| connections.get(c)) {
                Some(c) if c.name == c.url => (c.url.clone(), String::new()),
                Some(c) => (c.name.clone(), c.url.clone()),
                None => ("Quick connect".to_string(), String::new()),
            };
            let name = truncate(&name, room);
            let rest = room.saturating_sub(name.width());
            let url = if url.is_empty() || rest < 4 {
                String::new()
            } else {
                format!("  {}", truncate(&url, rest - 2))
            };
            let pad = " ".repeat(rest.saturating_sub(url.width()));
            let muted = if selected { row } else { row.fg(t.muted) };
            Line::from(vec![
                Span::styled(marker, row.fg(t.accent)),
                Span::styled(name, row),
                Span::styled(url, muted),
                Span::styled(pad, row),
            ])
        })
        .collect();
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        fit(
            " Enter Open   Ins Save the panel   Del Remove   Esc Close",
            width,
        ),
        Style::default().fg(t.muted),
    )));
    let inner = Rect {
        height: layout.area.height.saturating_sub(2),
        ..layout.list
    };
    frame.render_widget(Paragraph::new(lines).style(base), inner);
}

/// Draw a menu box with a title and return the area for the lines.
fn menu_box(frame: &mut Frame, layout: &MenuLayout, title: &str, t: &Theme) -> Rect {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .title(Span::styled(
            title.to_string(),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ))
        .style(base_style(t));
    frame.render_widget(Clear, layout.area);
    frame.render_widget(block, layout.area);
    Rect {
        height: layout.area.height.saturating_sub(2),
        ..layout.list
    }
}

/// The row of a menu with a selection marker and a label with a muted
/// note. `label_color` is the color of the label.
fn label_row(
    selected: bool,
    label: &str,
    note: &str,
    label_color: ratatui::style::Color,
    width: usize,
    t: &Theme,
) -> Line<'static> {
    let row = if selected {
        Style::default()
            .fg(label_color)
            .bg(t.cursor)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(label_color)
    };
    let marker = if selected { " ▸ " } else { "   " };
    let room = width.saturating_sub(3);
    let label = fit(label, room);
    let note = if note.is_empty() {
        String::new()
    } else {
        fit(&format!("  {note}"), room.saturating_sub(label.width()))
    };
    let pad = room.saturating_sub(label.width() + note.width());
    let note_style = if selected {
        row.fg(t.muted).remove_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(t.muted)
    };
    Line::from(vec![
        Span::styled(marker, row.fg(t.accent)),
        Span::styled(label, row),
        Span::styled(note, note_style),
        Span::styled(" ".repeat(pad), row),
    ])
}

/// Draw the menu "Open with".
fn draw_open_menu(frame: &mut Frame, screen: Rect, menu: &OpenMenu, t: &Theme) {
    let layout = MenuLayout::with_width(screen, &menu.list, DIR_MENU_WIDTH);
    let inner = menu_box(frame, &layout, " Open with ", t);
    let rows = usize::from(layout.list.height);
    let width = usize::from(layout.list.width);
    let mut lines: Vec<Line> = menu
        .items
        .iter()
        .enumerate()
        .skip(layout.offset)
        .take(rows)
        .map(|(i, item)| {
            let label = if item.default {
                format!("* {}", item.label)
            } else {
                format!("  {}", item.label)
            };
            label_row(i == menu.list.selected, &label, &item.note, t.fg, width, t)
        })
        .collect();
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        fit(" ↑↓ Select   Enter Open   Esc Close", width),
        Style::default().fg(t.muted),
    )));
    frame.render_widget(Paragraph::new(lines).style(base_style(t)), inner);
}

/// Draw the association editor.
fn draw_assoc_menu(
    frame: &mut Frame,
    screen: Rect,
    menu: &AssocMenu,
    pairs: &[(String, String)],
    t: &Theme,
) {
    let layout = MenuLayout::with_width(screen, &menu.list, DIR_MENU_WIDTH);
    let inner = menu_box(frame, &layout, " File associations ", t);
    let rows = usize::from(layout.list.height);
    let width = usize::from(layout.list.width);
    let matching = crate::external::matching_lines(pairs, &menu.name);
    let mut lines: Vec<Line> = if pairs.is_empty() {
        vec![Line::from(Span::styled(
            fit(" No associations. Push Insert to add one.", width),
            Style::default().fg(t.muted),
        ))]
    } else {
        pairs
            .iter()
            .enumerate()
            .skip(layout.offset)
            .take(rows)
            .map(|(i, (pattern, command))| {
                let color = if matching.contains(&i) {
                    t.accent
                } else {
                    t.fg
                };
                let text = format!("{pattern}  →  {command}");
                label_row(i == menu.list.selected, &text, "", color, width, t)
            })
            .collect()
    };
    let command = matching.first().map_or("xdg-open", |&i| pairs[i].1.trim());
    lines.push(Line::from(Span::styled(
        fit(&format!(" {}: {command}", menu.name), width),
        Style::default().fg(t.muted),
    )));
    lines.push(Line::from(Span::styled(
        fit(" Ins Add   Enter Change   Del Remove   Esc Close", width),
        Style::default().fg(t.muted),
    )));
    frame.render_widget(Paragraph::new(lines).style(base_style(t)), inner);
}

fn menu_row(theme: &CoreTheme, selected: bool, width: usize, t: &Theme) -> Line<'static> {
    let row = if selected {
        Style::default().fg(t.fg).bg(t.cursor)
    } else {
        Style::default().fg(t.fg)
    };
    let own = Theme::from(theme);
    let sample = match own.bg {
        Some(bg) => Style::default().fg(own.fg).bg(bg),
        None => Style::default().fg(own.fg),
    };
    let marker = if selected { " ▸ " } else { "   " };
    let mut spans = vec![
        Span::styled(marker, row.fg(t.accent)),
        Span::styled(
            format!(
                "{:<w$}",
                fit(&theme.name, MENU_NAME_WIDTH),
                w = MENU_NAME_WIDTH
            ),
            if selected {
                row.add_modifier(Modifier::BOLD)
            } else {
                row
            },
        ),
        Span::styled(" ", row),
        Span::styled(" Aa ", sample),
        Span::styled(" ", row),
    ];
    for c in [own.accent, own.accent2, own.ok, own.warn, own.crit] {
        spans.push(Span::styled("██", row.fg(c)));
        spans.push(Span::styled(" ", row));
    }
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    spans.push(Span::styled(" ".repeat(width.saturating_sub(used)), row));
    Line::from(spans)
}

/// Break a line into lines of at most `width` columns. Break at a space
/// when possible, else in a word.
fn wrap(s: &str, width: usize) -> Vec<String> {
    let body = s.trim_start_matches(' ');
    let indent = &s[..s.len() - body.len()];
    let width = width.saturating_sub(indent.len()).max(1);
    let mut out = Vec::new();
    let mut line = String::new();
    for word in body.split(' ') {
        let sep = usize::from(!line.is_empty());
        if !line.is_empty() && line.width() + sep + word.width() > width {
            out.push(std::mem::take(&mut line));
        } else if sep == 1 {
            line.push(' ');
        }
        for c in word.chars() {
            if line.width() + c.width().unwrap_or(0) > width && !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            line.push(c);
        }
    }
    out.push(line);
    out.into_iter().map(|l| format!("{indent}{l}")).collect()
}

fn gauge_line(fraction: f64, width: usize, t: &Theme) -> Line<'static> {
    let label = format!(" {:>3}%", (fraction * 100.0).floor() as u32);
    let bar = width.saturating_sub(label.width());
    let full = ((bar as f64) * fraction).round() as usize;
    Line::from(vec![
        Span::raw(" "),
        Span::styled("█".repeat(full), Style::default().fg(t.accent)),
        Span::styled("░".repeat(bar - full), Style::default().fg(t.dim)),
        Span::styled(label, Style::default().fg(t.fg)),
    ])
}

/// The characters that an input line shows: the text, or `*` for each
/// character of a secret text.
fn input_chars(input: &crate::dialog::TextInput, secret: bool) -> Vec<char> {
    if secret {
        vec!['*'; input.text().chars().count()]
    } else {
        input.text().chars().collect()
    }
}

/// The index of the first visible character of an input line. The
/// cursor must be visible in `width` cells.
fn input_scroll(chars: &[char], cursor: usize, width: usize) -> usize {
    let cursor = cursor.min(chars.len());
    let mut start = 0;
    let mut used: usize = chars[..cursor].iter().map(|c| c.width().unwrap_or(0)).sum();
    while used + 1 > width && start < cursor {
        used -= chars[start].width().unwrap_or(0);
        start += 1;
    }
    start
}

/// The character position in an input line at a column. The column
/// counts from the first cell of the text. A column after the text
/// gives the end of the text.
pub fn input_position(
    input: &crate::dialog::TextInput,
    secret: bool,
    width: usize,
    column: usize,
) -> usize {
    let chars = input_chars(input, secret);
    let start = input_scroll(&chars, input.cursor(), width);
    let mut used = 0;
    for (i, c) in chars.iter().enumerate().skip(start) {
        let w = c.width().unwrap_or(0);
        if column < used + w.max(1) {
            return i;
        }
        used += w;
    }
    chars.len()
}

fn input_line(
    input: &crate::dialog::TextInput,
    width: usize,
    t: &Theme,
    focused: bool,
    secret: bool,
) -> Line<'static> {
    let field = Style::default().fg(t.fg).bg(t.border);
    let selected = Style::default()
        .fg(t.bg.unwrap_or(ratatui::style::Color::Black))
        .bg(t.accent);
    let chars = input_chars(input, secret);
    let cursor = input.cursor().min(chars.len());
    let selection = input.selection();
    let start = input_scroll(&chars, cursor, width);
    let mut spans: Vec<Span<'static>> = vec![Span::raw(" ")];
    let mut text = String::new();
    let mut style = field;
    let mut used = 0;
    for i in start..=chars.len() {
        let c = match chars.get(i) {
            Some(&c) => c,
            None if i == cursor => ' ',
            None => break,
        };
        let w = c.width().unwrap_or(0);
        if used + w > width {
            break;
        }
        let s = if focused && i == cursor {
            field.add_modifier(Modifier::REVERSED)
        } else if selection.is_some_and(|(a, b)| (a..b).contains(&i)) {
            selected
        } else {
            field
        };
        if s != style && !text.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut text), style));
        }
        style = s;
        text.push(c);
        used += w;
    }
    if !text.is_empty() {
        spans.push(Span::styled(text, style));
    }
    if used < width {
        spans.push(Span::styled(" ".repeat(width - used), field));
    }
    Line::from(spans)
}

fn buttons_line(d: &Dialog, width: usize, t: &Theme) -> Line<'static> {
    let mut spans = Vec::new();
    let total: usize = d.buttons.iter().map(|b| b.label.width() + 4).sum::<usize>()
        + 2 * d.buttons.len().saturating_sub(1);
    spans.push(Span::raw(" ".repeat(width.saturating_sub(total) / 2)));
    for (i, b) in d.buttons.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        let style = if d.button_focused(i) {
            Style::default()
                .fg(t.bg.unwrap_or(ratatui::style::Color::Black))
                .bg(t.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(t.fg)
        };
        spans.push(Span::styled("[ ", style));
        // Underline the hotkey in a dialog without input.
        let hot = if d.input.is_none() && d.fields.is_empty() {
            b.label
                .char_indices()
                .find(|(_, c)| c.to_ascii_lowercase() == b.hotkey)
                .map(|(i, _)| i)
        } else {
            None
        };
        match hot {
            Some(k) => {
                let next = k + b.hotkey.len_utf8();
                spans.push(Span::styled(b.label[..k].to_string(), style));
                spans.push(Span::styled(
                    b.label[k..next].to_string(),
                    style.add_modifier(Modifier::UNDERLINED),
                ));
                spans.push(Span::styled(b.label[next..].to_string(), style));
            }
            None => spans.push(Span::styled(b.label.to_string(), style)),
        }
        spans.push(Span::styled(" ]", style));
    }
    Line::from(spans)
}

/// The labels of the function key bar and the state of each action.
const FUNCTION_KEYS: [(&str, bool); 10] = [
    ("Help", false),
    ("Rename", true),
    ("View", true),
    ("Edit", true),
    ("Copy", true),
    ("Move", true),
    ("MkDir", true),
    ("Trash", true),
    ("Follow", true),
    ("Exit", true),
];

fn draw_key_bar(frame: &mut Frame, rect: Rect, keys: &[(&str, bool); 10], t: &Theme) {
    let bar = base_style(t);
    let total = usize::from(rect.width);
    let mut spans = Vec::new();
    for (i, (label, ready)) in keys.iter().enumerate() {
        let start = total * i / 10;
        let end = total * (i + 1) / 10;
        let cell = end - start;
        let number = (i + 1).to_string();
        let number_text = if cell > number.len() + 1 {
            number.clone()
        } else {
            String::new()
        };
        let label_width = cell.saturating_sub(number_text.width());
        let label_color = if *ready { t.muted } else { t.dim };
        spans.push(Span::styled(
            number_text,
            bar.fg(t.accent).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(fit(label, label_width), bar.fg(label_color)));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(bar), rect);
}

/// The text area of the terminal viewer: all lines except the first and the last.
pub fn viewer_body(area: Rect) -> Rect {
    Rect::new(
        area.x,
        area.y.saturating_add(1),
        area.width,
        area.height.saturating_sub(2),
    )
}

/// The function key bar of the terminal viewer: the last line.
pub fn viewer_key_bar(area: Rect) -> Rect {
    if area.height < 2 {
        return Rect::default();
    }
    Rect::new(area.x, area.bottom() - 1, area.width, 1)
}

fn draw_viewer(
    frame: &mut Frame,
    area: Rect,
    v: &Viewer,
    message: Option<&(String, Severity)>,
    t: &Theme,
) {
    let base = base_style(t);
    let title_rect = Rect::new(area.x, area.y, area.width, 1);
    let body = viewer_body(area);
    let mode = match v.mode {
        ViewMode::Text if v.wrap => "Text, wrap",
        ViewMode::Text => "Text",
        ViewMode::Hex => "Hex",
    };
    let mut right = match &v.content {
        Some(c) if c.truncated() => format!(
            "{mode} │ first {} of {} │ {:>3}%",
            human_size(c.data().len() as u64),
            human_size(c.size()),
            v.percent()
        ),
        Some(c) => format!("{mode} │ {} │ {:>3}%", human_size(c.size()), v.percent()),
        None => mode.to_string(),
    };
    right.push(' ');
    let right_width = right.width();
    let path = &v.title;
    let left_width = usize::from(area.width).saturating_sub(right_width + 1);
    let mut spans = vec![
        Span::styled(
            format!(
                " {}",
                fit(
                    &fit_left(path, left_width.saturating_sub(1)),
                    left_width.saturating_sub(1)
                )
            ),
            base.fg(t.accent).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ", base),
    ];
    if let Some((text, severity)) = message {
        let color = match severity {
            Severity::Info => t.fg,
            Severity::Warn => t.warn,
            Severity::Error => t.crit,
        };
        spans = vec![
            Span::styled(
                format!(" {}", fit(text, left_width.saturating_sub(1))),
                base.fg(color),
            ),
            Span::styled(" ", base),
        ];
    }
    spans.push(Span::styled(right, base.fg(t.muted)));
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(base.bg(t.border)),
        title_rect,
    );
    let lines = match (&v.content, &v.error) {
        (_, Some(e)) => vec![Line::from(Span::styled(e.clone(), base.fg(t.crit)))],
        (None, None) => vec![Line::from(Span::styled("Loading…", base.fg(t.muted)))],
        (Some(c), None) => match v.mode {
            ViewMode::Text => text_lines(v, c, body, t),
            ViewMode::Hex => hex_lines(v, c, body, t),
        },
    };
    frame.render_widget(Paragraph::new(lines).style(base), body);
    let labels: [(&str, bool); 10] = [
        ("", false),
        (if v.wrap { "Unwrap" } else { "Wrap" }, true),
        ("Quit", true),
        (
            if v.mode == ViewMode::Hex {
                "Text"
            } else {
                "Hex"
            },
            true,
        ),
        ("", false),
        ("", false),
        ("Search", true),
        ("", false),
        ("", false),
        ("Quit", true),
    ];
    draw_key_bar(frame, viewer_key_bar(area), &labels, t);
}

/// The style of a cell of the viewer. Bytes of the last match have the cursor color.
fn viewer_style(v: &Viewer, offset: usize, t: &Theme) -> Style {
    match v.found {
        Some((s, e)) if (s..e).contains(&offset) => Style::default()
            .fg(t.bg.unwrap_or(ratatui::style::Color::Black))
            .bg(t.accent2),
        _ => Style::default().fg(t.fg),
    }
}

/// Make the spans of a row of cells. Neighbor cells with one style share a span.
fn cell_spans(v: &Viewer, cells: &[(char, usize)], t: &Theme) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut text = String::new();
    let mut style = None;
    for &(c, offset) in cells {
        let s = viewer_style(v, offset, t);
        if style.is_some_and(|old| old != s) {
            spans.push(Span::styled(std::mem::take(&mut text), style.unwrap_or(s)));
        }
        style = Some(s);
        text.push(c);
    }
    if let Some(s) = style {
        spans.push(Span::styled(text, s));
    }
    Line::from(spans)
}

fn text_lines(v: &Viewer, c: &Content, body: Rect, t: &Theme) -> Vec<Line<'static>> {
    let (width, height) = (usize::from(body.width), usize::from(body.height));
    let mut out = Vec::with_capacity(height);
    let mut line = v.top;
    let mut skip = v.top_sub;
    while out.len() < height && line < c.line_count() {
        let cells = c.line_cells(line);
        if v.wrap {
            for row in wrap_cells(&cells, width).into_iter().skip(skip) {
                if out.len() == height {
                    break;
                }
                out.push(cell_spans(v, row, t));
            }
        } else {
            let mut start = 0;
            let mut col = 0;
            while start < cells.len() && col < v.left {
                col += cells[start].0.width().unwrap_or(1);
                start += 1;
            }
            let rows = wrap_cells(&cells[start..], width);
            out.push(cell_spans(v, rows[0], t));
        }
        skip = 0;
        line += 1;
    }
    out
}

fn hex_lines(v: &Viewer, c: &Content, body: Rect, t: &Theme) -> Vec<Line<'static>> {
    let data = c.data();
    let muted = Style::default().fg(t.muted);
    (v.top..c.hex_rows())
        .take(usize::from(body.height))
        .map(|row| {
            let start = row * HEX_WIDTH;
            let end = (start + HEX_WIDTH).min(data.len());
            let mut spans = vec![Span::styled(format!("{start:08x}  "), muted)];
            for i in 0..HEX_WIDTH {
                let gap = if i == 7 { "  " } else { " " };
                let text = match data.get(start + i).filter(|_| start + i < end) {
                    Some(b) => format!("{b:02x}{gap}"),
                    None => format!("  {gap}"),
                };
                spans.push(Span::styled(text, viewer_style(v, start + i, t)));
            }
            spans.push(Span::styled(" ", muted));
            for (i, b) in data[start..end].iter().enumerate() {
                let ch = if b.is_ascii_graphic() || *b == b' ' {
                    char::from(*b)
                } else {
                    '.'
                };
                spans.push(Span::styled(ch.to_string(), viewer_style(v, start + i, t)));
            }
            Line::from(spans)
        })
        .collect()
}

fn draw_command_line(frame: &mut Frame, rect: Rect, app: &App) {
    let t = &app.theme;
    let width = usize::from(rect.width);
    let dir = app.panels[app.active].tab().location().display();
    let prompt = format!("{}$ ", fit_left(&dir, (width / 3).max(4)));
    let mut spans = vec![Span::styled(prompt.clone(), base_style(t).fg(t.muted))];
    let rest = width.saturating_sub(prompt.width());
    let field = input_line(&app.command, rest.saturating_sub(1), t, true, false).spans;
    // The input line starts with a space and has a field color. The
    // command line uses the base color.
    spans.extend(field.into_iter().skip(1).map(|s| {
        let reversed = s.style.add_modifier.contains(Modifier::REVERSED);
        let style = if reversed {
            base_style(t).add_modifier(Modifier::REVERSED)
        } else {
            base_style(t)
        };
        Span::styled(s.content, style)
    }));
    frame.render_widget(Paragraph::new(Line::from(spans)).style(base_style(t)), rect);
}

fn draw_status(frame: &mut Frame, rect: Rect, app: &App) {
    let t = &app.theme;
    let tab = app.panels[app.active].tab();
    let base = base_style(t);
    let right = if let Some(s) = job_status(app) {
        Span::styled(s, base.fg(t.accent2))
    } else if tab.error().is_some() {
        Span::styled("Read error", base.fg(t.crit))
    } else if tab.is_loading() {
        Span::styled(format!("Loading… {}", tab.entry_count()), base.fg(t.warn))
    } else if tab.marked_stats().count() > 0 {
        let s = tab.marked_stats();
        Span::styled(
            format!(
                "Marked: {} dirs, {} files, {}",
                s.dirs,
                s.files,
                status_size(s.bytes)
            ),
            base.fg(t.marked),
        )
    } else {
        let s = tab.visible_stats(app.show_hidden);
        Span::styled(
            format!(
                "{} dirs, {} files, {}",
                s.dirs,
                s.files,
                status_size(s.bytes)
            ),
            base,
        )
    };
    let right = if app.follow {
        Line::from(vec![Span::styled("Follow ", base.fg(t.accent2)), right])
    } else {
        Line::from(right)
    };
    let right_width = right.width() as u16;
    let [left_rect, right_rect] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(right_width)]).areas(rect);
    let left = match (&app.status_message, tab.row(tab.cursor())) {
        (Some((text, severity)), _) => {
            let color = match severity {
                Severity::Info => t.fg,
                Severity::Warn => t.warn,
                Severity::Error => t.crit,
            };
            vec![Span::styled(safe_name(text).into_owned(), base.fg(color))]
        }
        (None, _) if app.connecting_text().is_some() => vec![Span::styled(
            safe_name(&app.connecting_text().unwrap_or_default()).into_owned(),
            base.fg(t.accent),
        )],
        (None, Some(Row::Entry(e))) => entry_info(e, t, tab.dir_size(e.name())),
        (None, Some(Row::Parent)) => vec![Span::styled("..", base)],
        (None, None) => Vec::new(),
    };
    frame.render_widget(Paragraph::new(Line::from(left)).style(base), left_rect);
    frame.render_widget(Paragraph::new(right).style(base), right_rect);
}

fn entry_info(e: &Entry, t: &Theme, dir_size: Option<Option<u64>>) -> Vec<Span<'static>> {
    let base = base_style(t);
    let sep = || Span::styled(" │ ", base.fg(t.dim));
    let size = if let Some(Some(n)) = dir_size {
        group_thousands(n)
    } else if e.is_dir_like() {
        "<DIR>".to_string()
    } else {
        group_thousands(e.size())
    };
    let mut spans = vec![
        Span::styled(
            safe_name(&e.name().to_string_lossy()).into_owned(),
            if e.is_broken_link() {
                base.fg(t.crit)
            } else {
                base
            },
        ),
        sep(),
        Span::styled(size, base),
        sep(),
        Span::styled(mode_string(e.mode()), base),
        sep(),
        Span::styled(date_text(e), base),
    ];
    if let Some(target) = e.link_target() {
        spans.push(Span::styled(
            format!(" -> {}", safe_name(&target.to_string_lossy())),
            base.fg(if e.is_broken_link() {
                t.crit
            } else {
                t.symlink
            }),
        ));
    }
    spans
}

/// Format a number with a comma between groups of three digits.
pub fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Format the type and permission bits of a mode like `ls -l`, for example `drwxr-xr-x`.
pub fn mode_string(mode: u32) -> String {
    let kind = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o010000 => 'p',
        0o140000 => 's',
        0o020000 => 'c',
        0o060000 => 'b',
        _ => '-',
    };
    let bit = |mask: u32, c: char| if mode & mask != 0 { c } else { '-' };
    let special = |exec: u32, special: u32, on: char, off: char| match (
        mode & exec != 0,
        mode & special != 0,
    ) {
        (true, true) => on,
        (false, true) => off,
        (true, false) => 'x',
        (false, false) => '-',
    };
    let mut out = String::with_capacity(10);
    out.push(kind);
    out.push(bit(0o400, 'r'));
    out.push(bit(0o200, 'w'));
    out.push(special(0o100, 0o4000, 's', 'S'));
    out.push(bit(0o040, 'r'));
    out.push(bit(0o020, 'w'));
    out.push(special(0o010, 0o2000, 's', 'S'));
    out.push(bit(0o004, 'r'));
    out.push(bit(0o002, 'w'));
    out.push(special(0o001, 0o1000, 't', 'T'));
    out
}

fn base_style(t: &Theme) -> Style {
    let s = Style::default().fg(t.fg);
    match t.bg {
        Some(bg) => s.bg(bg),
        None => s,
    }
}

/// The largest width of the name of a tab in the tab bar.
const TAB_NAME_MAX: usize = 16;

/// The tab bar: one label for each tab. The labels have the number and
/// the name of the directory. The bar fits in `width` columns. When it
/// is too long, the labels near the active tab stay.
fn tab_bar(panel: &Panel, active_panel: bool, width: usize, t: &Theme) -> Line<'static> {
    let labels: Vec<String> = panel
        .tabs()
        .iter()
        .enumerate()
        .map(|(i, tab)| {
            if let Some(s) = tab.location().vfs.search() {
                let label = if s.is_stash() { "Stash" } else { "Search" };
                return format!(" {}:{label} ", i + 1);
            }
            let shown = std::path::PathBuf::from(tab.location().display());
            let name = shown
                .file_name()
                .map_or_else(|| shown.to_string_lossy(), |n| n.to_string_lossy());
            format!(" {}:{} ", i + 1, truncate(&name, TAB_NAME_MAX))
        })
        .collect();
    let current = panel.active_index();
    let cols = |s: &String| s.width();
    let (mut first, mut last) = (current, current);
    let mut used = cols(&labels[current]);
    loop {
        let mut grew = false;
        if last + 1 < labels.len() && used + cols(&labels[last + 1]) <= width {
            last += 1;
            used += cols(&labels[last]);
            grew = true;
        }
        if first > 0 && used + cols(&labels[first - 1]) <= width {
            first -= 1;
            used += cols(&labels[first]);
            grew = true;
        }
        if !grew {
            break;
        }
    }
    let spans = (first..=last)
        .map(|i| {
            let style = if i == current {
                let fg = if active_panel { t.accent } else { t.muted };
                Style::default()
                    .fg(fg)
                    .add_modifier(Modifier::BOLD | Modifier::REVERSED)
            } else {
                Style::default().fg(t.muted)
            };
            Span::styled(truncate(&labels[i], width), style)
        })
        .collect::<Vec<_>>();
    Line::from(spans)
}

/// The title of a panel: the path, or for a result tab the search, the
/// number of results and the state of the search.
fn panel_title(tab: &crate::panel::Tab) -> String {
    let Some(s) = tab.location().vfs.search() else {
        return tab.location().display();
    };
    if s.is_stash() {
        return format!("Stash · {} entries", tab.entry_count());
    }
    let mut title = format!("{} · {} found", s.title(), tab.entry_count());
    if s.errors() > 0 {
        title.push_str(&format!(" · {} errors", s.errors()));
    }
    title.push_str(" · ");
    title.push_str(s.state().label());
    title
}

#[allow(clippy::too_many_arguments)]
fn draw_panel(
    frame: &mut Frame,
    rect: Rect,
    panel: &Panel,
    active: bool,
    view: &PanelView,
    hover: Option<(usize, Duration)>,
    rename: Option<&crate::dialog::TextInput>,
    t: &Theme,
) {
    let tab = panel.tab();
    let border = if active { t.accent } else { t.panel_inactive };
    let title_width = usize::from(rect.width.saturating_sub(4));
    let path = panel_title(tab);
    let title = format!(" {} ", fit_left(&path, title_width));
    let title_style = if active {
        Style::default().fg(t.accent).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(t.muted)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border))
        .title(Span::styled(title, title_style))
        .style(base_style(t));
    let width = usize::from(rect.width.saturating_sub(4));
    let mut bottom: Vec<Span<'static>> = Vec::new();
    let mut left = width;
    if tab.has_filter() || tab.filter_open() {
        let color = if tab.filter_open() { t.accent } else { t.muted };
        let cap = if panel.tabs().len() > 1 {
            width / 2
        } else {
            width
        };
        let cursor = if tab.filter_open() { "\u{258f}" } else { "" };
        let text = format!(" Filter: {}{cursor} ", tab.filter());
        let text = truncate(&text, cap);
        left = left.saturating_sub(text.width());
        bottom.push(Span::styled(text, Style::default().fg(color)));
    }
    if panel.tabs().len() > 1 && left > 0 {
        bottom.extend(tab_bar(panel, active, left, t).spans);
    }
    let block = if bottom.is_empty() {
        block
    } else {
        block.title_bottom(Line::from(bottom))
    };
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let [header, body] =
        Layout::vertical([Constraint::Length(HEADER_LINES), Constraint::Min(0)]).areas(inner);
    frame.render_widget(
        Paragraph::new(header_line(usize::from(inner.width), tab.order(), t, view)),
        header,
    );
    if let Some(err) = tab.error() {
        let p = Paragraph::new(safe_name(err).into_owned()).style(base_style(t).fg(t.crit));
        frame.render_widget(p, body);
        return;
    }
    if tab.is_loading() && tab.entry_count() == 0 {
        let p = Paragraph::new("Loading…").style(base_style(t).fg(t.muted));
        frame.render_widget(p, body);
        return;
    }

    let width = usize::from(inner.width);
    let rows = usize::from(inner.height.saturating_sub(HEADER_LINES));
    let end = (tab.scroll() + rows).min(tab.row_count());
    let lines: Vec<Line> = (tab.scroll()..end)
        .filter_map(|i| {
            let row = tab.row(i)?;
            let cursor_style = (i == tab.cursor()).then(|| {
                let bg = if active { t.cursor } else { t.dim };
                Style::default().bg(bg)
            });
            Some(row_line(
                row,
                width,
                t,
                cursor_style,
                tab.is_marked(i),
                view,
                match row {
                    Row::Entry(e) => tab.dir_size(e.name()),
                    Row::Parent => None,
                },
                hover.filter(|h| h.0 == i).map(|h| h.1),
                match row {
                    Row::Entry(e) => tab.git_status(e.name()),
                    Row::Parent => None,
                },
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), body);
    if let Some(input) = rename
        && let Some(cell) = inline_rename_cell(body, tab, view)
    {
        let w = usize::from(cell.width);
        let mut line = input_line(input, w, t, true, false);
        // The first span is the space in front of a dialog input.
        line.spans.remove(0);
        let line = Line::from(line.spans);
        frame.render_widget(Paragraph::new(line), cell);
    }
}

/// The screen cells of the inline rename in the list `body` of a tab.
/// `None` when the cursor row is not visible.
pub fn inline_rename_cell(body: Rect, tab: &crate::panel::Tab, view: &PanelView) -> Option<Rect> {
    let rows = usize::from(body.height);
    let row = tab.cursor().checked_sub(tab.scroll())?;
    if row >= rows {
        return None;
    }
    let (offset, w) = name_cell(view, usize::from(body.width));
    Some(Rect::new(
        body.x + u16::try_from(offset).ok()?,
        body.y + u16::try_from(row).ok()?,
        u16::try_from(w).ok()?,
        1,
    ))
}

/// The start and the width of the cells that the inline rename uses in a
/// row of `width` cells. The cells are the name, without the icon. The
/// classic style adds the extension column.
fn name_cell(view: &PanelView, width: usize) -> (usize, usize) {
    let icon = |w: usize| {
        if view.icons && w > ICON_WIDTH {
            ICON_WIDTH
        } else {
            0
        }
    };
    if view.config.has_columns() {
        let mut x = 0;
        for s in lsd::layout(view.config, width) {
            if s.column == Column::Name {
                let i = icon(s.width);
                return (x + i, s.width - i);
            }
            x += s.width + 1;
        }
        return (0, width);
    }
    let cols = Columns::new(width);
    let i = icon(cols.name);
    let ext = if cols.ext > 0 { 1 + cols.ext } else { 0 };
    (i, cols.name - i + ext)
}

/// The number of lines above the body of the preview: the name, the
/// size, the time and the permissions.
const PREVIEW_HEADER: u16 = 4;

/// Draw the preview panel. It has the border of an inactive panel.
fn draw_preview(frame: &mut Frame, rect: Rect, p: &Preview, view: &PanelView, t: &Theme) {
    let icons = view.icons;
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.panel_inactive))
        .title(Span::styled(" Preview ", Style::default().fg(t.muted)))
        .style(base_style(t));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let Some(e) = &p.entry else {
        return;
    };
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let [header, body] =
        Layout::vertical([Constraint::Length(PREVIEW_HEADER), Constraint::Min(0)]).areas(inner);
    let width = usize::from(inner.width);
    let base = base_style(t);
    let field = |label: &str, value: String| {
        Line::from(vec![
            Span::styled(format!("{label:<6}"), base.fg(t.muted)),
            Span::styled(truncate(&value, width.saturating_sub(6)), base),
        ])
    };
    let size = if e.is_dir_like() {
        "<DIR>".to_string()
    } else {
        group_thousands(e.size())
    };
    let lines = vec![
        Line::from(Span::styled(
            truncate(&e.name().to_string_lossy(), width),
            entry_style(e, t, view),
        )),
        field("Size", size),
        field("Time", date_text(e)),
        field("Mode", mode_string(e.mode())),
    ];
    frame.render_widget(Paragraph::new(lines), header);
    if body.width == 0 || body.height == 0 {
        return;
    }
    let lines = match &p.body {
        Body::Empty => return,
        Body::Error(text) => vec![Line::from(Span::styled(
            truncate(text, width),
            base.fg(t.crit),
        ))],
        Body::File(v) => match (&v.content, v.mode) {
            (Some(c), ViewMode::Text) => text_lines(v, c, body, t),
            (Some(c), ViewMode::Hex) => hex_lines(v, c, body, t),
            (None, _) => return,
        },
        Body::Dir(list) => list
            .iter()
            .skip(p.top)
            .take(usize::from(body.height))
            .map(|e| {
                let style = entry_style(e, t, view);
                let name = |w| Span::styled(truncate(&e.name().to_string_lossy(), w), style);
                if icons && width > ICON_WIDTH {
                    let i = entry_icon(e, view);
                    let glyph = Span::styled(format!("{} ", i.glyph), icon_style(i, style, t));
                    Line::from(vec![glyph, name(width - ICON_WIDTH)])
                } else {
                    Line::from(name(width))
                }
            })
            .collect(),
    };
    frame.render_widget(Paragraph::new(lines), body);
}

/// The widths of the columns of a list. A width of 0 means that the column is hidden.
struct Columns {
    name: usize,
    ext: usize,
    size: usize,
    date: usize,
}

impl Columns {
    fn new(width: usize) -> Self {
        let ext = if width >= 24 { EXT_WIDTH } else { 0 };
        let size = if width >= 34 { SIZE_WIDTH } else { 0 };
        let date = if width >= 50 { DATE_WIDTH } else { 0 };
        let fixed: usize = [ext, size, date]
            .iter()
            .filter(|&&w| w > 0)
            .map(|w| w + 1)
            .sum();
        Self {
            name: width.saturating_sub(fixed).max(1),
            ext,
            size,
            date,
        }
    }
}

fn header_line(width: usize, order: SortOrder, t: &Theme, view: &PanelView) -> Line<'static> {
    if view.config.has_columns() {
        return lsd_header_line(width, order, t, view.config);
    }
    let cols = Columns::new(width);
    let muted = Style::default().fg(t.muted);
    let accent = Style::default().fg(t.accent);
    let arrow = if order.descending { "↓" } else { "↑" };
    let mut spans = Vec::new();
    let mut cell = |label: &str, key: SortKey, w: usize, right: bool, lead: bool| {
        if w == 0 {
            return;
        }
        if lead {
            spans.push(Span::styled(" ", muted));
        }
        let mark = if order.key == key { arrow } else { "" };
        let pad = w.saturating_sub(label.width() + mark.width());
        if right {
            spans.push(Span::styled(" ".repeat(pad), muted));
        }
        spans.push(Span::styled(truncate(label, w), muted));
        spans.push(Span::styled(mark.to_string(), accent));
        if !right {
            spans.push(Span::styled(" ".repeat(pad), muted));
        }
    };
    cell("Name", SortKey::Name, cols.name, false, false);
    cell("Ext", SortKey::Extension, cols.ext, false, true);
    cell("Size", SortKey::Size, cols.size, true, true);
    cell("Date", SortKey::Time, cols.date, false, true);
    Line::from(spans)
}

#[allow(clippy::too_many_arguments)]
fn row_line(
    row: Row<'_>,
    width: usize,
    t: &Theme,
    cursor: Option<Style>,
    marked: bool,
    view: &PanelView,
    dir_size: Option<Option<u64>>,
    marquee: Option<Duration>,
    git: Option<GitStatus>,
) -> Line<'static> {
    // A marked row gets a tinted background on all columns. The cursor
    // background has priority.
    let cursor = cursor.or_else(|| marked.then(|| Style::default().bg(t.marked_bg)));
    if view.config.has_columns() {
        let state = RowState {
            cursor,
            marked,
            dir_size,
            marquee,
            git,
        };
        return lsd_row_line(row, width, t, view, &state);
    }
    let icons = view.icons;
    let cols = Columns::new(width);
    let (show_ext, show_size, show_date) = (cols.ext > 0, cols.size > 0, cols.date > 0);
    let icon = icons.then(|| match row {
        Row::Parent => parent_icon(view),
        Row::Entry(e) => entry_icon(e, view),
    });
    let name_width = if icon.is_some() && cols.name > ICON_WIDTH {
        cols.name - ICON_WIDTH
    } else {
        cols.name
    };

    let (name, ext, size, date, style) = match row {
        Row::Parent => (
            "..".to_string(),
            String::new(),
            "<DIR>".to_string(),
            String::new(),
            Style::default().fg(t.dir).add_modifier(Modifier::BOLD),
        ),
        Row::Entry(e) => {
            let full = safe_name(&e.name().to_string_lossy()).into_owned();
            let (name, ext) = split_name(e, full);
            let size = match dir_size {
                Some(Some(n)) => human_size(n),
                Some(None) => "…".to_string(),
                None => size_text(e),
            };
            (name, ext, size, date_text(e), entry_style(e, t, view))
        }
    };
    let mut text = match marquee {
        Some(elapsed) if name.width() > name_width => scroll_text(&name, name_width, elapsed),
        _ => fit(&name, name_width),
    };
    if show_ext {
        text.push(' ');
        text.push_str(&fit(&ext, EXT_WIDTH));
    }
    let mut line_style = style;
    if marked {
        line_style = line_style.fg(t.marked).add_modifier(Modifier::BOLD);
    }
    if let Some(c) = cursor {
        line_style = line_style.patch(c);
    }
    // The lsd style colors the size and the date. A mark keeps one color.
    let lsd_colors = match row {
        Row::Entry(e) if view.config.style == PanelStyle::Lsd && !marked => {
            let (_, size_color) = lsd_size(e, view.config, dir_size);
            let age = DateAge::of(e.mtime(), std::time::SystemTime::now()).color();
            Some((
                line_style.fg(t.column_color(size_color)),
                line_style.fg(t.column_color(age)),
            ))
        }
        _ => None,
    };
    let (size_style, date_style) = lsd_colors.unwrap_or((line_style, line_style));
    let mut spans = Vec::with_capacity(4);
    if let Some(i) = icon.filter(|_| name_width < cols.name) {
        spans.push(Span::styled(
            format!("{} ", i.glyph),
            icon_style(i, line_style, t),
        ));
    }
    spans.push(Span::styled(text, line_style));
    if show_size {
        spans.push(Span::styled(" ", line_style));
        spans.push(Span::styled(fit_right(&size, SIZE_WIDTH), size_style));
    }
    if show_date {
        spans.push(Span::styled(" ", line_style));
        spans.push(Span::styled(fit(&date, DATE_WIDTH), date_style));
    }
    let mut line = Line::from(spans);
    if let Some(c) = cursor {
        line = line.style(c);
    }
    line
}

/// The parts of a row that change often.
struct RowState {
    cursor: Option<Style>,
    marked: bool,
    dir_size: Option<Option<u64>>,
    marquee: Option<Duration>,
    git: Option<GitStatus>,
}

fn lsd_label(column: Column) -> &'static str {
    match column {
        Column::Permissions => "Perm",
        Column::User => "User",
        Column::Group => "Group",
        Column::Size => "Size",
        Column::Date => "Date",
        Column::Git => "Git",
        Column::Name => "Name",
    }
}

fn lsd_header_line(width: usize, order: SortOrder, t: &Theme, cfg: &PanelConfig) -> Line<'static> {
    let muted = Style::default().fg(t.muted);
    let accent = Style::default().fg(t.accent);
    let arrow = if order.descending { "↓" } else { "↑" };
    let mut spans = Vec::new();
    for (i, s) in lsd::layout(cfg, width).into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", muted));
        }
        let key = match s.column {
            Column::Size => Some(SortKey::Size),
            Column::Date => Some(SortKey::Time),
            Column::Name => Some(SortKey::Name),
            _ => None,
        };
        let label = lsd_label(s.column);
        let mark = if key == Some(order.key) { arrow } else { "" };
        let pad = s.width.saturating_sub(label.width() + mark.width());
        let right = s.column == Column::Size;
        if right {
            spans.push(Span::styled(" ".repeat(pad), muted));
        }
        spans.push(Span::styled(truncate(label, s.width), muted));
        spans.push(Span::styled(mark.to_string(), accent));
        if !right {
            spans.push(Span::styled(" ".repeat(pad), muted));
        }
    }
    Line::from(spans)
}

/// The name of an entry and the target of a link, for example `lib -> /usr/lib`.
fn lsd_name_text(e: &Entry) -> String {
    let mut text = safe_name(&e.name().to_string_lossy()).into_owned();
    if let Some(target) = e.link_target() {
        text.push_str(" -> ");
        text.push_str(&safe_name(&target.to_string_lossy()));
    }
    text
}

fn absolute_date(time: SystemTime) -> String {
    let time: DateTime<Local> = time.into();
    time.format("%Y-%m-%d %H:%M").to_string()
}

fn lsd_size(e: &Entry, cfg: &PanelConfig, dir_size: Option<Option<u64>>) -> (String, ColumnColor) {
    let is_dir = e.kind() == EntryKind::Dir;
    let bytes = match dir_size {
        Some(Some(n)) => n,
        Some(None) => return ("…".into(), ColumnColor::SizeNone),
        None => e.size(),
    };
    let show_dir = is_dir && dir_size.is_none();
    let text = if show_dir {
        "-".to_string()
    } else if cfg.size == SizeFormat::Bytes {
        columns::size_bytes(bytes)
    } else {
        human_size(bytes)
    };
    (text, SizeClass::of(bytes, show_dir).color())
}

/// Cut the text pieces to `width` cells. Put `…` at the end of a cut
/// text. Pad with spaces.
fn fit_pieces(pieces: &[(String, Style)], width: usize) -> Vec<Span<'static>> {
    let total: usize = pieces.iter().map(|p| p.0.width()).sum();
    let mut out = Vec::new();
    if total <= width {
        out.extend(pieces.iter().map(|(s, st)| Span::styled(s.clone(), *st)));
        out.push(Span::raw(" ".repeat(width - total)));
        return out;
    }
    let budget = width.saturating_sub(1);
    let mut used = 0;
    let mut last = Style::default();
    'pieces: for (text, style) in pieces {
        let mut part = String::new();
        for c in text.chars() {
            let w = c.width().unwrap_or(0);
            if used + w > budget {
                if !part.is_empty() {
                    out.push(Span::styled(part, *style));
                }
                last = *style;
                break 'pieces;
            }
            part.push(c);
            used += w;
        }
        last = *style;
        out.push(Span::styled(part, *style));
    }
    if width > 0 {
        out.push(Span::styled("…", last));
        used += 1;
    }
    out.push(Span::raw(" ".repeat(width.saturating_sub(used))));
    out
}

fn lsd_row_line(
    row: Row<'_>,
    width: usize,
    t: &Theme,
    view: &PanelView,
    state: &RowState,
) -> Line<'static> {
    let cfg = view.config;
    let now = SystemTime::now();
    let cursor = state.cursor.unwrap_or_default();
    let col = |c: ColumnColor| Style::default().fg(t.column_color(c)).patch(cursor);
    let entry = match row {
        Row::Entry(e) => Some(e),
        Row::Parent => None,
    };
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, s) in lsd::layout(cfg, width).into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" "));
        }
        let w = s.width;
        let Some(e) = entry else {
            if s.column == Column::Name {
                let style = Style::default()
                    .fg(t.dir)
                    .add_modifier(Modifier::BOLD)
                    .patch(cursor);
                let icon = view.icons.then_some(parent_icon(view));
                let tw = if icon.is_some() && w > ICON_WIDTH {
                    w - ICON_WIDTH
                } else {
                    w
                };
                if let Some(i) = icon.filter(|_| tw < w) {
                    spans.push(Span::styled(
                        format!("{} ", i.glyph),
                        icon_style(i, style, t),
                    ));
                }
                spans.push(Span::styled(fit("..", tw), style));
            } else {
                spans.push(Span::raw(" ".repeat(w)));
            }
            continue;
        };
        match s.column {
            Column::Permissions => match cfg.permissions {
                PermissionsFormat::Text => {
                    let text = columns::permissions_text(e.mode());
                    for c in text.chars().take(w) {
                        spans.push(Span::styled(
                            c.to_string(),
                            col(columns::permission_color(c)),
                        ));
                    }
                }
                PermissionsFormat::Octal => spans.push(Span::styled(
                    fit(&columns::permissions_octal(e.mode()), w),
                    col(ColumnColor::PermRead),
                )),
            },
            Column::User => spans.push(Span::styled(
                fit(&owner::user_label(e.uid()), w),
                col(ColumnColor::User),
            )),
            Column::Group => spans.push(Span::styled(
                fit(&owner::group_label(e.gid()), w),
                col(ColumnColor::Group),
            )),
            Column::Size => {
                let (text, color) = lsd_size(e, cfg, state.dir_size);
                spans.push(Span::styled(fit_right(&text, w), col(color)));
            }
            Column::Date => {
                let absolute = || absolute_date(e.mtime());
                let text = match cfg.date {
                    DateFormat::Absolute => absolute(),
                    DateFormat::Relative => {
                        columns::relative_date(e.mtime(), now).unwrap_or_else(absolute)
                    }
                };
                let color = DateAge::of(e.mtime(), now).color();
                spans.push(Span::styled(fit(&text, w), col(color)));
            }
            Column::Git => match state.git {
                Some(g) => {
                    let [a, b] = g.text();
                    spans.push(Span::styled(a.to_string(), col(g.index.color())));
                    spans.push(Span::styled(b.to_string(), col(g.worktree.color())));
                }
                None => spans.push(Span::raw("  ")),
            },
            Column::Name => {
                let mut style = entry_style(e, t, view);
                if state.marked {
                    style = style.fg(t.marked).add_modifier(Modifier::BOLD);
                }
                let style = style.patch(cursor);
                let icon = view.icons.then(|| entry_icon(e, view));
                let tw = if icon.is_some() && w > ICON_WIDTH {
                    w - ICON_WIDTH
                } else {
                    w
                };
                if let Some(i) = icon.filter(|_| tw < w) {
                    spans.push(Span::styled(
                        format!("{} ", i.glyph),
                        icon_style(i, style, t),
                    ));
                }
                let text = lsd_name_text(e);
                match state.marquee {
                    Some(elapsed) if text.width() > tw => {
                        spans.push(Span::styled(scroll_text(&text, tw, elapsed), style));
                    }
                    _ => {
                        let name = safe_name(&e.name().to_string_lossy()).into_owned();
                        let mut pieces = vec![(name, style)];
                        if let Some(target) = e.link_target() {
                            let target_style = if e.is_broken_link() {
                                col(ColumnColor::LinkBroken)
                            } else {
                                style
                            };
                            pieces.push((" -> ".to_string(), style));
                            pieces.push((
                                safe_name(&target.to_string_lossy()).into_owned(),
                                target_style,
                            ));
                        }
                        spans.extend(fit_pieces(&pieces, tw));
                    }
                }
            }
        }
    }
    let mut line = Line::from(spans);
    if let Some(c) = state.cursor {
        line = line.style(c);
    }
    line
}

/// The time between two steps of the scroll of a long name.
pub const MARQUEE_STEP: Duration = Duration::from_millis(150);
/// The time before a long name starts to scroll.
const MARQUEE_PAUSE: Duration = Duration::from_millis(500);
/// The spaces between the end and the start of a scrolled name.
const MARQUEE_GAP: &str = "   ";

/// True when the name of `e` is too long for the name column of a list
/// with `width` cells.
pub fn name_overflows(e: &Entry, width: usize, icons: bool, cfg: &PanelConfig) -> bool {
    if cfg.has_columns() {
        let w = lsd::name_width(cfg, width);
        let w = if icons && w > ICON_WIDTH {
            w - ICON_WIDTH
        } else {
            w
        };
        return lsd_name_text(e).width() > w;
    }
    let cols = Columns::new(width);
    let name_width = if icons && cols.name > ICON_WIDTH {
        cols.name - ICON_WIDTH
    } else {
        cols.name
    };
    let full = safe_name(&e.name().to_string_lossy()).into_owned();
    split_name(e, full).0.width() > name_width
}

/// Show `width` cells of `s`. The text moves one character to the left
/// for each [`MARQUEE_STEP`] after [`MARQUEE_PAUSE`]. The text repeats.
fn scroll_text(s: &str, width: usize, elapsed: Duration) -> String {
    let s = safe_name(s);
    let chars: Vec<char> = s.chars().chain(MARQUEE_GAP.chars()).collect();
    let step = elapsed.saturating_sub(MARQUEE_PAUSE).as_millis() / MARQUEE_STEP.as_millis();
    let start = usize::try_from(step % chars.len() as u128).unwrap_or(0);
    let mut out = String::new();
    let mut used = 0;
    for &c in chars.iter().cycle().skip(start) {
        let w = c.width().unwrap_or(0);
        if used + w > width {
            break;
        }
        out.push(c);
        used += w;
    }
    out.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
    out
}

/// The icon of an entry. The lsd style uses the icons of lsd.
fn entry_icon(e: &Entry, view: &PanelView) -> icon::Icon {
    if view.config.style == PanelStyle::Lsd {
        tuifile_core::icon_lsd::for_entry(e)
    } else {
        icon::for_entry(e)
    }
}

/// The icon of the parent row `..`.
fn parent_icon(view: &PanelView) -> icon::Icon {
    if view.config.style == PanelStyle::Lsd {
        tuifile_core::icon_lsd::PARENT
    } else {
        icon::PARENT
    }
}

/// The columns of an icon and the space after it.
const ICON_WIDTH: usize = 2;

/// The style of an icon. An icon without a group uses the style of the name.
fn icon_style(i: icon::Icon, name: Style, t: &Theme) -> Style {
    match i.color {
        icon::IconColor::Group(g) => name.fg(t.icon_color(g)),
        icon::IconColor::Name => name,
    }
}

fn split_name(e: &Entry, full: String) -> (String, String) {
    if e.is_dir_like() {
        return (full, String::new());
    }
    match e.extension() {
        Some(ext) if !ext.is_empty() => {
            let ext = ext.to_string_lossy().into_owned();
            let stem = full[..full.len() - ext.len() - 1].to_string();
            (stem, ext)
        }
        _ => (full, String::new()),
    }
}

/// The style of the name of `e`. A directory is bold.
fn entry_style(e: &Entry, t: &Theme, view: &PanelView) -> Style {
    let color = match name_class(e, view.groups, view.file_colors) {
        NameClass::Crit => t.crit,
        NameClass::Muted => t.muted,
        NameClass::Dir => t.dir,
        NameClass::Symlink => t.symlink,
        NameClass::User(GroupColor::Rgb(c)) => Color::Rgb(c.0, c.1, c.2),
        NameClass::User(GroupColor::Icon(g)) | NameClass::Group(g) => t.icon_color(g),
        NameClass::User(GroupColor::Fg) | NameClass::Fg => t.fg,
        NameClass::Exec => t.exec,
    };
    let style = Style::default().fg(color);
    if e.kind() == EntryKind::Dir {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    }
}

/// The settings of the config that the drawing of the panels uses.
pub struct PanelView<'a> {
    /// The section `[panel]` of the config.
    pub config: &'a PanelConfig,
    /// The compiled file groups.
    pub groups: &'a FileGroups,
    /// Use the file groups and the icon groups for the colors of the names.
    pub file_colors: bool,
    /// Show an icon in front of each name.
    pub icons: bool,
}

fn size_text(e: &Entry) -> String {
    match e.kind() {
        EntryKind::Dir => "<DIR>".to_string(),
        EntryKind::Symlink if e.is_dir_like() => "<LNK>".to_string(),
        _ => human_size(e.size()),
    }
}

fn date_text(e: &Entry) -> String {
    let time: DateTime<Local> = e.mtime().into();
    time.format("%Y-%m-%d %H:%M").to_string()
}

pub fn status_size(bytes: u64) -> String {
    if bytes < 1000 {
        format!("{bytes} B")
    } else {
        human_size(bytes)
    }
}

pub use tuifile_core::size::human_size;

/// Cut `s` to `width` columns. Put `…` at the end of a cut string. Pad with spaces.
fn fit(s: &str, width: usize) -> String {
    let mut out = truncate(s, width);
    let used = out.width();
    out.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
    out
}

fn fit_right(s: &str, width: usize) -> String {
    let out = truncate(s, width);
    let pad = width.saturating_sub(out.width());
    format!("{}{out}", " ".repeat(pad))
}

fn truncate(s: &str, width: usize) -> String {
    let s = &*safe_name(s);
    if s.width() <= width {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    if width > 0 {
        out.push('…');
    }
    out
}

/// Cut `s` from the left to `width` columns. Put `…` at the start of a cut string.
fn fit_left(s: &str, width: usize) -> String {
    let s = &*safe_name(s);
    if s.width() <= width {
        return s.to_string();
    }
    let mut tail: Vec<char> = Vec::new();
    let mut used = 0;
    for c in s.chars().rev() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        tail.push(c);
        used += w;
    }
    tail.push('…');
    tail.into_iter().rev().collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn scroll_text_moves_after_the_pause() {
        let ms = Duration::from_millis;
        assert_eq!(scroll_text("abcdef", 4, ms(0)), "abcd");
        assert_eq!(scroll_text("abcdef", 4, ms(400)), "abcd");
        assert_eq!(scroll_text("abcdef", 4, ms(500 + 150)), "bcde");
        assert_eq!(scroll_text("abcdef", 4, ms(500 + 4 * 150)), "ef  ");
        assert_eq!(scroll_text("abcdef", 4, ms(500 + 7 * 150)), "  ab");
        assert_eq!(scroll_text("abcdef", 4, ms(500 + 9 * 150)), "abcd");
    }

    #[test]
    fn scroll_text_keeps_the_width_with_wide_characters() {
        let s = scroll_text("日本語の名前", 5, Duration::ZERO);
        assert_eq!(s.width(), 5);
    }

    #[test]
    fn input_position_maps_columns_to_characters() {
        let input = crate::dialog::TextInput::new("a漢b");
        let at = |col| input_position(&input, false, 20, col);
        assert_eq!(
            [at(0), at(1), at(2), at(3), at(4), at(9)],
            [0, 1, 1, 2, 3, 3]
        );
        // The cursor at the end scrolls a long text to the left.
        let long = crate::dialog::TextInput::new("0123456789");
        assert_eq!(input_position(&long, false, 5, 0), 6);
    }

    #[test]
    fn input_line_shows_the_selection() {
        let t = Theme::phosphor();
        let mut input = crate::dialog::TextInput::new("abcd");
        input.set_cursor(1, false);
        input.set_cursor(3, true);
        let line = input_line(&input, 6, &t, true, false);
        let texts: Vec<&str> = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(texts, [" ", "a", "bc", "d", "  "]);
        assert_eq!(line.spans[2].style.bg, Some(t.accent));
    }

    #[test]
    fn secret_input_shows_stars() {
        let t = Theme::phosphor();
        let input = crate::dialog::TextInput::new("pässword");
        let shown = |secret| -> String {
            input_line(&input, 20, &t, true, secret)
                .spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect()
        };
        assert!(shown(false).contains("pässword"));
        let hidden = shown(true);
        assert!(!hidden.contains('p') && !hidden.contains('ä'));
        assert!(hidden.contains("********"));
        assert_eq!(input.text(), "pässword");
    }

    #[test]
    fn wrap_breaks_at_spaces() {
        assert_eq!(wrap("aaa bbb ccc", 7), ["aaa bbb", "ccc"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4), [""]);
        assert_eq!(wrap("  ab cd", 5), ["  ab", "  cd"]);
    }

    #[test]
    fn form_layout_has_room_for_fields_and_buttons() {
        use crate::dialog::{Button, Field, Purpose};
        let d = Dialog::form(
            "Find",
            vec![],
            vec![Field::new("Name", "*"), Field::new("Text", "")],
            &[
                Button {
                    label: "Find",
                    hotkey: 'f',
                },
                Button {
                    label: "Cancel",
                    hotkey: 'c',
                },
            ],
            Purpose::Notice,
        );
        let l = DialogLayout::new(Rect::new(0, 0, 80, 24), &d);
        // The border, two lines for each field, one empty line, the buttons.
        assert_eq!(l.rect.height, 2 + 4 + 2);
        assert_eq!(l.button_at(l.buttons[0].x, l.buttons[0].y), Some(0));
        assert!(l.buttons[1].y < l.rect.bottom());
    }

    #[test]
    fn checkbox_takes_one_row() {
        use crate::dialog::{Purpose, transfer_field as f};
        use tuifile_core::ops::Mode;
        let purpose = Purpose::Transfer {
            mode: Mode::Copy,
            sources: vec![],
        };
        let d = Dialog::transfer("Copy", "Copy a to:", "/t", Mode::Copy, purpose);
        let l = DialogLayout::new(Rect::new(0, 0, 80, 30), &d);
        // The border, the prompt, two text fields, four checkboxes, one
        // empty line and the buttons.
        assert_eq!(l.rect.height, 2 + 1 + 4 + 4 + 2);
        assert_eq!(l.inputs[f::MASK].y, l.inputs[f::DEST].y + 2);
        assert_eq!(l.inputs[f::OWNER].y, l.inputs[f::MASK].y + 1);
        assert_eq!(l.inputs[f::FOLLOW].y, l.inputs[f::OWNER].y + 3);
        assert_eq!(
            l.input_at(l.inputs[f::TIMES].x, l.inputs[f::TIMES].y),
            Some(f::TIMES)
        );
        assert!(l.inputs[f::FOLLOW].y < l.buttons[0].y);
    }

    #[test]
    fn fitting() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit_right("1K", 4), "  1K");
        assert_eq!(fit_left("/a/b/cdef", 5), "…cdef");
        assert_eq!(fit_left("/a", 5), "/a");
    }

    #[test]
    fn mode_and_thousands() {
        assert_eq!(mode_string(0o040755), "drwxr-xr-x");
        assert_eq!(mode_string(0o100644), "-rw-r--r--");
        assert_eq!(mode_string(0o120777), "lrwxrwxrwx");
        assert_eq!(mode_string(0o104755), "-rwsr-xr-x");
        assert_eq!(mode_string(0o041777), "drwxrwxrwt");
        assert_eq!(mode_string(0o102644), "-rw-r-Sr--");
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1234567), "1,234,567");
    }

    #[test]
    fn rows_for_height() {
        assert_eq!(list_rows(24), 17);
        assert_eq!(list_rows(2), 1);
    }

    use ratatui::{Terminal, backend::TestBackend};
    use std::ffi::OsStr;

    fn app_with_entries() -> App {
        let (mut app, _rx) = App::new("/tmp".into());
        for panel in &mut app.panels {
            let tab = panel.tab_mut();
            let g = tab.begin_load(false);
            let batch: Vec<Entry> = (0..100)
                .map(|i| {
                    Entry::new(
                        Box::<OsStr>::from(OsStr::new(&format!("file{i:03}.txt"))),
                        if i % 10 == 0 {
                            EntryKind::Dir
                        } else {
                            EntryKind::File
                        },
                        i * 1000,
                        1_700_000_000,
                        0,
                        0o644,
                    )
                })
                .collect();
            tab.apply_batch(g, batch, false);
            tab.finish_load(g);
            tab.move_cursor(50);
        }
        app
    }

    fn screen(term: &Terminal<TestBackend>) -> String {
        term.backend().to_string()
    }

    #[test]
    fn tab_bar_shows_in_the_bottom_border() {
        use tuifile_core::Location;
        let mut app = app_with_entries();
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(!screen(&term).contains("1:tmp"));
        app.panels[0].open_tab(crate::panel::Tab::new(Location::local("/usr/share")));
        term.draw(|f| draw(f, &app)).unwrap();
        let text = screen(&term);
        let line = text.lines().find(|l| l.contains("1:tmp")).expect("tab bar");
        assert!(line.contains("2:share"), "{line}");
        // A narrow panel keeps the label of the active tab.
        for _ in 0..8 {
            app.panels[0].open_tab(crate::panel::Tab::new(Location::local("/usr")));
        }
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(screen(&term).contains("10:usr"));
    }

    #[test]
    fn sync_view_draws_rows_and_the_footer() {
        use tuifile_core::Location;
        use tuifile_core::sync::{
            Direction, SyncAction, SyncOptions, SyncPlan, SyncRow, SyncState, WalkOptions,
        };
        let e = |name: &str| {
            Entry::new(
                Box::<OsStr>::from(OsStr::new(name)),
                EntryKind::File,
                2048,
                1_700_000_000,
                0,
                0o644,
            )
        };
        let rows = vec![
            SyncRow {
                path: "a.txt".into(),
                left: Some(e("a.txt")),
                right: None,
                state: SyncState::LeftOnly,
                action: SyncAction::CopyRight,
            },
            SyncRow {
                path: "b.txt".into(),
                left: None,
                right: Some(e("b.txt")),
                state: SyncState::RightOnly,
                action: SyncAction::DeleteRight,
            },
        ];
        let settings = crate::syncview::SyncSettings {
            opts: SyncOptions {
                method: tuifile_core::compare::Method::Time,
                direction: Direction::LeftToRight,
                delete: true,
            },
            walk: WalkOptions::default(),
            verify: false,
        };
        let mut app = app_with_entries();
        app.syncview = Some(SyncPreview::new(
            settings,
            Location::local("/l"),
            Location::local("/r"),
            [true, true],
            SyncPlan {
                rows,
                ..SyncPlan::default()
            },
        ));
        let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let text = screen(&term);
        assert!(text.contains("Synchronize: /l"), "{text}");
        assert!(text.contains("a.txt"));
        assert!(text.contains("→"));
        assert!(text.contains("×→"));
        assert!(text.contains("1 copies, 1 deletes"), "{text}");
        assert!(text.contains("1 Equal[ ]"));
        for (w, h) in [(0, 0), (10, 5), (19, 7), (40, 8), (60, 12)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
        }
    }

    #[test]
    fn no_panic_at_any_size() {
        let mut app = app_with_entries();
        let mut sizes: Vec<(u16, u16)> = Vec::new();
        // All small sizes, then a coarser grid. A full grid is slow in a debug build.
        for w in 0..=130 {
            for h in 0..=40 {
                if (w <= 60 && h <= 20) || (w % 3 == 0 && h % 3 == 0) {
                    sizes.push((w, h));
                }
            }
        }
        sizes.extend([(300, 100), (500, 3), (3, 500), (200, 60), (1000, 1)]);
        for (w, h) in sizes {
            app.set_terminal_height(h);
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
            for id in 0..2 {
                let tab = app.panels[id].tab();
                let rows = app.list_rows;
                assert!(rows >= 1);
                assert!(tab.cursor() >= tab.scroll(), "{w}x{h}");
                assert!(tab.cursor() < tab.scroll() + rows, "{w}x{h}");
                assert!(tab.scroll() + rows <= tab.row_count().max(rows), "{w}x{h}");
            }
        }
    }

    #[test]
    fn small_terminal_shows_only_the_message() {
        let app = app_with_entries();
        let mut term = Terminal::new(TestBackend::new(39, 20)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let s = screen(&term);
        assert!(s.contains("Terminal too small"), "{s}");
        assert!(!s.contains("file"), "{s}");
        let mut term = Terminal::new(TestBackend::new(60, 7)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(screen(&term).contains("Terminal too small"));
        let mut term = Terminal::new(TestBackend::new(10, 3)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(screen(&term).contains("Terminal t"));
        let mut term = Terminal::new(TestBackend::new(40, 8)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(!screen(&term).contains("Terminal too small"));
    }

    #[test]
    fn paging_with_few_rows() {
        let mut app = app_with_entries();
        app.set_terminal_height(0);
        for a in [
            crate::action::Action::PageDown,
            crate::action::Action::PageUp,
            crate::action::Action::CursorEnd,
            crate::action::Action::CursorHome,
        ] {
            app.handle_action(a);
        }
        assert_eq!(app.panels[0].tab().cursor(), 0);
    }

    #[test]
    fn rename_areas_find_the_focus() {
        let a = RenameAreas::new(Rect::new(0, 0, 100, 30)).expect("areas");
        let x = a.inner.x;
        let at = |dx: u16, r: Rect| a.focus_at(x + dx, r.y);
        assert_eq!(at(20, a.fields[0]), Some(mr::FOCUS_PATTERN));
        assert_eq!(at(20, a.fields[2]), Some(mr::FOCUS_REPLACE));
        assert_eq!(at(15, a.fields[3]), Some(mr::FOCUS_REGEX));
        assert_eq!(at(30, a.fields[3]), Some(mr::FOCUS_CASE));
        assert_eq!(at(16, a.fields[4]), Some(mr::FOCUS_START));
        assert_eq!(at(30, a.fields[4]), Some(mr::FOCUS_STEP));
        assert_eq!(at(42, a.fields[4]), Some(mr::FOCUS_DIGITS));
        let start = a.inner.width.saturating_sub(RENAME_BUTTONS_WIDTH) / 2;
        assert_eq!(at(start + 2, a.buttons), Some(mr::FOCUS_RENAME));
        assert_eq!(at(start + 15, a.buttons), Some(mr::FOCUS_CANCEL));
        assert_eq!(at(0, a.buttons), None);
        assert_eq!(at(0, a.list), None);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod safe_tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn view<'a>(c: &'a PanelConfig, g: &'a FileGroups, icons: bool) -> PanelView<'a> {
        PanelView {
            config: c,
            groups: g,
            file_colors: false,
            icons,
        }
    }

    #[test]
    fn the_lsd_style_uses_the_icons_of_lsd() {
        let g = FileGroups::default();
        let e = Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new("main.rs")),
            EntryKind::File,
            1,
            0,
            0,
            0o100644,
        );
        let classic = PanelConfig::default();
        let lsd = PanelConfig {
            style: PanelStyle::Lsd,
            ..PanelConfig::default()
        };
        assert_eq!(entry_icon(&e, &view(&classic, &g, true)).glyph, '\u{e7a8}');
        assert_eq!(entry_icon(&e, &view(&lsd, &g, true)).glyph, '\u{e68b}');
    }

    #[test]
    fn row_line_has_no_control_character() {
        let t = Theme::phosphor();
        let e = Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new("a\x1b[31m\u{9b}\u{202e}b.txt")),
            EntryKind::File,
            1,
            0,
            0,
            0o644,
        );
        let (c, g) = (PanelConfig::default(), FileGroups::default());
        let line = row_line(
            Row::Entry(&e),
            60,
            &t,
            None,
            false,
            &view(&c, &g, false),
            None,
            None,
            None,
        );
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(text.contains("a·[31m"));
        assert!(!text.chars().any(tuifile_core::display::is_unsafe));
    }

    fn lsd_config(columns: &[Column]) -> PanelConfig {
        PanelConfig {
            style: PanelStyle::Lsd,
            columns: columns.to_vec(),
            ..PanelConfig::default()
        }
    }

    fn text_of(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn lsd_row_shows_the_columns_and_the_link_target() {
        let t = Theme::phosphor();
        let e = Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new("lib")),
            EntryKind::Symlink,
            4300,
            0,
            0,
            0o120777,
        )
        .with_link(
            Some(Box::<std::ffi::OsStr>::from("/usr/lib".as_ref())),
            true,
        );
        let c = lsd_config(&[Column::Permissions, Column::Size, Column::Git, Column::Name]);
        let g = FileGroups::default();
        let v = view(&c, &g, false);
        let git = Some(GitStatus {
            index: tuifile_core::git::GitState::Modified,
            worktree: tuifile_core::git::GitState::Clean,
        });
        let line = row_line(Row::Entry(&e), 60, &t, None, false, &v, None, None, git);
        let text = text_of(&line);
        assert_eq!(line.width(), 60);
        assert!(text.starts_with("lrwxrwxrwx"));
        assert!(text.contains("4.2K"));
        assert!(text.contains("M-"));
        assert!(text.contains("lib -> /usr/lib"));
        let m = line.spans.iter().find(|s| s.content == "M").unwrap();
        assert_eq!(m.style.fg, Some(t.column_color(ColumnColor::GitModified)));
    }

    #[test]
    fn lsd_parent_row_shows_only_the_name() {
        let t = Theme::phosphor();
        let c = lsd_config(&[Column::Permissions, Column::Size, Column::Name]);
        let g = FileGroups::default();
        let line = row_line(
            Row::Parent,
            60,
            &t,
            None,
            false,
            &view(&c, &g, false),
            None,
            None,
            None,
        );
        let text = text_of(&line);
        assert_eq!(line.width(), 60);
        assert_eq!(text.trim(), "..");
    }

    #[test]
    fn lsd_name_overflow_uses_the_remaining_width() {
        let c = lsd_config(&[Column::Permissions, Column::Name]);
        let long = Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new("a_very_long_file_name.txt")),
            EntryKind::File,
            1,
            0,
            0,
            0o644,
        );
        assert!(name_overflows(&long, 30, false, &c));
        assert!(!name_overflows(&long, 60, false, &c));
    }

    #[test]
    fn fit_pieces_cuts_with_an_ellipsis() {
        let s = Style::default();
        let spans = fit_pieces(&[("abcdef".into(), s), (" -> xyz".into(), s)], 8);
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "abcdef …");
        assert_eq!(text.width(), 8);
    }

    #[test]
    fn row_line_shows_the_icon_in_front_of_the_name() {
        let t = Theme::phosphor();
        let e = Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new("main.rs")),
            EntryKind::File,
            1,
            0,
            0,
            0o644,
        );
        let (c, g) = (PanelConfig::default(), FileGroups::default());
        let v = view(&c, &g, false);
        let plain = row_line(Row::Entry(&e), 60, &t, None, false, &v, None, None, None);
        let v = view(&c, &g, true);
        let line = row_line(Row::Entry(&e), 60, &t, None, false, &v, None, None, None);
        assert_eq!(line.width(), plain.width());
        assert_eq!(line.spans[0].content, "\u{e7a8} ");
        assert_eq!(
            line.spans[0].style.fg,
            Some(t.icon_color(icon::IconGroup::Code))
        );
        assert!(line.spans[1].content.starts_with("main "));
    }

    #[test]
    fn buffer_is_sanitized() {
        let mut term = Terminal::new(TestBackend::new(10, 1)).unwrap();
        term.draw(|f| {
            f.render_widget(Paragraph::new("a\u{202e}b\u{9b}c"), f.area());
            sanitize_buffer(f.buffer_mut());
        })
        .unwrap();
        let text: String = term
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(!text.chars().any(tuifile_core::display::is_unsafe));
    }
}
