//! Themes: the built-in themes and the theme TOML files.
//!
//! A theme file has one key for each color, with a value `#rrggbb`.
//! The key `base` names a theme that gives the colors that the file
//! does not set. Without `base`, the file must set the nine main colors.

use std::{collections::BTreeMap, fmt, fs, io, path::Path, str::FromStr};

use serde::Deserialize;

use crate::icon::IconGroup;

/// A color with red, green and blue parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl FromStr for Rgb {
    type Err = ThemeError;

    /// Parse a color in the form `#rrggbb`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || ThemeError::Color(s.to_string());
        let hex = s.strip_prefix('#').ok_or_else(bad)?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad());
        Ok(Self(part(0)?, part(2)?, part(4)?))
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

/// An error in a theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeError {
    /// A color value is not in the form `#rrggbb`.
    Color(String),
    /// A color is missing and the file has no `base`.
    Missing(&'static str),
    /// The `base` theme is not a built-in theme.
    UnknownBase(String),
    /// A key of `[icon_colors]` is not the name of an icon group.
    IconGroup(String),
    /// A key of `[column_colors]` is not the name of a column color.
    ColumnColor(String),
    /// The TOML text is not correct.
    Toml(String),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Color(v) => write!(f, "The color \"{v}\" is not in the form #rrggbb"),
            Self::Missing(k) => write!(f, "The color \"{k}\" is missing"),
            Self::UnknownBase(b) => write!(f, "The base theme \"{b}\" does not exist"),
            Self::IconGroup(g) => write!(f, "The icon group \"{g}\" does not exist"),
            Self::ColumnColor(k) => write!(f, "The column color \"{k}\" does not exist"),
            Self::Toml(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ThemeError {}

/// A short message for a TOML error: the line number and the message.
pub(crate) fn toml_message(text: &str, e: &toml::de::Error) -> String {
    let message = e.message().trim();
    match e.span() {
        Some(span) => {
            let line = text[..span.start.min(text.len())].matches('\n').count() + 1;
            format!("line {line}: {message}")
        }
        None => message.to_string(),
    }
}

/// A color of a column of the lsd style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColumnColor {
    /// The letter `r` of the permissions, and octal permissions.
    PermRead,
    /// The letter `w` of the permissions.
    PermWrite,
    /// The letters `x`, `s` and `t` of the permissions.
    PermExec,
    /// The character `-` of the permissions.
    PermNone,
    /// The name of the owner.
    User,
    /// The name of the group.
    Group,
    /// A size of 0 bytes, and a directory.
    SizeNone,
    /// A size below 1 MiB.
    SizeSmall,
    /// A size below 1 GiB.
    SizeMedium,
    /// A size of 1 GiB or more.
    SizeLarge,
    /// A time less than one hour ago.
    DateHour,
    /// A time less than one day ago.
    DateDay,
    /// An older time.
    DateOld,
    /// The target of a broken link.
    LinkBroken,
    /// Git: no change.
    GitClean,
    /// Git: new file.
    GitNew,
    /// Git: changed file.
    GitModified,
    /// Git: deleted file.
    GitDeleted,
    /// Git: renamed file.
    GitRenamed,
    /// Git: ignored file.
    GitIgnored,
    /// Git: conflict.
    GitConflict,
}

impl ColumnColor {
    /// All column colors.
    pub const ALL: [Self; 21] = [
        Self::PermRead,
        Self::PermWrite,
        Self::PermExec,
        Self::PermNone,
        Self::User,
        Self::Group,
        Self::SizeNone,
        Self::SizeSmall,
        Self::SizeMedium,
        Self::SizeLarge,
        Self::DateHour,
        Self::DateDay,
        Self::DateOld,
        Self::LinkBroken,
        Self::GitClean,
        Self::GitNew,
        Self::GitModified,
        Self::GitDeleted,
        Self::GitRenamed,
        Self::GitIgnored,
        Self::GitConflict,
    ];

    /// The name of the color in a theme file, in snake case.
    pub const fn key(self) -> &'static str {
        match self {
            Self::PermRead => "perm_read",
            Self::PermWrite => "perm_write",
            Self::PermExec => "perm_exec",
            Self::PermNone => "perm_none",
            Self::User => "user",
            Self::Group => "group",
            Self::SizeNone => "size_none",
            Self::SizeSmall => "size_small",
            Self::SizeMedium => "size_medium",
            Self::SizeLarge => "size_large",
            Self::DateHour => "date_hour",
            Self::DateDay => "date_day",
            Self::DateOld => "date_old",
            Self::LinkBroken => "link_broken",
            Self::GitClean => "git_clean",
            Self::GitNew => "git_new",
            Self::GitModified => "git_modified",
            Self::GitDeleted => "git_deleted",
            Self::GitRenamed => "git_renamed",
            Self::GitIgnored => "git_ignored",
            Self::GitConflict => "git_conflict",
        }
    }

    /// Find a color by the name in a theme file.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }
}

/// A theme: a name and a set of colors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// The name of the theme.
    pub name: String,
    /// Normal text.
    pub fg: Rgb,
    /// Less important text.
    pub muted: Rgb,
    /// The least important text.
    pub dim: Rgb,
    /// The border of the active panel.
    pub border: Rgb,
    /// The main accent color.
    pub accent: Rgb,
    /// The second accent color.
    pub accent2: Rgb,
    /// The color for success.
    pub ok: Rgb,
    /// The color for a warning.
    pub warn: Rgb,
    /// The color for an error.
    pub crit: Rgb,
    /// The background. `None` uses the background of the terminal.
    pub bg: Option<Rgb>,
    /// The background of the cursor line.
    pub cursor: Rgb,
    /// Marked entries.
    pub marked: Rgb,
    /// Directories.
    pub dir: Rgb,
    /// Executable files.
    pub exec: Rgb,
    /// Symbolic links.
    pub symlink: Rgb,
    /// The border of the inactive panel.
    pub panel_inactive: Rgb,
    /// The colors of the icon groups, in the order of `IconGroup::ALL`.
    icon_colors: [Rgb; IconGroup::ALL.len()],
    /// The colors of the lsd columns, in the order of `ColumnColor::ALL`.
    column_colors: [Rgb; ColumnColor::ALL.len()],
}

/// The name of the default theme.
pub const DEFAULT_THEME: &str = "phosphor";

/// The main colors of the built-in themes: name, FG, Muted, Dim,
/// Border, Accent, Accent2, OK, Warn, Crit and BG. `0` for BG is no
/// background.
const BUILTIN: [(&str, [u32; 10]); 8] = [
    (
        "phosphor",
        [
            0xc4f5d2, 0x7fb592, 0x3c6a4c, 0x1e5a37, 0x39ff88, 0x00d0ff, 0x39ff88, 0xffb000,
            0xff3860, 0,
        ],
    ),
    (
        "amber",
        [
            0xffd99a, 0xc4975a, 0x6b4e25, 0x5a3c12, 0xffb000, 0xff5f1f, 0xc8e05a, 0xffb000,
            0xff3d3d, 0,
        ],
    ),
    (
        "tokyo",
        [
            0xc0caf5, 0x8a93c2, 0x454b6e, 0x2f3561, 0x7aa2f7, 0xbb9af7, 0x9ece6a, 0xe0af68,
            0xf7768e, 0,
        ],
    ),
    (
        "matrix",
        [
            0xb6ffb6, 0x5fbf5f, 0x2a5a2a, 0x164016, 0x00ff41, 0xc6ff00, 0x00ff41, 0xe5ff00,
            0xff2a2a, 0,
        ],
    ),
    (
        "mocha",
        [
            0xcdd6f4, 0xa6adc8, 0x6c7086, 0x45475a, 0xcba6f7, 0x74c7ec, 0xa6e3a1, 0xf9e2af,
            0xf38ba8, 0x1e1e2e,
        ],
    ),
    (
        "macchiato",
        [
            0xcad3f5, 0xa5adcb, 0x6e738d, 0x494d64, 0xc6a0f6, 0x7dc4e4, 0xa6da95, 0xeed49f,
            0xed8796, 0x24273a,
        ],
    ),
    (
        "frappe",
        [
            0xc6d0f5, 0xa5adce, 0x737994, 0x51576d, 0xca9ee6, 0x85c1dc, 0xa6d189, 0xe5c890,
            0xe78284, 0x303446,
        ],
    ),
    (
        "latte",
        [
            0x4c4f69, 0x6c6f85, 0x9ca0b0, 0xbcc0cc, 0x8839ef, 0x209fb5, 0x40a02b, 0xdf8e1d,
            0xd20f39, 0xeff1f5,
        ],
    ),
];

fn rgb(v: u32) -> Rgb {
    let [_, r, g, b] = v.to_be_bytes();
    Rgb(r, g, b)
}

impl Theme {
    /// The names of the built-in themes, in the order of the theme menu.
    pub fn builtin_names() -> impl Iterator<Item = &'static str> {
        BUILTIN.iter().map(|(n, _)| *n)
    }

    /// Find a built-in theme.
    pub fn builtin(name: &str) -> Option<Self> {
        let (n, c) = BUILTIN.iter().find(|(n, _)| *n == name)?;
        Some(Self::from_main(
            n,
            [
                rgb(c[0]),
                rgb(c[1]),
                rgb(c[2]),
                rgb(c[3]),
                rgb(c[4]),
                rgb(c[5]),
                rgb(c[6]),
                rgb(c[7]),
                rgb(c[8]),
            ],
            (c[9] != 0).then(|| rgb(c[9])),
        ))
    }

    /// The default theme, `phosphor`.
    pub fn phosphor() -> Self {
        // `phosphor` is in the built-in table.
        #[allow(clippy::expect_used)]
        Self::builtin(DEFAULT_THEME).expect("phosphor is a built-in theme")
    }

    /// Make a theme from the nine main colors in the order of the table.
    /// The other colors get their defaults.
    fn from_main(name: &str, c: [Rgb; 9], bg: Option<Rgb>) -> Self {
        let [fg, muted, dim, border, accent, accent2, ok, warn, crit] = c;
        Self {
            name: name.to_string(),
            fg,
            muted,
            dim,
            border,
            accent,
            accent2,
            ok,
            warn,
            crit,
            bg,
            cursor: border,
            marked: warn,
            dir: accent,
            exec: ok,
            symlink: accent2,
            panel_inactive: dim,
            icon_colors: [Rgb(0, 0, 0); IconGroup::ALL.len()],
            column_colors: [Rgb(0, 0, 0); ColumnColor::ALL.len()],
        }
        .with_derived_colors()
    }

    fn with_derived_colors(mut self) -> Self {
        self.default_icon_colors();
        self.default_column_colors();
        self
    }

    /// The color of a column of the lsd style.
    pub fn column_color(&self, color: ColumnColor) -> Rgb {
        self.column_colors[color as usize]
    }

    /// The default colors of the lsd columns. They come from the
    /// colors of the theme.
    fn default_column_colors(&mut self) {
        let mix = |a: Rgb, b: Rgb| Rgb(avg(a.0, b.0), avg(a.1, b.1), avg(a.2, b.2));
        for c in ColumnColor::ALL {
            self.column_colors[c as usize] = match c {
                ColumnColor::PermRead | ColumnColor::DateHour | ColumnColor::GitNew => self.ok,
                ColumnColor::PermWrite | ColumnColor::SizeLarge | ColumnColor::GitModified => {
                    self.warn
                }
                ColumnColor::PermExec
                | ColumnColor::LinkBroken
                | ColumnColor::GitDeleted
                | ColumnColor::GitConflict => self.crit,
                ColumnColor::PermNone
                | ColumnColor::SizeNone
                | ColumnColor::GitClean
                | ColumnColor::GitIgnored => self.dim,
                ColumnColor::User | ColumnColor::SizeSmall => mix(self.fg, self.warn),
                ColumnColor::Group => mix(self.fg, self.muted),
                ColumnColor::SizeMedium => mix(self.warn, self.crit),
                ColumnColor::DateDay => mix(self.ok, self.muted),
                ColumnColor::DateOld => self.muted,
                ColumnColor::GitRenamed => self.accent2,
            };
        }
    }

    /// The color of an icon group.
    pub fn icon_color(&self, group: IconGroup) -> Rgb {
        self.icon_colors[group as usize]
    }

    /// The default colors of the icon groups. They come from the
    /// colors of the theme.
    fn default_icon_colors(&mut self) {
        let mix = |a: Rgb, b: Rgb| Rgb(avg(a.0, b.0), avg(a.1, b.1), avg(a.2, b.2));
        for g in IconGroup::ALL {
            self.icon_colors[g as usize] = match g {
                IconGroup::Code => self.accent,
                IconGroup::Shell => self.ok,
                IconGroup::Config => self.muted,
                IconGroup::Doc => self.accent2,
                IconGroup::Web => mix(self.accent, self.crit),
                IconGroup::Data => mix(self.ok, self.accent2),
                IconGroup::Image => mix(self.accent, self.accent2),
                IconGroup::Audio => mix(self.accent2, self.crit),
                IconGroup::Video => self.warn,
                IconGroup::Archive => mix(self.warn, self.ok),
                IconGroup::Git => self.crit,
            };
        }
    }

    /// Parse the TOML text of a theme file.
    pub fn parse(name: &str, text: &str) -> Result<Self, ThemeError> {
        let f: ThemeFile =
            toml::from_str(text).map_err(|e| ThemeError::Toml(toml_message(text, &e)))?;
        let base = match &f.base {
            Some(b) => Some(Self::builtin(b).ok_or_else(|| ThemeError::UnknownBase(b.clone()))?),
            None => None,
        };
        let main = |key: &'static str,
                    value: &Option<String>,
                    pick: fn(&Self) -> Rgb|
         -> Result<Rgb, ThemeError> {
            match (value, &base) {
                (Some(v), _) => v.parse(),
                (None, Some(b)) => Ok(pick(b)),
                (None, None) => Err(ThemeError::Missing(key)),
            }
        };
        let bg = match (&f.bg, &base) {
            (Some(v), _) if v.is_empty() => None,
            (Some(v), _) => Some(v.parse()?),
            (None, Some(b)) => b.bg,
            (None, None) => None,
        };
        let mut t = Self::from_main(
            name,
            [
                main("fg", &f.fg, |t| t.fg)?,
                main("muted", &f.muted, |t| t.muted)?,
                main("dim", &f.dim, |t| t.dim)?,
                main("border", &f.border, |t| t.border)?,
                main("accent", &f.accent, |t| t.accent)?,
                main("accent2", &f.accent2, |t| t.accent2)?,
                main("ok", &f.ok, |t| t.ok)?,
                main("warn", &f.warn, |t| t.warn)?,
                main("crit", &f.crit, |t| t.crit)?,
            ],
            bg,
        );
        let extra = |value: &Option<String>, default: Rgb| -> Result<Rgb, ThemeError> {
            value.as_deref().map_or(Ok(default), str::parse)
        };
        t.cursor = extra(&f.cursor, t.cursor)?;
        t.marked = extra(&f.marked, t.marked)?;
        t.dir = extra(&f.dir, t.dir)?;
        t.exec = extra(&f.exec, t.exec)?;
        t.symlink = extra(&f.symlink, t.symlink)?;
        t.panel_inactive = extra(&f.panel_inactive, t.panel_inactive)?;
        t.default_icon_colors();
        for (key, value) in f.icon_colors.iter().flatten() {
            let group =
                IconGroup::from_key(key).ok_or_else(|| ThemeError::IconGroup(key.clone()))?;
            t.icon_colors[group as usize] = value.parse()?;
        }
        t.default_column_colors();
        for (key, value) in f.column_colors.iter().flatten() {
            let color =
                ColumnColor::from_key(key).ok_or_else(|| ThemeError::ColumnColor(key.clone()))?;
            t.column_colors[color as usize] = value.parse()?;
        }
        Ok(t)
    }
}

fn avg(a: u8, b: u8) -> u8 {
    u8::try_from((u16::from(a) + u16::from(b)) / 2).unwrap_or(u8::MAX)
}

/// The keys of a theme file.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    base: Option<String>,
    fg: Option<String>,
    muted: Option<String>,
    dim: Option<String>,
    border: Option<String>,
    accent: Option<String>,
    accent2: Option<String>,
    ok: Option<String>,
    warn: Option<String>,
    crit: Option<String>,
    bg: Option<String>,
    cursor: Option<String>,
    marked: Option<String>,
    dir: Option<String>,
    exec: Option<String>,
    symlink: Option<String>,
    panel_inactive: Option<String>,
    icon_colors: Option<BTreeMap<String, String>>,
    column_colors: Option<BTreeMap<String, String>>,
}

/// The themes of a directory and the errors that the read found.
#[derive(Debug, Default)]
pub struct UserThemes {
    /// The themes, sorted by name.
    pub themes: Vec<Theme>,
    /// One message for each file that has an error.
    pub errors: Vec<String>,
}

/// Read each file `<name>.toml` in `dir` as a theme.
///
/// A missing directory gives no themes and no errors. This function
/// blocks. Do not call it in the UI thread after the start.
pub fn load_user_themes(dir: &Path) -> UserThemes {
    let mut out = UserThemes::default();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return out,
        Err(e) => {
            out.errors.push(format!("{}: {e}", dir.display()));
            return out;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let result = fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| Theme::parse(name, &text).map_err(|e| e.to_string()));
        match result {
            Ok(t) => out.themes.push(t),
            Err(e) => out.errors.push(format!("{}: {e}", path.display())),
        }
    }
    out.themes.sort_by(|a, b| a.name.cmp(&b.name));
    out.errors.sort();
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn colors_parse() {
        assert_eq!("#1e5a37".parse::<Rgb>().unwrap(), Rgb(0x1e, 0x5a, 0x37));
        assert_eq!("#ABCDEF".parse::<Rgb>().unwrap().to_string(), "#abcdef");
        for bad in ["1e5a37", "#1e5a3", "#1e5a3g", "#1e5a377", ""] {
            assert!(bad.parse::<Rgb>().is_err(), "{bad}");
        }
    }

    #[test]
    fn builtin_themes() {
        let names: Vec<_> = Theme::builtin_names().collect();
        assert_eq!(names.len(), 8);
        for n in names {
            assert_eq!(Theme::builtin(n).unwrap().name, n);
        }
        let p = Theme::phosphor();
        assert_eq!(p.fg, Rgb(0xc4, 0xf5, 0xd2));
        assert_eq!(p.bg, None);
        assert_eq!(p.cursor, p.border);
        assert_eq!(p.marked, p.warn);
        assert_eq!(p.panel_inactive, p.dim);
        let m = Theme::builtin("mocha").unwrap();
        assert_eq!(m.bg, Some(Rgb(0x1e, 0x1e, 0x2e)));
        assert_eq!(m.symlink, m.accent2);
        assert!(Theme::builtin("nope").is_none());
    }

    #[test]
    fn parse_with_base() {
        let t = Theme::parse("mine", "base = \"mocha\"\naccent = \"#010203\"\n").unwrap();
        let m = Theme::builtin("mocha").unwrap();
        assert_eq!(t.name, "mine");
        assert_eq!(t.accent, Rgb(1, 2, 3));
        assert_eq!(t.dir, Rgb(1, 2, 3));
        assert_eq!(t.fg, m.fg);
        assert_eq!(t.bg, m.bg);
        let t = Theme::parse("x", "base = \"mocha\"\nbg = \"\"\n").unwrap();
        assert_eq!(t.bg, None);
    }

    #[test]
    fn parse_full_and_extra_colors() {
        let text = "fg = \"#000001\"\nmuted = \"#000002\"\ndim = \"#000003\"\n\
                    border = \"#000004\"\naccent = \"#000005\"\naccent2 = \"#000006\"\n\
                    ok = \"#000007\"\nwarn = \"#000008\"\ncrit = \"#000009\"\n\
                    cursor = \"#0000aa\"\n";
        let t = Theme::parse("full", text).unwrap();
        assert_eq!(t.crit, Rgb(0, 0, 9));
        assert_eq!(t.cursor, Rgb(0, 0, 0xaa));
        assert_eq!(t.marked, t.warn);
        assert_eq!(t.bg, None);
    }

    #[test]
    fn parse_errors() {
        assert_eq!(
            Theme::parse("x", "fg = \"#000000\"").unwrap_err(),
            ThemeError::Missing("muted")
        );
        assert_eq!(
            Theme::parse("x", "base = \"nope\"").unwrap_err(),
            ThemeError::UnknownBase("nope".into())
        );
        assert_eq!(
            Theme::parse("x", "base = \"amber\"\nfg = \"red\"").unwrap_err(),
            ThemeError::Color("red".into())
        );
        assert!(matches!(
            Theme::parse("x", "base = \"amber\"\ncolour = \"#000000\""),
            Err(ThemeError::Toml(_))
        ));
    }

    #[test]
    fn every_theme_colors_every_icon_group() {
        for n in Theme::builtin_names() {
            let t = Theme::builtin(n).unwrap();
            assert_eq!(t.icon_color(IconGroup::Code), t.accent);
            assert_eq!(t.icon_color(IconGroup::Git), t.crit);
            let colors: Vec<_> = IconGroup::ALL.iter().map(|g| t.icon_color(*g)).collect();
            let mut unique = colors.clone();
            unique.sort_by_key(|c| (c.0, c.1, c.2));
            unique.dedup();
            assert!(unique.len() >= 8, "{n}: {}", unique.len());
        }
    }

    #[test]
    fn icon_colors_follow_the_palette_and_can_be_set() {
        let t = Theme::parse("x", "base = \"mocha\"\naccent = \"#010203\"").unwrap();
        assert_eq!(t.icon_color(IconGroup::Code), Rgb(1, 2, 3));
        let text = "base = \"mocha\"\n[icon_colors]\naudio = \"#0a0b0c\"\n";
        let t = Theme::parse("x", text).unwrap();
        let m = Theme::builtin("mocha").unwrap();
        assert_eq!(t.icon_color(IconGroup::Audio), Rgb(10, 11, 12));
        assert_eq!(
            t.icon_color(IconGroup::Video),
            m.icon_color(IconGroup::Video)
        );
        assert_eq!(
            Theme::parse("x", "base = \"mocha\"\n[icon_colors]\nfoo = \"#000000\"").unwrap_err(),
            ThemeError::IconGroup("foo".into())
        );
        assert_eq!(
            Theme::parse("x", "base = \"mocha\"\n[icon_colors]\ncode = \"red\"").unwrap_err(),
            ThemeError::Color("red".into())
        );
    }

    #[test]
    fn column_colors_follow_the_palette_and_can_be_set() {
        let t = Theme::parse("x", "base = \"mocha\"\nok = \"#102030\"").unwrap();
        assert_eq!(t.column_color(ColumnColor::PermRead), Rgb(16, 32, 48));
        assert_eq!(t.column_color(ColumnColor::GitNew), Rgb(16, 32, 48));
        assert_eq!(t.column_color(ColumnColor::PermNone), t.dim);
        assert_eq!(t.column_color(ColumnColor::GitRenamed), t.accent2);
        let p = Theme::phosphor();
        let mix = |a: Rgb, b: Rgb| Rgb(avg(a.0, b.0), avg(a.1, b.1), avg(a.2, b.2));
        assert_eq!(p.column_color(ColumnColor::User), mix(p.fg, p.warn));
        assert_eq!(p.column_color(ColumnColor::SizeMedium), mix(p.warn, p.crit));
        assert_eq!(p.column_color(ColumnColor::DateDay), mix(p.ok, p.muted));
        assert_eq!(p.column_color(ColumnColor::DateOld), p.muted);
        let text = "base = \"mocha\"\n[column_colors]\ngit_new = \"#0a0b0c\"\n";
        let t = Theme::parse("x", text).unwrap();
        let m = Theme::builtin("mocha").unwrap();
        assert_eq!(t.column_color(ColumnColor::GitNew), Rgb(10, 11, 12));
        assert_eq!(
            t.column_color(ColumnColor::GitClean),
            m.column_color(ColumnColor::GitClean)
        );
        assert_eq!(
            Theme::parse("x", "base = \"mocha\"\n[column_colors]\nfoo = \"#000000\"").unwrap_err(),
            ThemeError::ColumnColor("foo".into())
        );
        assert_eq!(
            Theme::parse("x", "base = \"mocha\"\n[column_colors]\nuser = \"red\"").unwrap_err(),
            ThemeError::Color("red".into())
        );
        for c in ColumnColor::ALL {
            assert_eq!(ColumnColor::from_key(c.key()), Some(c));
        }
    }

    #[test]
    fn user_theme_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_user_themes(&dir.path().join("none")).themes.is_empty());
        fs::write(dir.path().join("b.toml"), "base = \"latte\"").unwrap();
        fs::write(dir.path().join("a.toml"), "base = \"tokyo\"").unwrap();
        fs::write(dir.path().join("bad.toml"), "fg = 1").unwrap();
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let u = load_user_themes(dir.path());
        let names: Vec<_> = u.themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(u.errors.len(), 1);
        assert!(u.errors[0].contains("bad.toml"));
    }
}
