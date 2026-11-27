//! The menu bar: the line at the top of the screen with the menus
//! File, Mark, Commands, Show, Configuration and Help.
//!
//! The menus are data. An item has a label and an [`Action`]. The
//! functions in this module are pure: they change the state or find
//! positions. The application runs the action of an item.

use ratatui::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::action::Action;

/// An action in the open menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuBarAction {
    /// Open the previous menu.
    Left,
    /// Open the next menu.
    Right,
    /// Select the previous item.
    Up,
    /// Select the next item.
    Down,
    /// Select the first item.
    Home,
    /// Select the last item.
    End,
    /// Run the selected item and close the menu bar.
    Confirm,
    /// Close the menu bar.
    Close,
    /// Open the menu with this index. A click on a title gives it.
    Open(usize),
    /// Run the item with this index. A click gives it.
    Click(usize),
    /// Run the first item with a label that starts with this character.
    Letter(char),
}

/// An item of a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuItem {
    /// The text of the item.
    pub label: &'static str,
    /// The action that the item runs.
    pub action: Action,
}

/// A menu of the menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Menu {
    /// The title in the bar.
    pub title: &'static str,
    /// The items of the menu.
    pub items: &'static [MenuItem],
}

const fn item(label: &'static str, action: Action) -> MenuItem {
    MenuItem { label, action }
}

/// The menus, from left to right.
pub const MENUS: [Menu; 6] = [
    Menu {
        title: "File",
        items: &[
            item("View", Action::View),
            item("Edit", Action::Edit),
            item("Open with…", Action::OpenWith),
            item("Copy", Action::Copy),
            item("Move", Action::Move),
            item("Rename", Action::Rename),
            item("New directory", Action::MakeDir),
            item("Move to trash", Action::Trash),
            item("Delete", Action::Delete),
            item("Pack…", Action::Pack),
            item("Split file…", Action::Split),
            item("Combine files…", Action::Combine),
            item("Wipe (secure delete)…", Action::SecureDelete),
            item("Multi-rename…", Action::MultiRename),
            item("Quit", Action::Quit),
        ],
    },
    Menu {
        title: "Mark",
        items: &[
            item("Mark/unmark", Action::ToggleMark),
            item("Mark all", Action::MarkAll),
            item("Invert marks", Action::InvertMarks),
            item("Mark by pattern…", Action::MarkPattern),
            item("Unmark by pattern…", Action::UnmarkPattern),
            item("Copy paths", Action::CopyPaths),
        ],
    },
    Menu {
        title: "Commands",
        items: &[
            item("Find…", Action::Find),
            item("Compare directories…", Action::Compare),
            item("Synchronize directories…", Action::Synchronize),
            item("Quick filter", Action::QuickFilter),
            item("Hotlist…", Action::Hotlist),
            item("History…", Action::HistoryMenu),
            item("Connect…", Action::Connect),
            item("Disconnect", Action::Disconnect),
            item("Jobs…", Action::ShowJobs),
            item("Add to stash", Action::AddToStash),
            item("Show stash", Action::ShowStash),
            item("Remove from stash", Action::RemoveFromStash),
        ],
    },
    Menu {
        title: "Show",
        items: &[
            item("Hidden files", Action::ToggleHidden),
            item("Sort by name", Action::SortByName),
            item("Sort by extension", Action::SortByExtension),
            item("Sort by size", Action::SortBySize),
            item("Sort by time", Action::SortByTime),
            item("Preview panel", Action::PreviewPanel),
            item("Refresh", Action::Refresh),
            item("Swap panels", Action::SwapPanels),
            item("New tab", Action::NewTab),
            item("Close tab", Action::CloseTab),
        ],
    },
    Menu {
        title: "Configuration",
        items: &[
            item("Edit config file", Action::EditConfig),
            item("Theme…", Action::ThemeMenu),
        ],
    },
    Menu {
        title: "Help",
        items: &[
            item("Keys", Action::ShowHelp),
            item("About tuifile", Action::About),
        ],
    },
];

/// The state of the open menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MenuBar {
    /// The index of the open menu.
    pub menu: usize,
    /// The index of the selected item.
    pub item: usize,
}

impl MenuBar {
    /// Open the first menu with the first item selected.
    pub fn new() -> Self {
        Self::default()
    }

    /// The open menu.
    pub fn current(&self) -> &'static Menu {
        &MENUS[self.menu.min(MENUS.len() - 1)]
    }

    /// The action of the selected item.
    pub fn action(&self) -> Option<Action> {
        self.current().items.get(self.item).map(|i| i.action)
    }

    /// Open the menu with an index. The first item is selected.
    pub fn open(&mut self, menu: usize) {
        self.menu = menu.min(MENUS.len() - 1);
        self.item = 0;
    }

    /// Open the previous menu. The first menu follows the last one.
    pub fn left(&mut self) {
        self.open((self.menu + MENUS.len() - 1) % MENUS.len());
    }

    /// Open the next menu. The last menu is followed by the first one.
    pub fn right(&mut self) {
        self.open((self.menu + 1) % MENUS.len());
    }

    /// Select the previous item. The selection stops at the first item.
    pub fn up(&mut self) {
        self.item = self.item.saturating_sub(1);
    }

    /// Select the next item. The selection stops at the last item.
    pub fn down(&mut self) {
        self.item = (self.item + 1).min(self.last());
    }

    /// Select the first item.
    pub fn home(&mut self) {
        self.item = 0;
    }

    /// Select the last item.
    pub fn end(&mut self) {
        self.item = self.last();
    }

    fn last(&self) -> usize {
        self.current().items.len().saturating_sub(1)
    }

    /// The index of the first item with a label that starts with `c`.
    /// The case of the character is not important.
    pub fn item_for_letter(&self, c: char) -> Option<usize> {
        let c = c.to_lowercase().next()?;
        self.current()
            .items
            .iter()
            .position(|i| i.label.chars().next().and_then(|f| f.to_lowercase().next()) == Some(c))
    }
}

/// The start column and the width of the title of a menu. A title has
/// one space on each side.
pub fn title_span(index: usize) -> (u16, u16) {
    let mut x = 0u16;
    for (i, m) in MENUS.iter().enumerate() {
        let w = u16::try_from(m.title.width()).unwrap_or(u16::MAX) + 2;
        if i == index {
            return (x, w);
        }
        x = x.saturating_add(w);
    }
    (x, 0)
}

/// The index of the menu with a title at a column.
pub fn title_at(col: u16) -> Option<usize> {
    (0..MENUS.len()).find(|&i| {
        let (x, w) = title_span(i);
        col >= x && col < x.saturating_add(w)
    })
}

/// The area of the open menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DropLayout {
    /// The area with the border.
    pub area: Rect,
    /// The area of the item rows.
    pub list: Rect,
    /// The index of the item in the first row.
    pub offset: usize,
}

impl DropLayout {
    /// Find the position of the open menu under its title. `key_width`
    /// is the width of the longest key text of the items.
    pub fn new(screen: Rect, bar: &MenuBar, key_width: usize) -> Self {
        let items = bar.current().items;
        let label_width = items.iter().map(|i| i.label.width()).max().unwrap_or(0);
        let gap = if key_width > 0 { 3 } else { 0 };
        // Border and one space on each side.
        let wanted = u16::try_from(label_width + gap + key_width + 4).unwrap_or(u16::MAX);
        let width = wanted.min(screen.width);
        let (title_x, _) = title_span(bar.menu);
        let x = screen.x + title_x.min(screen.width - width);
        let y = screen.y + 1;
        let room = screen.height.saturating_sub(1);
        let height = u16::try_from(items.len() + 2).unwrap_or(u16::MAX).min(room);
        let area = Rect::new(x, y, width, height);
        let list = Rect::new(
            x + 1,
            y + 1,
            width.saturating_sub(2),
            height.saturating_sub(2),
        );
        let rows = usize::from(list.height).max(1);
        let offset = (bar.item + 1).saturating_sub(rows);
        Self { area, list, offset }
    }

    /// The index of the item at a cell. `None` outside the list.
    pub fn item_at(&self, col: u16, row: u16, len: usize) -> Option<usize> {
        let l = self.list;
        if col < l.x || col >= l.x + l.width || row < l.y || row >= l.y + l.height {
            return None;
        }
        let i = self.offset + usize::from(row - l.y);
        (i < len).then_some(i)
    }
}

impl MenuBarAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Left => "Open the previous menu.",
            Self::Right => "Open the next menu.",
            Self::Up => "Select the previous choice.",
            Self::Down => "Select the next choice.",
            Self::Home => "Select the first choice.",
            Self::End => "Select the last choice.",
            Self::Confirm => "Start the selected choice.",
            Self::Close => "Close the menu bar.",
            Self::Open(_) => "Open a menu.",
            Self::Click(_) => "Start a choice.",
            Self::Letter(_) => "Start the choice that begins with the letter.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_in_order() {
        let t: Vec<_> = MENUS.iter().map(|m| m.title).collect();
        assert_eq!(
            t,
            ["File", "Mark", "Commands", "Show", "Configuration", "Help"]
        );
        assert_eq!(title_span(0), (0, 6));
        assert_eq!(title_span(1), (6, 6));
        assert_eq!(title_at(0), Some(0));
        assert_eq!(title_at(5), Some(0));
        assert_eq!(title_at(6), Some(1));
        assert_eq!(title_at(500), None);
    }

    #[test]
    fn left_and_right_wrap() {
        let mut b = MenuBar::new();
        b.down();
        b.left();
        assert_eq!((b.menu, b.item), (MENUS.len() - 1, 0));
        b.right();
        assert_eq!(b.menu, 0);
        b.right();
        assert_eq!(b.menu, 1);
    }

    #[test]
    fn up_and_down_stop_at_the_ends() {
        let mut b = MenuBar::new();
        b.up();
        assert_eq!(b.item, 0);
        b.down();
        assert_eq!(b.item, 1);
        b.end();
        assert_eq!(b.item, MENUS[0].items.len() - 1);
        b.down();
        assert_eq!(b.item, MENUS[0].items.len() - 1);
        b.home();
        assert_eq!(b.item, 0);
    }

    #[test]
    fn letter_finds_first_item() {
        let b = MenuBar::new();
        assert_eq!(b.item_for_letter('m'), Some(4));
        assert_eq!(b.item_for_letter('M'), Some(4));
        assert_eq!(b.item_for_letter('q'), Some(14));
        assert_eq!(b.item_for_letter('w'), Some(12));
        assert_eq!(b.item_for_letter('z'), None);
    }

    #[test]
    fn every_menu_has_items() {
        for m in &MENUS {
            assert!(!m.items.is_empty());
        }
    }

    #[test]
    fn drop_layout_stays_on_screen() {
        let screen = Rect::new(0, 0, 40, 24);
        let mut b = MenuBar::new();
        b.open(4);
        let l = DropLayout::new(screen, &b, 6);
        assert!(l.area.right() <= screen.right());
        assert_eq!(l.area.y, 1);
        assert_eq!(l.item_at(l.list.x, l.list.y, 2), Some(0));
        assert_eq!(l.item_at(l.list.x, l.list.y + 5, 2), None);
        let small = Rect::new(0, 0, 40, 5);
        let l = DropLayout::new(small, &MenuBar::new(), 0);
        assert!(l.area.bottom() <= small.bottom());
    }
}
