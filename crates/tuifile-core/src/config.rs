//! The config file: `$XDG_CONFIG_HOME/tuifile/config.toml`.
//!
//! Each key has a default. A missing file gives the defaults. A file
//! with an error gives the defaults and an error message.

use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;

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
        toml::from_str(text).map_err(|e| crate::theme::toml_message(text, &e))
    }

    /// Read a config file. A missing file gives the defaults without
    /// an error. This function blocks.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match fs::read_to_string(path) {
            Ok(text) => match Self::parse(&text) {
                Ok(c) => (c, None),
                Err(e) => (Self::default(), Some(format!("{}: {e}", path.display()))),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (Self::default(), Some(format!("{}: {e}", path.display()))),
        }
    }
}

/// The config, the user themes and the errors of both. The program
/// reads them one time before the first frame.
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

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
}
