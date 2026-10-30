//! Conversion of window events to key events.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use eframe::egui::{Event, Key, Modifiers};

fn key_modifiers(m: &Modifiers) -> KeyModifiers {
    let mut out = KeyModifiers::NONE;
    if m.shift {
        out |= KeyModifiers::SHIFT;
    }
    if m.ctrl {
        out |= KeyModifiers::CONTROL;
    }
    if m.alt {
        out |= KeyModifiers::ALT;
    }
    out
}

fn named_key(key: Key) -> Option<KeyCode> {
    Some(match key {
        Key::ArrowUp => KeyCode::Up,
        Key::ArrowDown => KeyCode::Down,
        Key::ArrowLeft => KeyCode::Left,
        Key::ArrowRight => KeyCode::Right,
        Key::PageUp => KeyCode::PageUp,
        Key::PageDown => KeyCode::PageDown,
        Key::Home => KeyCode::Home,
        Key::End => KeyCode::End,
        Key::Enter => KeyCode::Enter,
        Key::Backspace => KeyCode::Backspace,
        Key::Tab => KeyCode::Tab,
        Key::Escape => KeyCode::Esc,
        Key::Insert => KeyCode::Insert,
        Key::Delete => KeyCode::Delete,
        Key::F1 => KeyCode::F(1),
        Key::F2 => KeyCode::F(2),
        Key::F3 => KeyCode::F(3),
        Key::F4 => KeyCode::F(4),
        Key::F5 => KeyCode::F(5),
        Key::F6 => KeyCode::F(6),
        Key::F7 => KeyCode::F(7),
        Key::F8 => KeyCode::F(8),
        Key::F9 => KeyCode::F(9),
        Key::F10 => KeyCode::F(10),
        Key::F11 => KeyCode::F(11),
        Key::F12 => KeyCode::F(12),
        _ => return None,
    })
}

/// The character of a letter or digit key, in lower case.
fn char_key(key: Key) -> Option<char> {
    let name = key.name();
    let mut chars = name.chars();
    let c = chars.next()?;
    if chars.next().is_none() && c.is_ascii_alphabetic() {
        return Some(c.to_ascii_lowercase());
    }
    // The names of the digit keys are "0" to "9".
    (name.len() == 1 && c.is_ascii_digit()).then_some(c)
}

/// Convert a key press event. Other events give `None`.
///
/// Named keys always give a key event. A letter or a digit gives a key
/// event only when Control or Alt is down. Typed characters come as
/// text events. See [`key_events`].
pub fn key_event(event: &Event) -> Option<KeyEvent> {
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    let mods = key_modifiers(modifiers);
    if let Some(code) = named_key(*key) {
        let code = if code == KeyCode::Tab && modifiers.shift {
            KeyCode::BackTab
        } else {
            code
        };
        return Some(KeyEvent::new(code, mods));
    }
    if modifiers.ctrl || modifiers.alt {
        let c = char_key(*key)?;
        return Some(KeyEvent::new(KeyCode::Char(c), mods));
    }
    None
}

/// Convert the events of one frame to key events.
///
/// `modifiers` are the modifier keys of the frame. A text event with
/// Control or Alt down is a side effect of a command. The function
/// ignores it, so that no key arrives twice.
pub fn key_events(events: &[Event], modifiers: &Modifiers) -> Vec<KeyEvent> {
    let mut out = Vec::new();
    for event in events {
        match event {
            Event::Text(text) if !(modifiers.ctrl || modifiers.alt || modifiers.command) => {
                out.extend(
                    text.chars()
                        .filter(|c| !c.is_control())
                        .map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
                );
            }
            other => out.extend(key_event(other)),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    const NONE: Modifiers = Modifiers::NONE;
    const CTRL: Modifiers = Modifiers::CTRL;

    #[test]
    fn named_keys() {
        let e = key_event(&press(Key::ArrowUp, NONE)).unwrap();
        assert_eq!(e.code, KeyCode::Up);
        assert_eq!(e.modifiers, KeyModifiers::NONE);
        let e = key_event(&press(Key::F3, CTRL)).unwrap();
        assert_eq!(e.code, KeyCode::F(3));
        assert_eq!(e.modifiers, KeyModifiers::CONTROL);
        let e = key_event(&press(Key::F10, NONE)).unwrap();
        assert_eq!(e.code, KeyCode::F(10));
        for (k, c) in [
            (Key::PageDown, KeyCode::PageDown),
            (Key::Home, KeyCode::Home),
            (Key::End, KeyCode::End),
            (Key::Enter, KeyCode::Enter),
            (Key::Backspace, KeyCode::Backspace),
            (Key::Escape, KeyCode::Esc),
            (Key::Insert, KeyCode::Insert),
            (Key::Delete, KeyCode::Delete),
        ] {
            assert_eq!(key_event(&press(k, NONE)).map(|e| e.code), Some(c));
        }
    }

    #[test]
    fn shift_tab_is_backtab() {
        let shift = Modifiers::SHIFT;
        let e = key_event(&press(Key::Tab, shift)).unwrap();
        assert_eq!(e.code, KeyCode::BackTab);
        assert!(e.modifiers.contains(KeyModifiers::SHIFT));
        let e = key_event(&press(Key::Tab, NONE)).unwrap();
        assert_eq!(e.code, KeyCode::Tab);
    }

    #[test]
    fn letters_need_control_or_alt() {
        assert_eq!(key_event(&press(Key::H, NONE)), None);
        let e = key_event(&press(Key::H, CTRL)).unwrap();
        assert_eq!(e.code, KeyCode::Char('h'));
        assert_eq!(e.modifiers, KeyModifiers::CONTROL);
        let e = key_event(&press(Key::Num5, Modifiers::ALT)).unwrap();
        assert_eq!(e.code, KeyCode::Char('5'));
        assert_eq!(e.modifiers, KeyModifiers::ALT);
    }

    #[test]
    fn releases_are_ignored() {
        let release = Event::Key {
            key: Key::ArrowUp,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: NONE,
        };
        assert_eq!(key_event(&release), None);
    }

    #[test]
    fn text_and_no_double_delivery() {
        let events = [Event::Text("a".into()), Event::Text("é".into())];
        let keys = key_events(&events, &NONE);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].code, KeyCode::Char('a'));
        assert_eq!(keys[1].code, KeyCode::Char('é'));
        // Alt+x gives a key event and a text event. Only the key event counts.
        let alt = Modifiers::ALT;
        let events = [press(Key::X, alt), Event::Text("x".into())];
        let keys = key_events(&events, &alt);
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].modifiers, KeyModifiers::ALT);
        // A plain letter key gives no key event. The text event gives the character.
        let events = [press(Key::X, NONE), Event::Text("x".into())];
        assert_eq!(key_events(&events, &NONE).len(), 1);
        let keys = key_events(&[Event::Text("\u{7f}".into())], &NONE);
        assert!(keys.is_empty());
    }
}
