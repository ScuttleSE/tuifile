//! Drawing. These functions only read the state.

use ratatui::{
    Frame,
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Borders, Paragraph},
};

use crate::app::App;

/// Draw the whole screen.
pub fn draw(frame: &mut Frame, app: &App) {
    let t = &app.theme;
    let mut base = Style::default().fg(t.fg);
    if let Some(bg) = t.bg {
        base = base.bg(bg);
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .title(" tuifile ".fg(t.accent).bold())
        .style(base);
    let action = match app.last_action {
        Some(a) => format!("{a:?}"),
        None => "none".to_string(),
    };
    let lines = vec![
        Line::from(app.start_dir.display().to_string()),
        Line::from(format!("Last action: {action}")).style(Style::default().fg(t.muted)),
    ];
    frame.render_widget(Paragraph::new(lines).block(block), frame.area());
}
