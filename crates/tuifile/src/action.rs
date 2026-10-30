//! Actions that the keymap sends to the application.

use tuifile_core::SortKey;

use crate::{dialog::DialogAction, panel::PanelId, viewer::ViewerAction};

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
}
