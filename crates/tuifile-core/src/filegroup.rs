//! File groups and the color class of a name.
//!
//! The icon groups are the built-in file groups. The user adds more
//! groups with `[[file_group]]` in the config. [`name_class`] selects
//! the class of the color of a name in the order of "File colors" in
//! the plan. The panel maps the class to a color of the theme.

use std::ffi::OsStr;

use globset::GlobSet;

use crate::config::{FileGroup, pattern_set};
use crate::entry::{Entry, EntryKind};
use crate::icon::{self, IconGroup};
use crate::theme::Rgb;

/// The color of a file group of the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupColor {
    /// The color from the config.
    Rgb(Rgb),
    /// The color that the theme gives to an icon group.
    Icon(IconGroup),
    /// The color FG of the theme.
    Fg,
}

/// The class of the color of a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameClass {
    /// A broken link: the color Crit.
    Crit,
    /// A hidden entry: the color Muted.
    Muted,
    /// A directory: the color `dir`.
    Dir,
    /// A link: the color `symlink`.
    Symlink,
    /// A file group of the config.
    User(GroupColor),
    /// An executable file: the color `exec`.
    Exec,
    /// An icon group.
    Group(IconGroup),
    /// Other files: the color FG.
    Fg,
}

struct Compiled {
    name: String,
    set: GlobSet,
    color: GroupColor,
}

/// The compiled file groups of the config.
#[derive(Default)]
pub struct FileGroups {
    groups: Vec<Compiled>,
}

impl FileGroups {
    /// Compile the groups of the config. Return an error for a bad
    /// pattern or a bad color.
    pub fn new(groups: &[FileGroup]) -> Result<Self, String> {
        let mut out = Vec::with_capacity(groups.len());
        for g in groups {
            let set = pattern_set(&g.pattern)
                .map_err(|e| format!("[[file_group]] \"{}\": bad pattern: {e}", g.name))?;
            let color = match &g.color {
                Some(c) => GroupColor::Rgb(
                    c.parse()
                        .map_err(|e| format!("[[file_group]] \"{}\": {e}", g.name))?,
                ),
                None => IconGroup::from_key(&g.name.to_lowercase())
                    .map_or(GroupColor::Fg, GroupColor::Icon),
            };
            out.push(Compiled {
                name: g.name.clone(),
                set,
                color,
            });
        }
        Ok(Self { groups: out })
    }

    /// The first group with a pattern that matches `name`: its name and
    /// its color.
    pub fn find(&self, name: &OsStr) -> Option<(&str, GroupColor)> {
        self.groups
            .iter()
            .find(|g| g.set.is_match(name))
            .map(|g| (g.name.as_str(), g.color))
    }
}

/// Select the class of the color of the name of `e`.
///
/// The order is: broken link, hidden entry, directory or link, group of
/// the config, executable file, icon group, other. The steps "group of
/// the config" and "icon group" apply only when `file_colors` is true.
/// A link to a directory is a link. The parent row `..` is not hidden.
pub fn name_class(e: &Entry, groups: &FileGroups, file_colors: bool) -> NameClass {
    if e.is_broken_link() {
        return NameClass::Crit;
    }
    if e.is_hidden() {
        return NameClass::Muted;
    }
    match e.kind() {
        EntryKind::Dir => return NameClass::Dir,
        EntryKind::Symlink => return NameClass::Symlink,
        _ => {}
    }
    if file_colors && let Some((_, color)) = groups.find(e.name()) {
        return NameClass::User(color);
    }
    if e.kind() == EntryKind::File && e.mode() & 0o111 != 0 {
        return NameClass::Exec;
    }
    if file_colors && let Some(g) = icon::group_of(e) {
        return NameClass::Group(g);
    }
    NameClass::Fg
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: EntryKind, mode: u32) -> Entry {
        Entry::new(Box::<OsStr>::from(OsStr::new(name)), kind, 0, 0, 0, mode)
    }

    fn groups() -> FileGroups {
        let g = |n: &str, p: &str, c: Option<&str>| FileGroup {
            name: n.into(),
            pattern: p.into(),
            color: c.map(Into::into),
        };
        FileGroups::new(&[
            g("notes", "*.md;*.org", Some("#010203")),
            g("image", "*.kra", None),
            g("other", "*.kra;*.sh", None),
            g("hid", ".*", Some("#ffffff")),
        ])
        .unwrap()
    }

    #[test]
    fn order_of_the_classes() {
        let g = groups();
        let f = |e: &Entry| name_class(e, &g, true);
        let file = |n| entry(n, EntryKind::File, 0o644);
        assert_eq!(
            f(&entry("a.md", EntryKind::Symlink, 0o777).with_broken_link(true)),
            NameClass::Crit
        );
        assert_eq!(f(&file(".hid.md")), NameClass::Muted);
        assert_eq!(f(&entry("d.md", EntryKind::Dir, 0o755)), NameClass::Dir);
        assert_eq!(
            f(&entry("l.md", EntryKind::Symlink, 0o777).with_link(None, true)),
            NameClass::Symlink
        );
        assert_eq!(
            f(&file("A.MD")),
            NameClass::User(GroupColor::Rgb(Rgb(1, 2, 3)))
        );
        assert_eq!(
            f(&entry("run.md", EntryKind::File, 0o755)),
            NameClass::User(GroupColor::Rgb(Rgb(1, 2, 3)))
        );
        assert_eq!(f(&entry("run.rs", EntryKind::File, 0o755)), NameClass::Exec);
        assert_eq!(f(&file("a.rs")), NameClass::Group(IconGroup::Code));
        assert_eq!(f(&file("a.txt")), NameClass::Fg);
        assert_eq!(f(&file("plain")), NameClass::Fg);
    }

    #[test]
    fn user_group_colors_and_first_match() {
        let g = groups();
        let f = |n| name_class(&entry(n, EntryKind::File, 0o644), &g, true);
        assert_eq!(
            f("a.kra"),
            NameClass::User(GroupColor::Icon(IconGroup::Image))
        );
        assert_eq!(f("a.sh"), NameClass::User(GroupColor::Fg));
        assert_eq!(g.find(OsStr::new("a.kra")).map(|x| x.0), Some("image"));
        assert_eq!(g.find(OsStr::new("a.zip")).map(|x| x.0), None);
    }

    #[test]
    fn file_colors_off_skips_groups() {
        let g = groups();
        let f = |e: &Entry| name_class(e, &g, false);
        assert_eq!(f(&entry("a.md", EntryKind::File, 0o644)), NameClass::Fg);
        assert_eq!(f(&entry("a.rs", EntryKind::File, 0o644)), NameClass::Fg);
        assert_eq!(f(&entry("a.rs", EntryKind::File, 0o755)), NameClass::Exec);
        assert_eq!(f(&entry("a.md", EntryKind::Dir, 0o755)), NameClass::Dir);
        assert_eq!(f(&entry(".x", EntryKind::File, 0o644)), NameClass::Muted);
    }

    #[test]
    fn bad_groups_are_errors() {
        let bad = |p: &str, c: Option<&str>| {
            FileGroups::new(&[FileGroup {
                name: "x".into(),
                pattern: p.into(),
                color: c.map(Into::into),
            }])
            .is_err()
        };
        assert!(bad("[", None));
        assert!(bad("*", Some("blue")));
        assert!(!bad("*", Some("#000000")));
    }
}
