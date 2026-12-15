//! The state file. It keeps the directories and the sort orders between runs.

use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tuifile_core::{SortKey, SortOrder};

/// The panel that is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// The left panel.
    #[default]
    Left,
    /// The right panel.
    Right,
}

/// The key of a sort in the state file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SavedKey {
    /// Sort by name.
    #[default]
    Name,
    /// Sort by extension.
    Extension,
    /// Sort by size.
    Size,
    /// Sort by modification time.
    Time,
}

/// The sort order of one panel in the state file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedSort {
    /// The sort key.
    pub key: SavedKey,
    /// True for the reverse order.
    pub descending: bool,
}

impl From<SortOrder> for SavedSort {
    fn from(o: SortOrder) -> Self {
        let key = match o.key {
            SortKey::Name => SavedKey::Name,
            SortKey::Extension => SavedKey::Extension,
            SortKey::Size => SavedKey::Size,
            SortKey::Time => SavedKey::Time,
        };
        Self {
            key,
            descending: o.descending,
        }
    }
}

impl From<SavedSort> for SortOrder {
    fn from(s: SavedSort) -> Self {
        let key = match s.key {
            SavedKey::Name => SortKey::Name,
            SavedKey::Extension => SortKey::Extension,
            SavedKey::Size => SortKey::Size,
            SavedKey::Time => SortKey::Time,
        };
        Self {
            key,
            descending: s.descending,
        }
    }
}

/// A search template: the values of the find dialog with a name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FindTemplate {
    /// The name of the template.
    pub name: String,
    /// The name patterns.
    pub names: String,
    /// The text in the files.
    pub text: String,
    /// True when the text is hexadecimal bytes.
    pub hex: bool,
    /// True to find the files without the text.
    pub without_text: bool,
    /// The size filter, for example `>10K`.
    pub size: String,
    /// The age filter, for example `<7d`.
    pub age: String,
    /// The permission pattern, for example `??x??????`.
    pub perms: String,
    /// The maximum depth. Empty has no limit.
    pub depth: String,
}

/// The data in the state file. Each field has a default.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedState {
    /// The directory of the left panel.
    #[serde(with = "saved_path::option")]
    pub left: Option<PathBuf>,
    /// The directory of the right panel.
    #[serde(with = "saved_path::option")]
    pub right: Option<PathBuf>,
    /// The active panel.
    pub active: Side,
    /// True when the panels show hidden entries.
    pub show_hidden: bool,
    /// The sort order of the left panel.
    pub left_sort: SavedSort,
    /// The sort order of the right panel.
    pub right_sort: SavedSort,
    /// The name of the theme that the user selected in the theme menu.
    pub theme: Option<String>,
    /// The directories of all tabs of the left panel, from left to right.
    #[serde(with = "saved_path::list")]
    pub left_tabs: Vec<PathBuf>,
    /// The index of the active tab of the left panel.
    pub left_tab: usize,
    /// The directories of all tabs of the right panel, from left to right.
    #[serde(with = "saved_path::list")]
    pub right_tabs: Vec<PathBuf>,
    /// The index of the active tab of the right panel.
    pub right_tab: usize,
    /// The directories of the hotlist.
    #[serde(with = "saved_path::list")]
    pub hotlist: Vec<PathBuf>,
    /// True when the preview panel is on.
    pub preview_panel: bool,
    /// The search templates.
    pub find_templates: Vec<FindTemplate>,
}

/// The format of a path in the state file.
///
/// A UTF-8 path is a TOML string, as in the previous versions. A path
/// that is not UTF-8 is a table with the bytes of the path, for example
/// `{ bytes = [47, 255] }`. Thus the state file keeps each path exactly.
mod saved_path {
    use std::{
        ffi::OsString,
        os::unix::ffi::{OsStrExt, OsStringExt},
        path::{Path, PathBuf},
    };

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Repr<'a> {
        Text(std::borrow::Cow<'a, str>),
        Bytes { bytes: std::borrow::Cow<'a, [u8]> },
    }

    fn repr(path: &Path) -> Repr<'_> {
        match path.to_str() {
            Some(t) => Repr::Text(t.into()),
            None => Repr::Bytes {
                bytes: path.as_os_str().as_bytes().into(),
            },
        }
    }

    #[derive(Deserialize)]
    #[serde(transparent)]
    struct Owned(#[serde(deserialize_with = "deserialize")] PathBuf);

    fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<PathBuf, D::Error> {
        Ok(match Repr::deserialize(d)? {
            Repr::Text(t) => PathBuf::from(t.into_owned()),
            Repr::Bytes { bytes } => PathBuf::from(OsString::from_vec(bytes.into_owned())),
        })
    }

    pub mod option {
        use super::*;

        #[allow(clippy::ref_option)] // serde gives a reference to the field.
        pub fn serialize<S: Serializer>(p: &Option<PathBuf>, s: S) -> Result<S::Ok, S::Error> {
            p.as_deref().map(repr).serialize(s)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<PathBuf>, D::Error> {
            Ok(Option::<Owned>::deserialize(d)?.map(|o| o.0))
        }
    }

    pub mod list {
        use super::*;

        pub fn serialize<S: Serializer>(list: &[PathBuf], s: S) -> Result<S::Ok, S::Error> {
            s.collect_seq(list.iter().map(|p| repr(p)))
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<PathBuf>, D::Error> {
            Ok(Vec::<Owned>::deserialize(d)?
                .into_iter()
                .map(|o| o.0)
                .collect())
        }
    }
}

/// What the program needs at the start: the directories and the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPlan {
    /// The directory of the left panel.
    pub left: PathBuf,
    /// The directory of the right panel.
    pub right: PathBuf,
    /// The active panel.
    pub active: Side,
    /// True when the panels show hidden entries.
    pub show_hidden: bool,
    /// The sort orders of the left and the right panel.
    pub orders: [SortOrder; 2],
    /// The name of the saved theme.
    pub theme: Option<String>,
    /// The directories of all tabs of the left and the right panel. An
    /// empty list gives one tab. The active tab uses `left` or `right`.
    pub tabs: [Vec<PathBuf>; 2],
    /// The index of the active tab of the left and the right panel.
    pub tab_index: [usize; 2],
    /// The directories of the hotlist.
    pub hotlist: Vec<PathBuf>,
    /// True when the preview panel is on.
    pub preview_panel: bool,
    /// The search templates.
    pub find_templates: Vec<FindTemplate>,
}

/// The directory of the state file and of the log file.
///
/// It is `$XDG_STATE_HOME/tuifile`, or `~/.local/state/tuifile`.
pub fn state_dir() -> Option<PathBuf> {
    let base = match env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => PathBuf::from(env::var_os("HOME").filter(|v| !v.is_empty())?).join(".local/state"),
    };
    Some(base.join("tuifile"))
}

/// Make the state directory with mode 0700. Set mode 0700 on an old
/// directory that other users can read.
pub fn create_state_dir(dir: &Path) -> io::Result<()> {
    tuifile_core::safe_fs::make_private_dir(dir)
}

/// The path of the state file.
pub fn state_path() -> Option<PathBuf> {
    state_dir().map(|d| d.join("state.toml"))
}

/// Read the state file. A missing or a damaged file gives `None`.
pub fn load(path: &Path) -> Option<SavedState> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!("cannot read {}: {e}", path.display());
            }
            return None;
        }
    };
    match toml::from_str(&text) {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::warn!("cannot parse {}: {e}", path.display());
            None
        }
    }
}

/// Write the state file.
///
/// The function writes a temporary file in the same directory, calls
/// `fsync` and then renames it. A crash does not leave a partial file.
pub fn save(path: &Path, state: &SavedState) -> io::Result<()> {
    let text = toml::to_string_pretty(state).map_err(io::Error::other)?;
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("the state path has no directory"))?;
    create_state_dir(dir)?;
    // The temporary file has a random name, mode 0600 and `O_EXCL`.
    // The rename replaces a link at `path`. It does not follow it.
    let mut tmp = tempfile::Builder::new()
        .prefix(".state.toml.")
        .tempfile_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    File::open(dir)?.sync_all()
}

/// Find the directory to show for a saved path.
///
/// Walk up from `path` to the nearest directory that exists. When no
/// directory exists, use `fallback`. `is_dir` checks one path.
pub fn resolve_dir(path: &Path, fallback: &Path, is_dir: impl Fn(&Path) -> bool) -> PathBuf {
    path.ancestors()
        .find(|p| !p.as_os_str().is_empty() && is_dir(p))
        .map_or_else(|| fallback.to_path_buf(), Path::to_path_buf)
}

/// Decide the start directories and settings.
///
/// Without `arg`, both panels use the saved directories. With `arg`,
/// the left panel is the active panel and uses `arg`. The right panel
/// uses its saved directory, or `arg` when there is none. `cwd` is the
/// last choice for a directory.
pub fn plan_start(
    saved: Option<&SavedState>,
    arg: Option<&Path>,
    cwd: &Path,
    is_dir: impl Fn(&Path) -> bool,
) -> StartPlan {
    let default = SavedState::default();
    let saved = saved.unwrap_or(&default);
    let resolve = |p: &Path| resolve_dir(p, cwd, &is_dir);
    let saved_left = saved.left.as_deref().map(resolve);
    let saved_right = saved.right.as_deref().map(resolve);
    let resolve_all = |list: &[PathBuf]| list.iter().map(|p| resolve(p)).collect::<Vec<_>>();
    let mut tabs = [
        resolve_all(&saved.left_tabs),
        resolve_all(&saved.right_tabs),
    ];
    if arg.is_some() {
        tabs[0].clear();
    }
    let (left, right, active) = match arg {
        Some(a) => {
            let a = a.to_path_buf();
            let right = saved_right.unwrap_or_else(|| a.clone());
            (a, right, Side::Left)
        }
        None => {
            let left = saved_left.unwrap_or_else(|| cwd.to_path_buf());
            let right = saved_right.unwrap_or_else(|| left.clone());
            (left, right, saved.active)
        }
    };
    StartPlan {
        left,
        right,
        active,
        show_hidden: saved.show_hidden,
        orders: [saved.left_sort.into(), saved.right_sort.into()],
        theme: saved.theme.clone(),
        tabs,
        tab_index: [saved.left_tab, saved.right_tab],
        hotlist: saved.hotlist.clone(),
        preview_panel: saved.preview_panel,
        find_templates: saved.find_templates.clone(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn sample() -> SavedState {
        SavedState {
            left: Some("/home/a".into()),
            right: Some("/tmp".into()),
            active: Side::Right,
            show_hidden: true,
            left_sort: SavedSort {
                key: SavedKey::Size,
                descending: true,
            },
            right_sort: SavedSort::default(),
            theme: Some("amber".into()),
            left_tabs: vec!["/home/a".into(), "/gone/x".into()],
            left_tab: 0,
            right_tabs: Vec::new(),
            right_tab: 0,
            hotlist: vec!["/srv".into()],
            preview_panel: true,
            find_templates: vec![FindTemplate {
                name: "big".into(),
                names: "*".into(),
                size: ">10M".into(),
                ..FindTemplate::default()
            }],
        }
    }

    #[test]
    fn round_trip() {
        let s = sample();
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("active = \"right\""), "{text}");
        assert!(text.contains("key = \"size\""), "{text}");
        assert_eq!(toml::from_str::<SavedState>(&text).unwrap(), s);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let s: SavedState = toml::from_str("left = \"/x\"\n").unwrap();
        assert_eq!(s.left.as_deref(), Some(Path::new("/x")));
        assert_eq!(s.right, None);
        assert_eq!(s.active, Side::Left);
        assert!(!s.show_hidden);
        assert!(!s.preview_panel);
        assert!(toml::from_str::<SavedState>("active = \"up\"").is_err());
    }

    #[test]
    fn old_state_file_has_no_preview_panel() {
        let old = "left = \"/x\"\nactive = \"right\"\nhotlist = [\"/h\"]\n";
        let s: SavedState = toml::from_str(old).unwrap();
        assert!(!s.preview_panel);
        assert_eq!(s.hotlist.len(), 1);
        let text = toml::to_string_pretty(&sample()).unwrap();
        assert!(text.contains("preview_panel = true"), "{text}");
    }

    #[test]
    fn plan_keeps_the_preview_panel() {
        let plan = plan_start(Some(&sample()), None, Path::new("/cwd"), dirs(&[]));
        assert!(plan.preview_panel);
        let plan = plan_start(None, None, Path::new("/cwd"), dirs(&[]));
        assert!(!plan.preview_panel);
    }

    #[test]
    fn sort_order_conversion() {
        let o = SortOrder {
            key: SortKey::Time,
            descending: true,
        };
        assert_eq!(SortOrder::from(SavedSort::from(o)), o);
    }

    #[test]
    fn save_and_load_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/state.toml");
        assert_eq!(load(&path), None);
        save(&path, &sample()).unwrap();
        assert_eq!(load(&path), Some(sample()));
        let mut changed = sample();
        changed.show_hidden = false;
        save(&path, &changed).unwrap();
        assert_eq!(load(&path), Some(changed));
        let names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["state.toml"]);
        fs::write(&path, "not [valid").unwrap();
        assert_eq!(load(&path), None);
    }

    #[test]
    fn save_uses_mode_0600_and_does_not_follow_links() {
        use std::os::unix::fs::{MetadataExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        save(&path, &sample()).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        let target = dir.path().join("target");
        fs::write(&target, "keep").unwrap();
        fs::remove_file(&path).unwrap();
        symlink(&target, &path).unwrap();
        // Old versions used the fixed name `.state.toml.tmp<pid>`.
        let old = dir
            .path()
            .join(format!(".state.toml.tmp{}", std::process::id()));
        symlink(&target, &old).unwrap();
        save(&path, &sample()).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
        assert!(!fs::symlink_metadata(&path).unwrap().is_symlink());
        let private = dir.path().join("new/dir");
        create_state_dir(&private).unwrap();
        assert_eq!(fs::metadata(&private).unwrap().mode() & 0o777, 0o700);
    }

    #[test]
    fn save_keeps_a_non_utf8_path_and_the_other_data() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let bad = PathBuf::from(OsStr::from_bytes(b"/tmp/bad\xff"));
        let mut s = sample();
        s.left = Some(bad.clone());
        s.left_tabs = vec![bad.clone(), "/home/a".into()];
        s.hotlist = vec!["/srv".into(), "/opt".into(), bad.clone()];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        save(&path, &s).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded, s);
        assert_eq!(loaded.left.unwrap().as_os_str().as_bytes(), b"/tmp/bad\xff");
        assert_eq!(loaded.left_tabs[1], Path::new("/home/a"));
        assert_eq!(loaded.hotlist[1], Path::new("/opt"));
        // A UTF-8 path stays a TOML string, as in the previous version.
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("right = \"/tmp\""), "{text}");
    }

    #[test]
    fn load_a_state_file_of_the_previous_version() {
        let old = "left = \"/x\"\nright = \"/y\"\nleft_tabs = [\"/x\", \"/z\"]\n\
                   hotlist = [\"/h\"]\ntheme = \"amber\"\n";
        let s: SavedState = toml::from_str(old).unwrap();
        assert_eq!(s.left.as_deref(), Some(Path::new("/x")));
        assert_eq!(s.right.as_deref(), Some(Path::new("/y")));
        assert_eq!(s.left_tabs, [Path::new("/x"), Path::new("/z")]);
        assert_eq!(s.hotlist, [Path::new("/h")]);
    }

    fn dirs(list: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |p| list.iter().any(|d| Path::new(d) == p)
    }

    #[test]
    fn resolve_walks_up() {
        let is_dir = dirs(&["/", "/a", "/a/b"]);
        let cwd = Path::new("/cwd");
        assert_eq!(
            resolve_dir(Path::new("/a/b"), cwd, &is_dir),
            Path::new("/a/b")
        );
        assert_eq!(
            resolve_dir(Path::new("/a/b/c/d"), cwd, &is_dir),
            Path::new("/a/b")
        );
        assert_eq!(resolve_dir(Path::new("/x/y"), cwd, &is_dir), Path::new("/"));
        assert_eq!(resolve_dir(Path::new("/x"), cwd, dirs(&[])), cwd);
        assert_eq!(
            resolve_dir(Path::new("rel"), cwd, dirs(&["rel"])),
            Path::new("rel")
        );
        assert_eq!(resolve_dir(Path::new("rel/x"), cwd, dirs(&[])), cwd);
    }

    #[test]
    fn plan_without_argument_restores_all() {
        let is_dir = dirs(&["/", "/home", "/tmp"]);
        let plan = plan_start(Some(&sample()), None, Path::new("/cwd"), is_dir);
        assert_eq!(plan.left, Path::new("/home"));
        assert_eq!(plan.right, Path::new("/tmp"));
        assert_eq!(plan.active, Side::Right);
        assert!(plan.show_hidden);
        assert!(plan.orders[0].descending);
        assert_eq!(plan.orders[0].key, SortKey::Size);
        assert_eq!(plan.tabs[0], [Path::new("/home"), Path::new("/")]);
        assert!(plan.tabs[1].is_empty());
    }

    #[test]
    fn plan_without_state_uses_cwd() {
        let plan = plan_start(None, None, Path::new("/cwd"), dirs(&[]));
        assert_eq!(plan.left, Path::new("/cwd"));
        assert_eq!(plan.right, Path::new("/cwd"));
        assert_eq!(plan.active, Side::Left);
        assert!(!plan.show_hidden);
    }

    #[test]
    fn plan_with_argument() {
        let is_dir = dirs(&["/", "/tmp"]);
        let plan = plan_start(
            Some(&sample()),
            Some(Path::new("/arg")),
            Path::new("/cwd"),
            is_dir,
        );
        assert_eq!(plan.left, Path::new("/arg"));
        assert_eq!(plan.right, Path::new("/tmp"));
        assert_eq!(plan.active, Side::Left);
        let plan = plan_start(None, Some(Path::new("/arg")), Path::new("/cwd"), dirs(&[]));
        assert_eq!(plan.right, Path::new("/arg"));
    }
}
