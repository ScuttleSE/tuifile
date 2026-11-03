//! Conversion of window events to key events and mouse inputs.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use eframe::egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Vec2};

use crate::mouse::{MouseInput, MouseKind, WHEEL_ROWS};

/// The number of lines that one page of the wheel scrolls.
const PAGE_LINES: f32 = 20.0;

/// The cell of the grid at a position. `origin` is the top left corner of
/// the grid. `cell` is the size of one cell.
pub fn cell_at(pos: Pos2, origin: Pos2, cell: Vec2) -> Option<(u16, u16)> {
    let x = (pos.x - origin.x) / cell.x;
    let y = (pos.y - origin.y) / cell.y;
    let ok = |v: f32| v.is_finite() && (0.0..f32::from(u16::MAX)).contains(&v);
    // The checks make sure that the casts do not saturate.
    (ok(x) && ok(y)).then_some((x as u16, y as u16))
}

/// The mouse state of the window between frames.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MouseState {
    /// The part of a wheel step that is not complete.
    pub wheel: f32,
    /// The cell of the last right button input while the button is down.
    pub right: Option<(u16, u16)>,
    /// The cell of the last left button input while the button is down.
    pub left: Option<(u16, u16)>,
    /// The cell of the pointer at the last move without a button down.
    pub hover: Option<(u16, u16)>,
}

/// Convert the mouse events of one frame to mouse inputs.
///
/// `hover` is the position of the pointer. The wheel inputs use it.
/// Each wheel step of [`WHEEL_ROWS`] lines gives one input. A move to a
/// new cell with the left or the right button down gives a drag input.
pub fn mouse_inputs(
    events: &[Event],
    origin: Pos2,
    cell: Vec2,
    hover: Option<Pos2>,
    state: &mut MouseState,
) -> Vec<MouseInput> {
    let mut out = Vec::new();
    let wheel = &mut state.wheel;
    for event in events {
        match event {
            Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } => {
                let at = cell_at(*pos, origin, cell);
                if *button == PointerButton::Primary && !*pressed && state.left.take().is_none() {
                    continue;
                }
                let Some((col, row)) = at else {
                    continue;
                };
                let kind = match (button, pressed) {
                    (PointerButton::Primary, true) => {
                        state.left = Some((col, row));
                        MouseKind::Left
                    }
                    (PointerButton::Primary, false) => MouseKind::LeftUp,
                    (PointerButton::Secondary, true) => {
                        state.right = Some((col, row));
                        MouseKind::Right
                    }
                    (PointerButton::Secondary, false) => {
                        state.right = None;
                        MouseKind::RightUp
                    }
                    _ => continue,
                };
                out.push(MouseInput { kind, col, row });
            }
            Event::PointerMoved(pos) => {
                let Some(at) = cell_at(*pos, origin, cell) else {
                    continue;
                };
                for (last, kind) in [
                    (&mut state.left, MouseKind::LeftDrag),
                    (&mut state.right, MouseKind::RightDrag),
                ] {
                    if let Some(l) = last
                        && *l != at
                    {
                        *l = at;
                        out.push(MouseInput {
                            kind,
                            col: at.0,
                            row: at.1,
                        });
                    }
                }
                if state.left.is_none() && state.right.is_none() && state.hover != Some(at) {
                    state.hover = Some(at);
                    out.push(MouseInput {
                        kind: MouseKind::Move,
                        col: at.0,
                        row: at.1,
                    });
                }
            }
            Event::MouseWheel { unit, delta, .. } => {
                let Some((col, row)) = hover.and_then(|p| cell_at(p, origin, cell)) else {
                    continue;
                };
                let lines = match unit {
                    MouseWheelUnit::Point => delta.y / cell.y / WHEEL_ROWS as f32,
                    MouseWheelUnit::Line => delta.y,
                    MouseWheelUnit::Page => delta.y * PAGE_LINES / WHEEL_ROWS as f32,
                };
                if !lines.is_finite() {
                    continue;
                }
                *wheel += lines;
                // A positive value moves the content down: the list scrolls up.
                while *wheel >= 1.0 {
                    *wheel -= 1.0;
                    out.push(MouseInput {
                        kind: MouseKind::WheelUp,
                        col,
                        row,
                    });
                }
                while *wheel <= -1.0 {
                    *wheel += 1.0;
                    out.push(MouseInput {
                        kind: MouseKind::WheelDown,
                        col,
                        row,
                    });
                }
            }
            _ => {}
        }
    }
    out
}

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
    fn control_m_is_not_enter() {
        let e = key_event(&press(Key::M, CTRL)).unwrap();
        assert_eq!(e.code, KeyCode::Char('m'));
        assert_eq!(e.modifiers, KeyModifiers::CONTROL);
        let e = key_event(&press(Key::Enter, NONE)).unwrap();
        assert_eq!(e.code, KeyCode::Enter);
        assert_eq!(e.modifiers, KeyModifiers::NONE);
    }

    #[test]
    fn shift_f2_keeps_the_shift_modifier() {
        let e = key_event(&press(Key::F2, Modifiers::SHIFT)).unwrap();
        assert_eq!(e.code, KeyCode::F(2));
        assert_eq!(e.modifiers, KeyModifiers::SHIFT);
    }

    #[test]
    fn alt_q_keeps_the_alt_modifier() {
        let e = key_event(&press(Key::Q, Modifiers::ALT)).unwrap();
        assert_eq!(e.code, KeyCode::Char('q'));
        assert_eq!(e.modifiers, KeyModifiers::ALT);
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
        let e = key_event(&press(Key::S, CTRL)).unwrap();
        assert_eq!(e.code, KeyCode::Char('s'));
        assert_eq!(e.modifiers, KeyModifiers::CONTROL);
        let e = key_event(&press(Key::Num5, Modifiers::ALT)).unwrap();
        assert_eq!(e.code, KeyCode::Char('5'));
        assert_eq!(e.modifiers, KeyModifiers::ALT);
    }

    #[test]
    fn mouse_events_give_cells() {
        let cell = Vec2::new(10.0, 20.0);
        let origin = Pos2::new(5.0, 5.0);
        let click = |button, x, y| Event::PointerButton {
            pos: Pos2::new(x, y),
            button,
            pressed: true,
            modifiers: NONE,
        };
        let mut wheel = MouseState::default();
        let events = [
            click(PointerButton::Primary, 36.0, 46.0),
            click(PointerButton::Secondary, 5.0, 5.0),
            click(PointerButton::Middle, 5.0, 5.0),
            click(PointerButton::Primary, 0.0, 0.0),
        ];
        let got = mouse_inputs(&events, origin, cell, None, &mut wheel);
        assert_eq!(
            got,
            [
                MouseInput {
                    kind: MouseKind::Left,
                    col: 3,
                    row: 2
                },
                MouseInput {
                    kind: MouseKind::Right,
                    col: 0,
                    row: 0
                },
            ]
        );
        let scroll = |unit, y| Event::MouseWheel {
            unit,
            delta: Vec2::new(0.0, y),
            phase: eframe::egui::TouchPhase::Move,
            source: eframe::egui::MouseWheelSource::Unknown,
            modifiers: NONE,
        };
        let hover = Some(Pos2::new(50.0, 50.0));
        let events = [scroll(MouseWheelUnit::Line, -2.0)];
        let got = mouse_inputs(&events, origin, cell, hover, &mut wheel);
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|m| m.kind == MouseKind::WheelDown));
        // 30 points are half a step of 3 rows of 20 points.
        let events = [scroll(MouseWheelUnit::Point, 30.0)];
        assert!(mouse_inputs(&events, origin, cell, hover, &mut wheel).is_empty());
        let got = mouse_inputs(&events, origin, cell, hover, &mut wheel);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, MouseKind::WheelUp);
        assert!(mouse_inputs(&events, origin, cell, None, &mut wheel).is_empty());

        // A drag with the right button.
        let mut s = MouseState::default();
        let events = [
            click(PointerButton::Secondary, 5.0, 5.0),
            Event::PointerMoved(Pos2::new(6.0, 6.0)),
            Event::PointerMoved(Pos2::new(6.0, 26.0)),
            Event::PointerButton {
                pos: Pos2::new(6.0, 26.0),
                button: PointerButton::Secondary,
                pressed: false,
                modifiers: NONE,
            },
            Event::PointerMoved(Pos2::new(6.0, 46.0)),
        ];
        let kinds: Vec<_> = mouse_inputs(&events, origin, cell, None, &mut s)
            .iter()
            .map(|m| (m.kind, m.row))
            .collect();
        assert_eq!(
            kinds,
            [
                (MouseKind::Right, 0),
                (MouseKind::RightDrag, 1),
                (MouseKind::RightUp, 1),
                (MouseKind::Move, 2)
            ]
        );

        // A drag with the left button. A release outside the grid gives
        // no input, but it ends the drag.
        let mut s = MouseState::default();
        let release = |x, y| Event::PointerButton {
            pos: Pos2::new(x, y),
            button: PointerButton::Primary,
            pressed: false,
            modifiers: NONE,
        };
        let events = [
            click(PointerButton::Primary, 5.0, 5.0),
            Event::PointerMoved(Pos2::new(6.0, 6.0)),
            Event::PointerMoved(Pos2::new(16.0, 26.0)),
            release(16.0, 26.0),
            Event::PointerMoved(Pos2::new(6.0, 46.0)),
            click(PointerButton::Primary, 5.0, 5.0),
            release(-50.0, 5.0),
            Event::PointerMoved(Pos2::new(6.0, 46.0)),
            release(6.0, 46.0),
        ];
        let kinds: Vec<_> = mouse_inputs(&events, origin, cell, None, &mut s)
            .iter()
            .map(|m| (m.kind, m.col, m.row))
            .collect();
        assert_eq!(
            kinds,
            [
                (MouseKind::Left, 0, 0),
                (MouseKind::LeftDrag, 1, 1),
                (MouseKind::LeftUp, 1, 1),
                (MouseKind::Move, 0, 2),
                (MouseKind::Left, 0, 0),
            ]
        );
        assert_eq!(s.left, None);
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
