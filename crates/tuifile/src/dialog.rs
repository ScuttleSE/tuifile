//! The dialogs: confirm, input, question and progress.
//!
//! All dialogs use one layout: a title, lines of text, an optional input
//! line and a row of buttons. The keymap gives the dialog actions. This
//! module keeps the state. The `ui` module draws it.

use std::path::PathBuf;

use tuifile_core::ops::Mode;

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
pub const TRANSFER_BUTTONS: [Button; 3] = [
    Button::new("OK", 'o'),
    Button::new("OK and check", 'k'),
    Button::new("Cancel", 'c'),
];
/// The buttons of the permanent delete. "Cancel" is first and is the default.
pub const DELETE_BUTTONS: [Button; 2] = [Button::new("Cancel", 'c'), Button::new("Delete", 'd')];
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
/// The buttons of the find dialog.
pub const FIND_BUTTONS: [Button; 2] = [Button::new("Find", 'f'), Button::new("Cancel", 'c')];
/// The buttons of the compare dialog.
pub const COMPARE_BUTTONS: [Button; 4] = [
    Button::new("Time", 't'),
    Button::new("Size", 's'),
    Button::new("Content", 'o'),
    Button::new("Cancel", 'c'),
];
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
    /// Search for files. The fields are the name patterns and the text.
    Find {
        /// The directory where the search starts.
        start: PathBuf,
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
    /// The error question of a job.
    JobError(JobId),
    /// The conflict question of a job.
    JobConflict(JobId),
    /// Quit while jobs run.
    Quit,
    /// The progress dialog of the running job.
    Progress,
    /// A dialog that only gives information.
    Notice,
}

/// A line of text that the user can edit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    text: String,
    /// The cursor position in characters.
    cursor: usize,
}

impl TextInput {
    /// Make an input with a text. The cursor is at the end.
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.chars().count();
        Self { text, cursor }
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The cursor position in characters.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    fn byte_index(&self, chars: usize) -> usize {
        self.text
            .char_indices()
            .nth(chars)
            .map_or(self.text.len(), |(i, _)| i)
    }

    /// Put a character at the cursor.
    pub fn insert(&mut self, c: char) {
        let i = self.byte_index(self.cursor);
        self.text.insert(i, c);
        self.cursor += 1;
    }

    /// Remove the character before the cursor.
    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            let i = self.byte_index(self.cursor);
            self.text.remove(i);
        }
    }

    /// Remove the character at the cursor.
    pub fn delete(&mut self) {
        if self.cursor < self.text.chars().count() {
            let i = self.byte_index(self.cursor);
            self.text.remove(i);
        }
    }

    /// Move the cursor by `delta` characters.
    pub fn move_cursor(&mut self, delta: isize) {
        let len = self.text.chars().count();
        self.cursor = self.cursor.saturating_add_signed(delta).min(len);
    }

    /// Move the cursor to the start or to the end.
    pub fn home_end(&mut self, end: bool) {
        self.cursor = if end { self.text.chars().count() } else { 0 };
    }

    /// Select the name without the extension: put the cursor before the last dot.
    pub fn cursor_before_extension(&mut self) {
        if let Some(dot) = self.text.rfind('.').filter(|&i| i > 0) {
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
}

impl Field {
    /// Make a field with a label and a start text.
    pub fn new(label: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            input: TextInput::new(text),
            secret: false,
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

    fn handle_form(&mut self, action: DialogAction) -> Outcome {
        let nf = self.fields.len();
        let ring = nf + self.buttons.len();
        let field = self.focused_field();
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
