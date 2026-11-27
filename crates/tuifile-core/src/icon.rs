//! Icons for entries. An icon is a glyph of a Nerd Font and a color.
//!
//! The name of an entry selects the icon first. Then the extension
//! selects it: the section `[file_icons]` of the config first, then the
//! built-in table. Then the kind of the entry selects it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{PoisonError, RwLock};

use crate::entry::{Entry, EntryKind};

use IconGroup::{Archive, Audio, Code, Config, Data, Doc, Git, Image, Shell, Video, Web};

/// The icon of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Icon {
    /// The glyph in the Private Use Area of a Nerd Font.
    pub glyph: char,
    /// The color of the icon.
    pub color: IconColor,
}

/// The color of an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconColor {
    /// Use the color of the name.
    Name,
    /// Use the color that the theme gives to an icon group.
    Group(IconGroup),
}

/// An icon group. Each group has one color in each theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconGroup {
    /// Source code files and code projects.
    Code,
    /// Shell scripts and build scripts.
    Shell,
    /// Configuration files.
    Config,
    /// Documents, books and presentations.
    Doc,
    /// Web files, for example HTML, CSS and JSON.
    Web,
    /// Tables of data, for example CSV and spreadsheets.
    Data,
    /// Images.
    Image,
    /// Audio files.
    Audio,
    /// Video files.
    Video,
    /// Archives and packages.
    Archive,
    /// Files of Git.
    Git,
}

impl IconGroup {
    /// All icon groups.
    pub const ALL: [Self; 11] = [
        Self::Code,
        Self::Shell,
        Self::Config,
        Self::Doc,
        Self::Web,
        Self::Data,
        Self::Image,
        Self::Audio,
        Self::Video,
        Self::Archive,
        Self::Git,
    ];

    /// The name of the group in a theme file, in snake case.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Shell => "shell",
            Self::Config => "config",
            Self::Doc => "doc",
            Self::Web => "web",
            Self::Data => "data",
            Self::Image => "image",
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Archive => "archive",
            Self::Git => "git",
        }
    }

    /// Find a group by the name in a theme file.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.key() == key)
    }
}

const fn icon(glyph: char, color: IconColor) -> Icon {
    Icon { glyph, color }
}

const fn g(group: IconGroup) -> IconColor {
    IconColor::Group(group)
}

/// The icon of the parent row `..`.
pub const PARENT: Icon = icon('\u{f062}', IconColor::Name);
const DIR: Icon = icon('\u{e5ff}', IconColor::Name);
const FILE: Icon = icon('\u{f016}', IconColor::Name);
const EXEC: Icon = icon('\u{f489}', IconColor::Name);
const LINK_FILE: Icon = icon('\u{f481}', IconColor::Name);
const LINK_DIR: Icon = icon('\u{f482}', IconColor::Name);
const BROKEN: Icon = icon('\u{f127}', IconColor::Name);
const SOCKET: Icon = icon('\u{f1e6}', IconColor::Name);
const FIFO: Icon = icon('\u{f0ec}', IconColor::Name);
const DEVICE: Icon = icon('\u{f0a0}', IconColor::Name);

/// Icons for directory names. The name is in lower case.
const DIR_NAMES: &[(&str, Icon)] = &[
    (".git", icon('\u{e5fb}', g(Git))),
    (".github", icon('\u{e5fd}', IconColor::Name)),
    (".config", icon('\u{e5fc}', IconColor::Name)),
    ("node_modules", icon('\u{e5fa}', g(Code))),
];

/// Icons for file names. The name is in lower case.
const FILE_NAMES: &[(&str, Icon)] = &[
    ("cargo.toml", icon('\u{e7a8}', g(Code))),
    ("cargo.lock", icon('\u{e7a8}', g(Code))),
    ("makefile", icon('\u{f489}', g(Shell))),
    ("dockerfile", icon('\u{f308}', g(Config))),
    ("license", icon('\u{f02d}', g(Doc))),
    ("readme", icon('\u{f48a}', g(Doc))),
    ("readme.md", icon('\u{f48a}', g(Doc))),
    (".gitignore", icon('\u{e702}', g(Git))),
    (".gitattributes", icon('\u{e702}', g(Git))),
    (".gitmodules", icon('\u{e702}', g(Git))),
];

/// Icons for extensions. The extension is in lower case.
const EXTENSIONS: &[(&str, Icon)] = &[
    ("rs", icon('\u{e7a8}', g(Code))),
    ("py", icon('\u{e606}', g(Code))),
    ("js", icon('\u{e74e}', g(Code))),
    ("mjs", icon('\u{e74e}', g(Code))),
    ("ts", icon('\u{e628}', g(Code))),
    ("jsx", icon('\u{e7ba}', g(Code))),
    ("tsx", icon('\u{e7ba}', g(Code))),
    ("go", icon('\u{e626}', g(Code))),
    ("c", icon('\u{e61e}', g(Code))),
    ("h", icon('\u{e61e}', g(Code))),
    ("cpp", icon('\u{e61d}', g(Code))),
    ("cc", icon('\u{e61d}', g(Code))),
    ("hpp", icon('\u{e61d}', g(Code))),
    ("java", icon('\u{e738}', g(Code))),
    ("kt", icon('\u{e634}', g(Code))),
    ("rb", icon('\u{e21e}', g(Code))),
    ("php", icon('\u{e73d}', g(Code))),
    ("lua", icon('\u{e620}', g(Code))),
    ("sh", icon('\u{f489}', g(Shell))),
    ("bash", icon('\u{f489}', g(Shell))),
    ("zsh", icon('\u{f489}', g(Shell))),
    ("fish", icon('\u{f489}', g(Shell))),
    ("html", icon('\u{f13b}', g(Web))),
    ("htm", icon('\u{f13b}', g(Web))),
    ("css", icon('\u{e749}', g(Web))),
    ("scss", icon('\u{e603}', g(Web))),
    ("json", icon('\u{e60b}', g(Web))),
    ("toml", icon('\u{f013}', g(Config))),
    ("yaml", icon('\u{f013}', g(Config))),
    ("yml", icon('\u{f013}', g(Config))),
    ("ini", icon('\u{f013}', g(Config))),
    ("conf", icon('\u{f013}', g(Config))),
    ("cfg", icon('\u{f013}', g(Config))),
    ("xml", icon('\u{f121}', g(Web))),
    ("md", icon('\u{f48a}', g(Doc))),
    ("txt", icon('\u{f15c}', IconColor::Name)),
    ("log", icon('\u{f15c}', IconColor::Name)),
    ("pdf", icon('\u{f1c1}', g(Doc))),
    ("doc", icon('\u{f1c2}', g(Doc))),
    ("docx", icon('\u{f1c2}', g(Doc))),
    ("odt", icon('\u{f1c2}', g(Doc))),
    ("xls", icon('\u{f1c3}', g(Data))),
    ("xlsx", icon('\u{f1c3}', g(Data))),
    ("ods", icon('\u{f1c3}', g(Data))),
    ("csv", icon('\u{f1c3}', g(Data))),
    ("ppt", icon('\u{f1c4}', g(Doc))),
    ("pptx", icon('\u{f1c4}', g(Doc))),
    ("odp", icon('\u{f1c4}', g(Doc))),
    ("png", icon('\u{f1c5}', g(Image))),
    ("jpg", icon('\u{f1c5}', g(Image))),
    ("jpeg", icon('\u{f1c5}', g(Image))),
    ("gif", icon('\u{f1c5}', g(Image))),
    ("bmp", icon('\u{f1c5}', g(Image))),
    ("webp", icon('\u{f1c5}', g(Image))),
    ("svg", icon('\u{f1c5}', g(Image))),
    ("ico", icon('\u{f1c5}', g(Image))),
    ("tif", icon('\u{f1c5}', g(Image))),
    ("tiff", icon('\u{f1c5}', g(Image))),
    ("mp3", icon('\u{f1c7}', g(Audio))),
    ("flac", icon('\u{f1c7}', g(Audio))),
    ("ogg", icon('\u{f1c7}', g(Audio))),
    ("opus", icon('\u{f1c7}', g(Audio))),
    ("wav", icon('\u{f1c7}', g(Audio))),
    ("m4a", icon('\u{f1c7}', g(Audio))),
    ("m4b", icon('\u{f1c7}', g(Audio))),
    ("aac", icon('\u{f1c7}', g(Audio))),
    ("oga", icon('\u{f1c7}', g(Audio))),
    ("wma", icon('\u{f1c7}', g(Audio))),
    ("ape", icon('\u{f1c7}', g(Audio))),
    ("alac", icon('\u{f1c7}', g(Audio))),
    ("aif", icon('\u{f1c7}', g(Audio))),
    ("aiff", icon('\u{f1c7}', g(Audio))),
    ("mid", icon('\u{f1c7}', g(Audio))),
    ("midi", icon('\u{f1c7}', g(Audio))),
    ("mka", icon('\u{f1c7}', g(Audio))),
    ("mp4", icon('\u{f1c8}', g(Video))),
    ("m4v", icon('\u{f1c8}', g(Video))),
    ("mkv", icon('\u{f1c8}', g(Video))),
    ("webm", icon('\u{f1c8}', g(Video))),
    ("avi", icon('\u{f1c8}', g(Video))),
    ("mov", icon('\u{f1c8}', g(Video))),
    ("wmv", icon('\u{f1c8}', g(Video))),
    ("flv", icon('\u{f1c8}', g(Video))),
    ("mpg", icon('\u{f1c8}', g(Video))),
    ("mpeg", icon('\u{f1c8}', g(Video))),
    ("3gp", icon('\u{f1c8}', g(Video))),
    ("heic", icon('\u{f1c5}', g(Image))),
    ("heif", icon('\u{f1c5}', g(Image))),
    ("avif", icon('\u{f1c5}', g(Image))),
    ("jxl", icon('\u{f1c5}', g(Image))),
    ("raw", icon('\u{f1c5}', g(Image))),
    ("cr2", icon('\u{f1c5}', g(Image))),
    ("nef", icon('\u{f1c5}', g(Image))),
    ("dng", icon('\u{f1c5}', g(Image))),
    ("psd", icon('\u{f1c5}', g(Image))),
    ("xcf", icon('\u{f1c5}', g(Image))),
    ("epub", icon('\u{f02d}', g(Doc))),
    ("mobi", icon('\u{f02d}', g(Doc))),
    ("azw3", icon('\u{f02d}', g(Doc))),
    ("djvu", icon('\u{f02d}', g(Doc))),
    ("rtf", icon('\u{f1c2}', g(Doc))),
    ("lz4", icon('\u{f410}', g(Archive))),
    ("lzma", icon('\u{f410}', g(Archive))),
    ("cab", icon('\u{f410}', g(Archive))),
    ("jar", icon('\u{f410}', g(Archive))),
    ("apk", icon('\u{f410}', g(Archive))),
    ("appimage", icon('\u{f489}', g(Shell))),
    ("zip", icon('\u{f410}', g(Archive))),
    ("tar", icon('\u{f410}', g(Archive))),
    ("gz", icon('\u{f410}', g(Archive))),
    ("tgz", icon('\u{f410}', g(Archive))),
    ("bz2", icon('\u{f410}', g(Archive))),
    ("xz", icon('\u{f410}', g(Archive))),
    ("zst", icon('\u{f410}', g(Archive))),
    ("7z", icon('\u{f410}', g(Archive))),
    ("rar", icon('\u{f410}', g(Archive))),
    ("iso", icon('\u{f410}', g(Archive))),
    ("deb", icon('\u{f410}', g(Archive))),
    ("rpm", icon('\u{f410}', g(Archive))),
    ("ttf", icon('\u{f031}', IconColor::Name)),
    ("otf", icon('\u{f031}', IconColor::Name)),
    ("woff", icon('\u{f031}', IconColor::Name)),
    ("woff2", icon('\u{f031}', IconColor::Name)),
    ("lock", icon('\u{f023}', g(Config))),
    ("db", icon('\u{f1c0}', IconColor::Name)),
    ("sqlite", icon('\u{f1c0}', IconColor::Name)),
    ("diff", icon('\u{f440}', IconColor::Name)),
    ("patch", icon('\u{f440}', IconColor::Name)),
];

fn lookup(table: &[(&str, Icon)], key: &str) -> Option<Icon> {
    table.iter().find(|(k, _)| *k == key).map(|(_, i)| *i)
}

/// The icon kinds that the section `[file_icons]` of the config can use.
const KINDS: &[(&str, Icon)] = &[
    ("audio", icon('\u{f1c7}', g(Audio))),
    ("video", icon('\u{f1c8}', g(Video))),
    ("image", icon('\u{f1c5}', g(Image))),
    ("archive", icon('\u{f410}', g(Archive))),
    ("document", icon('\u{f1c2}', g(Doc))),
    ("book", icon('\u{f02d}', g(Doc))),
    ("text", icon('\u{f15c}', IconColor::Name)),
    ("code", icon('\u{f121}', IconColor::Name)),
    ("config", icon('\u{f013}', g(Config))),
    ("font", icon('\u{f031}', IconColor::Name)),
    ("database", icon('\u{f1c0}', IconColor::Name)),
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

pub(crate) fn user_icon(ext: &str) -> Option<Icon> {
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

/// Give the icon group of the name or of the extension of `e`.
///
/// Only files have a group, and only when their icon has one. A
/// directory, a link and a special file return `None`. The section
/// `[file_icons]` of the config applies.
pub fn group_of(e: &Entry) -> Option<IconGroup> {
    if !matches!(e.kind(), EntryKind::File | EntryKind::Unknown) || e.is_broken_link() {
        return None;
    }
    match for_entry(e).color {
        IconColor::Group(g) => Some(g),
        IconColor::Name => None,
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
    fn colors_are_groups_or_the_name() {
        let color = |n: &str| for_entry(&entry(n, EntryKind::File, 0o644)).color;
        assert_eq!(color("a.rs"), IconColor::Group(IconGroup::Code));
        assert_eq!(color("a.mp3"), IconColor::Group(IconGroup::Audio));
        assert_eq!(color("a.zip"), IconColor::Group(IconGroup::Archive));
        assert_eq!(color("a.txt"), IconColor::Name);
        assert_eq!(color("plain"), IconColor::Name);
    }

    #[test]
    fn group_keys_round_trip() {
        for g in IconGroup::ALL {
            assert_eq!(IconGroup::from_key(g.key()), Some(g));
        }
        assert_eq!(IconGroup::from_key("nothing"), None);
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
