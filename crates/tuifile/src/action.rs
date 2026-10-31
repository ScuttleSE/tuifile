//! Actions that the keymap sends to the application.

use tuifile_core::SortKey;

use crate::{
    dialog::DialogAction, menu::MenuAction, menubar::MenuBarAction, multi_rename::RenameAction,
    panel::PanelId, viewer::ViewerAction,
};

/// An action of the quick filter line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterAction {
    /// Move the cursor one row up.
    Up,
    /// Move the cursor one row down.
    Down,
    /// Move the cursor one page up.
    PageUp,
    /// Move the cursor one page down.
    PageDown,
    /// Move the cursor to the first row.
    Home,
    /// Move the cursor to the last row.
    End,
    /// Add a character to the filter text.
    Char(char),
    /// Remove the last character of the filter text.
    Backspace,
    /// Keep the filter and close the filter line.
    Keep,
    /// Remove the filter and close the filter line.
    Clear,
}

/// A command that the user can start with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Leave the program.
    Quit,
    /// Move the cursor one entry up.
    CursorUp,
    /// Move the cursor one entry down.
    CursorDown,
    /// Move the cursor one page up.
    PageUp,
    /// Move the cursor one page down.
    PageDown,
    /// Move the cursor to the first entry.
    CursorHome,
    /// Move the cursor to the last entry.
    CursorEnd,
    /// Open the entry under the cursor.
    Open,
    /// Go to the parent directory.
    Parent,
    /// Make the other panel the active panel.
    SwitchPanel,
    /// Show or hide the hidden entries.
    ToggleHidden,
    /// Sort the entries by name.
    SortByName,
    /// Sort the entries by extension.
    SortByExtension,
    /// Sort the entries by size.
    SortBySize,
    /// Sort the entries by modification time.
    SortByTime,
    /// Read the directory again.
    Refresh,
    /// Set or remove the mark of the cursor entry. Move the cursor down.
    ToggleMark,
    /// Invert the marks of all visible entries.
    InvertMarks,
    /// Set the mark of all visible entries.
    MarkAll,
    /// Mark the files with a name that matches a pattern.
    MarkPattern,
    /// Unmark the files with a name that matches a pattern.
    UnmarkPattern,
    /// Copy the marked entries or the cursor entry to the other panel.
    Copy,
    /// Move the marked entries or the cursor entry to the other panel.
    Move,
    /// Rename the cursor entry.
    Rename,
    /// Make a directory.
    MakeDir,
    /// Move the marked entries or the cursor entry to the trash.
    Trash,
    /// Delete the marked entries or the cursor entry permanently.
    Delete,
    /// Show the progress dialog of the running job again.
    ShowJobs,
    /// Make a panel the active panel. A mouse click gives it.
    ActivatePanel(PanelId),
    /// Make a panel the active panel and move its cursor to a row.
    ClickRow {
        /// The panel.
        panel: PanelId,
        /// The row index.
        row: usize,
    },
    /// Move the cursor to a row and open the entry. A double click gives it.
    OpenRow {
        /// The panel.
        panel: PanelId,
        /// The row index.
        row: usize,
    },
    /// Set or remove the mark of the entry in a row. A right click gives it.
    MarkRow {
        /// The panel.
        panel: PanelId,
        /// The row index.
        row: usize,
    },
    /// Set or remove the marks of the entries in a range of rows. A drag
    /// with the right button gives it.
    MarkRows {
        /// The panel.
        panel: PanelId,
        /// The first row of the drag step.
        from: usize,
        /// The last row of the drag step.
        to: usize,
        /// Set (true) or remove (false) the marks.
        on: bool,
    },
    /// Scroll the list of a panel. The wheel gives it.
    Scroll {
        /// The panel.
        panel: PanelId,
        /// The number of rows. A negative number scrolls up.
        delta: isize,
    },
    /// Sort a panel by a column. A click on the column header gives it.
    SortColumn {
        /// The panel.
        panel: PanelId,
        /// The sort key of the column.
        key: SortKey,
    },
    /// Start the action of the function key with this number, 1 to 10.
    /// A click on the function key bar gives it.
    FunctionKey(u8),
    /// Edit the cursor file with the editor.
    Edit,
    /// Open the cursor file in the terminal viewer.
    View,
    /// An action in the terminal viewer.
    Viewer(ViewerAction),
    /// An action in the command line. `Confirm` runs the command.
    /// `Cancel` clears the line.
    CommandLine(DialogAction),
    /// An action in the open dialog.
    Dialog(DialogAction),
    /// Open the theme menu.
    ThemeMenu,
    /// An action in the theme menu.
    Menu(MenuAction),
    /// Open a new tab with the directory of the active tab.
    NewTab,
    /// Close the active tab.
    CloseTab,
    /// Go to the next tab.
    NextTab,
    /// Go to the previous tab.
    PrevTab,
    /// Swap the left and the right panel.
    SwapPanels,
    /// Open the cursor directory in the other panel. On a file, open the
    /// directory of the active panel.
    OpenInOther,
    /// Go back in the history of the active tab.
    Back,
    /// Go forward in the history of the active tab.
    Forward,
    /// Open the history menu of the active tab.
    HistoryMenu,
    /// Open the hotlist menu.
    Hotlist,
    /// Open the connection menu.
    Connect,
    /// Close the remote connection of the active panel.
    Disconnect,
    /// Open the menu "Open with" for the cursor file.
    OpenWith,
    /// Pack the marked entries into a new archive.
    Pack,
    /// Start or stop follow mode of the viewer.
    Follow,
    /// Open the cursor entry in the viewer in focused mode.
    ViewFocused,
    /// Put the marked entries or the cursor entry in the clipboard.
    ClipCopy,
    /// Put the entries in the clipboard. A paste moves them.
    ClipCut,
    /// Copy or move the files of the clipboard to the active panel.
    ClipPaste,
    /// Put the full paths of the entries in the clipboard as text.
    CopyPaths,
    /// Open the find dialog.
    Find,
    /// Stop the search of the active result tab.
    StopSearch,
    /// Open the quick filter line of the active panel.
    QuickFilter,
    /// An action in the quick filter line.
    Filter(FilterAction),
    /// Open the multi-rename dialog for the marked entries or the cursor entry.
    MultiRename,
    /// An action in the multi-rename dialog.
    MultiRenameDialog(RenameAction),
    /// Open the dialog that compares the directories of the two panels.
    Compare,
    /// Show or hide the preview panel.
    PreviewPanel,
    /// Scroll the preview panel by a number of rows. A negative number scrolls up.
    PreviewScroll(isize),
    /// Edit the config file with the editor. Make the file when it does
    /// not exist.
    EditConfig,
    /// Stop the search of the active result tab. When no search runs,
    /// open the menu bar.
    MenuBar,
    /// An action in the open menu bar.
    MenuBarNav(MenuBarAction),
    /// Show the version of the program.
    About,
}

/// The actions that the config can bind to a key, with their names.
const NAMED: [(&str, Action); 60] = [
    ("quit", Action::Quit),
    ("cursor_up", Action::CursorUp),
    ("cursor_down", Action::CursorDown),
    ("page_up", Action::PageUp),
    ("page_down", Action::PageDown),
    ("cursor_home", Action::CursorHome),
    ("cursor_end", Action::CursorEnd),
    ("open", Action::Open),
    ("parent", Action::Parent),
    ("switch_panel", Action::SwitchPanel),
    ("toggle_hidden", Action::ToggleHidden),
    ("sort_by_name", Action::SortByName),
    ("sort_by_extension", Action::SortByExtension),
    ("sort_by_size", Action::SortBySize),
    ("sort_by_time", Action::SortByTime),
    ("refresh", Action::Refresh),
    ("toggle_mark", Action::ToggleMark),
    ("invert_marks", Action::InvertMarks),
    ("mark_all", Action::MarkAll),
    ("mark_pattern", Action::MarkPattern),
    ("unmark_pattern", Action::UnmarkPattern),
    ("copy", Action::Copy),
    ("move", Action::Move),
    ("rename", Action::Rename),
    ("make_dir", Action::MakeDir),
    ("trash", Action::Trash),
    ("delete", Action::Delete),
    ("show_jobs", Action::ShowJobs),
    ("edit", Action::Edit),
    ("view", Action::View),
    ("theme_menu", Action::ThemeMenu),
    ("new_tab", Action::NewTab),
    ("close_tab", Action::CloseTab),
    ("next_tab", Action::NextTab),
    ("prev_tab", Action::PrevTab),
    ("swap_panels", Action::SwapPanels),
    ("open_in_other", Action::OpenInOther),
    ("back", Action::Back),
    ("forward", Action::Forward),
    ("history", Action::HistoryMenu),
    ("hotlist", Action::Hotlist),
    ("connect", Action::Connect),
    ("disconnect", Action::Disconnect),
    ("open_with", Action::OpenWith),
    ("pack", Action::Pack),
    ("follow", Action::Follow),
    ("view_focused", Action::ViewFocused),
    ("clip_copy", Action::ClipCopy),
    ("clip_cut", Action::ClipCut),
    ("clip_paste", Action::ClipPaste),
    ("copy_paths", Action::CopyPaths),
    ("find", Action::Find),
    ("stop_search", Action::StopSearch),
    ("quick_filter", Action::QuickFilter),
    ("multi_rename", Action::MultiRename),
    ("compare", Action::Compare),
    ("preview_panel", Action::PreviewPanel),
    ("edit_config", Action::EditConfig),
    ("menu_bar", Action::MenuBar),
    ("about", Action::About),
];

impl Action {
    /// Find an action by its name in the config.
    pub fn from_name(name: &str) -> Option<Self> {
        NAMED.iter().find(|(n, _)| *n == name).map(|(_, a)| *a)
    }

    /// The names of the actions that the config can use.
    pub fn names() -> impl Iterator<Item = &'static str> {
        NAMED.iter().map(|(n, _)| *n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_found() {
        let mut names: Vec<_> = Action::names().collect();
        for n in &names {
            assert!(Action::from_name(n).is_some());
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), NAMED.len());
        assert_eq!(Action::from_name("copy"), Some(Action::Copy));
        assert_eq!(Action::from_name("Copy"), None);
        assert_eq!(Action::from_name("find"), Some(Action::Find));
        assert_eq!(Action::from_name("stop_search"), Some(Action::StopSearch));
        assert_eq!(Action::from_name("menu_bar"), Some(Action::MenuBar));
        assert_eq!(Action::from_name("quick_filter"), Some(Action::QuickFilter));
        assert_eq!(Action::from_name("multi_rename"), Some(Action::MultiRename));
        assert_eq!(Action::from_name("compare"), Some(Action::Compare));
        assert_eq!(Action::from_name("connect"), Some(Action::Connect));
        assert_eq!(Action::from_name("disconnect"), Some(Action::Disconnect));
        assert_eq!(
            Action::from_name("preview_panel"),
            Some(Action::PreviewPanel)
        );
    }
}
