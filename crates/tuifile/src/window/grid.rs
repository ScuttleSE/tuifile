//! The grid backend. It keeps the cells in memory and gives them to the window.

use super::paint::Palette;
use std::{
    io,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

use ratatui::{
    backend::{Backend, ClearType, WindowSize},
    buffer::{Buffer, Cell},
    layout::{Position, Rect, Size},
};

/// A snapshot of the screen. It has one cell for each column and row.
#[derive(Debug, Clone)]
pub struct Grid {
    /// The cells.
    pub buffer: Buffer,
}

/// The data that the window thread and the application thread share.
#[derive(Debug)]
pub struct Shared {
    frame: Mutex<Option<Arc<Grid>>>,
    size: AtomicU32,
    palette: Mutex<Option<Palette>>,
    /// The font size of the config in points, as the bits of an `f32`.
    /// Zero until the application sets it.
    font_size: AtomicU32,
}

impl Shared {
    /// Make the shared data for a screen of `cols` by `rows` cells.
    pub fn new(cols: u16, rows: u16) -> Arc<Self> {
        Arc::new(Self {
            frame: Mutex::new(None),
            size: AtomicU32::new(pack(cols, rows)),
            palette: Mutex::new(None),
            font_size: AtomicU32::new(0),
        })
    }

    /// Set the default colors of the window. The theme gives them.
    pub fn set_palette(&self, palette: Palette) {
        *self.palette.lock().unwrap_or_else(PoisonError::into_inner) = Some(palette);
    }

    /// The default colors of the window. `None` before the application sets them.
    pub fn palette(&self) -> Option<Palette> {
        *self.palette.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Set the font size of the config in points.
    pub fn set_font_size(&self, size: f32) {
        self.font_size.store(size.to_bits(), Ordering::Relaxed);
    }

    /// The font size of the config. `None` before the application sets it.
    pub fn font_size(&self) -> Option<f32> {
        Some(f32::from_bits(self.font_size.load(Ordering::Relaxed))).filter(|s| *s > 0.0)
    }

    /// Tell the new size of the window in cells.
    pub fn set_size(&self, cols: u16, rows: u16) {
        self.size.store(pack(cols, rows), Ordering::Relaxed);
    }

    /// The last size of the window in cells, as columns and rows.
    pub fn size(&self) -> (u16, u16) {
        let v = self.size.load(Ordering::Relaxed);
        ((v >> 16) as u16, (v & 0xffff) as u16)
    }

    /// The newest snapshot of the screen. `None` before the first frame.
    pub fn latest(&self) -> Option<Arc<Grid>> {
        self.frame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn publish(&self, grid: Arc<Grid>) {
        *self.frame.lock().unwrap_or_else(PoisonError::into_inner) = Some(grid);
    }
}

fn pack(cols: u16, rows: u16) -> u32 {
    (u32::from(cols) << 16) | u32::from(rows)
}

/// A ratatui backend for a window.
///
/// `flush` publishes a snapshot of the cells and calls the notify
/// function. The notify function asks the window to paint again. The
/// cursor is always hidden.
pub struct GridBackend {
    shared: Arc<Shared>,
    buffer: Buffer,
    notify: Box<dyn Fn() + Send>,
}

impl GridBackend {
    /// Make a backend. `notify` runs after each published frame.
    pub fn new(shared: Arc<Shared>, notify: impl Fn() + Send + 'static) -> Self {
        let (cols, rows) = shared.size();
        Self {
            shared,
            buffer: Buffer::empty(Rect::new(0, 0, cols, rows)),
            notify: Box::new(notify),
        }
    }
}

impl Backend for GridBackend {
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let area = self.buffer.area;
        for (x, y, cell) in content {
            if x < area.width && y < area.height {
                self.buffer[(x, y)] = cell.clone();
            }
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(Position::new(0, 0))
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, _position: P) -> io::Result<()> {
        Ok(())
    }

    /// Clear the cells. The buffer gets the current size of the window.
    fn clear(&mut self) -> io::Result<()> {
        let (cols, rows) = self.shared.size();
        self.buffer = Buffer::empty(Rect::new(0, 0, cols, rows));
        Ok(())
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        match clear_type {
            ClearType::All => self.clear(),
            _ => Ok(()),
        }
    }

    fn size(&self) -> io::Result<Size> {
        let (cols, rows) = self.shared.size();
        Ok(Size::new(cols, rows))
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        let (cols, rows) = self.shared.size();
        Ok(WindowSize {
            columns_rows: Size::new(cols, rows),
            pixels: Size::new(0, 0),
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.shared.publish(Arc::new(Grid {
            buffer: self.buffer.clone(),
        }));
        (self.notify)();
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use ratatui::{Terminal, style::Color, style::Style, widgets::Paragraph};

    use super::*;

    #[test]
    fn font_size_is_none_until_set() {
        let shared = Shared::new(20, 5);
        assert_eq!(shared.font_size(), None);
        shared.set_font_size(18.0);
        assert_eq!(shared.font_size(), Some(18.0));
    }

    #[test]
    fn draw_publishes_a_snapshot() {
        let shared = Shared::new(20, 5);
        let calls = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&calls);
        let backend = GridBackend::new(Arc::clone(&shared), move || {
            c.fetch_add(1, Ordering::Relaxed);
        });
        let mut term = Terminal::new(backend).unwrap();
        assert!(shared.latest().is_none());
        term.draw(|f| {
            f.render_widget(
                Paragraph::new("hello").style(Style::default().fg(Color::Red)),
                f.area(),
            );
        })
        .unwrap();
        let grid = shared.latest().unwrap();
        assert_eq!(grid.buffer.area, Rect::new(0, 0, 20, 5));
        assert_eq!(grid.buffer[(0, 0)].symbol(), "h");
        assert_eq!(grid.buffer[(4, 0)].symbol(), "o");
        assert_eq!(grid.buffer[(0, 0)].fg, Color::Red);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn resize_follows_the_window() {
        let shared = Shared::new(10, 3);
        let mut term = Terminal::new(GridBackend::new(Arc::clone(&shared), || {})).unwrap();
        term.draw(|f| f.render_widget(Paragraph::new("ab"), f.area()))
            .unwrap();
        assert_eq!(shared.latest().unwrap().buffer.area.width, 10);
        shared.set_size(30, 8);
        term.draw(|f| f.render_widget(Paragraph::new("xy"), f.area()))
            .unwrap();
        let grid = shared.latest().unwrap();
        assert_eq!(grid.buffer.area, Rect::new(0, 0, 30, 8));
        assert_eq!(grid.buffer[(1, 0)].symbol(), "y");
        assert_eq!(shared.size(), (30, 8));
    }
}
