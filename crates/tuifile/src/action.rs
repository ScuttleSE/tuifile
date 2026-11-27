//! Actions that the keymap sends to the application.

use tuifile_core::SortKey;

use crate::{
    dialog::DialogAction, help::HelpAction, joblist::JobListAction, menu::MenuAction,
    menubar::MenuBarAction, multi_rename::RenameAction, panel::PanelId, syncview::SyncViewAction,
    viewer::ViewerAction,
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
    /// Set or remove the mark of the cursor entry. Move the cursor down.
    /// When the mark goes on a local directory, calculate its size.
    ToggleMarkSize,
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
    /// Rename the cursor entry in the panel. The name becomes a text input.
    Rename,
    /// Rename the cursor entry in a dialog.
    RenameDialog,
    /// An action in the inline rename.
    InlineRename(DialogAction),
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
    /// Split the cursor file into parts with a checksum file.
    Split,
    /// Combine the parts of the cursor part or checksum file into one file.
    Combine,
    /// Write over the contents of the selected files, then delete them.
    SecureDelete,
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
    /// Open the dialog that synchronizes the directories of the two panels.
    Synchronize,
    /// An action in the sync preview.
    SyncView(SyncViewAction),
    /// Show or hide the preview panel.
    PreviewPanel,
    /// Add the marked entries or the cursor entry to the stash.
    AddToStash,
    /// Show the stash in the active panel.
    ShowStash,
    /// Remove the marked entries or the cursor entry from the stash.
    RemoveFromStash,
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
    /// Show the help screen with the keys.
    ShowHelp,
    /// An action in the help screen.
    Help(HelpAction),
    /// An action in the job list.
    JobList(JobListAction),
}

/// The actions that the config can bind to a key, with their names.
const NAMED: [(&str, Action); 70] = [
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
    ("toggle_mark_size", Action::ToggleMarkSize),
    ("invert_marks", Action::InvertMarks),
    ("mark_all", Action::MarkAll),
    ("mark_pattern", Action::MarkPattern),
    ("unmark_pattern", Action::UnmarkPattern),
    ("copy", Action::Copy),
    ("move", Action::Move),
    ("rename", Action::Rename),
    ("rename_dialog", Action::RenameDialog),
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
    ("split", Action::Split),
    ("combine", Action::Combine),
    ("secure_delete", Action::SecureDelete),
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
    ("synchronize", Action::Synchronize),
    ("preview_panel", Action::PreviewPanel),
    ("add_to_stash", Action::AddToStash),
    ("show_stash", Action::ShowStash),
    ("remove_from_stash", Action::RemoveFromStash),
    ("edit_config", Action::EditConfig),
    ("menu_bar", Action::MenuBar),
    ("about", Action::About),
    ("show_help", Action::ShowHelp),
];

impl FilterAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Up => "Move the cursor one row up.",
            Self::Down => "Move the cursor one row down.",
            Self::PageUp => "Move the cursor one page up.",
            Self::PageDown => "Move the cursor one page down.",
            Self::Home => "Move the cursor to the first row.",
            Self::End => "Move the cursor to the last row.",
            Self::Char(_) => "Add a character to the filter text.",
            Self::Backspace => "Remove the last character of the filter text.",
            Self::Keep => "Keep the filter and close the filter line.",
            Self::Clear => "Remove the filter and close the filter line.",
        }
    }
}

impl Action {
    /// Find an action by its name in the config.
    pub fn from_name(name: &str) -> Option<Self> {
        NAMED.iter().find(|(n, _)| *n == name).map(|(_, a)| *a)
    }

    /// The names of the actions that the config can use.
    pub fn names() -> impl Iterator<Item = &'static str> {
        NAMED.iter().map(|(n, _)| *n)
    }

    /// The position of the action in the table of the config names.
    /// An action without a name gives `None`.
    pub fn name_rank(&self) -> Option<usize> {
        NAMED.iter().position(|(_, a)| a == self)
    }

    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Quit => "Leave the program.",
            Self::CursorUp => "Move the cursor one entry up.",
            Self::CursorDown => "Move the cursor one entry down.",
            Self::PageUp => "Move the cursor one page up.",
            Self::PageDown => "Move the cursor one page down.",
            Self::CursorHome => "Move the cursor to the first entry.",
            Self::CursorEnd => "Move the cursor to the last entry.",
            Self::Open => "Open the entry under the cursor.",
            Self::Parent => "Go to the parent directory.",
            Self::SwitchPanel => "Make the other panel the active panel.",
            Self::ToggleHidden => "Show or hide the hidden entries.",
            Self::SortByName => "Sort the entries by name.",
            Self::SortByExtension => "Sort the entries by extension.",
            Self::SortBySize => "Sort the entries by size.",
            Self::SortByTime => "Sort the entries by modification time.",
            Self::Refresh => "Read the directory again.",
            Self::ToggleMark => "Set or remove the mark of the cursor entry.",
            Self::ToggleMarkSize => {
                "Set or remove the mark of the cursor entry. Calculate the size of a directory."
            }
            Self::InvertMarks => "Invert the marks of all visible entries.",
            Self::MarkAll => "Set the mark of all visible entries.",
            Self::MarkPattern => "Mark the files with a name that matches a pattern.",
            Self::UnmarkPattern => "Unmark the files with a name that matches a pattern.",
            Self::Copy => "Copy the selected entries to the other panel.",
            Self::Move => "Move the selected entries to the other panel.",
            Self::Rename => "Rename the cursor entry in the panel.",
            Self::RenameDialog => "Rename the cursor entry in a dialog.",
            Self::InlineRename(a) => a.description(),
            Self::MakeDir => "Make a directory.",
            Self::Trash => {
                "Move the selected entries to the trash. With `trash = false`, delete them."
            }
            Self::Delete => "Delete the selected entries permanently.",
            Self::ShowJobs => "Show the job list.",
            Self::ActivatePanel(_) => "Make a panel the active panel.",
            Self::ClickRow { .. } => "Move the cursor to the row of a click.",
            Self::OpenRow { .. } => "Open the entry in the row of a double click.",
            Self::MarkRow { .. } => "Set or remove the mark of the entry in a row.",
            Self::MarkRows { .. } => "Set or remove the marks of the entries in a range of rows.",
            Self::Scroll { .. } => "Scroll the list of a panel.",
            Self::SortColumn { .. } => "Sort a panel by a column.",
            Self::FunctionKey(_) => "Start the action of a function key.",
            Self::Edit => "Edit the cursor file with the editor.",
            Self::View => "Open the cursor file in the terminal viewer.",
            Self::Viewer(a) => a.description(),
            Self::CommandLine(a) | Self::Dialog(a) => a.description(),
            Self::ThemeMenu => "Open the theme menu.",
            Self::Menu(a) => a.description(),
            Self::NewTab => "Open a new tab with the directory of the active tab.",
            Self::CloseTab => "Close the active tab.",
            Self::NextTab => "Go to the next tab.",
            Self::PrevTab => "Go to the previous tab.",
            Self::SwapPanels => "Swap the left and the right panel.",
            Self::OpenInOther => "Open the cursor directory in the other panel.",
            Self::Back => "Go back in the history of the active tab.",
            Self::Forward => "Go forward in the history of the active tab.",
            Self::HistoryMenu => "Open the history menu of the active tab.",
            Self::Hotlist => "Open the hotlist menu.",
            Self::Connect => "Open the connection menu.",
            Self::Disconnect => "Close the remote connection of the active panel.",
            Self::OpenWith => "Open the menu \"Open with\" for the cursor file.",
            Self::Pack => "Pack the selected entries into a new archive.",
            Self::Split => "Split the cursor file into parts and write a checksum file.",
            Self::Combine => "Combine the parts of the cursor file into one file.",
            Self::SecureDelete => "Write over the selected files, then delete them permanently.",
            Self::Follow => "Start or stop follow mode of the viewer.",
            Self::ViewFocused => "Open the cursor entry in the viewer in focused mode.",
            Self::ClipCopy => "Put the selected entries in the clipboard.",
            Self::ClipCut => "Put the selected entries in the clipboard. A paste moves them.",
            Self::ClipPaste => "Copy or move the files of the clipboard to the active panel.",
            Self::CopyPaths => "Put the full paths of the selected entries in the clipboard.",
            Self::Find => "Open the find dialog.",
            Self::StopSearch => "Stop the search of the active result tab.",
            Self::QuickFilter => "Open the quick filter line of the active panel.",
            Self::Filter(a) => a.description(),
            Self::MultiRename => "Open the multi-rename dialog for the selected entries.",
            Self::MultiRenameDialog(a) => a.description(),
            Self::Compare => "Compare the directories of the two panels.",
            Self::Synchronize => "Synchronize the directories of the two panels.",
            Self::SyncView(a) => a.description(),
            Self::PreviewPanel => "Show or hide the preview panel.",
            Self::AddToStash => "Add the selected entries to the stash.",
            Self::ShowStash => "Show the stash in the active panel.",
            Self::RemoveFromStash => {
                "Remove the selected entries from the stash. The files do not change."
            }
            Self::PreviewScroll(_) => "Scroll the preview panel.",
            Self::EditConfig => "Edit the config file with the editor.",
            Self::MenuBar => "Open the menu bar. During a search, stop the search.",
            Self::MenuBarNav(a) => a.description(),
            Self::About => "Show the version of the program.",
            Self::ShowHelp => "Show the help screen with the keys.",
            Self::Help(a) => a.description(),
            Self::JobList(a) => a.description(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_a_description() {
        for (name, action) in NAMED {
            assert!(!action.description().is_empty(), "{name}");
        }
        let nested = [
            Action::ActivatePanel(0),
            Action::ClickRow { panel: 0, row: 0 },
            Action::OpenRow { panel: 0, row: 0 },
            Action::MarkRow { panel: 0, row: 0 },
            Action::MarkRows {
                panel: 0,
                from: 0,
                to: 0,
                on: true,
            },
            Action::Scroll { panel: 0, delta: 1 },
            Action::SortColumn {
                panel: 0,
                key: SortKey::Name,
            },
            Action::FunctionKey(1),
            Action::PreviewScroll(1),
            Action::Filter(FilterAction::Char('a')),
            Action::Dialog(DialogAction::Push(0)),
            Action::CommandLine(DialogAction::Char('a')),
            Action::InlineRename(DialogAction::Cancel),
            Action::Menu(MenuAction::Select(0)),
            Action::MenuBarNav(MenuBarAction::Letter('a')),
            Action::MultiRenameDialog(RenameAction::Focus(0)),
            Action::Viewer(ViewerAction::Close),
            Action::Help(HelpAction::Char('a')),
            Action::JobList(JobListAction::Select(0)),
            Action::SyncView(SyncViewAction::Filter(0)),
            Action::Synchronize,
        ];
        for action in nested {
            assert!(!action.description().is_empty(), "{action:?}");
        }
    }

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
        assert_eq!(
            Action::from_name("rename_dialog"),
            Some(Action::RenameDialog)
        );
        assert_eq!(Action::from_name("compare"), Some(Action::Compare));
        assert_eq!(Action::from_name("connect"), Some(Action::Connect));
        assert_eq!(Action::from_name("disconnect"), Some(Action::Disconnect));
        assert_eq!(
            Action::from_name("preview_panel"),
            Some(Action::PreviewPanel)
        );
    }
}
