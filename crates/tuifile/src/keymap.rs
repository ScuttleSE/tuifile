//! The keymap: it converts key events to actions.

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::{
    action::{Action, FilterAction},
    dialog::{DialogAction, EditAction},
    help::HelpAction,
    joblist::JobListAction,
    menu::MenuAction,
    menubar::MenuBarAction,
    multi_rename::RenameAction,
    syncview::SyncViewAction,
    viewer::ViewerAction,
};

/// A key and its modifiers, in a normalized form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyChord {
    /// The key.
    pub code: KeyCode,
    /// The modifier keys that the user holds.
    pub modifiers: KeyModifiers,
}

impl KeyChord {
    /// Make a normalized chord.
    ///
    /// Shift is removed for character keys, with one exception: a letter
    /// with Control keeps Shift. Thus Ctrl+Shift+F is not Ctrl+F.
    /// `BackTab` becomes `Tab` with Shift. Letters become lower case.
    /// Only Shift, Control and Alt stay in the modifiers.
    pub fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        let mut modifiers =
            modifiers & (KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT);
        let code = match code {
            KeyCode::BackTab => {
                modifiers |= KeyModifiers::SHIFT;
                KeyCode::Tab
            }
            KeyCode::Char(c) => {
                if !(c.is_ascii_alphabetic() && modifiers.contains(KeyModifiers::CONTROL)) {
                    modifiers.remove(KeyModifiers::SHIFT);
                }
                KeyCode::Char(c.to_ascii_lowercase())
            }
            other => other,
        };
        Self { code, modifiers }
    }
}

impl From<&KeyEvent> for KeyChord {
    fn from(e: &KeyEvent) -> Self {
        Self::new(e.code, e.modifiers)
    }
}

/// The names of the keys without a character.
const KEY_NAMES: [(&str, KeyCode); 17] = [
    ("up", KeyCode::Up),
    ("down", KeyCode::Down),
    ("left", KeyCode::Left),
    ("right", KeyCode::Right),
    ("pageup", KeyCode::PageUp),
    ("pagedown", KeyCode::PageDown),
    ("home", KeyCode::Home),
    ("end", KeyCode::End),
    ("enter", KeyCode::Enter),
    ("esc", KeyCode::Esc),
    ("escape", KeyCode::Esc),
    ("tab", KeyCode::Tab),
    ("backspace", KeyCode::Backspace),
    ("insert", KeyCode::Insert),
    ("delete", KeyCode::Delete),
    ("space", KeyCode::Char(' ')),
    ("plus", KeyCode::Char('+')),
];

/// Parse a key name of the config, for example `ctrl+h`, `shift+f6`
/// or `alt+pagedown`. The case of the letters is not important.
pub fn parse_chord(text: &str) -> Result<KeyChord, String> {
    let lower = text.trim().to_ascii_lowercase();
    let bad = || format!("The key \"{text}\" is not a known key");
    let (mods, key) = if lower == "+" {
        ("", "+")
    } else {
        match lower.rsplit_once('+') {
            // "ctrl++" has the key "+".
            Some((m, "")) => (m.strip_suffix('+').ok_or_else(bad)?, "+"),
            Some((m, k)) => (m, k),
            None => ("", lower.as_str()),
        }
    };
    let mut modifiers = KeyModifiers::NONE;
    for m in mods.split('+').filter(|m| !m.is_empty()) {
        modifiers |= match m {
            "ctrl" | "control" => KeyModifiers::CONTROL,
            "alt" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => return Err(bad()),
        };
    }
    let code = if let Some((_, c)) = KEY_NAMES.iter().find(|(n, _)| *n == key) {
        *c
    } else if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        if !(1..=24).contains(&n) {
            return Err(bad());
        }
        KeyCode::F(n)
    } else {
        let mut chars = key.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => KeyCode::Char(c),
            _ => return Err(bad()),
        }
    };
    Ok(KeyChord::new(code, modifiers))
}

/// The name of a chord in the form that the config uses, for example
/// `Ctrl+H` or `F5`.
pub fn format_chord(chord: KeyChord) -> String {
    let mut out = String::new();
    for (flag, name) in [
        (KeyModifiers::CONTROL, "Ctrl+"),
        (KeyModifiers::ALT, "Alt+"),
        (KeyModifiers::SHIFT, "Shift+"),
    ] {
        if chord.modifiers.contains(flag) {
            out.push_str(name);
        }
    }
    let key = match chord.code {
        KeyCode::F(n) => format!("F{n}"),
        KeyCode::Char(' ') => "Space".to_string(),
        KeyCode::Char(c) => c.to_uppercase().collect(),
        KeyCode::Up => "Up".into(),
        KeyCode::Down => "Down".into(),
        KeyCode::Left => "Left".into(),
        KeyCode::Right => "Right".into(),
        KeyCode::PageUp => "PageUp".into(),
        KeyCode::PageDown => "PageDown".into(),
        KeyCode::Home => "Home".into(),
        KeyCode::End => "End".into(),
        KeyCode::Enter => "Enter".into(),
        KeyCode::Esc => "Esc".into(),
        KeyCode::Tab => "Tab".into(),
        KeyCode::Backspace => "Backspace".into(),
        KeyCode::Insert => "Insert".into(),
        KeyCode::Delete => "Delete".into(),
        other => format!("{other:?}"),
    };
    out.push_str(&key);
    out
}

/// The character of a text key: a key press of a character without
/// Control and Alt. Other keys give `None`.
pub fn text_char(event: &KeyEvent) -> Option<char> {
    let plain = !event
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match event.code {
        KeyCode::Char(c) if plain && event.kind != KeyEventKind::Release => Some(c),
        _ => None,
    }
}

/// The keys of the text selection: Shift with an arrow key, Home or End.
const SELECT_KEYS: [(KeyCode, EditAction); 4] = [
    (KeyCode::Left, EditAction::SelectLeft),
    (KeyCode::Right, EditAction::SelectRight),
    (KeyCode::Home, EditAction::SelectHome),
    (KeyCode::End, EditAction::SelectEnd),
];

/// The keys of the text clipboard that do not use a letter: Ctrl+Insert,
/// Shift+Delete and Shift+Insert.
const CLIP_KEYS: [(KeyCode, KeyModifiers, EditAction); 3] = [
    (KeyCode::Insert, KeyModifiers::CONTROL, EditAction::Copy),
    (KeyCode::Delete, KeyModifiers::SHIFT, EditAction::Cut),
    (KeyCode::Insert, KeyModifiers::SHIFT, EditAction::Paste),
];

/// The keys of the text clipboard with a letter: Ctrl+A, Ctrl+C,
/// Ctrl+X and Ctrl+V.
const LETTER_CLIP_KEYS: [(char, EditAction); 4] = [
    ('a', EditAction::SelectAll),
    ('c', EditAction::Copy),
    ('x', EditAction::Cut),
    ('v', EditAction::Paste),
];

/// All the edit keys of a text input in a dialog.
fn text_edit_keys() -> Vec<(KeyChord, EditAction)> {
    let mut keys: Vec<(KeyChord, EditAction)> = SELECT_KEYS
        .iter()
        .map(|&(c, a)| (KeyChord::new(c, KeyModifiers::SHIFT), a))
        .collect();
    keys.extend(CLIP_KEYS.iter().map(|&(c, m, a)| (KeyChord::new(c, m), a)));
    keys.extend(
        LETTER_CLIP_KEYS
            .iter()
            .map(|&(c, a)| (KeyChord::new(KeyCode::Char(c), KeyModifiers::CONTROL), a)),
    );
    keys.extend(WORD_KEYS.iter().map(|&(c, m, a)| (KeyChord::new(c, m), a)));
    keys
}

/// The keys that move the text cursor by words or remove words.
const WORD_KEYS: [(KeyCode, KeyModifiers, EditAction); 6] = [
    (KeyCode::Left, KeyModifiers::CONTROL, EditAction::WordLeft),
    (KeyCode::Right, KeyModifiers::CONTROL, EditAction::WordRight),
    (
        KeyCode::Left,
        KeyModifiers::CONTROL.union(KeyModifiers::SHIFT),
        EditAction::SelectWordLeft,
    ),
    (
        KeyCode::Right,
        KeyModifiers::CONTROL.union(KeyModifiers::SHIFT),
        EditAction::SelectWordRight,
    ),
    (
        KeyCode::Backspace,
        KeyModifiers::CONTROL,
        EditAction::DeleteWordLeft,
    ),
    (
        KeyCode::Delete,
        KeyModifiers::CONTROL,
        EditAction::DeleteWordRight,
    ),
];

/// A map from key chords to actions.
#[derive(Debug, Clone, Default)]
pub struct Keymap {
    map: HashMap<KeyChord, Action>,
}

impl Keymap {
    /// Make the default keymap. It uses the keys of Double Commander.
    pub fn double_commander() -> Self {
        let none = KeyModifiers::NONE;
        let ctrl = KeyModifiers::CONTROL;
        let shift = KeyModifiers::SHIFT;
        let mut k = Self::default();
        let table = [
            (KeyCode::Up, none, Action::CursorUp),
            (KeyCode::Down, none, Action::CursorDown),
            (KeyCode::PageUp, none, Action::PageUp),
            (KeyCode::PageDown, none, Action::PageDown),
            (KeyCode::Home, none, Action::CursorHome),
            (KeyCode::End, none, Action::CursorEnd),
            (KeyCode::Enter, none, Action::Open),
            (KeyCode::Backspace, none, Action::Parent),
            (KeyCode::Tab, none, Action::SwitchPanel),
            (KeyCode::Tab, shift, Action::SwitchPanel),
            (KeyCode::Char('h'), ctrl, Action::ToggleHidden),
            (KeyCode::F(10), none, Action::Quit),
            (KeyCode::Char('q'), ctrl, Action::Quit),
            (KeyCode::F(3), ctrl, Action::SortByName),
            (KeyCode::F(4), ctrl, Action::SortByExtension),
            (KeyCode::F(5), ctrl, Action::SortByTime),
            (KeyCode::F(6), ctrl, Action::SortBySize),
            (KeyCode::Char('r'), ctrl, Action::Refresh),
            (KeyCode::Insert, none, Action::ToggleMark),
            (KeyCode::Char(' '), none, Action::ToggleMarkSize),
            (KeyCode::Char('*'), none, Action::InvertMarks),
            (KeyCode::Char('a'), ctrl, Action::MarkAll),
            (KeyCode::Char('+'), none, Action::MarkPattern),
            (KeyCode::Char('-'), none, Action::UnmarkPattern),
            (KeyCode::F(5), none, Action::Copy),
            (KeyCode::F(6), none, Action::Move),
            (KeyCode::F(6), shift, Action::Rename),
            (KeyCode::F(2), none, Action::Rename),
            (KeyCode::F(7), none, Action::MakeDir),
            (KeyCode::F(8), none, Action::Trash),
            (KeyCode::Delete, none, Action::Trash),
            (KeyCode::F(8), shift, Action::Delete),
            (KeyCode::Delete, shift, Action::Delete),
            (KeyCode::F(12), none, Action::ShowJobs),
            (KeyCode::F(3), none, Action::View),
            (KeyCode::F(4), none, Action::Edit),
            (KeyCode::Char('t'), KeyModifiers::ALT, Action::ThemeMenu),
            (KeyCode::Char('t'), ctrl, Action::NewTab),
            (KeyCode::Char('w'), ctrl, Action::CloseTab),
            (KeyCode::Tab, ctrl, Action::NextTab),
            (KeyCode::Tab, ctrl | shift, Action::PrevTab),
            (KeyCode::PageDown, ctrl, Action::NextTab),
            (KeyCode::PageUp, ctrl, Action::PrevTab),
            (KeyCode::Char('u'), ctrl, Action::SwapPanels),
            (KeyCode::Left, ctrl, Action::OpenInOther),
            (KeyCode::Right, ctrl, Action::OpenInOther),
            (KeyCode::Left, KeyModifiers::ALT, Action::Back),
            (KeyCode::Right, KeyModifiers::ALT, Action::Forward),
            (KeyCode::Down, KeyModifiers::ALT, Action::HistoryMenu),
            (KeyCode::Char('d'), ctrl, Action::Hotlist),
            (KeyCode::Char('f'), ctrl, Action::Connect),
            (KeyCode::Char('f'), ctrl | shift, Action::Disconnect),
            (KeyCode::Char('o'), KeyModifiers::ALT, Action::OpenWith),
            (KeyCode::F(5), KeyModifiers::ALT, Action::Pack),
            (KeyCode::F(9), none, Action::Follow),
            (KeyCode::F(3), shift, Action::ViewFocused),
            (KeyCode::Char('c'), ctrl, Action::ClipCopy),
            (KeyCode::Char('x'), ctrl, Action::ClipCut),
            (KeyCode::Char('v'), ctrl, Action::ClipPaste),
            (KeyCode::Char('c'), KeyModifiers::ALT, Action::CopyPaths),
            (KeyCode::F(7), KeyModifiers::ALT, Action::Find),
            (KeyCode::F(1), none, Action::ShowHelp),
            (KeyCode::Esc, KeyModifiers::NONE, Action::MenuBar),
            (KeyCode::Char('s'), ctrl, Action::QuickFilter),
            (KeyCode::Char('m'), ctrl, Action::MultiRename),
            (KeyCode::F(2), shift, Action::Compare),
            (KeyCode::F(2), ctrl, Action::Synchronize),
            (KeyCode::Char('q'), KeyModifiers::ALT, Action::PreviewPanel),
            (KeyCode::Char('a'), KeyModifiers::ALT, Action::AddToStash),
            (KeyCode::Char('s'), KeyModifiers::ALT, Action::ShowStash),
            (KeyCode::Delete, KeyModifiers::ALT, Action::RemoveFromStash),
        ];
        for (code, modifiers, action) in table {
            k.bind(KeyChord::new(code, modifiers), action);
        }
        k
    }

    /// Make the keymap of the terminal viewer.
    pub fn viewer() -> Self {
        let none = KeyModifiers::NONE;
        let shift = KeyModifiers::SHIFT;
        let mut k = Self::default();
        let table = [
            (KeyCode::Esc, none, ViewerAction::Close),
            (KeyCode::F(3), none, ViewerAction::Close),
            (KeyCode::F(10), none, ViewerAction::Close),
            (KeyCode::Char('q'), none, ViewerAction::Close),
            (KeyCode::Up, none, ViewerAction::Scroll(-1)),
            (KeyCode::Down, none, ViewerAction::Scroll(1)),
            (KeyCode::PageUp, none, ViewerAction::PageUp),
            (KeyCode::PageDown, none, ViewerAction::PageDown),
            (KeyCode::Char(' '), none, ViewerAction::PageDown),
            (KeyCode::Home, none, ViewerAction::Home),
            (KeyCode::End, none, ViewerAction::End),
            (KeyCode::Left, none, ViewerAction::Left),
            (KeyCode::Right, none, ViewerAction::Right),
            (KeyCode::F(2), none, ViewerAction::ToggleWrap),
            (KeyCode::Char('w'), none, ViewerAction::ToggleWrap),
            (KeyCode::F(4), none, ViewerAction::ToggleHex),
            (KeyCode::Char('h'), none, ViewerAction::ToggleHex),
            (KeyCode::F(7), none, ViewerAction::Search),
            (KeyCode::Char('/'), none, ViewerAction::Search),
            (KeyCode::F(7), shift, ViewerAction::SearchNext),
            (KeyCode::Char('n'), none, ViewerAction::SearchNext),
            (KeyCode::Char('p'), none, ViewerAction::SearchPrev),
        ];
        for (code, modifiers, action) in table {
            k.bind(KeyChord::new(code, modifiers), Action::Viewer(action));
        }
        k
    }

    /// Make the keymap of the multi-rename dialog.
    ///
    /// [`Keymap::multi_rename_action`] adds the text keys.
    pub fn multi_rename() -> Self {
        let none = KeyModifiers::NONE;
        let shift = KeyModifiers::SHIFT;
        let mut k = Self::default();
        let table = [
            (KeyCode::Tab, none, RenameAction::Next),
            (KeyCode::Tab, shift, RenameAction::Prev),
            (KeyCode::Up, none, RenameAction::Scroll(-1)),
            (KeyCode::Down, none, RenameAction::Scroll(1)),
            (KeyCode::PageUp, none, RenameAction::PageUp),
            (KeyCode::PageDown, none, RenameAction::PageDown),
            (KeyCode::Left, none, RenameAction::Left),
            (KeyCode::Right, none, RenameAction::Right),
            (KeyCode::Home, none, RenameAction::Home),
            (KeyCode::End, none, RenameAction::End),
            (KeyCode::Backspace, none, RenameAction::Backspace),
            (KeyCode::Delete, none, RenameAction::Delete),
            (KeyCode::Enter, none, RenameAction::Confirm),
            (KeyCode::Esc, none, RenameAction::Close),
            (KeyCode::F(10), none, RenameAction::Close),
        ];
        for (code, modifiers, action) in table {
            k.bind(
                KeyChord::new(code, modifiers),
                Action::MultiRenameDialog(action),
            );
        }
        for (chord, e) in text_edit_keys() {
            k.bind(chord, Action::MultiRenameDialog(RenameAction::Edit(e)));
        }
        k
    }

    /// Find the action of a key in the multi-rename dialog. A text key
    /// gives a character.
    pub fn multi_rename_action(&self, event: &KeyEvent) -> Option<Action> {
        if let Some(a) = self.action(event) {
            return Some(a);
        }
        text_char(event).map(|c| Action::MultiRenameDialog(RenameAction::Char(c)))
    }

    /// Make the keymap of the quick filter line.
    ///
    /// [`Keymap::filter_action`] adds the text keys.
    pub fn quick_filter() -> Self {
        let none = KeyModifiers::NONE;
        let mut k = Self::default();
        let table = [
            (KeyCode::Up, FilterAction::Up),
            (KeyCode::Down, FilterAction::Down),
            (KeyCode::PageUp, FilterAction::PageUp),
            (KeyCode::PageDown, FilterAction::PageDown),
            (KeyCode::Home, FilterAction::Home),
            (KeyCode::End, FilterAction::End),
            (KeyCode::Backspace, FilterAction::Backspace),
            (KeyCode::Enter, FilterAction::Keep),
            (KeyCode::Esc, FilterAction::Clear),
        ];
        for (code, action) in table {
            k.bind(KeyChord::new(code, none), Action::Filter(action));
        }
        k
    }

    /// Find the action of a key in the quick filter line. A text key
    /// gives a character for the filter.
    pub fn filter_action(&self, event: &KeyEvent) -> Option<Action> {
        if let Some(a) = self.action(event) {
            return Some(a);
        }
        text_char(event).map(|c| Action::Filter(FilterAction::Char(c)))
    }

    /// Make the keymap of the theme menu.
    pub fn menu() -> Self {
        let none = KeyModifiers::NONE;
        let mut k = Self::default();
        let table = [
            (KeyCode::Up, MenuAction::Up),
            (KeyCode::Down, MenuAction::Down),
            (KeyCode::Home, MenuAction::Home),
            (KeyCode::End, MenuAction::End),
            (KeyCode::PageUp, MenuAction::Home),
            (KeyCode::PageDown, MenuAction::End),
            (KeyCode::Enter, MenuAction::Confirm),
            (KeyCode::Esc, MenuAction::Cancel),
            (KeyCode::F(10), MenuAction::Cancel),
            (KeyCode::Insert, MenuAction::Add),
            (KeyCode::Char('a'), MenuAction::Add),
            (KeyCode::Delete, MenuAction::Remove),
            (KeyCode::Char('d'), MenuAction::Remove),
            (KeyCode::Char('e'), MenuAction::Change),
        ];
        for (code, action) in table {
            k.bind(KeyChord::new(code, none), Action::Menu(action));
        }
        k
    }

    /// Make the keymap of the help screen.
    ///
    /// [`Keymap::help_action`] adds the text keys.
    pub fn help() -> Self {
        let none = KeyModifiers::NONE;
        let mut k = Self::default();
        let table = [
            (KeyCode::Up, HelpAction::Up),
            (KeyCode::Down, HelpAction::Down),
            (KeyCode::PageUp, HelpAction::PageUp),
            (KeyCode::PageDown, HelpAction::PageDown),
            (KeyCode::Home, HelpAction::Home),
            (KeyCode::End, HelpAction::End),
            (KeyCode::Backspace, HelpAction::Backspace),
            (KeyCode::Esc, HelpAction::Close),
            (KeyCode::F(1), HelpAction::Close),
            (KeyCode::F(10), HelpAction::Close),
        ];
        for (code, action) in table {
            k.bind(KeyChord::new(code, none), Action::Help(action));
        }
        k
    }

    /// Find the action of a key in the help screen. A text key gives a
    /// character for the filter.
    pub fn help_action(&self, event: &KeyEvent) -> Option<Action> {
        if let Some(a) = self.action(event) {
            return Some(a);
        }
        text_char(event).map(|c| Action::Help(HelpAction::Char(c)))
    }

    /// Make the keymap of the job list.
    pub fn job_list() -> Self {
        let none = KeyModifiers::NONE;
        let ctrl = KeyModifiers::CONTROL;
        let mut k = Self::default();
        let table = [
            (KeyCode::Up, none, JobListAction::Up),
            (KeyCode::Down, none, JobListAction::Down),
            (KeyCode::Home, none, JobListAction::Home),
            (KeyCode::End, none, JobListAction::End),
            (KeyCode::PageUp, none, JobListAction::Home),
            (KeyCode::PageDown, none, JobListAction::End),
            (KeyCode::Char(' '), none, JobListAction::Pause),
            (KeyCode::Char('p'), none, JobListAction::Pause),
            (KeyCode::Delete, none, JobListAction::Stop),
            (KeyCode::Char('s'), none, JobListAction::Stop),
            (KeyCode::Up, ctrl, JobListAction::MoveUp),
            (KeyCode::Down, ctrl, JobListAction::MoveDown),
            (KeyCode::Char('-'), none, JobListAction::MoveUp),
            (KeyCode::Char('+'), none, JobListAction::MoveDown),
            (KeyCode::Char('q'), none, JobListAction::NextQueue),
            (KeyCode::Esc, none, JobListAction::Close),
            (KeyCode::Enter, none, JobListAction::Close),
            (KeyCode::F(10), none, JobListAction::Close),
            (KeyCode::F(12), none, JobListAction::Close),
        ];
        for (code, modifiers, action) in table {
            k.bind(KeyChord::new(code, modifiers), Action::JobList(action));
        }
        k
    }

    /// Make the keymap of the sync preview.
    pub fn sync_view() -> Self {
        let none = KeyModifiers::NONE;
        let mut k = Self::default();
        let mut table = vec![
            (KeyCode::Up, SyncViewAction::Up),
            (KeyCode::Down, SyncViewAction::Down),
            (KeyCode::PageUp, SyncViewAction::PageUp),
            (KeyCode::PageDown, SyncViewAction::PageDown),
            (KeyCode::Home, SyncViewAction::Home),
            (KeyCode::End, SyncViewAction::End),
            (KeyCode::Right, SyncViewAction::CopyRight),
            (KeyCode::Left, SyncViewAction::CopyLeft),
            (KeyCode::Char(' '), SyncViewAction::Skip),
            (KeyCode::Delete, SyncViewAction::Delete),
            (KeyCode::Insert, SyncViewAction::Mark),
            (KeyCode::F(5), SyncViewAction::Run),
            (KeyCode::Enter, SyncViewAction::Run),
            (KeyCode::Esc, SyncViewAction::Close),
            (KeyCode::F(10), SyncViewAction::Close),
        ];
        for (i, c) in ('1'..='5').enumerate() {
            table.push((KeyCode::Char(c), SyncViewAction::Filter(i)));
        }
        for (code, action) in table {
            k.bind(KeyChord::new(code, none), Action::SyncView(action));
        }
        k
    }

    /// Make the keymap of the open menu bar.
    ///
    /// [`Keymap::menu_bar_action`] adds the letter keys.
    pub fn menu_bar() -> Self {
        let none = KeyModifiers::NONE;
        let mut k = Self::default();
        let table = [
            (KeyCode::Left, MenuBarAction::Left),
            (KeyCode::Right, MenuBarAction::Right),
            (KeyCode::Up, MenuBarAction::Up),
            (KeyCode::Down, MenuBarAction::Down),
            (KeyCode::Home, MenuBarAction::Home),
            (KeyCode::End, MenuBarAction::End),
            (KeyCode::Enter, MenuBarAction::Confirm),
            (KeyCode::Esc, MenuBarAction::Close),
            (KeyCode::F(10), MenuBarAction::Close),
        ];
        for (code, action) in table {
            k.bind(KeyChord::new(code, none), Action::MenuBarNav(action));
        }
        k
    }

    /// Find the action of a key in the open menu bar. A text key selects
    /// the item with this first letter.
    pub fn menu_bar_action(&self, event: &KeyEvent) -> Option<Action> {
        if let Some(a) = self.action(event) {
            return Some(a);
        }
        text_char(event).map(|c| Action::MenuBarNav(MenuBarAction::Letter(c)))
    }

    /// Make the keymap of the dialogs.
    ///
    /// [`Keymap::dialog_action`] adds the text keys.
    pub fn dialog() -> Self {
        let none = KeyModifiers::NONE;
        let shift = KeyModifiers::SHIFT;
        let mut k = Self::default();
        let table = [
            (KeyCode::Enter, none, DialogAction::Confirm),
            (KeyCode::Esc, none, DialogAction::Cancel),
            (KeyCode::Tab, none, DialogAction::NextButton),
            (KeyCode::Tab, shift, DialogAction::PrevButton),
            (KeyCode::Left, none, DialogAction::Left),
            (KeyCode::Right, none, DialogAction::Right),
            (KeyCode::Home, none, DialogAction::Home),
            (KeyCode::End, none, DialogAction::End),
            (KeyCode::Backspace, none, DialogAction::Backspace),
            (KeyCode::Delete, none, DialogAction::Delete),
            (KeyCode::F(10), none, DialogAction::Cancel),
        ];
        for (code, modifiers, action) in table {
            k.bind(KeyChord::new(code, modifiers), Action::Dialog(action));
        }
        for (chord, e) in text_edit_keys() {
            k.bind(chord, Action::Dialog(DialogAction::Edit(e)));
        }
        k
    }

    /// Find the action of a key in a dialog. A text key gives a character.
    pub fn dialog_action(&self, event: &KeyEvent) -> Option<Action> {
        if let Some(a) = self.action(event) {
            return Some(a);
        }
        text_char(event).map(|c| Action::Dialog(DialogAction::Char(c)))
    }

    /// Make the keymap of the inline rename.
    ///
    /// [`Keymap::inline_rename_action`] adds the text keys. The keys that
    /// move the cursor of the panel stop the rename.
    pub fn inline_rename() -> Self {
        let none = KeyModifiers::NONE;
        let mut k = Self::default();
        let table = [
            (KeyCode::Enter, DialogAction::Confirm),
            (KeyCode::Esc, DialogAction::Cancel),
            (KeyCode::F(10), DialogAction::Cancel),
            (KeyCode::Tab, DialogAction::Cancel),
            (KeyCode::Up, DialogAction::Cancel),
            (KeyCode::Down, DialogAction::Cancel),
            (KeyCode::PageUp, DialogAction::Cancel),
            (KeyCode::PageDown, DialogAction::Cancel),
            (KeyCode::Left, DialogAction::Left),
            (KeyCode::Right, DialogAction::Right),
            (KeyCode::Home, DialogAction::Home),
            (KeyCode::End, DialogAction::End),
            (KeyCode::Backspace, DialogAction::Backspace),
            (KeyCode::Delete, DialogAction::Delete),
        ];
        for (code, action) in table {
            k.bind(KeyChord::new(code, none), Action::InlineRename(action));
        }
        k.bind(
            KeyChord::new(KeyCode::Tab, KeyModifiers::SHIFT),
            Action::InlineRename(DialogAction::Cancel),
        );
        for (chord, e) in text_edit_keys() {
            k.bind(chord, Action::InlineRename(DialogAction::Edit(e)));
        }
        k
    }

    /// Find the action of a key in the inline rename. A text key gives a
    /// character.
    pub fn inline_rename_action(&self, event: &KeyEvent) -> Option<Action> {
        if let Some(a) = self.action(event) {
            return Some(a);
        }
        text_char(event).map(|c| Action::InlineRename(DialogAction::Char(c)))
    }

    /// Make the keymap of the command line. It applies when the command line has text.
    ///
    /// [`text_char`] gives the text keys.
    pub fn command_line() -> Self {
        let none = KeyModifiers::NONE;
        let mut k = Self::default();
        let table = [
            (KeyCode::Enter, DialogAction::Confirm),
            (KeyCode::Esc, DialogAction::Cancel),
            (KeyCode::Left, DialogAction::Left),
            (KeyCode::Right, DialogAction::Right),
            (KeyCode::Backspace, DialogAction::Backspace),
            (KeyCode::Delete, DialogAction::Delete),
        ];
        for (code, action) in table {
            k.bind(KeyChord::new(code, none), Action::CommandLine(action));
        }
        // Ctrl+A, Ctrl+C, Ctrl+X and Ctrl+V stay with the files.
        for (code, e) in SELECT_KEYS {
            k.bind(
                KeyChord::new(code, KeyModifiers::SHIFT),
                Action::CommandLine(DialogAction::Edit(e)),
            );
        }
        for (code, modifiers, e) in CLIP_KEYS {
            k.bind(
                KeyChord::new(code, modifiers),
                Action::CommandLine(DialogAction::Edit(e)),
            );
        }
        k
    }

    /// Bind a chord to an action. An older binding is replaced.
    pub fn bind(&mut self, chord: KeyChord, action: Action) {
        self.map.insert(chord, action);
    }

    /// Remove the binding of a chord.
    pub fn unbind(&mut self, chord: KeyChord) {
        self.map.remove(&chord);
    }

    /// Apply the section `[keys]` of the config: a key name and an
    /// action name. The action `none` removes the binding. The function
    /// returns one message for each bad entry. It skips the bad entries.
    pub fn apply<'a>(
        &mut self,
        keys: impl IntoIterator<Item = (&'a String, &'a String)>,
    ) -> Vec<String> {
        let mut errors = Vec::new();
        for (key, name) in keys {
            let chord = match parse_chord(key) {
                Ok(c) => c,
                Err(e) => {
                    errors.push(format!("config.toml [keys]: {e}"));
                    continue;
                }
            };
            if name == "none" {
                self.unbind(chord);
            } else if let Some(action) = Action::from_name(name) {
                self.bind(chord, action);
            } else {
                errors.push(format!(
                    "config.toml [keys]: the action \"{name}\" for \"{key}\" is not a known action"
                ));
            }
        }
        errors
    }

    /// The text of the first key that runs an action, for example `F5`,
    /// `Alt+T` or `Ctrl+H`. The text is empty when no key runs it.
    ///
    /// A key without a modifier comes first. A function key comes before
    /// other keys. The order of the names decides after that.
    pub fn key_label(&self, action: Action) -> String {
        self.map
            .iter()
            .filter(|(_, a)| **a == action)
            .map(|(c, _)| {
                let rank = (
                    c.modifiers.bits().count_ones(),
                    !matches!(c.code, KeyCode::F(_)),
                );
                (rank, format_chord(*c))
            })
            .min()
            .map(|(_, text)| text)
            .unwrap_or_default()
    }

    /// All bindings of the keymap, in an unspecified order.
    pub fn bindings(&self) -> impl Iterator<Item = (KeyChord, Action)> + '_ {
        self.map.iter().map(|(c, a)| (*c, *a))
    }

    /// Find the action for a key event. Release events give `None`.
    pub fn action(&self, event: &KeyEvent) -> Option<Action> {
        if event.kind == KeyEventKind::Release {
            return None;
        }
        self.map.get(&KeyChord::from(event)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, m)
    }

    #[test]
    fn key_labels() {
        let mut k = Keymap::double_commander();
        assert_eq!(k.key_label(Action::Copy), "F5");
        assert_eq!(k.key_label(Action::Trash), "F8");
        assert_eq!(k.key_label(Action::ThemeMenu), "Alt+T");
        assert_eq!(k.key_label(Action::ToggleHidden), "Ctrl+H");
        assert_eq!(k.key_label(Action::Quit), "F10");
        assert_eq!(k.key_label(Action::About), "");
        assert_eq!(k.key_label(Action::MenuBar), "Esc");
        k.bind(
            KeyChord::new(KeyCode::F(9), KeyModifiers::CONTROL | KeyModifiers::SHIFT),
            Action::EditConfig,
        );
        assert_eq!(k.key_label(Action::EditConfig), "Ctrl+Shift+F9");
    }

    #[test]
    fn menu_bar_keys() {
        let k = Keymap::menu_bar();
        let none = KeyModifiers::NONE;
        assert_eq!(
            k.menu_bar_action(&key(KeyCode::Esc, none)),
            Some(Action::MenuBarNav(MenuBarAction::Close))
        );
        assert_eq!(
            k.menu_bar_action(&key(KeyCode::Char('Q'), KeyModifiers::SHIFT)),
            Some(Action::MenuBarNav(MenuBarAction::Letter('Q')))
        );
        assert_eq!(
            k.menu_bar_action(&key(KeyCode::Char('x'), KeyModifiers::CONTROL)),
            None
        );
    }

    #[test]
    fn basic_keys() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::Up, KeyModifiers::NONE)),
            Some(Action::CursorUp)
        );
        assert_eq!(
            k.action(&key(KeyCode::Enter, KeyModifiers::NONE)),
            Some(Action::Open)
        );
        assert_eq!(
            k.action(&key(KeyCode::Backspace, KeyModifiers::NONE)),
            Some(Action::Parent)
        );
        assert_eq!(
            k.action(&key(KeyCode::F(10), KeyModifiers::NONE)),
            Some(Action::Quit)
        );
    }

    #[test]
    fn preview_panel_key() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::Char('q'), KeyModifiers::ALT)),
            Some(Action::PreviewPanel)
        );
    }

    #[test]
    fn synchronize_key() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::F(2), KeyModifiers::CONTROL)),
            Some(Action::Synchronize)
        );
    }

    #[test]
    fn sync_view_keys() {
        let k = Keymap::sync_view();
        let a = |c| k.action(&key(c, KeyModifiers::NONE));
        assert_eq!(
            a(KeyCode::Right),
            Some(Action::SyncView(SyncViewAction::CopyRight))
        );
        assert_eq!(
            a(KeyCode::Char('3')),
            Some(Action::SyncView(SyncViewAction::Filter(2)))
        );
        assert_eq!(
            a(KeyCode::F(5)),
            Some(Action::SyncView(SyncViewAction::Run))
        );
        assert_eq!(
            a(KeyCode::Esc),
            Some(Action::SyncView(SyncViewAction::Close))
        );
    }

    #[test]
    fn compare_key() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::F(2), KeyModifiers::SHIFT)),
            Some(Action::Compare)
        );
        assert_eq!(
            k.action(&key(KeyCode::F(2), KeyModifiers::NONE)),
            Some(Action::Rename)
        );
    }

    #[test]
    fn multi_rename_keys() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::Char('m'), KeyModifiers::CONTROL)),
            Some(Action::MultiRename)
        );
        assert_eq!(
            k.action(&key(KeyCode::Enter, KeyModifiers::NONE)),
            Some(Action::Open)
        );
        let m = Keymap::multi_rename();
        let act = |c, mods| m.multi_rename_action(&key(c, mods));
        let none = KeyModifiers::NONE;
        assert_eq!(
            act(KeyCode::Tab, none),
            Some(Action::MultiRenameDialog(RenameAction::Next))
        );
        assert_eq!(
            act(KeyCode::Tab, KeyModifiers::SHIFT),
            Some(Action::MultiRenameDialog(RenameAction::Prev))
        );
        assert_eq!(
            act(KeyCode::Char(' '), none),
            Some(Action::MultiRenameDialog(RenameAction::Char(' ')))
        );
        assert_eq!(
            act(KeyCode::Down, none),
            Some(Action::MultiRenameDialog(RenameAction::Scroll(1)))
        );
        assert_eq!(
            act(KeyCode::Esc, none),
            Some(Action::MultiRenameDialog(RenameAction::Close))
        );
        assert_eq!(
            act(KeyCode::Char('x'), KeyModifiers::CONTROL),
            Some(Action::MultiRenameDialog(RenameAction::Edit(
                EditAction::Cut
            )))
        );
        assert_eq!(act(KeyCode::Char('b'), KeyModifiers::CONTROL), None);
    }

    #[test]
    fn find_keys() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::F(7), KeyModifiers::ALT)),
            Some(Action::Find)
        );
        assert_eq!(
            k.action(&key(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Action::MenuBar)
        );
        let none = KeyModifiers::NONE;
        let q = Keymap::quick_filter();
        assert_eq!(
            Keymap::double_commander().action(&key(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            Some(Action::QuickFilter)
        );
        assert_eq!(
            q.filter_action(&key(KeyCode::Esc, none)),
            Some(Action::Filter(FilterAction::Clear))
        );
        assert_eq!(
            q.filter_action(&key(KeyCode::Enter, none)),
            Some(Action::Filter(FilterAction::Keep))
        );
        assert_eq!(
            q.filter_action(&key(KeyCode::Char('x'), none)),
            Some(Action::Filter(FilterAction::Char('x')))
        );
        assert_eq!(
            q.filter_action(&key(KeyCode::Char('x'), KeyModifiers::CONTROL)),
            None
        );
    }

    #[test]
    fn ctrl_keys() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::Char('h'), KeyModifiers::CONTROL)),
            Some(Action::ToggleHidden)
        );
        assert_eq!(
            k.action(&key(KeyCode::Char('H'), KeyModifiers::CONTROL)),
            Some(Action::ToggleHidden)
        );
        assert_eq!(
            k.action(&key(
                KeyCode::Char('H'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            None
        );
        assert_eq!(
            k.action(&key(KeyCode::F(6), KeyModifiers::CONTROL)),
            Some(Action::SortBySize)
        );
        assert_eq!(
            k.action(&key(KeyCode::F(5), KeyModifiers::CONTROL)),
            Some(Action::SortByTime)
        );
        assert_eq!(
            k.action(&key(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
    }

    #[test]
    fn mark_keys() {
        let k = Keymap::double_commander();
        let none = KeyModifiers::NONE;
        assert_eq!(
            k.action(&key(KeyCode::Insert, none)),
            Some(Action::ToggleMark)
        );
        assert_eq!(
            k.action(&key(KeyCode::Char(' '), none)),
            Some(Action::ToggleMarkSize)
        );
        assert_eq!(
            k.action(&key(KeyCode::Char('*'), KeyModifiers::SHIFT)),
            Some(Action::InvertMarks)
        );
        assert_eq!(
            k.action(&key(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            Some(Action::MarkAll)
        );
    }

    #[test]
    fn file_operation_keys() {
        let k = Keymap::double_commander();
        let none = KeyModifiers::NONE;
        let shift = KeyModifiers::SHIFT;
        assert_eq!(k.action(&key(KeyCode::F(5), none)), Some(Action::Copy));
        assert_eq!(k.action(&key(KeyCode::F(6), none)), Some(Action::Move));
        assert_eq!(k.action(&key(KeyCode::F(6), shift)), Some(Action::Rename));
        assert_eq!(k.action(&key(KeyCode::F(7), none)), Some(Action::MakeDir));
        assert_eq!(k.action(&key(KeyCode::F(8), none)), Some(Action::Trash));
        assert_eq!(k.action(&key(KeyCode::F(8), shift)), Some(Action::Delete));
        assert_eq!(k.action(&key(KeyCode::F(12), none)), Some(Action::ShowJobs));
    }

    #[test]
    fn dialog_keys() {
        let k = Keymap::dialog();
        assert_eq!(
            k.dialog_action(&key(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Action::Dialog(DialogAction::Cancel))
        );
        assert_eq!(
            k.dialog_action(&key(KeyCode::Char('A'), KeyModifiers::SHIFT)),
            Some(Action::Dialog(DialogAction::Char('A')))
        );
        let edit = |code, m| k.dialog_action(&key(code, m));
        let ctrl = KeyModifiers::CONTROL;
        let shift = KeyModifiers::SHIFT;
        let table = [
            (KeyCode::Char('a'), ctrl, EditAction::SelectAll),
            (KeyCode::Char('c'), ctrl, EditAction::Copy),
            (KeyCode::Char('x'), ctrl, EditAction::Cut),
            (KeyCode::Char('v'), ctrl, EditAction::Paste),
            (KeyCode::Insert, ctrl, EditAction::Copy),
            (KeyCode::Delete, shift, EditAction::Cut),
            (KeyCode::Insert, shift, EditAction::Paste),
            (KeyCode::Left, shift, EditAction::SelectLeft),
            (KeyCode::Right, shift, EditAction::SelectRight),
            (KeyCode::Home, shift, EditAction::SelectHome),
            (KeyCode::End, shift, EditAction::SelectEnd),
        ];
        for (code, m, e) in table {
            assert_eq!(edit(code, m), Some(Action::Dialog(DialogAction::Edit(e))));
        }
        assert_eq!(edit(KeyCode::Char('b'), ctrl), None);
    }

    #[test]
    fn command_line_keeps_ctrl_letters_for_files() {
        let k = Keymap::command_line();
        let act = |code, m| k.action(&key(code, m));
        assert_eq!(act(KeyCode::Char('c'), KeyModifiers::CONTROL), None);
        assert_eq!(act(KeyCode::Char('v'), KeyModifiers::CONTROL), None);
        assert_eq!(
            act(KeyCode::Insert, KeyModifiers::SHIFT),
            Some(Action::CommandLine(DialogAction::Edit(EditAction::Paste)))
        );
        assert_eq!(
            act(KeyCode::Left, KeyModifiers::SHIFT),
            Some(Action::CommandLine(DialogAction::Edit(
                EditAction::SelectLeft
            )))
        );
    }

    #[test]
    fn viewer_keys() {
        let k = Keymap::viewer();
        let none = KeyModifiers::NONE;
        let v = |a| Some(Action::Viewer(a));
        assert_eq!(k.action(&key(KeyCode::Esc, none)), v(ViewerAction::Close));
        assert_eq!(k.action(&key(KeyCode::F(3), none)), v(ViewerAction::Close));
        assert_eq!(
            k.action(&key(KeyCode::F(4), none)),
            v(ViewerAction::ToggleHex)
        );
        assert_eq!(
            k.action(&key(KeyCode::F(7), KeyModifiers::SHIFT)),
            v(ViewerAction::SearchNext)
        );
        let main = Keymap::double_commander();
        assert_eq!(main.action(&key(KeyCode::F(3), none)), Some(Action::View));
    }

    #[test]
    fn connect_keys() {
        let k = Keymap::double_commander();
        let ctrl = KeyModifiers::CONTROL;
        assert_eq!(
            k.action(&key(KeyCode::Char('f'), ctrl)),
            Some(Action::Connect)
        );
        for code in ['f', 'F'] {
            assert_eq!(
                k.action(&key(KeyCode::Char(code), ctrl | KeyModifiers::SHIFT)),
                Some(Action::Disconnect)
            );
        }
        assert_eq!(parse_chord("ctrl+shift+f"), parse_chord("ctrl+shift+F"));
        assert_ne!(parse_chord("ctrl+shift+f"), parse_chord("ctrl+f"));
    }

    #[test]
    fn backtab_switches_panel() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::BackTab, KeyModifiers::SHIFT)),
            Some(Action::SwitchPanel)
        );
    }

    #[test]
    fn chord_names() {
        let none = KeyModifiers::NONE;
        let ctrl = KeyModifiers::CONTROL;
        let shift = KeyModifiers::SHIFT;
        let alt = KeyModifiers::ALT;
        let cases = [
            ("ctrl+h", KeyCode::Char('h'), ctrl),
            ("Ctrl+H", KeyCode::Char('h'), ctrl),
            ("shift+f6", KeyCode::F(6), shift),
            ("alt+pagedown", KeyCode::PageDown, alt),
            ("control+alt+x", KeyCode::Char('x'), ctrl | alt),
            ("f12", KeyCode::F(12), none),
            ("space", KeyCode::Char(' '), none),
            ("+", KeyCode::Char('+'), none),
            ("ctrl++", KeyCode::Char('+'), ctrl),
            ("*", KeyCode::Char('*'), none),
            ("shift+tab", KeyCode::Tab, shift),
        ];
        for (text, code, m) in cases {
            assert_eq!(parse_chord(text), Ok(KeyChord::new(code, m)), "{text}");
        }
        for bad in ["", "ctrl+", "meta+x", "f0", "f25", "ctrl+xy", "hyper+f1"] {
            assert!(parse_chord(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn apply_config_keys() {
        let mut k = Keymap::double_commander();
        let keys: std::collections::BTreeMap<String, String> = [
            ("ctrl+h", "none"),
            ("alt+h", "toggle_hidden"),
            ("f2", "view"),
            ("meta+x", "copy"),
            ("f11", "explode"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let errors = k.apply(&keys);
        assert_eq!(errors.len(), 2);
        assert!(errors.iter().any(|e| e.contains("meta+x")));
        assert!(errors.iter().any(|e| e.contains("explode")));
        let none = KeyModifiers::NONE;
        assert_eq!(
            k.action(&key(KeyCode::Char('h'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(
            k.action(&key(KeyCode::Char('h'), KeyModifiers::ALT)),
            Some(Action::ToggleHidden)
        );
        assert_eq!(k.action(&key(KeyCode::F(2), none)), Some(Action::View));
        assert_eq!(k.action(&key(KeyCode::F(5), none)), Some(Action::Copy));
    }

    #[test]
    fn release_and_unknown_are_ignored() {
        let k = Keymap::double_commander();
        let mut e = key(KeyCode::Up, KeyModifiers::NONE);
        e.kind = KeyEventKind::Release;
        assert_eq!(k.action(&e), None);
        assert_eq!(k.action(&key(KeyCode::Char('x'), KeyModifiers::NONE)), None);
    }

    #[test]
    fn inline_rename_keys() {
        let k = Keymap::inline_rename();
        let key = |c| key(c, KeyModifiers::NONE);
        assert_eq!(
            k.inline_rename_action(&key(KeyCode::Enter)),
            Some(Action::InlineRename(DialogAction::Confirm))
        );
        for c in [KeyCode::Esc, KeyCode::Up, KeyCode::Down, KeyCode::Tab] {
            assert_eq!(
                k.inline_rename_action(&key(c)),
                Some(Action::InlineRename(DialogAction::Cancel))
            );
        }
        assert_eq!(
            k.inline_rename_action(&key(KeyCode::Char('x'))),
            Some(Action::InlineRename(DialogAction::Char('x')))
        );
    }
}
