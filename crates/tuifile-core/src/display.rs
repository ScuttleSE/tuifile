//! Safe text for display.
//!
//! A file name can have control characters. A terminal can run these
//! characters as commands. Use [`safe_name`] on each name before the
//! program draws it. Do not use the result to access a file.

use std::borrow::Cow;

/// The character that replaces an unsafe character. It has width 1.
pub const REPLACEMENT: char = '·';

/// Return true when the program must not draw `c`.
///
/// The unsafe characters are the control characters (C0, DEL and C1)
/// and the characters that change the direction of the text.
pub fn is_unsafe(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Replace each unsafe character of `s` with [`REPLACEMENT`].
///
/// The result has the same number of characters as `s`. Text without
/// unsafe characters is not copied.
pub fn safe_name(s: &str) -> Cow<'_, str> {
    if !s.chars().any(is_unsafe) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(
        s.chars()
            .map(|c| if is_unsafe(c) { REPLACEMENT } else { c })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn plain_text_is_borrowed() {
        let s = "päth/файл 名前.txt";
        assert!(matches!(safe_name(s), Cow::Borrowed(_)));
        assert_eq!(safe_name(s), s);
    }

    #[test]
    fn escape_sequence_is_replaced() {
        let out = safe_name("a\x1b[31mb");
        assert!(!out.contains('\x1b'));
        assert_eq!(out, "a·[31mb");
    }

    #[test]
    fn osc_and_bel_are_replaced() {
        let out = safe_name("\x1b]0;title\x07x");
        assert!(!out.chars().any(char::is_control));
    }

    #[test]
    fn c1_controls_are_replaced() {
        assert_eq!(safe_name("a\u{9b}b\u{80}\u{9f}"), "a·b··");
    }

    #[test]
    fn del_newline_tab_cr_are_replaced() {
        assert_eq!(safe_name("a\x7fb\nc\td\re"), "a·b·c·d·e");
    }

    #[test]
    fn bidi_controls_are_replaced() {
        assert_eq!(safe_name("a\u{202e}b\u{2066}c\u{2069}"), "a·b·c·");
    }

    #[test]
    fn width_is_kept() {
        let s = "x\x1b\u{9b}\n\u{202e}y";
        assert_eq!(safe_name(s).width(), s.chars().count());
    }
}
