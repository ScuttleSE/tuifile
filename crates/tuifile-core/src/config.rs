//! The config file: `$XDG_CONFIG_HOME/tuifile/config.toml`.
//!
//! Each key has a default. A missing file gives the defaults. A file
//! with an error gives the defaults and an error message.

use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;

use crate::remote::url::{RemoteUrl, UrlError};
use crate::theme::{Theme, UserThemes, load_user_themes};

/// The settings of the config file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The name of the theme at the start. `None` uses the theme of
    /// the state file.
    pub theme: Option<String>,
    /// The editor command line, for example `hx` or `code -w`. It has
    /// priority over `VISUAL` and `EDITOR`.
    pub editor: Option<String>,
    /// More editors with their own window. They do not get a terminal.
    pub gui_editors: Vec<String>,
    /// Terminal emulators to try before the built-in list.
    pub terminals: Vec<String>,
    /// Changes to the keymap: a key name and an action name.
    pub keys: BTreeMap<String, String>,
    /// The file associations: a pattern and a command line, in the
    /// order of the file. The first pattern that matches wins.
    #[serde(deserialize_with = "ordered_pairs")]
    pub open: Vec<(String, String)>,
    /// The previewers of the viewer, in the order of the file. The
    /// first previewer that matches wins.
    pub preview: Vec<Preview>,
    /// The saved remote connections, in the order of the file.
    #[serde(rename = "connection")]
    pub connections: Vec<Connection>,
    /// Show an icon in front of each name. The icons need a Nerd Font.
    /// `None` shows the icons only in window mode.
    pub icons: Option<bool>,
    /// More icons: an extension and an icon kind, for example
    /// `"m4b" = "audio"`, or an extension with a built-in icon.
    pub file_icons: BTreeMap<String, String>,
    /// The panel style and the file colors.
    pub panel: PanelConfig,
    /// The file groups with a color, in the order of the file. The
    /// first group that matches a name wins.
    #[serde(rename = "file_group")]
    pub file_groups: Vec<FileGroup>,
    /// The size of the font in points, in window mode and in the viewer.
    /// `None` uses [`DEFAULT_FONT_SIZE`].
    pub font_size: Option<u16>,
    /// The action `trash` (F8) moves the entries to the trash. `false`
    /// makes F8 delete the entries permanently. `None` uses the trash.
    pub trash: Option<bool>,
    /// A start of tuifile sends its paths to the tuifile that runs.
    /// `None` is `false`.
    pub single_instance: Option<bool>,
    /// The base of the size units: 1000 or 1024. `None` uses 1024.
    pub size_base: Option<u16>,
    /// The limit of jobs that run at the same time on one disk or one
    /// server. `None` uses [`DEFAULT_JOBS_PER_DEVICE`].
    pub jobs_per_device: Option<u16>,
}

/// The style of the panels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelStyle {
    /// The columns Name, Ext, Size and Date.
    #[default]
    Classic,
    /// The columns of `lsd -l`.
    Lsd,
}

/// A column of the lsd style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Column {
    /// The type and the permissions.
    Permissions,
    /// The owner.
    User,
    /// The group.
    Group,
    /// The size.
    Size,
    /// The time of the last change.
    Date,
    /// The Git status.
    Git,
    /// The icon, the name and the link target.
    Name,
}

impl Column {
    /// All columns, in the default order.
    pub const ALL: [Self; 7] = [
        Self::Permissions,
        Self::User,
        Self::Group,
        Self::Size,
        Self::Date,
        Self::Git,
        Self::Name,
    ];
}

/// The format of the permissions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionsFormat {
    /// For example `rwxr-xr-x`.
    #[default]
    Text,
    /// For example `0755`.
    Octal,
}

/// The format of the size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeFormat {
    /// For example `4.2K`.
    #[default]
    Short,
    /// For example `4,301`.
    Bytes,
}

/// The format of the date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DateFormat {
    /// For example `2026-11-27 14:05`.
    #[default]
    Absolute,
    /// For example `2 hours ago`.
    Relative,
}

/// The section `[panel]` of the config.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PanelConfig {
    /// The panel style.
    pub style: PanelStyle,
    /// The extra columns of the lsd style, in order. An empty list
    /// keeps the classic columns. A list that is not empty has `Name`
    /// one time.
    pub columns: Vec<Column>,
    /// The format of the permissions.
    pub permissions: PermissionsFormat,
    /// The format of the size.
    pub size: SizeFormat,
    /// The format of the date.
    pub date: DateFormat,
    /// Use the file groups and the icon groups for the colors of the
    /// names. `None` is on for the lsd style and off for the classic
    /// style.
    pub file_colors: Option<bool>,
}

impl PanelConfig {
    /// True when the panels show the columns of the key `columns`.
    /// Else the panels show the classic columns.
    pub fn has_columns(&self) -> bool {
        self.style == PanelStyle::Lsd && !self.columns.is_empty()
    }
}

/// A file group of the config. It is one entry `[[file_group]]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileGroup {
    /// The name of the group. The name of an icon group uses the color
    /// of that icon group.
    pub name: String,
    /// The patterns of the file names, in the syntax of `[open]`.
    pub pattern: String,
    /// The color as `#rrggbb`.
    pub color: Option<String>,
}

/// The default limit of jobs that run at the same time on one device.
pub const DEFAULT_JOBS_PER_DEVICE: u16 = 2;
/// The permitted limits of jobs that run at the same time on one device.
pub const JOBS_PER_DEVICE: std::ops::RangeInclusive<u16> = 1..=16;

/// The default size of the font in points.
pub const DEFAULT_FONT_SIZE: f32 = 15.0;
/// The permitted sizes of the font in points.
pub const FONT_SIZES: std::ops::RangeInclusive<u16> = 4..=100;

/// A saved remote connection. It is one entry `[[connection]]` of the
/// config. The config does not keep passwords.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    /// The name that the user sees.
    pub name: String,
    /// The URL, for example `sftp://deploy@example.org:2222/srv`.
    pub url: String,
    /// The path of the private key file. `None` uses the default keys.
    pub identity: Option<String>,
}

impl Connection {
    /// Read the URL of the connection. The URL of an old entry can have
    /// a raw path. `RemoteUrl::parse_saved` tells more.
    pub fn remote_url(&self) -> Result<RemoteUrl, UrlError> {
        RemoteUrl::parse_saved(&self.url)
    }
}

/// The kind of output of a previewer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewOutput {
    /// The command writes text. The viewer shows it as text.
    #[default]
    Text,
    /// The command writes the bytes of an image file.
    Image,
}

/// A previewer: a command that makes the text or the image for the
/// viewer. It is one entry `[[preview]]` of the config.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    /// The patterns of the file names. The syntax is the syntax of
    /// the section `[open]`.
    pub pattern: String,
    /// The command line. The placeholder `%f` is the path of the file.
    /// Without `%f`, the path is the last argument. `%%` is a percent
    /// sign. Quotes group words. A shell does not run the command.
    pub command: String,
    /// The kind of output. The default is `text`.
    #[serde(default)]
    pub output: PreviewOutput,
    /// The time limit in seconds. The default is 10.
    #[serde(default)]
    pub timeout: Option<u64>,
}

/// The default time limit of a previewer in seconds.
pub const DEFAULT_PREVIEW_TIMEOUT: u64 = 10;
/// The maximum time limit of a previewer in seconds.
pub const MAX_PREVIEW_TIMEOUT: u64 = 3600;

/// Make a set of patterns. A `;` separates the patterns. The case of
/// the letters is not important.
pub fn pattern_set(pattern: &str) -> Result<globset::GlobSet, String> {
    let mut builder = globset::GlobSetBuilder::new();
    for part in pattern.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let glob = globset::GlobBuilder::new(part)
            .case_insensitive(true)
            .literal_separator(true)
            .build()
            .map_err(|e| e.to_string())?;
        builder.add(glob);
    }
    builder.build().map_err(|e| e.to_string())
}

/// Split a command line in words without a shell. Space and tab
/// separate the words. Single quotes keep all characters. Double quotes
/// keep all characters except `\` before `"` or `\`. Outside quotes,
/// a `\` keeps the next character.
pub fn split_command(text: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err("a single quote is not closed".into()),
                    }
                }
            }
            '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\')) => word.push(c),
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => return Err("a double quote is not closed".into()),
                        },
                        Some(c) => word.push(c),
                        None => return Err("a double quote is not closed".into()),
                    }
                }
            }
            '\\' => {
                started = true;
                match chars.next() {
                    Some(c) => word.push(c),
                    None => return Err("the command ends with a backslash".into()),
                }
            }
            c => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

impl Preview {
    /// Check the previewer. The error text tells the problem.
    fn validate(&self) -> Result<(), String> {
        pattern_set(&self.pattern)?;
        if split_command(&self.command)?.is_empty() {
            return Err("the command is empty".into());
        }
        match self.timeout {
            Some(0) => Err("the timeout must be more than 0".into()),
            Some(t) if t > MAX_PREVIEW_TIMEOUT => Err(format!(
                "the timeout must not be more than {MAX_PREVIEW_TIMEOUT}"
            )),
            _ => Ok(()),
        }
    }

    /// True when a file name matches the patterns.
    pub fn matches(&self, name: &OsStr) -> bool {
        pattern_set(&self.pattern).is_ok_and(|set| set.is_match(name))
    }

    /// The time limit.
    pub fn timeout_limit(&self) -> Duration {
        Duration::from_secs(self.timeout.unwrap_or(DEFAULT_PREVIEW_TIMEOUT))
    }

    /// The command line for a file. The first item is the program. The
    /// path stays one argument, also when it has spaces or quotes.
    pub fn argv(&self, path: &Path) -> Result<Vec<OsString>, String> {
        let words = split_command(&self.command)?;
        let dashed;
        let path =
            if path.is_relative() && path.as_os_str().as_encoded_bytes().first() == Some(&b'-') {
                dashed = Path::new(".").join(path);
                dashed.as_path()
            } else {
                path
            };
        let mut used = false;
        let mut argv: Vec<OsString> = words
            .iter()
            .map(|w| expand_word(w, path.as_os_str(), &mut used))
            .collect();
        if argv.is_empty() {
            return Err("the command is empty".into());
        }
        if !used {
            argv.push(path.as_os_str().to_os_string());
        }
        Ok(argv)
    }
}

/// Replace `%f` with the path and `%%` with `%` in one word.
fn expand_word(word: &str, path: &OsStr, used: &mut bool) -> OsString {
    let mut out = OsString::new();
    let mut rest = word;
    while let Some(i) = rest.find('%') {
        out.push(&rest[..i]);
        let tail = &rest[i + 1..];
        if let Some(t) = tail.strip_prefix('f') {
            out.push(path);
            *used = true;
            rest = t;
        } else if let Some(t) = tail.strip_prefix('%') {
            out.push("%");
            rest = t;
        } else {
            out.push("%");
            rest = tail;
        }
    }
    out.push(rest);
    out
}

/// Read a table of strings. Keep the order of the file.
fn ordered_pairs<'de, D>(d: D) -> Result<Vec<(String, String)>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Pairs;
    impl<'de> serde::de::Visitor<'de> for Pairs {
        type Value = Vec<(String, String)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a table of patterns and command lines")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(pair) = map.next_entry()? {
                out.push(pair);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Pairs)
}

/// The directory of the config file and of the themes.
///
/// It is `$XDG_CONFIG_HOME/tuifile`, or `~/.config/tuifile`.
pub fn config_dir() -> Option<PathBuf> {
    let base = match env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => PathBuf::from(env::var_os("HOME").filter(|v| !v.is_empty())?).join(".config"),
    };
    Some(base.join("tuifile"))
}

impl Config {
    /// Parse the TOML text of a config file.
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self =
            toml::from_str(text).map_err(|e| crate::theme::toml_message(text, &e))?;
        for p in &config.preview {
            p.validate()
                .map_err(|e| format!("[[preview]] \"{}\": {e}", p.pattern))?;
        }
        for c in &config.connections {
            c.remote_url()
                .map_err(|e| format!("[[connection]] \"{}\": {e}", c.name))?;
        }
        config.validate_panel()?;
        if let Some(size) = config.font_size
            && !FONT_SIZES.contains(&size)
        {
            return Err(format!(
                "font_size = {size}: use a value from {} to {}",
                FONT_SIZES.start(),
                FONT_SIZES.end()
            ));
        }
        if let Some(base) = config.size_base {
            crate::size::check_base(base)?;
        }
        if let Some(n) = config.jobs_per_device
            && !JOBS_PER_DEVICE.contains(&n)
        {
            return Err(format!(
                "jobs_per_device = {n}: use a value from {} to {}",
                JOBS_PER_DEVICE.start(),
                JOBS_PER_DEVICE.end()
            ));
        }
        Ok(config)
    }

    fn validate_panel(&self) -> Result<(), String> {
        if self.panel.columns.is_empty() {
            return self.validate_groups();
        }
        let names = self
            .panel
            .columns
            .iter()
            .filter(|c| **c == Column::Name)
            .count();
        if names != 1 {
            return Err(format!(
                "[panel] columns: the list must contain \"name\" one time, not {names} times"
            ));
        }
        self.validate_groups()
    }

    fn validate_groups(&self) -> Result<(), String> {
        for g in &self.file_groups {
            let bad = |e: String| format!("[[file_group]] \"{}\": {e}", g.name);
            if g.name.trim().is_empty() {
                return Err(bad("the name is empty".into()));
            }
            if g.pattern.trim().is_empty() {
                return Err(bad("the pattern is empty".into()));
            }
            pattern_set(&g.pattern).map_err(|e| bad(format!("bad pattern: {e}")))?;
            if let Some(c) = &g.color {
                c.parse::<crate::theme::Rgb>()
                    .map_err(|e| bad(e.to_string()))?;
            }
        }
        Ok(())
    }

    /// Return true when the names get the colors of the file groups
    /// and of the icon groups. The default depends on the panel style.
    pub fn file_colors(&self) -> bool {
        self.panel
            .file_colors
            .unwrap_or(self.panel.style == PanelStyle::Lsd)
    }

    /// The panel style.
    pub fn panel_style(&self) -> PanelStyle {
        self.panel.style
    }

    /// The limit of jobs that run at the same time on one device.
    pub fn jobs_per_device(&self) -> usize {
        usize::from(self.jobs_per_device.unwrap_or(DEFAULT_JOBS_PER_DEVICE))
    }

    /// The size of the font in points.
    pub fn font_size(&self) -> f32 {
        self.font_size.map_or(DEFAULT_FONT_SIZE, f32::from)
    }

    /// The first previewer that matches a file name.
    pub fn previewer_for(&self, name: &OsStr) -> Option<&Preview> {
        self.preview.iter().find(|p| p.matches(name))
    }

    /// Read a config file. A missing file gives the defaults without
    /// an error. This function blocks.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match Self::read(path) {
            Ok(c) => (c.unwrap_or_default(), None),
            Err(e) => (Self::default(), Some(e)),
        }
    }

    /// Read a config file. A missing file gives `None`. An error does
    /// not give the defaults. This function blocks.
    pub fn read(path: &Path) -> Result<Option<Self>, String> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text)
                .map(Some)
                .map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}

/// The config, the user themes and the errors of both. The program
/// reads them before the first frame.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The config.
    pub config: Config,
    /// The built-in themes, then the user themes. A user theme with
    /// the name of a built-in theme replaces it.
    pub themes: Vec<Theme>,
    /// The errors in the config file and in the theme files.
    pub errors: Vec<String>,
}

impl Default for Settings {
    /// The default config and the built-in themes.
    fn default() -> Self {
        Self::from_parts(Config::default(), UserThemes::default(), Vec::new())
    }
}

impl Settings {
    /// Read the config and the themes in `dir`. This function blocks.
    pub fn load(dir: Option<&Path>) -> Self {
        let Some(dir) = dir else {
            return Self::default();
        };
        let (config, error) = Config::load(&dir.join("config.toml"));
        let user = load_user_themes(&dir.join("themes"));
        Self::from_parts(config, user, error.into_iter().collect())
    }

    fn from_parts(config: Config, user: UserThemes, mut errors: Vec<String>) -> Self {
        let mut themes: Vec<Theme> = Theme::builtin_names().filter_map(Theme::builtin).collect();
        for t in user.themes {
            match themes.iter_mut().find(|b| b.name == t.name) {
                Some(b) => *b = t,
                None => themes.push(t),
            }
        }
        errors.extend(user.errors);
        Self {
            config,
            themes,
            errors,
        }
    }

    /// Find a theme by name.
    pub fn theme(&self, name: &str) -> Option<&Theme> {
        self.themes.iter().find(|t| t.name == name)
    }

    /// Select the theme at the start: the config first, then `saved`,
    /// then the default. An unknown name in the config adds an error.
    pub fn start_theme(&mut self, saved: Option<&str>) -> Theme {
        if let Some(name) = self.config.theme.clone() {
            if let Some(t) = self.theme(&name) {
                return t.clone();
            }
            self.errors
                .push(format!("config.toml: the theme \"{name}\" does not exist"));
        }
        saved
            .and_then(|n| self.theme(n))
            .cloned()
            .unwrap_or_else(Theme::phosphor)
    }
}

/// Write the section `[open]` of a config file. Keep the other text
/// and the comments of the file. This function blocks.
///
/// The function writes a temporary file in the same directory, calls
/// `fsync` and then renames it. A crash does not leave a partial file.
/// When the file has a TOML error, the function does not change it.
pub fn write_open(path: &Path, pairs: &[(String, String)]) -> Result<(), String> {
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let (text, permissions) = match fs::read_to_string(path) {
        Ok(t) => (t, fs::metadata(path).ok().map(|m| m.permissions())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (String::new(), None),
        Err(e) => return Err(error(&e)),
    };
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| error(&e))?;
    let mut table = toml_edit::Table::new();
    for (pattern, command) in pairs {
        table.insert(pattern, toml_edit::value(command.as_str()));
    }
    if pairs.is_empty() {
        doc.remove("open");
    } else {
        doc.insert("open", toml_edit::Item::Table(table));
    }
    let new_text = doc.to_string();
    Config::parse(&new_text).map_err(|e| error(&e))?;
    let dir = path
        .parent()
        .ok_or_else(|| error(&"the path has no directory"))?;
    fs::create_dir_all(dir).map_err(|e| error(&e))?;
    let write = || -> io::Result<()> {
        let mut tmp = tempfile::Builder::new()
            .prefix(".config.toml.")
            .tempfile_in(dir)?;
        io::Write::write_all(&mut tmp, new_text.as_bytes())?;
        if let Some(p) = permissions {
            tmp.as_file().set_permissions(p)?;
        }
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| e.error)?;
        fs::File::open(dir)?.sync_all()
    };
    write().map_err(|e| error(&e))
}

/// Write the array `[[connection]]` of a config file. Keep the other
/// text and the comments of the file. This function blocks.
///
/// The function writes a temporary file in the same directory, calls
/// `fsync` and then renames it. A crash does not leave a partial file.
/// When the file has a TOML error, the function does not change it.
pub fn write_connections(path: &Path, connections: &[Connection]) -> Result<(), String> {
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let (text, permissions) = match fs::read_to_string(path) {
        Ok(t) => (t, fs::metadata(path).ok().map(|m| m.permissions())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (String::new(), None),
        Err(e) => return Err(error(&e)),
    };
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| error(&e))?;
    if connections.is_empty() {
        doc.remove("connection");
    } else {
        let mut array = toml_edit::ArrayOfTables::new();
        for c in connections {
            let mut t = toml_edit::Table::new();
            t.insert("name", toml_edit::value(c.name.as_str()));
            t.insert("url", toml_edit::value(c.url.as_str()));
            if let Some(i) = &c.identity {
                t.insert("identity", toml_edit::value(i.as_str()));
            }
            array.push(t);
        }
        doc.insert("connection", toml_edit::Item::ArrayOfTables(array));
    }
    let new_text = doc.to_string();
    Config::parse(&new_text).map_err(|e| error(&e))?;
    let dir = path
        .parent()
        .ok_or_else(|| error(&"the path has no directory"))?;
    fs::create_dir_all(dir).map_err(|e| error(&e))?;
    let write = || -> io::Result<()> {
        let mut tmp = tempfile::Builder::new()
            .prefix(".config.toml.")
            .tempfile_in(dir)?;
        io::Write::write_all(&mut tmp, new_text.as_bytes())?;
        if let Some(p) = permissions {
            tmp.as_file().set_permissions(p)?;
        }
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| e.error)?;
        fs::File::open(dir)?.sync_all()
    };
    write().map_err(|e| error(&e))
}

/// The text of a new config file. All lines are comments.
pub const CONFIG_TEMPLATE: &str = r##"# The config file of tuifile. Remove the "#" in front of a line to use it.
# The program reads this file again when you save it.

# The theme at the start, for example "phosphor", "amber" or "mocha".
# theme = "mocha"

# The editor command line. It has priority over VISUAL and EDITOR.
# editor = "hx"

# The size of the font in points, in the window and in the viewer.
# font_size = 15

# Show an icon in front of each name. The icons need a Nerd Font.
# icons = true

# F8 moves the entries to the trash. "false" makes F8 delete them permanently.
# trash = false

# A start of tuifile sends its paths to the tuifile that runs.
# single_instance = true

# The base of the size units: 1000 or 1024. The units are K, M and G for both.
# size_base = 1024

# The limit of jobs that run at the same time on one disk or one server.
# jobs_per_device = 2

# Changes to the keymap: a key name and an action name.
# [keys]
# "ctrl+h" = "toggle_hidden"

# File associations: a pattern and a command line.
# [open]
# "*.pdf" = "zathura"

# More icons: an extension and an icon kind, or an extension with an icon.
# [file_icons]
# "m4b" = "audio"
# "nfo" = "txt"

# The panel style: "classic" or "lsd". The other keys apply to "lsd".
# [panel]
# style = "lsd"          # the lsd colors in the classic columns
# Optional: the columns of "lsd -l". Without this key, the columns do not change.
# columns = ["permissions", "user", "group", "size", "date", "git", "name"]
# permissions = "text"   # or "octal"
# size = "short"         # or "bytes"
# date = "absolute"      # or "relative"
# file_colors = true     # colors from file groups and icon groups

# A file group with a color. The patterns use the syntax of [open].
# [[file_group]]
# name = "notes"
# pattern = "*.md;*.org;*.txt"
# color = "#f5c2e7"
"##;

/// Make the config file with [`CONFIG_TEMPLATE`] when it does not exist.
/// This function blocks.
///
/// The function writes a temporary file in the same directory, calls
/// `fsync` and then renames it. The rename does not replace a file
/// that exists.
pub fn create_config(path: &Path) -> Result<(), String> {
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    if fs::symlink_metadata(path).is_ok() {
        return Ok(());
    }
    let dir = path
        .parent()
        .ok_or_else(|| error(&"the path has no directory"))?;
    fs::create_dir_all(dir).map_err(|e| error(&e))?;
    let write = || -> io::Result<()> {
        let mut tmp = tempfile::Builder::new()
            .prefix(".config.toml.")
            .tempfile_in(dir)?;
        io::Write::write_all(&mut tmp, CONFIG_TEMPLATE.as_bytes())?;
        tmp.as_file().sync_all()?;
        match tmp.persist_noclobber(path) {
            Ok(_) => {}
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
            Err(e) => return Err(e.error),
        }
        fs::File::open(dir)?.sync_all()
    };
    write().map_err(|e| error(&e))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn panel_defaults_and_values() {
        let c = Config::parse("").unwrap();
        assert_eq!(c.panel, PanelConfig::default());
        assert!(c.panel.columns.is_empty());
        assert!(!c.panel.has_columns());
        assert_eq!(c.panel_style(), PanelStyle::Classic);
        assert!(!c.file_colors());
        let c = Config::parse(
            "[panel]\nstyle = \"lsd\"\ncolumns = [\"size\", \"name\"]\npermissions = \"octal\"\nsize = \"bytes\"\ndate = \"relative\"\n",
        )
        .unwrap();
        assert_eq!(c.panel.style, PanelStyle::Lsd);
        assert_eq!(c.panel.columns, vec![Column::Size, Column::Name]);
        assert_eq!(c.panel.permissions, PermissionsFormat::Octal);
        assert_eq!(c.panel.size, SizeFormat::Bytes);
        assert_eq!(c.panel.date, DateFormat::Relative);
        assert!(c.file_colors());
        let c = Config::parse("[panel]\nstyle = \"lsd\"\nfile_colors = false").unwrap();
        assert!(!c.file_colors());
        let c = Config::parse("[panel]\nfile_colors = true").unwrap();
        assert!(c.file_colors());
    }

    #[test]
    fn panel_errors() {
        let bad = |t: &str| Config::parse(t).unwrap_err();
        assert!(bad("[panel]\ncolumns = [\"size\"]").contains("name"));
        assert!(bad("[panel]\ncolumns = [\"name\", \"name\"]").contains("name"));
        assert!(Config::parse("[panel]\ncolumns = []").is_ok());
        assert!(bad("[panel]\ncolumns = [\"name\", \"owner\"]").contains("owner"));
        assert!(bad("[panel]\nstyle = \"fancy\"").contains("fancy"));
        assert!(bad("[panel]\ndate = \"never\"").contains("never"));
        assert!(bad("[panel]\nother = 1").contains("other"));
    }

    #[test]
    fn file_group_parse_and_errors() {
        let c = Config::parse(
            "[[file_group]]\nname = \"notes\"\npattern = \"*.md;*.txt\"\ncolor = \"#f5c2e7\"\n[[file_group]]\nname = \"image\"\npattern = \"*.kra\"\n",
        )
        .unwrap();
        assert_eq!(c.file_groups.len(), 2);
        assert_eq!(c.file_groups[0].color.as_deref(), Some("#f5c2e7"));
        assert_eq!(c.file_groups[1].color, None);
        let bad = |t: &str| Config::parse(t).unwrap_err();
        assert!(bad("[[file_group]]\nname = \"a\"\npattern = \"[\"").contains("pattern"));
        assert!(
            bad("[[file_group]]\nname = \"a\"\npattern = \"*\"\ncolor = \"red\"").contains("red")
        );
        assert!(bad("[[file_group]]\nname = \"a\"").contains("pattern"));
        assert!(bad("[[file_group]]\nname = \"a\"\npattern = \" \"").contains("empty"));
        assert!(bad("[[file_group]]\nname = \"\"\npattern = \"*\"").contains("empty"));
    }

    #[test]
    fn template_is_an_empty_config() {
        assert_eq!(Config::parse(CONFIG_TEMPLATE).unwrap(), Config::default());
    }

    #[test]
    fn create_config_makes_the_file_and_keeps_a_file_that_exists() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/config.toml");
        create_config(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG_TEMPLATE);
        fs::write(&path, "theme = \"amber\"\n").unwrap();
        create_config(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "theme = \"amber\"\n");
        let names: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(names.len(), 1);
    }
    #[test]
    fn parse_all_keys() {
        let c = Config::parse(
            "theme = \"amber\"\neditor = \"hx\"\ngui_editors = [\"lite-xl\"]\n\
             terminals = [\"ghostty\"]\n[keys]\n\"ctrl+h\" = \"none\"\n",
        )
        .unwrap();
        assert_eq!(c.theme.as_deref(), Some("amber"));
        assert_eq!(c.editor.as_deref(), Some("hx"));
        assert_eq!(c.gui_editors, ["lite-xl"]);
        assert_eq!(c.terminals, ["ghostty"]);
        assert_eq!(c.keys["ctrl+h"], "none");
        let c =
            Config::parse("[open]\n\"*.txt\" = \"hx\"\n\"*\" = \"zathura\"\n\"*.md\" = \"a b\"\n")
                .unwrap();
        assert_eq!(
            c.open,
            [
                ("*.txt".to_string(), "hx".to_string()),
                ("*".to_string(), "zathura".to_string()),
                ("*.md".to_string(), "a b".to_string()),
            ]
        );
        assert!(Config::parse("[open]\n\"*\" = 3\n").is_err());
        assert_eq!(Config::parse("").unwrap(), Config::default());
        assert!(Config::parse("colour = 1").is_err());
        let e = Config::parse("theme = \"a\"\neditor = 3\n").unwrap_err();
        assert!(e.starts_with("line 2: "), "{e}");
        assert!(!e.contains('\n'));
    }

    #[test]
    fn parse_size_base() {
        assert_eq!(Config::parse("").unwrap().size_base, None);
        assert_eq!(
            Config::parse("size_base = 1000\n").unwrap().size_base,
            Some(1000)
        );
        assert_eq!(
            Config::parse("size_base = 1024\n").unwrap().size_base,
            Some(1024)
        );
        let e = Config::parse("size_base = 1\n").unwrap_err();
        assert!(e.contains("size_base"), "{e}");
        assert!(Config::parse("size_base = \"1000\"\n").is_err());
    }

    #[test]
    fn parse_jobs_per_device() {
        let c = Config::parse("").unwrap();
        assert_eq!(c.jobs_per_device(), 2);
        let c = Config::parse("jobs_per_device = 1\n").unwrap();
        assert_eq!(c.jobs_per_device(), 1);
        assert!(Config::parse("jobs_per_device = 16\n").is_ok());
        let e = Config::parse("jobs_per_device = 0\n").unwrap_err();
        assert!(e.contains("jobs_per_device"), "{e}");
        assert!(Config::parse("jobs_per_device = 17\n").is_err());
    }

    #[test]
    fn parse_font_size() {
        assert_eq!(Config::parse("").unwrap().font_size(), DEFAULT_FONT_SIZE);
        let c = Config::parse("font_size = 18\n").unwrap();
        assert_eq!(c.font_size, Some(18));
        assert_eq!(c.font_size(), 18.0);
        assert!(Config::parse("font_size = 4\n").is_ok());
        assert!(Config::parse("font_size = 100\n").is_ok());
        let e = Config::parse("font_size = 3\n").unwrap_err();
        assert!(e.contains("font_size"), "{e}");
        assert!(Config::parse("font_size = 101\n").is_err());
        assert!(Config::parse("font_size = 15.5\n").is_err());
        assert!(Config::parse("font_size = -1\n").is_err());
    }

    #[test]
    fn parse_preview() {
        let c = Config::parse(
            "[[preview]]\npattern = \"*.docx\"\ncommand = \"pandoc -t plain %f\"\n\
             [[preview]]\npattern = \"*.xcf;*.psd\"\ncommand = \"convert %f png:-\"\n\
             output = \"image\"\ntimeout = 30\n",
        )
        .unwrap();
        assert_eq!(c.preview.len(), 2);
        assert_eq!(c.preview[0].output, PreviewOutput::Text);
        assert_eq!(c.preview[0].timeout, None);
        assert_eq!(c.preview[0].timeout_limit(), Duration::from_secs(10));
        assert_eq!(c.preview[1].output, PreviewOutput::Image);
        assert_eq!(c.preview[1].timeout_limit(), Duration::from_secs(30));
        assert!(Config::parse("").unwrap().preview.is_empty());
    }

    #[test]
    fn preview_errors() {
        let bad = |t: &str| Config::parse(t).unwrap_err();
        let e = bad("[[preview]]\npattern = \"*\"\ncommand = \"a\"\noutput = \"html\"\n");
        assert!(e.starts_with("line "), "{e}");
        assert!(!e.contains('\n'));
        assert!(bad("[[preview]]\npattern = \"*\"\n").contains("command"));
        assert!(bad("[[preview]]\ncommand = \"a\"\n").contains("pattern"));
        assert!(bad("[[preview]]\npattern = \"*\"\ncommand = \"a\"\nx = 1\n").contains("x"));
        let e = bad("[[preview]]\npattern = \"*\"\ncommand = \"  \"\n");
        assert!(e.contains("[[preview]]") && e.contains("empty"), "{e}");
        assert!(bad("[[preview]]\npattern = \"[\"\ncommand = \"a\"\n").contains("[[preview]]"));
        assert!(bad("[[preview]]\npattern = \"*\"\ncommand = \"a 'b\"\n").contains("quote"));
        assert!(
            bad("[[preview]]\npattern = \"*\"\ncommand = \"a\"\ntimeout = 0\n").contains("timeout")
        );
        assert!(
            bad("[[preview]]\npattern = \"*\"\ncommand = \"a\"\ntimeout = 99999\n")
                .contains("timeout")
        );
    }

    #[test]
    fn preview_first_match_wins() {
        let c = Config::parse(
            "[[preview]]\npattern = \"*.TXT\"\ncommand = \"one\"\n\
             [[preview]]\npattern = \"*\"\ncommand = \"two\"\n\
             [[preview]]\npattern = \"*.txt\"\ncommand = \"three\"\n",
        )
        .unwrap();
        let name = |n: &str| c.previewer_for(OsStr::new(n)).map(|p| p.command.as_str());
        assert_eq!(name("a.txt"), Some("one"));
        assert_eq!(name("a.md"), Some("two"));
        assert!(Config::default().previewer_for(OsStr::new("a")).is_none());
    }

    fn argv(command: &str, path: &str) -> Vec<String> {
        let p = Preview {
            pattern: "*".into(),
            command: command.into(),
            output: PreviewOutput::Text,
            timeout: None,
        };
        p.argv(Path::new(path))
            .unwrap()
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn preview_argv_keeps_nasty_names_as_one_argument() {
        for name in [
            "a;touch pwned",
            "$(touch pwned)",
            "`id`",
            "it's \"x\"",
            "a\nb",
        ] {
            assert_eq!(argv("t %f", name), ["t", name]);
            assert_eq!(argv("t", name), ["t", name]);
        }
        assert_eq!(argv("t %f", "-rf"), ["t", "./-rf"]);
        assert_eq!(argv("t --in=%f", "-rf"), ["t", "--in=./-rf"]);
        assert_eq!(argv("t", "/-rf"), ["t", "/-rf"]);
    }

    #[test]
    fn config_write_has_mode_0600_and_replaces_links() {
        use std::os::unix::fs::{MetadataExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let pairs = vec![("*.md".to_string(), "hx".to_string())];
        write_open(&path, &pairs).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        let target = dir.path().join("target");
        fs::write(&target, "# keep\n").unwrap();
        fs::remove_file(&path).unwrap();
        symlink(&target, &path).unwrap();
        write_open(&path, &pairs).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "# keep\n");
    }

    #[test]
    fn preview_argv() {
        assert_eq!(
            argv("pandoc -t plain %f", "/a b.docx"),
            ["pandoc", "-t", "plain", "/a b.docx"]
        );
        assert_eq!(argv("cat", "/x"), ["cat", "/x"]);
        assert_eq!(
            argv("tool --in=%f -o -", "/x y"),
            ["tool", "--in=/x y", "-o", "-"]
        );
        assert_eq!(argv("t %f %f", "/x"), ["t", "/x", "/x"]);
        assert_eq!(argv("t 100%% %x", "/x"), ["t", "100%", "%x", "/x"]);
        assert_eq!(
            argv("t 'a b' \"c d\" e\\ f \"\"", "/x"),
            ["t", "a b", "c d", "e f", "", "/x"]
        );
        // A name with quotes, semicolons, dollar signs and newlines stays one argument.
        for name in [
            "/it's \"q\".txt",
            "/a;rm -rf ~.txt",
            "/$(id) `id`.txt",
            "/a\nb %f.txt",
            "/-x",
        ] {
            assert_eq!(argv("t %f", name), ["t", name]);
        }
        assert!(split_command("a \"b").is_err());
        assert!(split_command("a\\").is_err());
        assert!(split_command("  ").unwrap().is_empty());
    }

    #[test]
    fn preview_argv_non_utf8_path() {
        use std::os::unix::ffi::OsStrExt;
        let p = Preview {
            pattern: "*".into(),
            command: "t %f".into(),
            output: PreviewOutput::Text,
            timeout: None,
        };
        let path = Path::new(OsStr::from_bytes(b"/a\xffb"));
        assert_eq!(p.argv(path).unwrap()[1].as_bytes(), b"/a\xffb");
    }

    #[test]
    fn write_open_keeps_other_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/config.toml");
        let pairs = vec![
            ("*.md".to_string(), "hx".to_string()),
            ("*.pdf;*.ps".to_string(), "zathura".to_string()),
        ];
        write_open(&path, &pairs).unwrap();
        assert_eq!(Config::load(&path).0.open, pairs);
        fs::write(
            &path,
            "# my theme\ntheme = \"amber\"\n\n[open]\n\"*.txt\" = \"vi\"\n\n[keys]\n\"f2\" = \"view\"\n",
        )
        .unwrap();
        write_open(&path, &pairs[..1]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# my theme"));
        let c = Config::load(&path).0;
        assert_eq!(c.open, pairs[..1]);
        assert_eq!(c.theme.as_deref(), Some("amber"));
        assert_eq!(c.keys["f2"], "view");
        write_open(&path, &[]).unwrap();
        assert!(Config::load(&path).0.open.is_empty());
        // A file with an error does not change.
        fs::write(&path, "theme = = 3").unwrap();
        assert!(write_open(&path, &pairs).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "theme = = 3");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn load_missing_and_bad() {
        let dir = tempfile::tempdir().unwrap();
        let (c, e) = Config::load(&dir.path().join("config.toml"));
        assert_eq!(c, Config::default());
        assert!(e.is_none());
        fs::write(dir.path().join("config.toml"), "theme = 3").unwrap();
        let (c, e) = Config::load(&dir.path().join("config.toml"));
        assert_eq!(c, Config::default());
        assert!(e.unwrap().contains("config.toml"));
    }

    #[test]
    fn settings_and_start_theme() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("themes")).unwrap();
        fs::write(dir.path().join("themes/mine.toml"), "base = \"latte\"").unwrap();
        fs::write(
            dir.path().join("themes/amber.toml"),
            "base = \"amber\"\nfg = \"#000000\"",
        )
        .unwrap();
        fs::write(dir.path().join("config.toml"), "theme = \"mine\"").unwrap();
        let mut s = Settings::load(Some(dir.path()));
        assert!(s.errors.is_empty());
        assert_eq!(s.themes.len(), 9);
        assert_eq!(s.theme("amber").unwrap().fg, crate::theme::Rgb(0, 0, 0));
        assert_eq!(s.start_theme(Some("tokyo")).name, "mine");
        s.config.theme = None;
        assert_eq!(s.start_theme(Some("tokyo")).name, "tokyo");
        assert_eq!(s.start_theme(Some("gone")).name, "phosphor");
        s.config.theme = Some("gone".into());
        assert_eq!(s.start_theme(None).name, "phosphor");
        assert_eq!(s.errors.len(), 1);
        let s = Settings::load(None);
        assert_eq!(s.themes.len(), 8);
    }

    #[test]
    fn parse_connections() {
        let c = Config::parse(
            "[[connection]]\nname = \"a\"\nurl = \"sftp://u@h:2222/x\"\nidentity = \"~/.ssh/k\"\n\
             [[connection]]\nname = \"b\"\nurl = \"ftp://h\"\n",
        )
        .unwrap();
        assert_eq!(c.connections.len(), 2);
        assert_eq!(c.connections[0].identity.as_deref(), Some("~/.ssh/k"));
        assert_eq!(c.connections[1].identity, None);
        assert_eq!(c.connections[0].remote_url().unwrap().port, 2222);
        assert!(Config::parse("").unwrap().connections.is_empty());
    }

    #[test]
    fn connection_errors() {
        let bad = |t: &str| Config::parse(t).unwrap_err();
        let e = bad("[[connection]]\nname = \"a\"\nurl = \"http://h\"\n");
        assert!(e.contains("[[connection]] \"a\""), "{e}");
        let e = bad("[[connection]]\nname = \"a\"\nurl = \"sftp://u:p@h\"\n");
        assert!(e.contains("password"), "{e}");
        assert!(bad("[[connection]]\nname = \"a\"\n").contains("url"));
        assert!(bad("[[connection]]\nname = \"a\"\nurl = \"ftp://h\"\nx = 1\n").contains("x"));
    }

    #[test]
    fn write_connections_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "# my comment\ntheme = \"amber\"\n\n[keys]\n\"f5\" = \"none\"\n",
        )
        .unwrap();
        let list = vec![
            Connection {
                name: "a".into(),
                url: "sftp://u@h/x".into(),
                identity: Some("/k".into()),
            },
            Connection {
                name: "b".into(),
                url: "ftps://h:990".into(),
                identity: None,
            },
        ];
        write_connections(&path, &list).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# my comment"), "{text}");
        let c = Config::parse(&text).unwrap();
        assert_eq!(c.connections, list);
        assert_eq!(c.theme.as_deref(), Some("amber"));
        assert_eq!(c.keys["f5"], "none");
        write_connections(&path, &list[..1]).unwrap();
        let c = Config::load(&path).0;
        assert_eq!(c.connections, list[..1]);
        write_connections(&path, &[]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("connection") && text.contains("# my comment"));
    }
}
