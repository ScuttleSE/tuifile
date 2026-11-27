//! The encodings of the encoding menu.

use encoding_rs::Encoding;

/// The entries of the encoding menu. The first entry is the detection.
/// The other entries are labels that `encoding_rs` knows.
pub const MENU: [&str; 13] = [
    "Automatic",
    "UTF-8",
    "UTF-16LE",
    "UTF-16BE",
    "windows-1252",
    "ISO-8859-15",
    "windows-1251",
    "KOI8-R",
    "Shift_JIS",
    "EUC-JP",
    "GBK",
    "Big5",
    "EUC-KR",
];

/// The encoding of a menu entry. The entry "Automatic" gives `None`.
pub fn encoding_at(index: usize) -> Option<&'static Encoding> {
    MENU.get(index)
        .filter(|_| index > 0)
        .and_then(|label| Encoding::for_label(label.as_bytes()))
}

/// The menu entry that selects `encoding`.
pub fn index_of(encoding: Option<&'static Encoding>) -> usize {
    encoding
        .and_then(|e| (1..MENU.len()).find(|&i| encoding_at(i) == Some(e)))
        .unwrap_or(0)
}

/// Move the selection of the menu by `delta`. The selection stops at
/// the first and at the last entry.
pub fn step(index: usize, delta: isize) -> usize {
    index.saturating_add_signed(delta).min(MENU.len() - 1)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::load::text::decode_text_with;

    #[test]
    fn every_entry_has_an_encoding() {
        assert_eq!(encoding_at(0), None);
        for (i, name) in MENU.iter().enumerate().skip(1) {
            let e = encoding_at(i).unwrap();
            assert_eq!(e.name(), *name);
            assert_eq!(index_of(Some(e)), i);
        }
        assert_eq!(encoding_at(99), None);
        assert_eq!(index_of(None), 0);
        assert_eq!(index_of(Some(encoding_rs::UTF_16LE)), 2);
    }

    #[test]
    fn selection_stops_at_the_edges() {
        assert_eq!(step(0, -1), 0);
        assert_eq!(step(0, 1), 1);
        assert_eq!(step(MENU.len() - 1, 1), MENU.len() - 1);
    }

    #[test]
    fn forced_decode_of_each_encoding() {
        let cases: [(&str, &[u8], &str); 12] = [
            ("UTF-8", "héé".as_bytes(), "héé"),
            ("UTF-16LE", &[b'h', 0, 0xe9, 0], "hé"),
            ("UTF-16BE", &[0, b'h', 0, 0xe9], "hé"),
            ("windows-1252", &[b'h', 0xe9, 0x80], "hé€"),
            ("ISO-8859-15", &[b'h', 0xe9, 0xa4], "hé€"),
            ("windows-1251", &[0xcf, 0xf0, 0xe8], "При"),
            ("KOI8-R", &[0xf0, 0xd2, 0xc9], "При"),
            ("Shift_JIS", &[0x93, 0xfa, 0x96, 0x7b], "日本"),
            ("EUC-JP", &[0xc6, 0xfc, 0xcb, 0xdc], "日本"),
            ("GBK", &[0xd6, 0xd0, 0xce, 0xc4], "中文"),
            ("Big5", &[0xa4, 0xa4, 0xa4, 0xe5], "中文"),
            ("EUC-KR", &[0xc7, 0xd1, 0xb1, 0xdb], "한글"),
        ];
        for (name, bytes, want) in cases {
            let index = MENU.iter().position(|m| *m == name).unwrap();
            let (text, label) = decode_text_with(bytes, encoding_at(index));
            assert_eq!(text, want, "{name}");
            assert_eq!(label, name);
        }
    }

    #[test]
    fn forced_encoding_beats_detection() {
        let bytes = "héllo".as_bytes();
        let (auto, _) = decode_text_with(bytes, None);
        assert_eq!(auto, "héllo");
        let (text, _) = decode_text_with(bytes, encoding_at(4));
        assert_eq!(text, "hÃ©llo");
    }

    #[test]
    fn forced_utf8_removes_its_own_mark() {
        let (text, _) = decode_text_with(b"\xEF\xBB\xBFab", encoding_at(1));
        assert_eq!(text, "ab");
    }
}
