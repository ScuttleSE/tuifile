//! The dialogs: confirm, input, question and progress.
//!
//! All dialogs use one layout: a title, lines of text, an optional input
//! line and a row of buttons. The keymap gives the dialog actions. This
//! module keeps the state. The `ui` module draws it.

use std::path::PathBuf;

use tuifile_core::ops::{CopyOptions, KEEP_NAME, Keep, MaskError, Mode, NameMask};

use crate::ops::JobId;

/// One button of a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    /// The text of the button.
    pub label: &'static str,
    /// The key that pushes the button. It is a lower-case letter.
    pub hotkey: char,
}

impl Button {
    const fn new(label: &'static str, hotkey: char) -> Self {
        Self { label, hotkey }
    }
}

/// The buttons of a dialog that asks for a confirmation.
pub const OK_CANCEL: [Button; 2] = [Button::new("OK", 'o'), Button::new("Cancel", 'c')];
/// The button of a dialog that only gives information.
pub const OK_BUTTON: [Button; 1] = [Button::new("OK", 'o')];
/// The buttons of the copy and move dialog.
pub const TRANSFER_BUTTONS: [Button; 4] = [
    Button::new("OK", 'o'),
    Button::new("OK and check", 'k'),
    Button::new("Start now", 'n'),
    Button::new("Cancel", 'c'),
];
/// The indices of the fields of the copy and the move dialog.
pub mod transfer_field {
    /// The target directory.
    pub const DEST: usize = 0;
    /// The name mask.
    pub const MASK: usize = 1;
    /// The checkbox "Keep the owner".
    pub const OWNER: usize = 2;
    /// The checkbox "Keep the permissions".
    pub const PERMISSIONS: usize = 3;
    /// The checkbox "Keep the times".
    pub const TIMES: usize = 4;
    /// The checkbox "Copy the targets of links". Only the copy dialog has it.
    pub const FOLLOW: usize = 5;
}
/// The buttons of the permanent delete. "Cancel" is first and is the default.
pub const DELETE_BUTTONS: [Button; 2] = [Button::new("Cancel", 'c'), Button::new("Delete", 'd')];
/// The buttons of the permanent delete of local entries. "Cancel" is
/// first and is the default. "Delete" puts the job in queue 1. "Start
/// now" runs the job immediately, outside the queue.
pub const DELETE_QUEUE_BUTTONS: [Button; 3] = [
    Button::new("Cancel", 'c'),
    Button::new("Delete", 'd'),
    Button::new("Start now", 'n'),
];
/// The buttons of the trash dialog. "OK" puts the job in queue 1. "Start
/// now" runs the job immediately, outside the queue.
pub const TRASH_BUTTONS: [Button; 3] = [
    Button::new("OK", 'o'),
    Button::new("Start now", 'n'),
    Button::new("Cancel", 'c'),
];
/// The buttons of the error question.
pub const ERROR_BUTTONS: [Button; 4] = [
    Button::new("Retry", 'r'),
    Button::new("Skip", 's'),
    Button::new("Skip all", 'a'),
    Button::new("Stop", 't'),
];
/// The buttons of the conflict question.
pub const CONFLICT_BUTTONS: [Button; 5] = [
    Button::new("Overwrite", 'o'),
    Button::new("Overwrite all", 'w'),
    Button::new("Skip", 's'),
    Button::new("Skip all", 'a'),
    Button::new("Stop", 't'),
];
/// The buttons of the question of the sync job about an entry that
/// changed before its delete.
pub const DELETE_CHANGED_BUTTONS: [Button; 4] = [
    Button::new("Delete", 'd'),
    Button::new("Skip", 's'),
    Button::new("Skip all", 'a'),
    Button::new("Stop", 't'),
];
/// The buttons of the question of the sync job after a failed copy.
pub const DELETE_ANYWAY_BUTTONS: [Button; 2] =
    [Button::new("Delete anyway", 'd'), Button::new("Stop", 't')];
/// The buttons of the find dialog.
pub const FIND_BUTTONS: [Button; 4] = [
    Button::new("Find", 'f'),
    Button::new("Load", 'l'),
    Button::new("Save", 's'),
    Button::new("Cancel", 'c'),
];
/// The buttons of the compare dialog.
pub const COMPARE_BUTTONS: [Button; 4] = [
    Button::new("Time", 't'),
    Button::new("Size", 's'),
    Button::new("Content", 'o'),
    Button::new("Cancel", 'c'),
];
/// The buttons of the sync dialog.
pub const SYNC_BUTTONS: [Button; 2] = [Button::new("Start", 's'), Button::new("Cancel", 'c')];
/// The buttons of the question for the side of a delete in the sync
/// preview.
pub const SYNC_SIDE_BUTTONS: [Button; 3] = [
    Button::new("Left", 'l'),
    Button::new("Right", 'r'),
    Button::new("Cancel", 'c'),
];
/// The buttons of the confirm dialog of the sync job.
pub const SYNC_RUN_BUTTONS: [Button; 2] =
    [Button::new("Synchronize", 's'), Button::new("Cancel", 'c')];
/// The buttons of the host key question.
pub const HOST_KEY_BUTTONS: [Button; 2] = [Button::new("Accept", 'a'), Button::new("Stop", 's')];
/// The buttons of the progress dialog.
pub const PROGRESS_BUTTONS: [Button; 2] =
    [Button::new("Background", 'b'), Button::new("Stop", 't')];

/// What the app does when the user pushes a button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    /// Copy or move entries. The input line has the target directory.
    Transfer {
        /// Copy or move.
        mode: Mode,
        /// The entries.
        sources: Vec<PathBuf>,
    },
    /// Copy entries from an archive, or copy or move entries from a
    /// server. The input line has the local target directory.
    Extract {
        /// Copy or move. Only a writable VFS can move.
        mode: Mode,
        /// The entries.
        sources: Vec<tuifile_core::Location>,
    },
    /// Copy or move entries into a writable VFS, for example a server.
    /// The input line has the target directory in that VFS.
    Upload {
        /// Copy or move.
        mode: Mode,
        /// The entries.
        sources: Vec<tuifile_core::Location>,
        /// The target directory. The input line changes the path.
        dest: tuifile_core::Location,
    },
    /// Delete entries permanently in a writable VFS.
    VfsDelete {
        /// The entries.
        targets: Vec<tuifile_core::Location>,
    },
    /// Make a directory in a writable VFS. The input line has the name.
    VfsMakeDir {
        /// The parent directory.
        dir: tuifile_core::Location,
    },
    /// Rename an entry in a writable VFS. The input line has the new name.
    VfsRename {
        /// The entry.
        from: tuifile_core::Location,
    },
    /// Pack entries into a new archive. The input line has the path of
    /// the archive.
    Pack {
        /// The entries.
        sources: Vec<PathBuf>,
    },
    /// Split a file into parts. The fields are the target directory
    /// and the part size.
    Split {
        /// The file.
        source: PathBuf,
        /// The size of the file.
        size: u64,
    },
    /// Combine parts into one file. The field is the target directory.
    Combine {
        /// The checksum file.
        checksum: PathBuf,
    },
    /// Write over files, then delete them. The field is the number
    /// of passes.
    SecureDelete {
        /// The entries.
        paths: Vec<PathBuf>,
    },
    /// Delete entries permanently.
    Delete {
        /// The entries.
        paths: Vec<PathBuf>,
    },
    /// Move entries to the trash.
    Trash {
        /// The entries.
        paths: Vec<PathBuf>,
    },
    /// Make a directory. The input line has the name.
    MakeDir {
        /// The parent directory.
        dir: PathBuf,
    },
    /// Rename an entry. The input line has the new name.
    Rename {
        /// The entry.
        from: PathBuf,
    },
    /// Mark (`on` is true) or unmark files. The input line has the pattern.
    MarkPattern {
        /// Mark or unmark.
        on: bool,
    },
    /// Search for files. The fields are the values of the search.
    Find {
        /// The directory where the search starts.
        start: tuifile_core::Location,
    },
    /// Search in the terminal viewer. The input line has the text.
    ViewerSearch,
    /// Open a file with a command line. The input line has the command.
    OpenWithCommand {
        /// The file.
        location: tuifile_core::Location,
        /// The mode of the file.
        mode: u32,
    },
    /// Add or change a file association. The input line has the pattern.
    AssocPattern {
        /// The line to change, or the place of the new line.
        index: usize,
        /// True to change a line, false to add a line.
        change: bool,
    },
    /// Add or change a file association. The input line has the command.
    AssocCommand {
        /// The line to change, or the place of the new line.
        index: usize,
        /// True to change a line, false to add a line.
        change: bool,
        /// The pattern from the first dialog.
        pattern: String,
    },
    /// Open a remote connection. The input line has the URL.
    QuickConnect,
    /// The question about an unknown host key of a server.
    HostKey,
    /// The question for a password or a passphrase. The input line is
    /// secret.
    Secret,
    /// Compare the directories of the two panels. The buttons are the
    /// methods.
    Compare,
    /// The options of a synchronization. The fields are the options.
    Sync,
    /// The question for the side of a delete in the sync preview.
    SyncDeleteSide,
    /// The confirm question of the sync job.
    SyncRun,
    /// The error question of a job.
    JobError(JobId),
    /// The conflict question of a job.
    JobConflict(JobId),
    /// The question of the sync job: delete after a failed copy.
    JobDeleteAnyway(JobId),
    /// The question of the sync job: delete an entry that changed.
    JobDeleteChanged(JobId),
    /// Quit while jobs run.
    Quit,
    /// The progress dialog of the running job.
    Progress,
    /// A dialog that only gives information.
    Notice,
}

/// A line of text that the user can edit.
///
/// The selection is the text between the anchor and the cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    text: String,
    /// The cursor position in characters.
    cursor: usize,
    /// The other end of the selection in characters, if a selection exists.
    anchor: Option<usize>,
}

/// An edit of a text input: a change of the selection or a clipboard
/// operation. The app does the clipboard operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditAction {
    /// Extend the selection one character to the left.
    SelectLeft,
    /// Extend the selection one character to the right.
    SelectRight,
    /// Extend the selection to the start.
    SelectHome,
    /// Extend the selection to the end.
    SelectEnd,
    /// Select all text.
    SelectAll,
    /// Move the cursor to the start of the word on the left.
    WordLeft,
    /// Move the cursor to the end of the word on the right.
    WordRight,
    /// Extend the selection to the start of the word on the left.
    SelectWordLeft,
    /// Extend the selection to the end of the word on the right.
    SelectWordRight,
    /// Remove the text to the start of the word on the left.
    DeleteWordLeft,
    /// Remove the text to the end of the word on the right.
    DeleteWordRight,
    /// Copy the selected text to the clipboard.
    Copy,
    /// Copy the selected text to the clipboard and remove it.
    Cut,
    /// Put the text of the clipboard at the cursor.
    Paste,
}

impl EditAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::SelectLeft => "Extend the text selection to the left.",
            Self::SelectRight => "Extend the text selection to the right.",
            Self::SelectHome => "Extend the text selection to the start.",
            Self::SelectEnd => "Extend the text selection to the end.",
            Self::SelectAll => "Select all the text.",
            Self::WordLeft => "Move the text cursor one word to the left.",
            Self::WordRight => "Move the text cursor one word to the right.",
            Self::SelectWordLeft => "Extend the text selection one word to the left.",
            Self::SelectWordRight => "Extend the text selection one word to the right.",
            Self::DeleteWordLeft => "Remove the word before the text cursor.",
            Self::DeleteWordRight => "Remove the word after the text cursor.",
            Self::Copy => "Copy the selected text. Without a selection, copy all the text.",
            Self::Cut => "Cut the selected text. Without a selection, cut all the text.",
            Self::Paste => "Paste the text of the clipboard.",
        }
    }
}

impl TextInput {
    /// Make an input with a text. The cursor is at the end.
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.chars().count();
        Self {
            text,
            cursor,
            anchor: None,
        }
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The cursor position in characters.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn byte_index(&self, chars: usize) -> usize {
        self.text
            .char_indices()
            .nth(chars)
            .map_or(self.text.len(), |(i, _)| i)
    }

    /// The selected range in characters: start and end. An empty
    /// selection gives `None`.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        (a != self.cursor).then(|| (a.min(self.cursor), a.max(self.cursor)))
    }

    /// The selected text, if a selection exists.
    pub fn selected_text(&self) -> Option<&str> {
        let (a, b) = self.selection()?;
        Some(&self.text[self.byte_index(a)..self.byte_index(b)])
    }

    /// Remove the selected text. The result is true when text was removed.
    pub fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let (start, end) = (self.byte_index(a), self.byte_index(b));
        self.text.replace_range(start..end, "");
        self.cursor = a;
        self.anchor = None;
        true
    }

    /// Select all text. The cursor goes to the end.
    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.len();
    }

    /// Move the cursor to a position. With `select`, the selection
    /// extends to the position.
    pub fn set_cursor(&mut self, pos: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = pos.min(self.len());
    }

    /// Select the word at a position. A word is a sequence of characters
    /// without a space.
    pub fn select_word(&mut self, pos: usize) {
        let chars: Vec<char> = self.text.chars().collect();
        let pos = pos.min(chars.len().saturating_sub(1));
        let Some(&c) = chars.get(pos) else {
            return;
        };
        let space = c.is_whitespace();
        let same = |i: usize| chars[i].is_whitespace() == space;
        let mut start = pos;
        while start > 0 && same(start - 1) {
            start -= 1;
        }
        let mut end = pos + 1;
        while end < chars.len() && same(end) {
            end += 1;
        }
        self.anchor = Some(start);
        self.cursor = end;
    }

    /// Put a character at the cursor. The character replaces the selection.
    pub fn insert(&mut self, c: char) {
        self.delete_selection();
        let i = self.byte_index(self.cursor);
        self.text.insert(i, c);
        self.cursor += 1;
    }

    /// Put a text at the cursor. The text replaces the selection. Line
    /// breaks at the end are removed. Other line breaks and control
    /// characters become spaces.
    pub fn insert_str(&mut self, text: &str) {
        self.delete_selection();
        let clean: String = text
            .trim_end_matches(['\r', '\n'])
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let i = self.byte_index(self.cursor);
        self.text.insert_str(i, &clean);
        self.cursor += clean.chars().count();
    }

    /// Remove the character before the cursor, or the selection.
    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor > 0 {
            self.cursor -= 1;
            let i = self.byte_index(self.cursor);
            self.text.remove(i);
        }
    }

    /// Remove the character at the cursor, or the selection.
    pub fn delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor < self.len() {
            let i = self.byte_index(self.cursor);
            self.text.remove(i);
        }
    }

    /// Move the cursor by `delta` characters. A selection is removed.
    /// The cursor goes to the start or the end of the selection.
    pub fn move_cursor(&mut self, delta: isize) {
        if let Some((a, b)) = self.selection() {
            self.anchor = None;
            self.cursor = if delta < 0 { a } else { b };
            return;
        }
        self.anchor = None;
        self.cursor = self.cursor.saturating_add_signed(delta).min(self.len());
    }

    /// Move the cursor to the start or to the end. A selection is removed.
    pub fn home_end(&mut self, end: bool) {
        self.anchor = None;
        self.cursor = if end { self.len() } else { 0 };
    }

    /// Change the selection for an edit action. The clipboard actions
    /// do nothing here.
    pub fn select(&mut self, action: EditAction) {
        let len = self.len();
        match action {
            EditAction::SelectLeft => self.set_cursor(self.cursor.saturating_sub(1), true),
            EditAction::SelectRight => self.set_cursor(self.cursor + 1, true),
            EditAction::SelectHome => self.set_cursor(0, true),
            EditAction::SelectEnd => self.set_cursor(len, true),
            EditAction::SelectAll => self.select_all(),
            EditAction::WordLeft => {
                let pos = self.word_left();
                self.set_cursor(pos, false);
            }
            EditAction::WordRight => {
                let pos = self.word_right();
                self.set_cursor(pos, false);
            }
            EditAction::SelectWordLeft => self.set_cursor(self.word_left(), true),
            EditAction::SelectWordRight => self.set_cursor(self.word_right(), true),
            EditAction::DeleteWordLeft => {
                if !self.delete_selection() {
                    self.set_cursor(self.word_left(), true);
                    self.delete_selection();
                }
            }
            EditAction::DeleteWordRight => {
                if !self.delete_selection() {
                    self.set_cursor(self.word_right(), true);
                    self.delete_selection();
                }
            }
            EditAction::Copy | EditAction::Cut | EditAction::Paste => {}
        }
    }

    /// The start of the word on the left of the cursor. A word is a
    /// sequence of letters and digits. Other characters, for example a
    /// dot, a dash or a space, separate words.
    fn word_left(&self) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor.min(chars.len());
        while i > 0 && !chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        while i > 0 && chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        i
    }

    /// The end of the word on the right of the cursor.
    fn word_right(&self) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor.min(chars.len());
        while i < chars.len() && !chars[i].is_alphanumeric() {
            i += 1;
        }
        while i < chars.len() && chars[i].is_alphanumeric() {
            i += 1;
        }
        i
    }

    /// Select the name without the extension: put the cursor before the last dot.
    pub fn cursor_before_extension(&mut self) {
        if let Some(dot) = self.text.rfind('.').filter(|&i| i > 0) {
            self.anchor = None;
            self.cursor = self.text[..dot].chars().count();
        }
    }
}

/// A labeled input line of a form dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The text above the input line.
    pub label: String,
    /// The input line.
    pub input: TextInput,
    /// True when the drawing shows `*` for each character.
    pub secret: bool,
    /// The state of a checkbox. A checkbox has no input line. Space
    /// changes the state.
    pub check: Option<bool>,
    /// The options of a choice field and the index of the selected
    /// option. A choice has no input line. Space and the arrow keys
    /// select an option.
    pub choice: Option<(Vec<String>, usize)>,
}

impl Field {
    /// Make a checkbox with a label and a start state.
    pub fn checkbox(label: impl Into<String>, on: bool) -> Self {
        Self {
            label: label.into(),
            input: TextInput::default(),
            secret: false,
            check: Some(on),
            choice: None,
        }
    }

    /// Make a choice with a label, the options and the index of the
    /// start option.
    pub fn choice(label: impl Into<String>, options: &[&str], selected: usize) -> Self {
        Self {
            label: label.into(),
            input: TextInput::default(),
            secret: false,
            check: None,
            choice: Some((
                options.iter().map(ToString::to_string).collect(),
                selected.min(options.len().saturating_sub(1)),
            )),
        }
    }

    /// True for a field without an input line: a checkbox or a choice.
    pub fn is_toggle(&self) -> bool {
        self.check.is_some() || self.choice.is_some()
    }

    /// The index of the selected option of a choice.
    pub fn selected_option(&self) -> Option<usize> {
        self.choice.as_ref().map(|(_, i)| *i)
    }

    /// The text of the selected option of a choice.
    pub fn option_text(&self) -> Option<&str> {
        let (options, i) = self.choice.as_ref()?;
        options.get(*i).map(String::as_str)
    }

    /// Select the next option of a choice, or the previous option when
    /// `back` is true. The list is a ring.
    pub fn cycle(&mut self, back: bool) {
        if let Some((options, i)) = &mut self.choice {
            let n = options.len().max(1);
            *i = if back { (*i + n - 1) % n } else { (*i + 1) % n };
        }
    }

    /// True for a checkbox that is on.
    pub fn is_on(&self) -> bool {
        self.check == Some(true)
    }

    /// Make a field with a label and a start text.
    pub fn new(label: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            input: TextInput::new(text),
            secret: false,
            check: None,
            choice: None,
        }
    }
}

/// How important a dialog is. It sets the color of the border.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// A normal dialog.
    Normal,
    /// A question after a conflict.
    Warn,
    /// A dialog that can remove data, or an error.
    Danger,
}

/// A dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    /// The title in the border.
    pub title: String,
    /// The lines of text.
    pub lines: Vec<String>,
    /// The input line, if the dialog has one.
    pub input: Option<TextInput>,
    /// True when the drawing shows `*` for each character of the input
    /// line. The text in the state is not changed.
    pub secret: bool,
    /// The fields of a form dialog. A form has no `input`. The keyboard
    /// focus moves through the fields and then through the buttons.
    pub fields: Vec<Field>,
    /// The index of the focus in a form: the fields first, then the buttons.
    pub focus: usize,
    /// The buttons.
    pub buttons: Vec<Button>,
    /// The index of the selected button.
    pub selected: usize,
    /// The color of the border.
    pub tone: Tone,
    /// A progress bar under the lines, from 0.0 to 1.0.
    pub gauge: Option<f64>,
    /// What the app does after the dialog.
    pub purpose: Purpose,
}

/// The result of a key in a dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The dialog stays open.
    Open,
    /// The user pushed the button with this index.
    Pushed(usize),
    /// The user closed the dialog without a decision.
    Cancelled,
}

impl Dialog {
    /// Make a dialog without an input line. The first button is selected.
    pub fn confirm(
        title: impl Into<String>,
        lines: Vec<String>,
        buttons: &[Button],
        tone: Tone,
        purpose: Purpose,
    ) -> Self {
        Self {
            title: title.into(),
            lines,
            input: None,
            secret: false,
            fields: Vec::new(),
            focus: 0,
            buttons: buttons.to_vec(),
            selected: 0,
            tone,
            gauge: None,
            purpose,
        }
    }

    /// Make a dialog with an input line and the buttons OK and Cancel.
    pub fn input(
        title: impl Into<String>,
        prompt: impl Into<String>,
        text: impl Into<String>,
        purpose: Purpose,
    ) -> Self {
        Self {
            title: title.into(),
            lines: vec![prompt.into()],
            input: Some(TextInput::new(text)),
            secret: false,
            fields: Vec::new(),
            focus: 0,
            buttons: OK_CANCEL.to_vec(),
            selected: 0,
            tone: Tone::Normal,
            gauge: None,
            purpose,
        }
    }

    /// Make a dialog with a secret input line, for example a password.
    /// The drawing shows `*` for each character.
    pub fn secret_input(
        title: impl Into<String>,
        prompt: impl Into<String>,
        purpose: Purpose,
    ) -> Self {
        let mut d = Self::input(title, prompt, "", purpose);
        d.secret = true;
        d
    }

    /// Make a form dialog with labeled fields. The focus starts in the
    /// first field. Enter in a field pushes the first button.
    pub fn form(
        title: impl Into<String>,
        lines: Vec<String>,
        fields: Vec<Field>,
        buttons: &[Button],
        purpose: Purpose,
    ) -> Self {
        Self {
            title: title.into(),
            lines,
            input: None,
            secret: false,
            fields,
            focus: 0,
            buttons: buttons.to_vec(),
            selected: 0,
            tone: Tone::Normal,
            gauge: None,
            purpose,
        }
    }

    /// Make the copy or the move dialog. The fields are the target
    /// directory, the name mask and the checkboxes of the options. Only
    /// a copy has the checkbox for links.
    pub fn transfer(
        title: impl Into<String>,
        prompt: impl Into<String>,
        dest: impl Into<String>,
        mode: Mode,
        purpose: Purpose,
    ) -> Self {
        let mut fields = vec![
            Field::new("Target directory:", dest),
            Field::new(
                "Target pattern (* is the old name, ? is one character):",
                KEEP_NAME,
            ),
            Field::checkbox("Keep the owner", true),
            Field::checkbox("Keep the permissions", true),
            Field::checkbox("Keep the times", true),
        ];
        if mode == Mode::Copy {
            fields.push(Field::checkbox("Copy the files that links point to", false));
        }
        Self::form(
            title,
            vec![prompt.into()],
            fields,
            &TRANSFER_BUTTONS,
            purpose,
        )
    }

    /// The copy options of the copy or the move dialog.
    pub fn copy_options(&self) -> Result<CopyOptions, MaskError> {
        use transfer_field as f;
        let on = |i: usize| self.fields.get(i).is_some_and(Field::is_on);
        let mask = NameMask::parse(self.field_text(f::MASK))?;
        Ok(CopyOptions {
            keep: Keep {
                owner: on(f::OWNER),
                permissions: on(f::PERMISSIONS),
                times: on(f::TIMES),
            },
            follow_links: on(f::FOLLOW),
            mask: (!mask.keeps_names()).then_some(mask),
        })
    }

    /// The text of a field of a form. An unknown index gives "".
    pub fn field_text(&self, index: usize) -> &str {
        self.fields.get(index).map_or("", |f| f.input.text())
    }

    /// The index of the field that has the focus, if a field has it.
    pub fn focused_field(&self) -> Option<usize> {
        (self.focus < self.fields.len()).then_some(self.focus)
    }

    /// True when the button with this index shows the focus.
    pub fn button_focused(&self, index: usize) -> bool {
        index == self.selected && (self.fields.is_empty() || self.focused_field().is_none())
    }

    /// Change the state of the checkbox at `index`.
    pub fn toggle(&mut self, index: usize) {
        if let Some(f) = self.fields.get_mut(index) {
            if let Some(on) = f.check {
                f.check = Some(!on);
            } else {
                f.cycle(false);
            }
        }
    }

    fn handle_form(&mut self, action: DialogAction) -> Outcome {
        let nf = self.fields.len();
        let ring = nf + self.buttons.len();
        let focus = self.focused_field();
        if let Some(i) = focus
            && self.fields[i].is_toggle()
        {
            match action {
                DialogAction::Char(' ') => {
                    self.toggle(i);
                    return Outcome::Open;
                }
                DialogAction::Left | DialogAction::Right if self.fields[i].choice.is_some() => {
                    self.fields[i].cycle(action == DialogAction::Left);
                    return Outcome::Open;
                }
                DialogAction::Char(c) => {
                    let lower = c.to_ascii_lowercase();
                    if let Some(k) = self.buttons.iter().position(|b| b.hotkey == lower) {
                        self.selected = k;
                        return Outcome::Pushed(k);
                    }
                    return Outcome::Open;
                }
                DialogAction::Left
                | DialogAction::Right
                | DialogAction::Home
                | DialogAction::End
                | DialogAction::Backspace
                | DialogAction::Delete
                | DialogAction::Edit(_) => return Outcome::Open,
                _ => {}
            }
        }
        let field = focus;
        match action {
            DialogAction::Confirm => {
                return Outcome::Pushed(if field.is_some() { 0 } else { self.selected });
            }
            DialogAction::Cancel => return Outcome::Cancelled,
            DialogAction::NextButton | DialogAction::PrevButton => {
                self.focus = if action == DialogAction::NextButton {
                    (self.focus + 1) % ring
                } else {
                    (self.focus + ring - 1) % ring
                };
                if self.focus >= nf {
                    self.selected = self.focus - nf;
                }
            }
            DialogAction::Left | DialogAction::Right => {
                let d = if action == DialogAction::Left { -1 } else { 1 };
                match field {
                    Some(i) => self.fields[i].input.move_cursor(d),
                    None => {
                        let n = self.buttons.len();
                        self.selected = (self.selected + n).saturating_add_signed(d) % n;
                        self.focus = nf + self.selected;
                    }
                }
            }
            DialogAction::Home | DialogAction::End => {
                if let Some(i) = field {
                    self.fields[i].input.home_end(action == DialogAction::End);
                }
            }
            DialogAction::Backspace => {
                if let Some(i) = field {
                    self.fields[i].input.backspace();
                }
            }
            DialogAction::Delete => {
                if let Some(i) = field {
                    self.fields[i].input.delete();
                }
            }
            DialogAction::Push(k) if k < self.buttons.len() => {
                self.selected = k;
                self.focus = nf + k;
                return Outcome::Pushed(k);
            }
            DialogAction::Push(_) => {}
            DialogAction::Edit(e) => {
                if let Some(i) = field {
                    self.fields[i].input.select(e);
                }
            }
            DialogAction::Char(c) => match field {
                Some(i) => self.fields[i].input.insert(c),
                None => {
                    let lower = c.to_ascii_lowercase();
                    if let Some(k) = self.buttons.iter().position(|b| b.hotkey == lower) {
                        self.selected = k;
                        return Outcome::Pushed(k);
                    }
                }
            },
        }
        Outcome::Open
    }

    /// The input line or the field that has the focus, if one exists.
    pub fn focused_input_mut(&mut self) -> Option<&mut TextInput> {
        if let Some(i) = self.focused_field()
            && self.fields[i].is_toggle()
        {
            return None;
        }
        match self.focused_field() {
            Some(i) if !self.fields.is_empty() => Some(&mut self.fields[i].input),
            _ if !self.fields.is_empty() => None,
            _ => self.input.as_mut(),
        }
    }

    /// True when the drawing must hide the text of the focused input.
    pub fn focused_input_secret(&self) -> bool {
        match self.focused_field() {
            Some(i) if !self.fields.is_empty() => self.fields[i].secret,
            _ => self.secret,
        }
    }

    /// The text of the input line. A dialog without input gives "".
    pub fn text(&self) -> &str {
        self.input.as_ref().map_or("", TextInput::text)
    }

    /// Change the state for a dialog action.
    pub fn handle(&mut self, action: DialogAction) -> Outcome {
        if !self.fields.is_empty() {
            return self.handle_form(action);
        }
        let n = self.buttons.len().max(1);
        match action {
            DialogAction::Confirm => return Outcome::Pushed(self.selected),
            DialogAction::Cancel => return Outcome::Cancelled,
            DialogAction::NextButton => self.selected = (self.selected + 1) % n,
            DialogAction::PrevButton => self.selected = (self.selected + n - 1) % n,
            DialogAction::Left | DialogAction::Right => {
                let d = if action == DialogAction::Left { -1 } else { 1 };
                match &mut self.input {
                    Some(i) => i.move_cursor(d),
                    None if d < 0 => self.selected = (self.selected + n - 1) % n,
                    None => self.selected = (self.selected + 1) % n,
                }
            }
            DialogAction::Home | DialogAction::End => {
                if let Some(i) = &mut self.input {
                    i.home_end(action == DialogAction::End);
                }
            }
            DialogAction::Backspace => {
                if let Some(i) = &mut self.input {
                    i.backspace();
                }
            }
            DialogAction::Delete => {
                if let Some(i) = &mut self.input {
                    i.delete();
                }
            }
            DialogAction::Push(k) if k < self.buttons.len() => {
                self.selected = k;
                return Outcome::Pushed(k);
            }
            DialogAction::Push(_) => {}
            DialogAction::Edit(e) => {
                if let Some(i) = &mut self.input {
                    i.select(e);
                }
            }
            DialogAction::Char(c) => match &mut self.input {
                Some(i) => i.insert(c),
                None => {
                    let lower = c.to_ascii_lowercase();
                    if let Some(k) = self.buttons.iter().position(|b| b.hotkey == lower) {
                        self.selected = k;
                        return Outcome::Pushed(k);
                    }
                }
            },
        }
        Outcome::Open
    }
}

/// An action of a dialog. The dialog keymap gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogAction {
    /// Push the selected button.
    Confirm,
    /// Close the dialog without a decision.
    Cancel,
    /// Select the next button.
    NextButton,
    /// Select the previous button.
    PrevButton,
    /// Move the text cursor left, or select the previous button.
    Left,
    /// Move the text cursor right, or select the next button.
    Right,
    /// Move the text cursor to the start.
    Home,
    /// Move the text cursor to the end.
    End,
    /// Remove the character before the text cursor.
    Backspace,
    /// Remove the character at the text cursor.
    Delete,
    /// Write a character, or push the button with this hotkey.
    Char(char),
    /// Push the button with this index. A mouse click gives it.
    Push(usize),
    /// Change the text selection, or use the clipboard.
    Edit(EditAction),
}

impl DialogAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Confirm => "Confirm the dialog.",
            Self::Cancel => "Cancel the dialog.",
            Self::NextButton => "Select the next button.",
            Self::PrevButton => "Select the previous button.",
            Self::Left => "Move the text cursor to the left.",
            Self::Right => "Move the text cursor to the right.",
            Self::Home => "Move the text cursor to the start.",
            Self::End => "Move the text cursor to the end.",
            Self::Backspace => "Remove the character before the text cursor.",
            Self::Delete => "Remove the character at the text cursor.",
            Self::Char(_) => "Add a character to the text.",
            Self::Push(_) => "Push a button of the dialog.",
            Self::Edit(e) => e.description(),
        }
    }
}

#[cfg(test)]
mod word_tests {
    use super::*;

    #[test]
    fn word_moves_and_deletes() {
        let mut i = TextInput::new("my-file name.txt");
        i.select(EditAction::WordLeft);
        assert_eq!(i.cursor(), 13);
        i.select(EditAction::WordLeft);
        assert_eq!(i.cursor(), 8);
        i.select(EditAction::SelectWordLeft);
        assert_eq!(i.selected_text(), Some("file "));
        i.select(EditAction::WordRight);
        assert_eq!(i.cursor(), 7);
        i.select(EditAction::WordRight);
        assert_eq!(i.cursor(), 12);
        i.select(EditAction::DeleteWordLeft);
        assert_eq!(i.text(), "my-file .txt");
        i.home_end(false);
        i.select(EditAction::DeleteWordRight);
        assert_eq!(i.text(), "-file .txt");
        i.select(EditAction::SelectWordRight);
        assert_eq!(i.selected_text(), Some("-file"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_extends_and_replaces() {
        let mut i = TextInput::new("hello.txt");
        i.home_end(false);
        for _ in 0..5 {
            i.select(EditAction::SelectRight);
        }
        assert_eq!(i.selected_text(), Some("hello"));
        i.insert('X');
        assert_eq!(i.text(), "X.txt");
        assert_eq!(i.selection(), None);
        i.select(EditAction::SelectEnd);
        assert_eq!(i.selected_text(), Some(".txt"));
        i.backspace();
        assert_eq!(i.text(), "X");
    }

    #[test]
    fn move_collapses_the_selection() {
        let mut i = TextInput::new("abcdef");
        i.select(EditAction::SelectLeft);
        i.select(EditAction::SelectLeft);
        i.move_cursor(-1);
        assert_eq!((i.cursor(), i.selection()), (4, None));
        i.select_all();
        i.move_cursor(1);
        assert_eq!((i.cursor(), i.selection()), (6, None));
    }

    #[test]
    fn insert_str_cleans_line_breaks() {
        let mut i = TextInput::new("ab");
        i.set_cursor(1, false);
        i.insert_str("x\ny\tz\r\n");
        assert_eq!(i.text(), "ax y zb");
        assert_eq!(i.cursor(), 6);
        i.select_all();
        i.insert_str("ü");
        assert_eq!(i.text(), "ü");
    }

    #[test]
    fn select_word_stops_at_spaces() {
        let mut i = TextInput::new("my file.txt  x");
        i.select_word(5);
        assert_eq!(i.selected_text(), Some("file.txt"));
        i.select_word(11);
        assert_eq!(i.selected_text(), Some("  "));
        let mut empty = TextInput::default();
        empty.select_word(3);
        assert_eq!(empty.selection(), None);
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn transfer_dialog_gives_the_copy_options() {
        use transfer_field as f;
        let purpose = Purpose::Transfer {
            mode: Mode::Copy,
            sources: vec![],
        };
        let mut d = Dialog::transfer("Copy", "Copy a to:", "/t", Mode::Copy, purpose);
        assert_eq!(d.fields.len(), 6);
        assert_eq!(d.field_text(f::DEST), "/t");
        assert_eq!(d.copy_options(), Ok(CopyOptions::default()));
        // Tab goes to the first checkbox. Space changes it. Text keys do
        // not write in a checkbox.
        d.handle(DialogAction::NextButton);
        d.handle(DialogAction::NextButton);
        assert_eq!(d.focused_field(), Some(f::OWNER));
        assert!(d.focused_input_mut().is_none());
        assert_eq!(d.handle(DialogAction::Char(' ')), Outcome::Open);
        assert_eq!(d.handle(DialogAction::Char('x')), Outcome::Open);
        d.toggle(f::TIMES);
        d.toggle(f::FOLLOW);
        d.fields[f::MASK].input = TextInput::new("*.bak");
        let o = d.copy_options().expect("options");
        assert_eq!(
            o.keep,
            Keep {
                owner: false,
                permissions: true,
                times: false,
            }
        );
        assert!(o.follow_links);
        assert_eq!(o.mask, Some(NameMask::parse("*.bak").expect("mask")));
        // The hotkey of a button works in a checkbox.
        assert_eq!(d.handle(DialogAction::Char('k')), Outcome::Pushed(1));
        d.fields[f::MASK].input = TextInput::new(" ");
        assert_eq!(d.copy_options(), Err(MaskError::Empty));

        let purpose = Purpose::Transfer {
            mode: Mode::Move,
            sources: vec![],
        };
        let d = Dialog::transfer("Move", "Move a to:", "/t", Mode::Move, purpose);
        assert_eq!(d.fields.len(), 5);
        assert!(!d.copy_options().expect("options").follow_links);
    }

    #[test]
    fn dialog_edit_selects_in_the_focused_field() {
        let mut d = find_form();
        d.handle(DialogAction::Edit(EditAction::SelectAll));
        let all = d.fields[0].input.text().to_string();
        assert_eq!(d.fields[0].input.selected_text(), Some(all.as_str()));
        assert_eq!(d.fields[1].input.selection(), None);
    }

    #[test]
    fn secret_input_keeps_the_text() {
        let mut d = Dialog::secret_input("Password", "Password for a@b", Purpose::Secret);
        assert!(d.secret);
        d.handle(DialogAction::Char('x'));
        d.handle(DialogAction::Char('y'));
        assert_eq!(d.text(), "xy");
        assert!(!Dialog::input("t", "p", "", Purpose::Notice).secret);
        assert!(!Field::new("a", "b").secret);
    }

    #[test]
    fn text_input_edits_unicode() {
        let mut t = TextInput::new("aé");
        assert_eq!(t.cursor(), 2);
        t.insert('x');
        assert_eq!(t.text(), "aéx");
        t.move_cursor(-2);
        t.backspace();
        assert_eq!(t.text(), "éx");
        t.delete();
        assert_eq!(t.text(), "x");
        t.home_end(true);
        t.move_cursor(5);
        assert_eq!(t.cursor(), 1);
        let mut t = TextInput::new("report.final.pdf");
        t.cursor_before_extension();
        assert_eq!(t.cursor(), 12);
        let mut t = TextInput::new(".hidden");
        t.cursor_before_extension();
        assert_eq!(t.cursor(), 7);
    }

    #[test]
    fn buttons_and_hotkeys() {
        let mut d = Dialog::confirm("t", vec![], &CONFLICT_BUTTONS, Tone::Warn, Purpose::Quit);
        assert_eq!(d.handle(DialogAction::PrevButton), Outcome::Open);
        assert_eq!(d.selected, 4);
        assert_eq!(d.handle(DialogAction::Right), Outcome::Open);
        assert_eq!(d.selected, 0);
        assert_eq!(d.handle(DialogAction::Char('S')), Outcome::Pushed(2));
        assert_eq!(d.handle(DialogAction::Char('z')), Outcome::Open);
        assert_eq!(d.handle(DialogAction::Cancel), Outcome::Cancelled);
    }

    fn find_form() -> Dialog {
        Dialog::form(
            "Find",
            vec![],
            vec![Field::new("Name", "*"), Field::new("Text", "")],
            &[Button::new("Find", 'f'), Button::new("Cancel", 'c')],
            Purpose::Notice,
        )
    }

    #[test]
    fn form_moves_focus_through_fields_and_buttons() {
        let mut d = find_form();
        assert_eq!(d.focused_field(), Some(0));
        d.handle(DialogAction::NextButton);
        assert_eq!(d.focused_field(), Some(1));
        d.handle(DialogAction::Char('c'));
        assert_eq!(d.field_text(1), "c");
        assert_eq!(d.field_text(0), "*");
        d.handle(DialogAction::NextButton);
        assert_eq!(d.focused_field(), None);
        assert!(d.button_focused(0));
        // A letter on a button pushes the hotkey.
        assert_eq!(d.handle(DialogAction::Char('c')), Outcome::Pushed(1));
        d.handle(DialogAction::NextButton);
        assert!(d.button_focused(1));
        d.handle(DialogAction::NextButton);
        assert_eq!(d.focused_field(), Some(0));
        d.handle(DialogAction::PrevButton);
        assert!(d.button_focused(1));
        assert_eq!(d.handle(DialogAction::Confirm), Outcome::Pushed(1));
    }

    #[test]
    fn form_enter_in_a_field_pushes_the_first_button() {
        let mut d = find_form();
        d.handle(DialogAction::Backspace);
        assert_eq!(d.field_text(0), "");
        assert_eq!(d.handle(DialogAction::Confirm), Outcome::Pushed(0));
        assert_eq!(d.handle(DialogAction::Push(1)), Outcome::Pushed(1));
        assert!(d.button_focused(1));
        assert_eq!(d.handle(DialogAction::Cancel), Outcome::Cancelled);
    }

    #[test]
    fn input_dialog_takes_letters_as_text() {
        let mut d = Dialog::input("t", "Name:", "", Purpose::Quit);
        d.handle(DialogAction::Char('o'));
        d.handle(DialogAction::Char('k'));
        d.handle(DialogAction::Left);
        assert_eq!(d.text(), "ok");
        assert_eq!(d.input.as_ref().map(TextInput::cursor), Some(1));
        assert_eq!(d.selected, 0);
        d.handle(DialogAction::NextButton);
        assert_eq!(d.handle(DialogAction::Confirm), Outcome::Pushed(1));
    }
}
