//! The keymap: it converts key events to actions.

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::{
    action::{Action, FilterAction},
    dialog::DialogAction,
    find_window::FindAction,
    menu::MenuAction,
    multi_rename::RenameAction,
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
    /// Shift is removed for character keys. `BackTab` becomes `Tab`
    /// with Shift. Letters become lower case. Only Shift, Control and
    /// Alt stay in the modifiers.
    pub fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        let mut modifiers =
            modifiers & (KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT);
        let code = match code {
            KeyCode::BackTab => {
                modifiers |= KeyModifiers::SHIFT;
                KeyCode::Tab
            }
            KeyCode::Char(c) => {
                modifiers.remove(KeyModifiers::SHIFT);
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
            (KeyCode::Char(' '), none, Action::ToggleMark),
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
            (KeyCode::Char('o'), KeyModifiers::ALT, Action::OpenWith),
            (KeyCode::F(5), KeyModifiers::ALT, Action::Pack),
            (KeyCode::F(9), none, Action::Follow),
            (KeyCode::F(3), shift, Action::ViewFocused),
            (KeyCode::Char('c'), ctrl, Action::ClipCopy),
            (KeyCode::Char('x'), ctrl, Action::ClipCut),
            (KeyCode::Char('v'), ctrl, Action::ClipPaste),
            (KeyCode::Char('c'), KeyModifiers::ALT, Action::CopyPaths),
            (KeyCode::F(7), KeyModifiers::ALT, Action::Find),
            (KeyCode::Char('s'), ctrl, Action::QuickFilter),
            (KeyCode::Char('m'), ctrl, Action::MultiRename),
            (KeyCode::F(2), shift, Action::Compare),
            (KeyCode::Char('q'), KeyModifiers::ALT, Action::PreviewPanel),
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

    /// Make the keymap of the result window of the search.
    ///
    /// [`Keymap::results_action`] adds the text keys for the filter.
    pub fn results() -> Self {
        let none = KeyModifiers::NONE;
        let mut k = Self::default();
        let table = [
            (KeyCode::Up, FindAction::Up),
            (KeyCode::Down, FindAction::Down),
            (KeyCode::PageUp, FindAction::PageUp),
            (KeyCode::PageDown, FindAction::PageDown),
            (KeyCode::Home, FindAction::Home),
            (KeyCode::End, FindAction::End),
            (KeyCode::Backspace, FindAction::Backspace),
            (KeyCode::Enter, FindAction::Confirm),
            (KeyCode::F(3), FindAction::View),
            (KeyCode::Esc, FindAction::Close),
            (KeyCode::F(10), FindAction::Close),
        ];
        for (code, action) in table {
            k.bind(KeyChord::new(code, none), Action::Results(action));
        }
        k
    }

    /// Find the action of a key in the result window. A text key gives
    /// a character for the filter.
    pub fn results_action(&self, event: &KeyEvent) -> Option<Action> {
        if let Some(a) = self.action(event) {
            return Some(a);
        }
        text_char(event).map(|c| Action::Results(FindAction::Char(c)))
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
        k
    }

    /// Find the action of a key in a dialog. A text key gives a character.
    pub fn dialog_action(&self, event: &KeyEvent) -> Option<Action> {
        if let Some(a) = self.action(event) {
            return Some(a);
        }
        text_char(event).map(|c| Action::Dialog(DialogAction::Char(c)))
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
        assert_eq!(act(KeyCode::Char('x'), KeyModifiers::CONTROL), None);
    }

    #[test]
    fn find_keys() {
        let k = Keymap::double_commander();
        assert_eq!(
            k.action(&key(KeyCode::F(7), KeyModifiers::ALT)),
            Some(Action::Find)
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
        let r = Keymap::results();
        let none = KeyModifiers::NONE;
        assert_eq!(
            r.results_action(&key(KeyCode::Enter, none)),
            Some(Action::Results(FindAction::Confirm))
        );
        assert_eq!(
            r.results_action(&key(KeyCode::F(3), none)),
            Some(Action::Results(FindAction::View))
        );
        assert_eq!(
            r.results_action(&key(KeyCode::F(10), none)),
            Some(Action::Results(FindAction::Close))
        );
        assert_eq!(
            r.results_action(&key(KeyCode::Char('q'), none)),
            Some(Action::Results(FindAction::Char('q')))
        );
        assert_eq!(
            r.results_action(&key(KeyCode::Char('x'), KeyModifiers::CONTROL)),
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
            k.action(&key(
                KeyCode::Char('H'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            Some(Action::ToggleHidden)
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
            Some(Action::ToggleMark)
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
        assert_eq!(
            k.dialog_action(&key(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            None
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
}
