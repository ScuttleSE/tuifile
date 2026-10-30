//! The menus: the theme menu, the history menu and the hotlist menu.
//!
//! In the theme menu, a move of the selection shows the theme at once.

use std::path::PathBuf;

use ratatui::layout::Rect;

/// An action in the theme menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    /// Select the previous theme.
    Up,
    /// Select the next theme.
    Down,
    /// Select the first theme.
    Home,
    /// Select the last theme.
    End,
    /// Keep the selected theme and close the menu.
    Confirm,
    /// Use the old theme again and close the menu.
    Cancel,
    /// Select the theme with this index. A click gives it.
    Select(usize),
    /// Add the directory of the active panel to the hotlist.
    Add,
    /// Remove the selected directory from the hotlist.
    Remove,
}

/// The result of an action in the theme menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuOutcome {
    /// The menu stays open. The selection can be different.
    Open,
    /// Keep the selected theme.
    Keep,
    /// Use the old theme again.
    Revert,
}

/// The state of the theme menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeMenu {
    /// The index of the selected theme.
    pub selected: usize,
    /// The index of the theme before the menu opened.
    pub original: usize,
    /// The number of themes.
    pub len: usize,
}

impl ThemeMenu {
    /// Open the menu with `current` selected.
    pub fn new(current: usize, len: usize) -> Self {
        let current = current.min(len.saturating_sub(1));
        Self {
            selected: current,
            original: current,
            len,
        }
    }

    /// Do an action.
    pub fn handle(&mut self, action: MenuAction) -> MenuOutcome {
        let last = self.len.saturating_sub(1);
        match action {
            MenuAction::Up => self.selected = self.selected.saturating_sub(1),
            MenuAction::Down => self.selected = (self.selected + 1).min(last),
            MenuAction::Home => self.selected = 0,
            MenuAction::End => self.selected = last,
            MenuAction::Select(i) => self.selected = i.min(last),
            MenuAction::Confirm => return MenuOutcome::Keep,
            MenuAction::Cancel => return MenuOutcome::Revert,
            MenuAction::Add | MenuAction::Remove => {}
        }
        MenuOutcome::Open
    }
}

/// The function of a directory menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirMenuKind {
    /// The history of the active tab.
    History,
    /// The hotlist.
    Hotlist,
}

/// A menu with a list of directories: the history or the hotlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirMenu {
    /// The function of the menu.
    pub kind: DirMenuKind,
    /// The directories, in the order of the menu.
    pub items: Vec<PathBuf>,
    /// For the history: the index in the history of each item.
    pub indices: Vec<usize>,
    /// The selection. `len` is the number of items.
    pub list: ThemeMenu,
}

impl DirMenu {
    /// Make a menu. `selected` is the item with the selection.
    pub fn new(
        kind: DirMenuKind,
        items: Vec<PathBuf>,
        indices: Vec<usize>,
        selected: usize,
    ) -> Self {
        let list = ThemeMenu::new(selected, items.len());
        Self {
            kind,
            items,
            indices,
            list,
        }
    }

    /// Change the items. The selection stays in the list.
    pub fn set_items(&mut self, items: Vec<PathBuf>, selected: usize) {
        self.list = ThemeMenu::new(selected, items.len());
        self.items = items;
    }

    /// The selected directory.
    pub fn selected(&self) -> Option<&PathBuf> {
        self.items.get(self.list.selected)
    }
}

/// The width of the theme menu, with the border.
const MENU_WIDTH: u16 = 46;

/// The largest width of a directory menu, with the border.
pub const DIR_MENU_WIDTH: u16 = 72;

/// The position of the theme menu on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuLayout {
    /// The area of the menu, with the border.
    pub area: Rect,
    /// The area of the list of themes.
    pub list: Rect,
    /// The index of the theme in the first row of the list.
    pub offset: usize,
}

impl MenuLayout {
    /// Find the position of the menu on a screen.
    ///
    /// The list keeps the selected theme visible. A line under the list
    /// shows the keys.
    pub fn new(screen: Rect, menu: &ThemeMenu) -> Self {
        Self::with_width(screen, menu, MENU_WIDTH)
    }

    /// Find the position of a menu with a width of `width` columns. An
    /// empty list gets one row for a message.
    pub fn with_width(screen: Rect, menu: &ThemeMenu, width: u16) -> Self {
        let width = width.min(screen.width);
        // Border, list, empty line, key line, border.
        let wanted = u16::try_from(menu.len.max(1))
            .unwrap_or(u16::MAX)
            .saturating_add(4);
        let height = wanted.min(screen.height);
        let area = Rect::new(
            screen.x + (screen.width - width) / 2,
            screen.y + (screen.height - height) / 2,
            width,
            height,
        );
        let list = Rect::new(
            area.x + 1,
            area.y + 1,
            width.saturating_sub(2),
            height.saturating_sub(4),
        );
        let rows = usize::from(list.height).max(1);
        let offset = (menu.selected + 1).saturating_sub(rows);
        Self { area, list, offset }
    }

    /// The index of the theme at a cell. `None` outside the list.
    pub fn theme_at(&self, col: u16, row: u16, len: usize) -> Option<usize> {
        let l = self.list;
        if col < l.x || col >= l.x + l.width || row < l.y || row >= l.y + l.height {
            return None;
        }
        let i = self.offset + usize::from(row - l.y);
        (i < len).then_some(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_and_outcomes() {
        let mut m = ThemeMenu::new(2, 4);
        assert_eq!(m.handle(MenuAction::Up), MenuOutcome::Open);
        assert_eq!(m.selected, 1);
        m.handle(MenuAction::Home);
        m.handle(MenuAction::Up);
        assert_eq!(m.selected, 0);
        m.handle(MenuAction::End);
        m.handle(MenuAction::Down);
        assert_eq!(m.selected, 3);
        m.handle(MenuAction::Select(9));
        assert_eq!(m.selected, 3);
        assert_eq!(m.original, 2);
        assert_eq!(m.handle(MenuAction::Confirm), MenuOutcome::Keep);
        assert_eq!(m.handle(MenuAction::Cancel), MenuOutcome::Revert);
        assert_eq!(ThemeMenu::new(7, 3).selected, 2);
    }

    #[test]
    fn layout_and_hit_test() {
        let screen = Rect::new(0, 0, 100, 30);
        let m = ThemeMenu::new(0, 8);
        let l = MenuLayout::new(screen, &m);
        assert_eq!(l.area.height, 12);
        assert_eq!(l.list.height, 8);
        assert_eq!(l.offset, 0);
        assert_eq!(l.theme_at(l.list.x, l.list.y + 3, 8), Some(3));
        assert_eq!(l.theme_at(l.list.x, l.area.y, 8), None);
        // A small screen scrolls the list to the selected theme.
        let small = Rect::new(0, 0, 40, 8);
        let m = ThemeMenu::new(6, 8);
        let l = MenuLayout::new(small, &m);
        assert_eq!(l.list.height, 4);
        assert_eq!(l.offset, 3);
        assert_eq!(l.theme_at(l.list.x, l.list.y, 8), Some(3));
        let empty = ThemeMenu::new(0, 0);
        let l = MenuLayout::with_width(screen, &empty, DIR_MENU_WIDTH);
        assert_eq!(l.list.height, 1);
        assert_eq!(l.area.width, DIR_MENU_WIDTH);
        assert_eq!(l.theme_at(l.list.x, l.list.y, 0), None);
    }

    #[test]
    fn dir_menu_selection() {
        let items = vec![PathBuf::from("/a"), PathBuf::from("/b")];
        let mut m = DirMenu::new(DirMenuKind::Hotlist, items, Vec::new(), 1);
        assert_eq!(m.selected(), Some(&PathBuf::from("/b")));
        m.set_items(vec![PathBuf::from("/a")], 1);
        assert_eq!(m.selected(), Some(&PathBuf::from("/a")));
        m.set_items(Vec::new(), 0);
        assert_eq!(m.selected(), None);
    }
}
