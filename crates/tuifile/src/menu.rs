//! The menus: the theme menu, the history menu, the hotlist menu and the
//! connection menu.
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
    /// Change the selected line of the association editor.
    Change,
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
            MenuAction::Add | MenuAction::Remove | MenuAction::Change => {}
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

/// What an item of the menu "Open with" does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenKind {
    /// Open the file with this command line.
    Command(String),
    /// Open the file with `xdg-open`.
    SystemDefault,
    /// Ask for a command line.
    Other,
    /// Open the association editor.
    Edit,
}

/// An item of the menu "Open with".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenItem {
    /// The text of the item.
    pub label: String,
    /// A muted note after the label.
    pub note: String,
    /// True for the default program: the first match.
    pub default: bool,
    /// The function of the item.
    pub kind: OpenKind,
}

/// The label of the item for `xdg-open`.
pub const SYSTEM_DEFAULT: &str = "System default (xdg-open)";

/// Make the items of the menu "Open with" for a file name.
///
/// The matching associations come first. The commands of the other
/// associations follow, without duplicates.
pub fn open_items(pairs: &[(String, String)], name: &str) -> Vec<OpenItem> {
    let matching = crate::external::matching_lines(pairs, name);
    let mut items: Vec<OpenItem> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (n, &i) in matching.iter().enumerate() {
        let (pattern, command) = &pairs[i];
        seen.push(command.trim());
        items.push(OpenItem {
            label: command.trim().to_string(),
            note: format!("({pattern})"),
            default: n == 0,
            kind: OpenKind::Command(command.clone()),
        });
    }
    for (_, command) in pairs {
        let command = command.trim();
        if command.is_empty() || seen.contains(&command) {
            continue;
        }
        seen.push(command);
        items.push(OpenItem {
            label: command.to_string(),
            note: String::new(),
            default: false,
            kind: OpenKind::Command(command.to_string()),
        });
    }
    let fixed = [
        (SYSTEM_DEFAULT, OpenKind::SystemDefault),
        ("Other command…", OpenKind::Other),
        ("Edit associations…", OpenKind::Edit),
    ];
    for (label, kind) in fixed {
        items.push(OpenItem {
            label: label.to_string(),
            note: String::new(),
            default: false,
            kind,
        });
    }
    items
}

/// The menu "Open with".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenMenu {
    /// The file.
    pub location: tuifile_core::Location,
    /// The mode of the file. An archive entry needs it.
    pub mode: u32,
    /// The items.
    pub items: Vec<OpenItem>,
    /// The selection.
    pub list: ThemeMenu,
}

impl OpenMenu {
    /// Make the menu. The first item has the selection.
    pub fn new(location: tuifile_core::Location, mode: u32, items: Vec<OpenItem>) -> Self {
        let list = ThemeMenu::new(0, items.len());
        Self {
            location,
            mode,
            items,
            list,
        }
    }

    /// The selected item.
    pub fn selected(&self) -> Option<&OpenItem> {
        self.items.get(self.list.selected)
    }

    /// Show the desktop file of the default program of the system.
    pub fn set_desktop(&mut self, desktop: &str) {
        for i in &mut self.items {
            if i.kind == OpenKind::SystemDefault {
                i.label = format!("{SYSTEM_DEFAULT}: {desktop}");
            }
        }
    }
}

/// The association editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssocMenu {
    /// The name of the cursor file.
    pub name: String,
    /// The selection. The length is the number of lines.
    pub list: ThemeMenu,
}

impl AssocMenu {
    /// Make the editor for a file name and a number of lines.
    pub fn new(name: String, len: usize) -> Self {
        Self {
            name,
            list: ThemeMenu::new(0, len),
        }
    }

    /// Change the number of lines. The selection stays in the list.
    pub fn set_len(&mut self, len: usize, selected: usize) {
        self.list = ThemeMenu::new(selected, len);
    }
}

/// The connection menu. The first item is "Quick connect". The
/// connections of the config follow it. The app keeps the connections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectMenu {
    /// The selection. The length is the number of connections plus one.
    pub list: ThemeMenu,
}

impl ConnectMenu {
    /// Make the menu for a number of connections. "Quick connect" has
    /// the selection.
    pub fn new(connections: usize) -> Self {
        Self {
            list: ThemeMenu::new(0, connections + 1),
        }
    }

    /// Change the number of connections. The selection is the item
    /// with index `selected`. Index 0 is "Quick connect".
    pub fn set_connections(&mut self, connections: usize, selected: usize) {
        self.list = ThemeMenu::new(selected, connections + 1);
    }

    /// The index of the selected connection. "Quick connect" gives
    /// `None`.
    pub fn selected_connection(&self) -> Option<usize> {
        self.list.selected.checked_sub(1)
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

impl MenuAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Up => "Select the previous row.",
            Self::Down => "Select the next row.",
            Self::Home => "Select the first row.",
            Self::End => "Select the last row.",
            Self::Confirm => "Confirm the selected row.",
            Self::Cancel => "Close the menu.",
            Self::Select(_) => "Select a row.",
            Self::Add => "Add a row.",
            Self::Remove => "Remove the selected row.",
            Self::Change => "Change the selected row.",
        }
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
    fn open_items_order() {
        let pairs: Vec<(String, String)> = [
            ("*.txt", "hx"),
            ("*.pdf", "zathura"),
            ("*.md;*.txt", "kate"),
            ("*.log", "hx"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .to_vec();
        let items = open_items(&pairs, "a.txt");
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "hx",
                "kate",
                "zathura",
                SYSTEM_DEFAULT,
                "Other command…",
                "Edit associations…"
            ]
        );
        assert!(items[0].default && !items[1].default);
        assert_eq!(items[0].note, "(*.txt)");
        let mut m = OpenMenu::new(tuifile_core::Location::local("/a.txt"), 0, items);
        m.set_desktop("x.desktop");
        assert!(m.items[3].label.contains("x.desktop"));
        assert_eq!(open_items(&[], "a")[0].kind, OpenKind::SystemDefault);
    }

    #[test]
    fn connect_menu_selection() {
        let mut m = ConnectMenu::new(2);
        assert_eq!(m.list.len, 3);
        assert_eq!(m.selected_connection(), None);
        m.list.handle(MenuAction::Down);
        assert_eq!(m.selected_connection(), Some(0));
        m.list.handle(MenuAction::End);
        assert_eq!(m.selected_connection(), Some(1));
        m.set_connections(1, 5);
        assert_eq!(m.list.len, 2);
        assert_eq!(m.selected_connection(), Some(0));
        m.set_connections(0, 0);
        assert_eq!(m.selected_connection(), None);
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
