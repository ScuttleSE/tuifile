//! The multi-rename dialog.
//!
//! The dialog covers the panels. It has fields for the name pattern, for
//! Search and Replace, for Regex and Case and for the counter. A list
//! shows the old name and the new name of each entry. This module keeps
//! the state. The `ui` module draws it. The app starts the job.

use std::{collections::HashSet, ffi::OsString, path::PathBuf};

use tuifile_core::rename::{Case, Options, PlannedName, Problem, RenameInput, plan};

use crate::dialog::{EditAction, TextInput};

/// The field of the name pattern.
pub const FOCUS_PATTERN: usize = 0;
/// The field Search.
pub const FOCUS_SEARCH: usize = 1;
/// The field Replace.
pub const FOCUS_REPLACE: usize = 2;
/// The switch Regex.
pub const FOCUS_REGEX: usize = 3;
/// The choice Case.
pub const FOCUS_CASE: usize = 4;
/// The field of the first counter value.
pub const FOCUS_START: usize = 5;
/// The field of the counter step.
pub const FOCUS_STEP: usize = 6;
/// The field of the number of digits of the counter.
pub const FOCUS_DIGITS: usize = 7;
/// The button "Rename".
pub const FOCUS_RENAME: usize = 8;
/// The button "Cancel".
pub const FOCUS_CANCEL: usize = 9;
/// The number of fields and buttons.
pub const FOCUS_COUNT: usize = 10;

/// The largest number of digits of the counter. A larger value is not useful.
const MAX_DIGITS: usize = 255;

/// An action in the multi-rename dialog. The keymap gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameAction {
    /// Move the focus to the next field or button.
    Next,
    /// Move the focus to the previous field or button.
    Prev,
    /// Scroll the list by a number of rows.
    Scroll(isize),
    /// Scroll the list one page up.
    PageUp,
    /// Scroll the list one page down.
    PageDown,
    /// Move the text cursor left, change Case, or select a button.
    Left,
    /// Move the text cursor right, change Case, or select a button.
    Right,
    /// Move the text cursor to the start of the field.
    Home,
    /// Move the text cursor to the end of the field.
    End,
    /// Write a character in a field. Space changes Regex and Case.
    Char(char),
    /// Remove the character before the text cursor.
    Backspace,
    /// Remove the character at the text cursor.
    Delete,
    /// Push the focused button. In a field, push "Rename".
    Confirm,
    /// Close the dialog.
    Close,
    /// Move the focus to a field or a button. A click gives it.
    Focus(usize),
    /// Change the text selection, or use the clipboard.
    Edit(EditAction),
}

/// The state of the multi-rename dialog.
#[derive(Debug)]
pub struct MultiRename {
    /// The directory of the entries.
    pub dir: PathBuf,
    /// The index of the focused field or button.
    pub focus: usize,
    /// The index of the first row of the list that shows.
    pub offset: usize,
    /// The name pattern.
    pub pattern: TextInput,
    /// The text to find.
    pub search: TextInput,
    /// The replacement text.
    pub replace: TextInput,
    /// True when Search is a regular expression.
    pub regex: bool,
    /// The change of the letters.
    pub case: Case,
    /// The first value of the counter.
    pub start: TextInput,
    /// The step of the counter.
    pub step: TextInput,
    /// The number of digits of the counter.
    pub digits: TextInput,
    inputs: Vec<RenameInput>,
    others: HashSet<OsString>,
    parent_name: String,
    planned: Vec<PlannedName>,
    error: Option<String>,
}

/// The text of a problem for the list.
pub fn problem_text(p: Problem) -> &'static str {
    match p {
        Problem::Empty => "Empty",
        Problem::DotName => "\".\" or \"..\"",
        Problem::InvalidChar => "\"/\" in name",
        Problem::TooLong => "Too long",
        Problem::Duplicate => "Duplicate",
        Problem::Exists => "Exists",
        Problem::NonUtf8 => "Not UTF-8",
    }
}

/// The text of a value of Case.
pub fn case_text(case: Case) -> &'static str {
    match case {
        Case::Keep => "Keep",
        Case::Lower => "Lower",
        Case::Upper => "Upper",
        Case::FirstUpper => "First upper",
    }
}

fn next_case(case: Case, forward: bool) -> Case {
    const ORDER: [Case; 4] = [Case::Keep, Case::Lower, Case::Upper, Case::FirstUpper];
    let i = ORDER.iter().position(|c| *c == case).unwrap_or(0);
    let n = ORDER.len();
    ORDER[if forward {
        (i + 1) % n
    } else {
        (i + n - 1) % n
    }]
}

impl MultiRename {
    /// Make the dialog. `inputs` are the entries to rename. `others` has
    /// the names in the directory that the job does not rename.
    /// `parent_name` is the value of `[P]`.
    pub fn new(
        dir: PathBuf,
        parent_name: String,
        inputs: Vec<RenameInput>,
        others: HashSet<OsString>,
    ) -> Self {
        let mut s = Self {
            dir,
            focus: FOCUS_PATTERN,
            offset: 0,
            pattern: TextInput::new(Options::default().pattern),
            search: TextInput::default(),
            replace: TextInput::default(),
            regex: false,
            case: Case::Keep,
            start: TextInput::new("1"),
            step: TextInput::new("1"),
            digits: TextInput::new("1"),
            inputs,
            others,
            parent_name,
            planned: Vec::new(),
            error: None,
        };
        s.recompute();
        s
    }

    /// The old name and the new name of each entry.
    pub fn planned(&self) -> &[PlannedName] {
        &self.planned
    }

    /// The message about a pattern or a counter that is not correct.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.inputs.len()
    }

    /// True when the dialog has no entries.
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }

    /// The number of entries with a new name that is not the old name.
    pub fn changed(&self) -> usize {
        self.planned.iter().filter(|p| p.old != p.new).count()
    }

    /// The number of entries with a problem.
    pub fn problems(&self) -> usize {
        self.planned.iter().filter(|p| p.problem.is_some()).count()
    }

    /// True when the button "Rename" is enabled. There is no error and no
    /// problem, and at least one name changes.
    pub fn can_rename(&self) -> bool {
        self.error.is_none() && self.problems() == 0 && self.changed() > 0
    }

    /// The pairs for the job: the old name and the new name of each
    /// entry that changes.
    pub fn pairs(&self) -> Vec<(OsString, OsString)> {
        self.planned
            .iter()
            .filter(|p| p.old != p.new)
            .map(|p| (p.old.clone(), p.new.clone()))
            .collect()
    }

    /// The new name of an entry, when the job renames it.
    pub fn new_name_of(&self, old: &std::ffi::OsStr) -> Option<OsString> {
        self.planned
            .iter()
            .find(|p| p.old == old && p.old != p.new)
            .map(|p| p.new.clone())
    }

    /// The text input of a focus index. Switches and buttons give `None`.
    pub fn input(&self, focus: usize) -> Option<&TextInput> {
        match focus {
            FOCUS_PATTERN => Some(&self.pattern),
            FOCUS_SEARCH => Some(&self.search),
            FOCUS_REPLACE => Some(&self.replace),
            FOCUS_START => Some(&self.start),
            FOCUS_STEP => Some(&self.step),
            FOCUS_DIGITS => Some(&self.digits),
            _ => None,
        }
    }

    /// The text input that has the focus, if a field has it.
    pub fn focused_input_mut(&mut self) -> Option<&mut TextInput> {
        self.input_mut(self.focus)
    }

    fn input_mut(&mut self, focus: usize) -> Option<&mut TextInput> {
        match focus {
            FOCUS_PATTERN => Some(&mut self.pattern),
            FOCUS_SEARCH => Some(&mut self.search),
            FOCUS_REPLACE => Some(&mut self.replace),
            FOCUS_START => Some(&mut self.start),
            FOCUS_STEP => Some(&mut self.step),
            FOCUS_DIGITS => Some(&mut self.digits),
            _ => None,
        }
    }

    /// Compute the new names again. A field change calls it.
    pub fn recompute(&mut self) {
        self.error = None;
        let mut options = Options {
            pattern: self.pattern.text().to_string(),
            search: self.search.text().to_string(),
            replace: self.replace.text().to_string(),
            regex: self.regex,
            case: self.case,
            ..Options::default()
        };
        match self.start.text().trim().parse::<i64>() {
            Ok(n) => options.counter_start = n,
            Err(_) => self.error = Some("The counter start is not a number".into()),
        }
        match self.step.text().trim().parse::<i64>() {
            Ok(n) => options.counter_step = n,
            Err(_) => self.error = Some("The counter step is not a number".into()),
        }
        match self.digits.text().trim().parse::<usize>() {
            Ok(n) => options.counter_digits = n.min(MAX_DIGITS),
            Err(_) => self.error = Some("The counter digits are not a number".into()),
        }
        self.planned = match plan(&self.inputs, &self.parent_name, &self.others, &options) {
            Ok(p) => p,
            Err(e) => {
                self.error = Some(e.to_string());
                self.inputs
                    .iter()
                    .map(|i| PlannedName {
                        old: i.name.clone(),
                        new: i.name.clone(),
                        problem: None,
                    })
                    .collect()
            }
        };
    }

    /// Do an action. `rows` is the number of rows of the list.
    ///
    /// `Confirm` and `Close` do nothing here. The app does them.
    pub fn handle(&mut self, action: RenameAction, rows: usize) {
        let page = rows.saturating_sub(1).max(1) as isize;
        match action {
            RenameAction::Next => self.focus = (self.focus + 1) % FOCUS_COUNT,
            RenameAction::Prev => self.focus = (self.focus + FOCUS_COUNT - 1) % FOCUS_COUNT,
            RenameAction::Focus(i) => self.focus = i.min(FOCUS_COUNT - 1),
            RenameAction::Scroll(d) => self.scroll(d, rows),
            RenameAction::PageUp => self.scroll(-page, rows),
            RenameAction::PageDown => self.scroll(page, rows),
            RenameAction::Left => self.horizontal(false),
            RenameAction::Right => self.horizontal(true),
            RenameAction::Home => {
                if let Some(i) = self.input_mut(self.focus) {
                    i.move_cursor(isize::MIN);
                }
            }
            RenameAction::End => {
                if let Some(i) = self.input_mut(self.focus) {
                    i.move_cursor(isize::MAX);
                }
            }
            RenameAction::Char(c) => self.write(c),
            RenameAction::Backspace => self.edit(TextInput::backspace),
            RenameAction::Delete => self.edit(TextInput::delete),
            RenameAction::Edit(e) => {
                if let Some(i) = self.input_mut(self.focus) {
                    i.select(e);
                }
                if matches!(e, EditAction::DeleteWordLeft | EditAction::DeleteWordRight) {
                    self.recompute();
                }
            }
            RenameAction::Confirm | RenameAction::Close => {}
        }
    }

    fn scroll(&mut self, delta: isize, rows: usize) {
        let max = self.planned.len().saturating_sub(rows);
        self.offset = self.offset.saturating_add_signed(delta).min(max);
    }

    fn horizontal(&mut self, forward: bool) {
        let delta = if forward { 1 } else { -1 };
        match self.focus {
            FOCUS_CASE => {
                self.case = next_case(self.case, forward);
                self.recompute();
            }
            FOCUS_RENAME | FOCUS_CANCEL => {
                self.focus = if forward { FOCUS_CANCEL } else { FOCUS_RENAME };
            }
            f => {
                if let Some(i) = self.input_mut(f) {
                    i.move_cursor(delta);
                }
            }
        }
    }

    fn write(&mut self, c: char) {
        match self.focus {
            FOCUS_REGEX if c == ' ' => {
                self.regex = !self.regex;
                self.recompute();
            }
            FOCUS_CASE if c == ' ' => {
                self.case = next_case(self.case, true);
                self.recompute();
            }
            f => {
                if let Some(i) = self.input_mut(f) {
                    i.insert(c);
                    self.recompute();
                }
            }
        }
    }

    fn edit(&mut self, op: fn(&mut TextInput)) {
        if let Some(i) = self.input_mut(self.focus) {
            op(i);
            self.recompute();
        }
    }
}

impl RenameAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Next => "Go to the next field.",
            Self::Prev => "Go to the previous field.",
            Self::Scroll(_) => "Scroll the list of names.",
            Self::PageUp => "Scroll the list of names one page up.",
            Self::PageDown => "Scroll the list of names one page down.",
            Self::Left => "Move the text cursor to the left.",
            Self::Right => "Move the text cursor to the right.",
            Self::Home => "Move the text cursor to the start.",
            Self::End => "Move the text cursor to the end.",
            Self::Char(_) => "Add a character to the field.",
            Self::Backspace => "Remove the character before the text cursor.",
            Self::Delete => "Remove the character at the text cursor.",
            Self::Confirm => "Rename the files.",
            Self::Close => "Close the dialog without a rename.",
            Self::Focus(_) => "Go to a field.",
            Self::Edit(e) => e.description(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str) -> RenameInput {
        RenameInput {
            name: name.into(),
            is_dir: false,
            mtime: None,
        }
    }

    fn dialog(names: &[&str], others: &[&str]) -> MultiRename {
        MultiRename::new(
            PathBuf::from("/d"),
            "d".into(),
            names.iter().map(|n| input(n)).collect(),
            others.iter().map(OsString::from).collect(),
        )
    }

    fn type_text(d: &mut MultiRename, text: &str) {
        for c in text.chars() {
            d.handle(RenameAction::Char(c), 10);
        }
    }

    fn news(d: &MultiRename) -> Vec<String> {
        d.planned()
            .iter()
            .map(|p| p.new.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn default_changes_nothing() {
        let d = dialog(&["a.txt", "b"], &[]);
        assert_eq!(news(&d), ["a.txt", "b"]);
        assert_eq!(d.changed(), 0);
        assert!(!d.can_rename());
        assert!(d.error().is_none());
    }

    #[test]
    fn typing_in_the_pattern_recomputes() {
        let mut d = dialog(&["a.txt", "b.txt"], &[]);
        d.handle(RenameAction::Home, 10);
        d.handle(RenameAction::Right, 10);
        d.handle(RenameAction::Right, 10);
        d.handle(RenameAction::Right, 10);
        type_text(&mut d, "_[C]");
        assert_eq!(d.pattern.text(), "[N]_[C].[E]");
        assert_eq!(news(&d), ["a_1.txt", "b_2.txt"]);
        assert_eq!(d.changed(), 2);
        assert!(d.can_rename());
        assert_eq!(
            d.pairs(),
            [
                (OsString::from("a.txt"), OsString::from("a_1.txt")),
                (OsString::from("b.txt"), OsString::from("b_2.txt"))
            ]
        );
        // Remove the `]` of `[N]`.
        d.handle(RenameAction::Home, 10);
        d.handle(RenameAction::Right, 10);
        d.handle(RenameAction::Right, 10);
        d.handle(RenameAction::Right, 10);
        d.handle(RenameAction::Backspace, 10);
        assert!(d.error().is_some());
        assert!(!d.can_rename());
        type_text(&mut d, "]");
        assert!(d.error().is_none());
    }

    #[test]
    fn search_and_replace_use_the_fields() {
        let mut d = dialog(&["foo.txt"], &[]);
        d.handle(RenameAction::Next, 10);
        type_text(&mut d, "foo");
        d.handle(RenameAction::Next, 10);
        type_text(&mut d, "bar");
        assert_eq!(news(&d), ["bar.txt"]);
        assert_eq!(
            d.new_name_of("foo.txt".as_ref()),
            Some(OsString::from("bar.txt"))
        );
        assert_eq!(d.new_name_of("other".as_ref()), None);
    }

    #[test]
    fn space_is_text_in_fields_and_toggles_switches() {
        let mut d = dialog(&["a"], &[]);
        d.handle(RenameAction::Next, 10);
        type_text(&mut d, "a b");
        assert_eq!(d.search.text(), "a b");
        d.focus = FOCUS_REGEX;
        d.handle(RenameAction::Char(' '), 10);
        assert!(d.regex);
        // `a b` is a valid regular expression.
        assert!(d.error().is_none());
        d.handle(RenameAction::Char(' '), 10);
        assert!(!d.regex);
        d.focus = FOCUS_CASE;
        for expected in [Case::Lower, Case::Upper, Case::FirstUpper, Case::Keep] {
            d.handle(RenameAction::Char(' '), 10);
            assert_eq!(d.case, expected);
        }
        d.handle(RenameAction::Left, 10);
        assert_eq!(d.case, Case::FirstUpper);
        d.handle(RenameAction::Right, 10);
        assert_eq!(d.case, Case::Keep);
    }

    #[test]
    fn case_and_regex_change_the_names() {
        let mut d = dialog(&["Ab.TXT"], &[]);
        d.focus = FOCUS_CASE;
        d.handle(RenameAction::Char(' '), 10);
        assert_eq!(news(&d), ["ab.txt"]);
        d.focus = FOCUS_SEARCH;
        type_text(&mut d, "(");
        assert!(d.error().is_none());
        d.focus = FOCUS_REGEX;
        d.handle(RenameAction::Char(' '), 10);
        assert!(d.error().is_some());
        assert!(!d.can_rename());
    }

    #[test]
    fn focus_moves_through_fields_and_buttons() {
        let mut d = dialog(&["a"], &[]);
        assert_eq!(d.focus, FOCUS_PATTERN);
        for _ in 0..FOCUS_COUNT {
            d.handle(RenameAction::Next, 10);
        }
        assert_eq!(d.focus, FOCUS_PATTERN);
        d.handle(RenameAction::Prev, 10);
        assert_eq!(d.focus, FOCUS_CANCEL);
        d.handle(RenameAction::Left, 10);
        assert_eq!(d.focus, FOCUS_RENAME);
        d.handle(RenameAction::Right, 10);
        assert_eq!(d.focus, FOCUS_CANCEL);
        d.handle(RenameAction::Focus(FOCUS_STEP), 10);
        assert_eq!(d.focus, FOCUS_STEP);
        // A character on a button does nothing.
        d.focus = FOCUS_RENAME;
        d.handle(RenameAction::Char('x'), 10);
        assert_eq!(d.pattern.text(), "[N].[E]");
    }

    #[test]
    fn counter_fields_are_checked() {
        let mut d = dialog(&["a", "b"], &[]);
        d.pattern = TextInput::new("[C]");
        d.focus = FOCUS_START;
        d.start = TextInput::new("");
        d.recompute();
        assert!(d.error().is_some());
        assert!(!d.can_rename());
        type_text(&mut d, "10");
        d.focus = FOCUS_STEP;
        d.handle(RenameAction::Backspace, 10);
        type_text(&mut d, "5");
        d.focus = FOCUS_DIGITS;
        d.handle(RenameAction::Backspace, 10);
        type_text(&mut d, "4");
        assert!(d.error().is_none());
        assert_eq!(news(&d), ["0010", "0015"]);
    }

    #[test]
    fn problems_disable_rename() {
        let mut d = dialog(&["a.txt", "b.txt"], &["c.txt"]);
        d.pattern = TextInput::new("c.txt");
        d.recompute();
        assert!(d.problems() > 0);
        assert!(!d.can_rename());
        let exists = d
            .planned()
            .iter()
            .any(|p| p.problem == Some(Problem::Exists));
        let dup = d
            .planned()
            .iter()
            .any(|p| p.problem == Some(Problem::Duplicate));
        assert!(exists || dup);
        d.pattern = TextInput::new("[N]x.[E]");
        d.recompute();
        assert!(d.can_rename());
    }

    #[test]
    fn scroll_is_clamped() {
        let names: Vec<String> = (0..20).map(|i| format!("f{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut d = dialog(&refs, &[]);
        d.handle(RenameAction::Scroll(-1), 5);
        assert_eq!(d.offset, 0);
        d.handle(RenameAction::PageDown, 5);
        assert_eq!(d.offset, 4);
        d.handle(RenameAction::Scroll(100), 5);
        assert_eq!(d.offset, 15);
        d.handle(RenameAction::PageUp, 5);
        assert_eq!(d.offset, 11);
    }

    #[test]
    fn text_cursor_keys_edit_the_field() {
        let mut d = dialog(&["a"], &[]);
        d.handle(RenameAction::Home, 10);
        type_text(&mut d, "x");
        assert_eq!(d.pattern.text(), "x[N].[E]");
        d.handle(RenameAction::End, 10);
        d.handle(RenameAction::Left, 10);
        d.handle(RenameAction::Delete, 10);
        assert_eq!(d.pattern.text(), "x[N].[E");
        assert!(d.error().is_some());
    }

    #[test]
    fn problem_texts_are_short() {
        for p in [
            Problem::Empty,
            Problem::DotName,
            Problem::InvalidChar,
            Problem::TooLong,
            Problem::Duplicate,
            Problem::Exists,
            Problem::NonUtf8,
        ] {
            assert!(problem_text(p).len() < 16);
        }
    }
}
