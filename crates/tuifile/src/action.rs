//! Actions that the keymap sends to the application.

use crate::dialog::DialogAction;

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
    /// An action in the open dialog.
    Dialog(DialogAction),
}
