//! The help screen: a list of the keys of all keymaps.
//!
//! The rows come from the keymaps that the program uses. A rebind in the
//! section `[keys]` of the config shows in the list. The functions in
//! this module are pure: they change the state or build rows.

use crate::{
    action::Action,
    keymap::{KeyChord, Keymap, format_chord},
};
use crossterm::event::KeyCode;

/// An action in the help screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpAction {
    /// Scroll one row up.
    Up,
    /// Scroll one row down.
    Down,
    /// Scroll one page up.
    PageUp,
    /// Scroll one page down.
    PageDown,
    /// Scroll to the first row.
    Home,
    /// Scroll to the last row.
    End,
    /// Add a character to the filter text.
    Char(char),
    /// Remove the last character of the filter text.
    Backspace,
    /// Scroll by a number of rows. The wheel gives it.
    Scroll(isize),
    /// Close the help screen.
    Close,
}

impl HelpAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Up => "Scroll one row up.",
            Self::Down => "Scroll one row down.",
            Self::PageUp => "Scroll one page up.",
            Self::PageDown => "Scroll one page down.",
            Self::Home => "Scroll to the first row.",
            Self::End => "Scroll to the last row.",
            Self::Char(_) => "Add a character to the filter text.",
            Self::Backspace => "Remove the last character of the filter text.",
            Self::Scroll(_) => "Scroll the list.",
            Self::Close => "Close the help screen.",
        }
    }
}

/// A row of the help screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelpRow {
    /// The name of a group of keys.
    Header(&'static str),
    /// The keys of one action and the description of the action.
    Key {
        /// The text of the keys, separated with a comma.
        keys: String,
        /// The description of the action.
        text: &'static str,
    },
}

/// The state of the help screen.
#[derive(Debug, Clone)]
pub struct Help {
    rows: Vec<HelpRow>,
    filter: String,
    top: usize,
    page: usize,
}

/// The order of the chords of one action: a key without a modifier
/// first, then a function key, then the text.
fn chord_order(chord: KeyChord) -> (u32, bool, String) {
    (
        chord.modifiers.bits().count_ones(),
        !matches!(chord.code, KeyCode::F(_)),
        format_chord(chord),
    )
}

/// The rows of one group. One row shows all chords of one action.
fn group_rows(keymaps: &[&Keymap]) -> Vec<HelpRow> {
    let mut actions: Vec<(Action, Vec<KeyChord>)> = Vec::new();
    for keymap in keymaps {
        for (chord, action) in keymap.bindings() {
            match actions.iter_mut().find(|(a, _)| *a == action) {
                Some((_, chords)) => chords.push(chord),
                None => actions.push((action, vec![chord])),
            }
        }
    }
    actions.sort_by_key(|(a, _)| (a.name_rank().unwrap_or(usize::MAX), a.description()));
    actions
        .into_iter()
        .map(|(action, mut chords)| {
            chords.sort_by_key(|c| chord_order(*c));
            let keys: Vec<String> = chords.into_iter().map(format_chord).collect();
            HelpRow::Key {
                keys: keys.join(", "),
                text: action.description(),
            }
        })
        .collect()
}

impl Help {
    /// Make the help screen from groups of keymaps. A group has a name
    /// and the keymaps that belong to it. An empty group has no rows.
    pub fn new(groups: &[(&'static str, Vec<&Keymap>)]) -> Self {
        let mut rows = Vec::new();
        for (name, keymaps) in groups {
            let group = group_rows(keymaps);
            if !group.is_empty() {
                rows.push(HelpRow::Header(name));
                rows.extend(group);
            }
        }
        Self {
            rows,
            filter: String::new(),
            top: 0,
            page: 10,
        }
    }

    /// The text of the filter.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// The index of the first visible row in the filtered list.
    pub fn top(&self) -> usize {
        self.top
    }

    /// Set the number of rows that the screen shows. Keep the scroll
    /// position valid.
    pub fn set_page(&mut self, page: usize) {
        self.page = page.max(1);
        self.clamp();
    }

    /// The rows that match the filter. A header stays only when a row of
    /// its group matches. The match ignores the case.
    pub fn visible(&self) -> Vec<&HelpRow> {
        let needle = self.filter.to_lowercase();
        let mut out = Vec::new();
        let mut header = None;
        for row in &self.rows {
            match row {
                HelpRow::Header(_) => header = Some(row),
                HelpRow::Key { keys, text } => {
                    let found = needle.is_empty()
                        || keys.to_lowercase().contains(&needle)
                        || text.to_lowercase().contains(&needle);
                    if found {
                        out.extend(header.take());
                        out.push(row);
                    }
                }
            }
        }
        out
    }

    fn max_top(&self) -> usize {
        self.visible().len().saturating_sub(self.page)
    }

    fn clamp(&mut self) {
        self.top = self.top.min(self.max_top());
    }

    /// Scroll by a number of rows. A negative number scrolls up. The
    /// position stops at the first and at the last row.
    pub fn scroll(&mut self, delta: isize) {
        let top = self.top.saturating_add_signed(delta);
        self.top = top.min(self.max_top());
    }

    /// Do an action. [`HelpAction::Close`] has no effect here.
    pub fn handle(&mut self, action: HelpAction) {
        let page = isize::try_from(self.page.saturating_sub(1).max(1)).unwrap_or(isize::MAX);
        match action {
            HelpAction::Up => self.scroll(-1),
            HelpAction::Down => self.scroll(1),
            HelpAction::PageUp => self.scroll(-page),
            HelpAction::PageDown => self.scroll(page),
            HelpAction::Home => self.top = 0,
            HelpAction::End => self.top = self.max_top(),
            HelpAction::Scroll(d) => self.scroll(d),
            HelpAction::Char(c) => {
                self.filter.push(c);
                self.top = 0;
            }
            HelpAction::Backspace => {
                self.filter.pop();
                self.top = 0;
            }
            HelpAction::Close => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn groups(main: &Keymap) -> Vec<(&'static str, Vec<&Keymap>)> {
        vec![("Panels", vec![main])]
    }

    fn keys_of(rows: &[(String, &'static str)], action: Action) -> String {
        rows.iter()
            .find(|(_, t)| *t == action.description())
            .map(|(k, _)| k.clone())
            .unwrap_or_default()
    }

    fn key_rows(h: &Help) -> Vec<(String, &'static str)> {
        h.visible()
            .into_iter()
            .filter_map(|r| match r {
                HelpRow::Key { keys, text } => Some((keys.clone(), *text)),
                HelpRow::Header(_) => None,
            })
            .collect()
    }

    #[test]
    fn rows_have_a_header_and_join_chords() {
        let main = Keymap::double_commander();
        let h = Help::new(&groups(&main));
        assert_eq!(h.visible()[0], &HelpRow::Header("Panels"));
        let rows = key_rows(&h);
        assert_eq!(keys_of(&rows, Action::Trash), "F8, Delete");
        assert_eq!(keys_of(&rows, Action::ShowHelp), "F1");
    }

    #[test]
    fn rows_reflect_a_rebind() {
        let mut main = Keymap::double_commander();
        let chord = KeyChord::new(KeyCode::F(1), KeyModifiers::NONE);
        main.bind(chord, Action::Find);
        let h = Help::new(&groups(&main));
        let rows = key_rows(&h);
        assert!(
            !rows
                .iter()
                .any(|(_, t)| *t == Action::ShowHelp.description())
        );
        assert_eq!(keys_of(&rows, Action::Find), "F1, Alt+F7");
    }

    #[test]
    fn filter_matches_keys_and_text_and_drops_headers() {
        let main = Keymap::double_commander();
        let viewer = Keymap::viewer();
        let g = vec![("Panels", vec![&main]), ("Viewer", vec![&viewer])];
        let mut h = Help::new(&g);
        for c in "HEX".chars() {
            h.handle(HelpAction::Char(c));
        }
        assert_eq!(h.filter(), "HEX");
        let all = h.visible();
        assert_eq!(all[0], &HelpRow::Header("Viewer"));
        assert!(all.len() >= 2);
        h.handle(HelpAction::Backspace);
        h.handle(HelpAction::Backspace);
        h.handle(HelpAction::Backspace);
        h.handle(HelpAction::Char('f'));
        h.handle(HelpAction::Char('8'));
        assert!(key_rows(&h).iter().any(|(k, _)| k.contains("F8")));
        h.handle(HelpAction::Char('9'));
        h.handle(HelpAction::Char('9'));
        assert!(h.visible().is_empty());
    }

    #[test]
    fn scroll_clamps() {
        let main = Keymap::double_commander();
        let mut h = Help::new(&groups(&main));
        h.set_page(5);
        let max = h.visible().len() - 5;
        h.handle(HelpAction::Up);
        assert_eq!(h.top(), 0);
        h.handle(HelpAction::Scroll(1000));
        assert_eq!(h.top(), max);
        h.handle(HelpAction::Down);
        assert_eq!(h.top(), max);
        h.handle(HelpAction::Home);
        assert_eq!(h.top(), 0);
        h.handle(HelpAction::PageDown);
        assert_eq!(h.top(), 4);
        h.handle(HelpAction::End);
        assert_eq!(h.top(), max);
        h.set_page(1000);
        assert_eq!(h.top(), 0);
    }

    #[test]
    fn every_binding_of_every_keymap_has_a_description() {
        let maps = [
            Keymap::double_commander(),
            Keymap::viewer(),
            Keymap::multi_rename(),
            Keymap::quick_filter(),
            Keymap::menu(),
            Keymap::menu_bar(),
            Keymap::dialog(),
            Keymap::command_line(),
            Keymap::help(),
        ];
        for map in &maps {
            for (_, action) in map.bindings() {
                assert!(!action.description().is_empty(), "{action:?}");
            }
        }
    }
}
