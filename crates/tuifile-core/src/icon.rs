//! Icons for entries. An icon is a glyph of a Nerd Font and a color.
//!
//! The name of an entry selects the icon first. Then the extension
//! selects it: the section `[file_icons]` of the config first, then the
//! built-in table. Then the kind of the entry selects it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{PoisonError, RwLock};

use crate::entry::{Entry, EntryKind};

/// The icon of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Icon {
    /// The glyph in the Private Use Area of a Nerd Font.
    pub glyph: char,
    /// The color as red, green and blue. `None` uses the color of the name.
    pub color: Option<(u8, u8, u8)>,
}

const fn icon(glyph: char, color: Option<(u8, u8, u8)>) -> Icon {
    Icon { glyph, color }
}

/// The icon of the parent row `..`.
pub const PARENT: Icon = icon('\u{f062}', None);
const DIR: Icon = icon('\u{e5ff}', None);
const FILE: Icon = icon('\u{f016}', None);
const EXEC: Icon = icon('\u{f489}', None);
const LINK_FILE: Icon = icon('\u{f481}', None);
const LINK_DIR: Icon = icon('\u{f482}', None);
const BROKEN: Icon = icon('\u{f127}', None);
const SOCKET: Icon = icon('\u{f1e6}', None);
const FIFO: Icon = icon('\u{f0ec}', None);
const DEVICE: Icon = icon('\u{f0a0}', None);

const RUST: (u8, u8, u8) = (0xde, 0xa5, 0x84);
const SHELL: (u8, u8, u8) = (0x89, 0xe0, 0x51);
const CONFIG: (u8, u8, u8) = (0x9e, 0x9e, 0x9e);
const DOC: (u8, u8, u8) = (0x42, 0xa5, 0xf5);
const IMAGE: (u8, u8, u8) = (0xa0, 0x74, 0xc4);
const AUDIO: (u8, u8, u8) = (0xc6, 0x78, 0xdd);
const VIDEO: (u8, u8, u8) = (0xfd, 0x97, 0x1f);
const ARCHIVE: (u8, u8, u8) = (0xec, 0xa5, 0x17);
const GIT: (u8, u8, u8) = (0xf1, 0x4e, 0x32);

/// Icons for directory names. The name is in lower case.
const DIR_NAMES: &[(&str, Icon)] = &[
    (".git", icon('\u{e5fb}', Some(GIT))),
    (".github", icon('\u{e5fd}', None)),
    (".config", icon('\u{e5fc}', None)),
    ("node_modules", icon('\u{e5fa}', Some((0xcb, 0x38, 0x37)))),
];

/// Icons for file names. The name is in lower case.
const FILE_NAMES: &[(&str, Icon)] = &[
    ("cargo.toml", icon('\u{e7a8}', Some(RUST))),
    ("cargo.lock", icon('\u{e7a8}', Some(RUST))),
    ("makefile", icon('\u{f489}', Some(SHELL))),
    ("dockerfile", icon('\u{f308}', Some((0x24, 0x96, 0xed)))),
    ("license", icon('\u{f02d}', Some((0xd0, 0xbf, 0x41)))),
    ("readme", icon('\u{f48a}', Some(DOC))),
    ("readme.md", icon('\u{f48a}', Some(DOC))),
    (".gitignore", icon('\u{e702}', Some(GIT))),
    (".gitattributes", icon('\u{e702}', Some(GIT))),
    (".gitmodules", icon('\u{e702}', Some(GIT))),
];

/// Icons for extensions. The extension is in lower case.
const EXTENSIONS: &[(&str, Icon)] = &[
    ("rs", icon('\u{e7a8}', Some(RUST))),
    ("py", icon('\u{e606}', Some((0x37, 0x76, 0xab)))),
    ("js", icon('\u{e74e}', Some((0xf1, 0xe0, 0x5a)))),
    ("mjs", icon('\u{e74e}', Some((0xf1, 0xe0, 0x5a)))),
    ("ts", icon('\u{e628}', Some((0x31, 0x78, 0xc6)))),
    ("jsx", icon('\u{e7ba}', Some((0x61, 0xda, 0xfb)))),
    ("tsx", icon('\u{e7ba}', Some((0x61, 0xda, 0xfb)))),
    ("go", icon('\u{e626}', Some((0x00, 0xad, 0xd8)))),
    ("c", icon('\u{e61e}', Some((0xa8, 0xb9, 0xcc)))),
    ("h", icon('\u{e61e}', Some((0xa8, 0xb9, 0xcc)))),
    ("cpp", icon('\u{e61d}', Some((0xf3, 0x4b, 0x7d)))),
    ("cc", icon('\u{e61d}', Some((0xf3, 0x4b, 0x7d)))),
    ("hpp", icon('\u{e61d}', Some((0xf3, 0x4b, 0x7d)))),
    ("java", icon('\u{e738}', Some((0xb0, 0x72, 0x19)))),
    ("kt", icon('\u{e634}', Some((0xa9, 0x7b, 0xff)))),
    ("rb", icon('\u{e21e}', Some((0xcc, 0x34, 0x2d)))),
    ("php", icon('\u{e73d}', Some((0x77, 0x7b, 0xb4)))),
    ("lua", icon('\u{e620}', Some((0x51, 0xa0, 0xcf)))),
    ("sh", icon('\u{f489}', Some(SHELL))),
    ("bash", icon('\u{f489}', Some(SHELL))),
    ("zsh", icon('\u{f489}', Some(SHELL))),
    ("fish", icon('\u{f489}', Some(SHELL))),
    ("html", icon('\u{f13b}', Some((0xe3, 0x4c, 0x26)))),
    ("htm", icon('\u{f13b}', Some((0xe3, 0x4c, 0x26)))),
    ("css", icon('\u{e749}', Some((0x42, 0xa5, 0xf5)))),
    ("scss", icon('\u{e603}', Some((0xc6, 0x53, 0x8c)))),
    ("json", icon('\u{e60b}', Some((0xcb, 0xcb, 0x41)))),
    ("toml", icon('\u{f013}', Some(CONFIG))),
    ("yaml", icon('\u{f013}', Some(CONFIG))),
    ("yml", icon('\u{f013}', Some(CONFIG))),
    ("ini", icon('\u{f013}', Some(CONFIG))),
    ("conf", icon('\u{f013}', Some(CONFIG))),
    ("cfg", icon('\u{f013}', Some(CONFIG))),
    ("xml", icon('\u{f121}', Some((0xe3, 0x79, 0x33)))),
    ("md", icon('\u{f48a}', Some(DOC))),
    ("txt", icon('\u{f15c}', None)),
    ("log", icon('\u{f15c}', None)),
    ("pdf", icon('\u{f1c1}', Some((0xf4, 0x0f, 0x02)))),
    ("doc", icon('\u{f1c2}', Some((0x2b, 0x57, 0x9a)))),
    ("docx", icon('\u{f1c2}', Some((0x2b, 0x57, 0x9a)))),
    ("odt", icon('\u{f1c2}', Some((0x2b, 0x57, 0x9a)))),
    ("xls", icon('\u{f1c3}', Some((0x21, 0x73, 0x46)))),
    ("xlsx", icon('\u{f1c3}', Some((0x21, 0x73, 0x46)))),
    ("ods", icon('\u{f1c3}', Some((0x21, 0x73, 0x46)))),
    ("csv", icon('\u{f1c3}', Some((0x21, 0x73, 0x46)))),
    ("ppt", icon('\u{f1c4}', Some((0xd2, 0x47, 0x26)))),
    ("pptx", icon('\u{f1c4}', Some((0xd2, 0x47, 0x26)))),
    ("odp", icon('\u{f1c4}', Some((0xd2, 0x47, 0x26)))),
    ("png", icon('\u{f1c5}', Some(IMAGE))),
    ("jpg", icon('\u{f1c5}', Some(IMAGE))),
    ("jpeg", icon('\u{f1c5}', Some(IMAGE))),
    ("gif", icon('\u{f1c5}', Some(IMAGE))),
    ("bmp", icon('\u{f1c5}', Some(IMAGE))),
    ("webp", icon('\u{f1c5}', Some(IMAGE))),
    ("svg", icon('\u{f1c5}', Some(IMAGE))),
    ("ico", icon('\u{f1c5}', Some(IMAGE))),
    ("tif", icon('\u{f1c5}', Some(IMAGE))),
    ("tiff", icon('\u{f1c5}', Some(IMAGE))),
    ("mp3", icon('\u{f1c7}', Some(AUDIO))),
    ("flac", icon('\u{f1c7}', Some(AUDIO))),
    ("ogg", icon('\u{f1c7}', Some(AUDIO))),
    ("opus", icon('\u{f1c7}', Some(AUDIO))),
    ("wav", icon('\u{f1c7}', Some(AUDIO))),
    ("m4a", icon('\u{f1c7}', Some(AUDIO))),
    ("m4b", icon('\u{f1c7}', Some(AUDIO))),
    ("aac", icon('\u{f1c7}', Some(AUDIO))),
    ("oga", icon('\u{f1c7}', Some(AUDIO))),
    ("wma", icon('\u{f1c7}', Some(AUDIO))),
    ("ape", icon('\u{f1c7}', Some(AUDIO))),
    ("alac", icon('\u{f1c7}', Some(AUDIO))),
    ("aif", icon('\u{f1c7}', Some(AUDIO))),
    ("aiff", icon('\u{f1c7}', Some(AUDIO))),
    ("mid", icon('\u{f1c7}', Some(AUDIO))),
    ("midi", icon('\u{f1c7}', Some(AUDIO))),
    ("mka", icon('\u{f1c7}', Some(AUDIO))),
    ("mp4", icon('\u{f1c8}', Some(VIDEO))),
    ("m4v", icon('\u{f1c8}', Some(VIDEO))),
    ("mkv", icon('\u{f1c8}', Some(VIDEO))),
    ("webm", icon('\u{f1c8}', Some(VIDEO))),
    ("avi", icon('\u{f1c8}', Some(VIDEO))),
    ("mov", icon('\u{f1c8}', Some(VIDEO))),
    ("wmv", icon('\u{f1c8}', Some(VIDEO))),
    ("flv", icon('\u{f1c8}', Some(VIDEO))),
    ("mpg", icon('\u{f1c8}', Some(VIDEO))),
    ("mpeg", icon('\u{f1c8}', Some(VIDEO))),
    ("3gp", icon('\u{f1c8}', Some(VIDEO))),
    ("heic", icon('\u{f1c5}', Some(IMAGE))),
    ("heif", icon('\u{f1c5}', Some(IMAGE))),
    ("avif", icon('\u{f1c5}', Some(IMAGE))),
    ("jxl", icon('\u{f1c5}', Some(IMAGE))),
    ("raw", icon('\u{f1c5}', Some(IMAGE))),
    ("cr2", icon('\u{f1c5}', Some(IMAGE))),
    ("nef", icon('\u{f1c5}', Some(IMAGE))),
    ("dng", icon('\u{f1c5}', Some(IMAGE))),
    ("psd", icon('\u{f1c5}', Some(IMAGE))),
    ("xcf", icon('\u{f1c5}', Some(IMAGE))),
    ("epub", icon('\u{f02d}', Some(DOC))),
    ("mobi", icon('\u{f02d}', Some(DOC))),
    ("azw3", icon('\u{f02d}', Some(DOC))),
    ("djvu", icon('\u{f02d}', Some(DOC))),
    ("rtf", icon('\u{f1c2}', Some((0x2b, 0x57, 0x9a)))),
    ("lz4", icon('\u{f410}', Some(ARCHIVE))),
    ("lzma", icon('\u{f410}', Some(ARCHIVE))),
    ("cab", icon('\u{f410}', Some(ARCHIVE))),
    ("jar", icon('\u{f410}', Some(ARCHIVE))),
    ("apk", icon('\u{f410}', Some(ARCHIVE))),
    ("appimage", icon('\u{f489}', Some(SHELL))),
    ("zip", icon('\u{f410}', Some(ARCHIVE))),
    ("tar", icon('\u{f410}', Some(ARCHIVE))),
    ("gz", icon('\u{f410}', Some(ARCHIVE))),
    ("tgz", icon('\u{f410}', Some(ARCHIVE))),
    ("bz2", icon('\u{f410}', Some(ARCHIVE))),
    ("xz", icon('\u{f410}', Some(ARCHIVE))),
    ("zst", icon('\u{f410}', Some(ARCHIVE))),
    ("7z", icon('\u{f410}', Some(ARCHIVE))),
    ("rar", icon('\u{f410}', Some(ARCHIVE))),
    ("iso", icon('\u{f410}', Some(ARCHIVE))),
    ("deb", icon('\u{f410}', Some(ARCHIVE))),
    ("rpm", icon('\u{f410}', Some(ARCHIVE))),
    ("ttf", icon('\u{f031}', None)),
    ("otf", icon('\u{f031}', None)),
    ("woff", icon('\u{f031}', None)),
    ("woff2", icon('\u{f031}', None)),
    ("lock", icon('\u{f023}', Some(CONFIG))),
    ("db", icon('\u{f1c0}', None)),
    ("sqlite", icon('\u{f1c0}', None)),
    ("diff", icon('\u{f440}', None)),
    ("patch", icon('\u{f440}', None)),
];

fn lookup(table: &[(&str, Icon)], key: &str) -> Option<Icon> {
    table.iter().find(|(k, _)| *k == key).map(|(_, i)| *i)
}

/// The icon kinds that the section `[file_icons]` of the config can use.
const KINDS: &[(&str, Icon)] = &[
    ("audio", icon('\u{f1c7}', Some(AUDIO))),
    ("video", icon('\u{f1c8}', Some(VIDEO))),
    ("image", icon('\u{f1c5}', Some(IMAGE))),
    ("archive", icon('\u{f410}', Some(ARCHIVE))),
    ("document", icon('\u{f1c2}', Some((0x2b, 0x57, 0x9a)))),
    ("book", icon('\u{f02d}', Some(DOC))),
    ("text", icon('\u{f15c}', None)),
    ("code", icon('\u{f121}', None)),
    ("config", icon('\u{f013}', Some(CONFIG))),
    ("font", icon('\u{f031}', None)),
    ("database", icon('\u{f1c0}', None)),
    ("executable", EXEC),
    ("file", FILE),
];

/// The icons from the section `[file_icons]` of the config. The key is
/// an extension in lower case.
static USER_ICONS: RwLock<Option<HashMap<String, Icon>>> = RwLock::new(None);

/// Make the table of user icons from the section `[file_icons]`.
///
/// The key is an extension. The value is a kind, for example `audio`,
/// or an extension with a built-in icon, for example `m4a`. Return the
/// table and an error for each value that is not known.
pub fn user_icons(map: &BTreeMap<String, String>) -> (HashMap<String, Icon>, Vec<String>) {
    let mut table = HashMap::new();
    let mut errors = Vec::new();
    for (ext, value) in map {
        let ext = ext.trim_start_matches('.').to_lowercase();
        let value = value.trim_start_matches('.').to_lowercase();
        match lookup(KINDS, &value).or_else(|| lookup(EXTENSIONS, &value)) {
            Some(i) => {
                table.insert(ext, i);
            }
            None => errors.push(format!(
                "config.toml [file_icons]: \"{value}\" for \"{ext}\" is not a known icon kind or extension"
            )),
        }
    }
    (table, errors)
}

/// Use `table` as the user icons. They have priority over the built-in
/// icons of the extensions.
pub fn set_user_icons(table: HashMap<String, Icon>) {
    let mut guard = USER_ICONS.write().unwrap_or_else(PoisonError::into_inner);
    *guard = (!table.is_empty()).then_some(table);
}

fn user_icon(ext: &str) -> Option<Icon> {
    let guard = USER_ICONS.read().unwrap_or_else(PoisonError::into_inner);
    guard.as_ref().and_then(|t| t.get(ext).copied())
}

/// Give the icon of `e`.
pub fn for_entry(e: &Entry) -> Icon {
    if e.is_broken_link() {
        return BROKEN;
    }
    let name = e.name().to_string_lossy().to_lowercase();
    match e.kind() {
        EntryKind::Dir => lookup(DIR_NAMES, &name).unwrap_or(DIR),
        EntryKind::Symlink if e.is_dir_like() => LINK_DIR,
        EntryKind::Symlink => LINK_FILE,
        EntryKind::Fifo => FIFO,
        EntryKind::Socket => SOCKET,
        EntryKind::CharDevice | EntryKind::BlockDevice => DEVICE,
        EntryKind::File | EntryKind::Unknown => {
            if let Some(i) = lookup(FILE_NAMES, &name) {
                return i;
            }
            let ext = name.rsplit_once('.').map(|(_, x)| x);
            if let Some(i) = ext.and_then(|x| user_icon(x).or_else(|| lookup(EXTENSIONS, x))) {
                return i;
            }
            if e.kind() == EntryKind::File && e.mode() & 0o111 != 0 {
                EXEC
            } else {
                FILE
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn entry(name: &str, kind: EntryKind, mode: u32) -> Entry {
        Entry::new(Box::<OsStr>::from(OsStr::new(name)), kind, 0, 0, 0, mode)
    }

    #[test]
    fn icons_by_name_extension_and_kind() {
        let cases = [
            ("main.rs", EntryKind::File, 0o644, '\u{e7a8}'),
            ("PHOTO.JPG", EntryKind::File, 0o644, '\u{f1c5}'),
            ("Cargo.toml", EntryKind::File, 0o644, '\u{e7a8}'),
            ("other.toml", EntryKind::File, 0o644, '\u{f013}'),
            ("run", EntryKind::File, 0o755, '\u{f489}'),
            ("plain", EntryKind::File, 0o644, '\u{f016}'),
            ("src", EntryKind::Dir, 0o755, '\u{e5ff}'),
            (".git", EntryKind::Dir, 0o755, '\u{e5fb}'),
            ("x.rs", EntryKind::Dir, 0o755, '\u{e5ff}'),
            ("pipe", EntryKind::Fifo, 0o644, '\u{f0ec}'),
            ("link", EntryKind::Symlink, 0o777, '\u{f481}'),
        ];
        for (name, kind, mode, glyph) in cases {
            assert_eq!(for_entry(&entry(name, kind, mode)).glyph, glyph, "{name}");
        }
    }

    #[test]
    fn links_to_directories_and_broken_links() {
        let e = entry("d", EntryKind::Symlink, 0o777).with_link(None, true);
        assert_eq!(for_entry(&e).glyph, '\u{f482}');
        let e = entry("b", EntryKind::Symlink, 0o777).with_broken_link(true);
        assert_eq!(for_entry(&e).glyph, '\u{f127}');
    }

    #[test]
    fn each_glyph_is_one_column_wide() {
        use unicode_width::UnicodeWidthChar;
        for (_, i) in DIR_NAMES
            .iter()
            .chain(FILE_NAMES)
            .chain(EXTENSIONS)
            .chain(KINDS)
        {
            assert_eq!(i.glyph.width(), Some(1));
        }
    }

    #[test]
    fn extensions_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (ext, _) in EXTENSIONS {
            assert!(seen.insert(ext), "{ext}");
        }
    }

    #[test]
    fn user_icons_use_kinds_and_extensions() {
        let map = BTreeMap::from([
            ("Zz1".to_string(), "audio".to_string()),
            ("zz2".to_string(), ".pdf".to_string()),
            ("zz3".to_string(), "nothing".to_string()),
        ]);
        let (table, errors) = user_icons(&map);
        assert_eq!(table.len(), 2);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("nothing"));
        set_user_icons(table);
        let glyph = |n| for_entry(&entry(n, EntryKind::File, 0o644)).glyph;
        assert_eq!(glyph("book.ZZ1"), '\u{f1c7}');
        assert_eq!(glyph("x.zz2"), '\u{f1c1}');
        assert_eq!(glyph("x.zz3"), '\u{f016}');
        assert_eq!(glyph("x.m4b"), '\u{f1c7}');
    }
}
