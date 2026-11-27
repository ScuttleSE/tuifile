//! Mouse inputs and the conversion of mouse inputs to actions.
//!
//! The terminal and the window send [`MouseInput`] values in character
//! cells. [`action`] finds the action for an input from the screen
//! areas. Widgets do not read mouse inputs directly.

use std::time::{Duration, Instant};

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use tuifile_core::config::PanelConfig;

use crate::{
    action::Action,
    panel::Tab,
    ui::{self, Areas},
};

/// The longest time between the two clicks of a double click.
pub const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// The number of rows that one step of the wheel scrolls.
pub const WHEEL_ROWS: isize = 3;

/// The type of a mouse input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseKind {
    /// The user pushed the left button.
    Left,
    /// The user pushed the right button.
    Right,
    /// The user moved the mouse with the right button down.
    RightDrag,
    /// The user released the right button.
    RightUp,
    /// The user moved the mouse with the left button down.
    LeftDrag,
    /// The user released the left button.
    LeftUp,
    /// The user turned the wheel one step up.
    WheelUp,
    /// The user turned the wheel one step down.
    WheelDown,
    /// The pointer moved to a different cell without a button down.
    Move,
}

/// A mouse input at a character cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseInput {
    /// The type of the input.
    pub kind: MouseKind,
    /// The column of the cell.
    pub col: u16,
    /// The row of the cell.
    pub row: u16,
}

impl MouseInput {
    /// Convert a terminal mouse event. Events that the program does not use give `None`.
    pub fn from_crossterm(e: MouseEvent) -> Option<Self> {
        let kind = match e.kind {
            MouseEventKind::Down(MouseButton::Left) => MouseKind::Left,
            MouseEventKind::Down(MouseButton::Right) => MouseKind::Right,
            MouseEventKind::Drag(MouseButton::Right) => MouseKind::RightDrag,
            MouseEventKind::Up(MouseButton::Right) => MouseKind::RightUp,
            MouseEventKind::Drag(MouseButton::Left) => MouseKind::LeftDrag,
            MouseEventKind::Up(MouseButton::Left) => MouseKind::LeftUp,
            MouseEventKind::ScrollUp => MouseKind::WheelUp,
            MouseEventKind::ScrollDown => MouseKind::WheelDown,
            MouseEventKind::Moved => MouseKind::Move,
            _ => return None,
        };
        Some(Self {
            kind,
            col: e.column,
            row: e.row,
        })
    }

    fn position(self) -> Position {
        Position::new(self.col, self.row)
    }
}

/// Finds double clicks. It keeps the time and the cell of the last left click.
#[derive(Debug, Default)]
pub struct ClickTracker {
    last: Option<(Instant, u16, u16)>,
}

impl ClickTracker {
    /// Record a left click. Return true when the click completes a double click.
    ///
    /// A double click is two clicks on the same cell in [`DOUBLE_CLICK`].
    /// The third click starts a new double click.
    pub fn click(&mut self, col: u16, row: u16, now: Instant) -> bool {
        let double = self.last.is_some_and(|(t, c, r)| {
            c == col && r == row && now.saturating_duration_since(t) <= DOUBLE_CLICK
        });
        self.last = if double { None } else { Some((now, col, row)) };
        double
    }
}

/// The row index of a tab at a screen line of a list, if the row exists.
fn row_at(list: Rect, tab: &Tab, y: u16) -> Option<usize> {
    let row = tab.scroll() + usize::from(y - list.y);
    (row < tab.row_count()).then_some(row)
}

/// The panel and the row of an entry row at the position of an input.
pub fn row_target(areas: &Areas, tabs: [&Tab; 2], input: MouseInput) -> Option<(usize, usize)> {
    let pos = input.position();
    let panel = areas.lists.iter().position(|r| r.contains(pos))?;
    row_at(areas.lists[panel], tabs[panel], input.row).map(|row| (panel, row))
}

/// The state of a drag with the right button: the panel, the mark state
/// and the last row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkDrag {
    /// The panel where the drag started.
    pub panel: usize,
    /// True when the drag sets marks. False when it removes marks.
    pub on: bool,
    /// The row of the last step.
    pub row: usize,
}

/// The row under the pointer and the time when the pointer came to it.
/// A long name in this row scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hover {
    /// The panel.
    pub panel: usize,
    /// The row in the panel.
    pub row: usize,
    /// The time when the pointer came to the row.
    pub since: Instant,
}

/// The state of a drag of entries with the left button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryDrag {
    /// The cell where the user pushed the button.
    pub origin: (u16, u16),
    /// The paths of the dragged entries. The list is empty until the
    /// pointer moves to a different cell.
    pub paths: Vec<std::path::PathBuf>,
}

/// Find the action of a mouse input on the panels.
///
/// `double` is true when the input is the second click of a double click.
pub fn action(
    areas: &Areas,
    tabs: [&Tab; 2],
    panel_config: &PanelConfig,
    input: MouseInput,
    double: bool,
) -> Option<Action> {
    let pos = input.position();
    let click = matches!(input.kind, MouseKind::Left);
    if areas.keys.contains(pos) {
        let n = ui::function_key_at(input.col - areas.keys.x, areas.keys.width)?;
        return click.then_some(Action::FunctionKey(n + 1));
    }
    if let Some(panel) = areas.headers.iter().position(|r| r.contains(pos))
        && click
    {
        let h = areas.headers[panel];
        return Some(
            match ui::column_at(input.col - h.x, h.width, panel_config) {
                Some(key) => Action::SortColumn { panel, key },
                None => Action::ActivatePanel(panel),
            },
        );
    }
    let panel = areas.panels.iter().position(|r| r.contains(pos))?;
    let list = areas.lists[panel];
    let row = if list.contains(pos) {
        row_at(list, tabs[panel], input.row)
    } else {
        None
    };
    match (input.kind, row) {
        (MouseKind::WheelUp, _) => Some(Action::Scroll {
            panel,
            delta: -WHEEL_ROWS,
        }),
        (MouseKind::WheelDown, _) => Some(Action::Scroll {
            panel,
            delta: WHEEL_ROWS,
        }),
        (MouseKind::Left, Some(row)) if double => Some(Action::OpenRow { panel, row }),
        (MouseKind::Left, Some(row)) => Some(Action::ClickRow { panel, row }),
        (MouseKind::Right, Some(row)) => Some(Action::MarkRow { panel, row }),
        (MouseKind::Left | MouseKind::Right, None) => Some(Action::ActivatePanel(panel)),
        // The app keeps the state of a drag. See `MarkDrag` and `EntryDrag`.
        (
            MouseKind::RightDrag
            | MouseKind::RightUp
            | MouseKind::LeftDrag
            | MouseKind::LeftUp
            | MouseKind::Move,
            _,
        ) => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use tuifile_core::{Entry, EntryKind, Location};

    fn tab(n: usize) -> Tab {
        let mut t = Tab::new(Location::local(std::path::PathBuf::from("/x")));
        let g = t.begin_load(false);
        let batch = (0..n)
            .map(|i| {
                Entry::new(
                    Box::<OsStr>::from(OsStr::new(&format!("f{i:03}"))),
                    EntryKind::File,
                    1,
                    0,
                    0,
                    0o644,
                )
            })
            .collect();
        t.apply_batch(g, batch, false);
        t.finish_load(g);
        t.run_sort_jobs(false);
        t
    }

    fn at(kind: MouseKind, col: u16, row: u16) -> MouseInput {
        MouseInput { kind, col, row }
    }

    #[test]
    fn clicks_on_rows() {
        let areas = Areas::new(Rect::new(0, 0, 100, 30)).unwrap();
        let (left, right) = (tab(5), tab(50));
        let tabs = [&left, &right];
        // Line 3 is the first row of the list: the row "..".
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::Left, 3, 3),
            false,
        );
        assert_eq!(a, Some(Action::ClickRow { panel: 0, row: 0 }));
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::Left, 60, 5),
            true,
        );
        assert_eq!(a, Some(Action::OpenRow { panel: 1, row: 2 }));
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::Right, 60, 6),
            false,
        );
        assert_eq!(a, Some(Action::MarkRow { panel: 1, row: 3 }));
        // Below the last row of the left panel: only activate the panel.
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::Left, 3, 20),
            false,
        );
        assert_eq!(a, Some(Action::ActivatePanel(0)));
        // The header sorts. The space between two columns only activates the panel.
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::Left, 3, 2),
            false,
        );
        assert_eq!(
            a,
            Some(Action::SortColumn {
                panel: 0,
                key: tuifile_core::SortKey::Name
            })
        );
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::Left, 98, 2),
            false,
        );
        assert_eq!(
            a,
            Some(Action::SortColumn {
                panel: 1,
                key: tuifile_core::SortKey::Size
            })
        );
        // The bar has 10 keys of 10 columns. Column 45 is F5.
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::Left, 45, 29),
            false,
        );
        assert_eq!(a, Some(Action::FunctionKey(5)));
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::WheelUp, 45, 29),
            false,
        );
        assert_eq!(a, None);
        let a = action(
            &areas,
            tabs,
            &PanelConfig::default(),
            at(MouseKind::WheelDown, 70, 10),
            false,
        );
        assert_eq!(a, Some(Action::Scroll { panel: 1, delta: 3 }));
        // The status bar is not a panel.
        assert_eq!(
            action(
                &areas,
                tabs,
                &PanelConfig::default(),
                at(MouseKind::Left, 3, 28),
                false
            ),
            None
        );
    }

    #[test]
    fn double_click_timing() {
        let mut c = ClickTracker::default();
        let t = Instant::now();
        assert!(!c.click(1, 1, t));
        assert!(c.click(1, 1, t + Duration::from_millis(200)));
        assert!(!c.click(1, 1, t + Duration::from_millis(300)));
        assert!(!c.click(2, 1, t + Duration::from_millis(350)));
        assert!(!c.click(2, 1, t + Duration::from_secs(2)));
    }

    #[test]
    fn crossterm_conversion() {
        use crossterm::event::KeyModifiers;
        let e = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: 4,
            row: 7,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(
            MouseInput::from_crossterm(e),
            Some(at(MouseKind::Right, 4, 7))
        );
        let e = MouseEvent {
            kind: MouseEventKind::Moved,
            ..e
        };
        assert_eq!(
            MouseInput::from_crossterm(e),
            Some(at(MouseKind::Move, 4, 7))
        );
    }
}
