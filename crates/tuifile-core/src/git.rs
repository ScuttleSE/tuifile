//! The Git status of the entries of a directory.
//!
//! [`dir_status`] finds the repository of a local directory with the
//! crate `gix`. It returns the status of each entry of the directory.
//! The function blocks and can take a long time in a large repository.
//! Call it only in a background task, never in the UI thread.
//!
//! The status has two states: the state in the index and the state in
//! the work tree. A directory shows the most important state of its
//! contents. The order is conflict, deleted, changed, renamed, new,
//! ignored and clean.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use gix::bstr::ByteSlice;
use gix::dir::entry::Status as DirStatus;
use gix::status::index_worktree::Item as WorktreeItem;
use gix::status::plumbing::index_as_worktree::{Change, EntryStatus};
use gix::status::{Item, UntrackedFiles};

use crate::theme::ColumnColor;

/// One Git state. The order of the variants is the order of the
/// importance: the last variant is the most important.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitState {
    /// No change.
    #[default]
    Clean,
    /// Ignored file.
    Ignored,
    /// New file.
    New,
    /// Renamed file.
    Renamed,
    /// Changed file.
    Modified,
    /// Deleted file.
    Deleted,
    /// Conflict.
    Conflict,
}

impl GitState {
    /// The character of the state: `-`, `I`, `N`, `R`, `M`, `D` or `C`.
    pub const fn symbol(self) -> char {
        match self {
            Self::Clean => '-',
            Self::Ignored => 'I',
            Self::New => 'N',
            Self::Renamed => 'R',
            Self::Modified => 'M',
            Self::Deleted => 'D',
            Self::Conflict => 'C',
        }
    }

    /// The color of the state.
    pub const fn color(self) -> ColumnColor {
        match self {
            Self::Clean => ColumnColor::GitClean,
            Self::Ignored => ColumnColor::GitIgnored,
            Self::New => ColumnColor::GitNew,
            Self::Renamed => ColumnColor::GitRenamed,
            Self::Modified => ColumnColor::GitModified,
            Self::Deleted => ColumnColor::GitDeleted,
            Self::Conflict => ColumnColor::GitConflict,
        }
    }
}

/// The Git status of an entry: the state in the index and the state in
/// the work tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GitStatus {
    /// The state in the index.
    pub index: GitState,
    /// The state in the work tree.
    pub worktree: GitState,
}

impl GitStatus {
    /// The two characters of the column `git`, for example `M-`.
    pub fn text(self) -> [char; 2] {
        [self.index.symbol(), self.worktree.symbol()]
    }

    fn merge(&mut self, other: Self) {
        self.index = self.index.max(other.index);
        self.worktree = self.worktree.max(other.worktree);
    }
}

/// The status of the entries of one directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirStatusMap {
    map: HashMap<OsString, GitStatus>,
}

impl DirStatusMap {
    /// The status of the entry `name`. An entry without a change gets
    /// the clean status.
    pub fn get(&self, name: &OsStr) -> GitStatus {
        self.map.get(name).copied().unwrap_or_default()
    }

    /// The number of entries that are not clean.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Return true when no entry has a change.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    fn add(&mut self, rela_path: &[u8], prefix: &[u8], status: GitStatus) {
        let Some(rest) = rela_path.strip_prefix(prefix) else {
            return;
        };
        let first = rest.split(|&b| b == b'/').next().unwrap_or_default();
        if first.is_empty() {
            return;
        }
        self.map
            .entry(OsStr::from_bytes(first).to_os_string())
            .or_default()
            .merge(status);
    }
}

fn worktree(state: GitState) -> GitStatus {
    GitStatus {
        index: GitState::Clean,
        worktree: state,
    }
}

fn index(state: GitState) -> GitStatus {
    GitStatus {
        index: state,
        worktree: GitState::Clean,
    }
}

fn status_of(item: &Item) -> Option<(Vec<u8>, GitStatus)> {
    use gix::diff::index::Change as TreeChange;
    let path = item.location().as_bytes().to_vec();
    let status = match item {
        Item::TreeIndex(change) => index(match change {
            TreeChange::Addition { .. } => GitState::New,
            TreeChange::Deletion { .. } => GitState::Deleted,
            TreeChange::Modification { .. } => GitState::Modified,
            TreeChange::Rewrite { .. } => GitState::Renamed,
        }),
        Item::IndexWorktree(WorktreeItem::Modification { status, .. }) => match status {
            EntryStatus::Conflict { .. } => GitStatus {
                index: GitState::Conflict,
                worktree: GitState::Conflict,
            },
            EntryStatus::Change(Change::Removed) => worktree(GitState::Deleted),
            EntryStatus::Change(_) => worktree(GitState::Modified),
            EntryStatus::IntentToAdd => index(GitState::New),
            EntryStatus::NeedsUpdate(_) => return None,
        },
        Item::IndexWorktree(WorktreeItem::DirectoryContents { entry, .. }) => match entry.status {
            DirStatus::Untracked => worktree(GitState::New),
            DirStatus::Ignored(_) => worktree(GitState::Ignored),
            DirStatus::Tracked | DirStatus::Pruned => return None,
        },
        Item::IndexWorktree(WorktreeItem::Rewrite { .. }) => worktree(GitState::Renamed),
    };
    Some((path, status))
}

/// Find the repository of `dir` and read the status of its entries.
///
/// Return `None` when `dir` is not in a work tree of a repository, or
/// when the repository cannot be read. An ignored directory counts as
/// one ignored entry, and the program does not read its contents. This
/// function blocks. See the note at the top of the module.
pub fn dir_status(dir: &Path) -> Option<DirStatusMap> {
    match read_status(dir) {
        Ok(v) => v,
        Err(e) => {
            tracing::debug!("git status of {}: {e}", dir.display());
            None
        }
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Search upwards from `dir`. The search does not use the variables
/// `GIT_DIR` and `GIT_INDEX_FILE`: the panel shows the repository of the
/// directory, not the repository of the environment.
fn open_repo(dir: &Path) -> Result<gix::Repository, gix::Error> {
    let mut permissions = gix::open::Permissions::default();
    permissions.env.git_prefix = gix::sec::Permission::Deny;
    let options = gix::open::Options::default().permissions(permissions);
    gix::discover_opts(dir, gix::discover::upwards::Options::default(), options)
}

fn read_status(dir: &Path) -> Result<Option<DirStatusMap>, BoxError> {
    let dir = std::fs::canonicalize(dir)?;
    let repo = match open_repo(&dir) {
        Ok(r) => r,
        Err(_) => return Ok(None),
    };
    let Some(workdir) = repo.workdir() else {
        return Ok(None);
    };
    let workdir = std::fs::canonicalize(workdir)?;
    let Ok(rela) = dir.strip_prefix(&workdir) else {
        return Ok(None);
    };
    if rela.components().any(|c| c.as_os_str() == ".git") {
        return Ok(None);
    }
    let mut prefix = rela.as_os_str().as_bytes().to_vec();
    let patterns = if prefix.is_empty() {
        Vec::new()
    } else {
        prefix.push(b'/');
        let mut p = b":(literal)".to_vec();
        p.extend_from_slice(&prefix);
        vec![gix::bstr::BString::from(p)]
    };
    let platform = repo
        .status(gix::progress::Discard)?
        .untracked_files(UntrackedFiles::Collapsed)
        .dirwalk_options(|o| o.emit_ignored(Some(gix::dir::walk::EmissionMode::CollapseDirectory)));
    let mut map = DirStatusMap::default();
    let mut covering = None;
    for item in platform.into_iter(patterns)? {
        let item = item?;
        if let Some((path, status)) = status_of(&item) {
            let whole = path.strip_suffix(b"/").unwrap_or(&path);
            if !whole.is_empty()
                && prefix.starts_with(whole)
                && prefix.get(whole.len()) == Some(&b'/')
            {
                covering = Some(status);
            } else {
                map.add(&path, &prefix, status);
            }
        }
    }
    // The walk reports one entry for an untracked or ignored directory.
    // When `dir` is inside such a directory, all its entries share it.
    if let Some(status) = covering {
        for e in std::fs::read_dir(&dir)?.flatten() {
            map.map.insert(e.file_name(), status);
        }
    }
    Ok(Some(map))
}

/// The path of the work tree that contains `dir`, or `None`.
pub fn work_tree_of(dir: &Path) -> Option<PathBuf> {
    let repo = open_repo(dir).ok()?;
    repo.workdir().map(Path::to_path_buf)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> bool {
        // The Git hook sets GIT_DIR. Without this, the test changes the
        // repository of the project.
        Command::new("git")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .current_dir(dir)
            // A Git hook sets these variables for the repository of the hook.
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_PREFIX")
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn st(map: &DirStatusMap, name: &str) -> String {
        map.get(OsStr::new(name)).text().iter().collect()
    }

    #[test]
    fn outside_a_repository_is_none() {
        let dir = tempfile::tempdir().unwrap();
        // A temporary directory can be inside a repository only by chance.
        if work_tree_of(dir.path()).is_none() {
            assert_eq!(dir_status(dir.path()), None);
        }
    }

    #[test]
    fn new_and_ignored_without_the_git_program() {
        let dir = tempfile::tempdir().unwrap();
        gix::init(dir.path()).unwrap();
        fs::write(dir.path().join(".gitignore"), "*.log\nbuild/\n").unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        fs::write(dir.path().join("b.log"), "x").unwrap();
        fs::create_dir_all(dir.path().join("build/deep")).unwrap();
        fs::write(dir.path().join("build/deep/o"), "x").unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/m.rs"), "x").unwrap();
        let map = dir_status(dir.path()).unwrap();
        assert_eq!(st(&map, "a.txt"), "-N");
        assert_eq!(st(&map, "b.log"), "-I");
        assert_eq!(st(&map, "build"), "-I");
        assert_eq!(st(&map, "src"), "-N");
        assert_eq!(st(&map, "nothing"), "--");
        let sub = dir_status(&dir.path().join("src")).unwrap();
        assert_eq!(st(&sub, "m.rs"), "-N");
        assert_eq!(sub.len(), 1);
        let ignored = dir_status(&dir.path().join("build/deep")).unwrap();
        assert_eq!(st(&ignored, "o"), "-I");
    }

    #[test]
    fn tracked_changes_with_the_git_program() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        if !git(p, &["init", "-q"]) {
            return;
        }
        fs::create_dir_all(p.join("d/e")).unwrap();
        for f in ["keep", "mod", "del", "d/e/inner", "d/same", "ren"] {
            fs::write(p.join(f), format!("content of {f}\n").repeat(20)).unwrap();
        }
        assert!(git(p, &["add", "."]));
        assert!(git(p, &["commit", "-q", "-m", "one"]));
        fs::write(p.join("mod"), "changed\n").unwrap();
        fs::remove_file(p.join("del")).unwrap();
        fs::write(p.join("d/e/inner"), "changed\n").unwrap();
        fs::write(p.join("staged"), "s\n").unwrap();
        assert!(git(p, &["add", "staged"]));
        fs::write(p.join("d/untracked"), "u\n").unwrap();
        assert!(git(p, &["mv", "ren", "ren2"]));
        let map = dir_status(p).unwrap();
        assert_eq!(st(&map, "keep"), "--");
        assert_eq!(st(&map, "mod"), "-M");
        assert_eq!(st(&map, "del"), "-D");
        assert_eq!(st(&map, "staged"), "N-");
        assert_eq!(st(&map, "ren2"), "R-");
        assert_eq!(st(&map, "d"), "-M");
        let d = dir_status(&p.join("d")).unwrap();
        assert_eq!(st(&d, "e"), "-M");
        assert_eq!(st(&d, "same"), "--");
        assert_eq!(st(&d, "untracked"), "-N");
    }

    #[test]
    fn directories_use_the_most_important_state() {
        let mut m = DirStatusMap::default();
        let s = |i, w| GitStatus {
            index: i,
            worktree: w,
        };
        m.add(b"d/a", b"", s(GitState::Clean, GitState::New));
        m.add(b"d/b", b"", s(GitState::Modified, GitState::Clean));
        m.add(b"d/c", b"", s(GitState::Clean, GitState::Deleted));
        m.add(b"d/e", b"", s(GitState::Clean, GitState::Ignored));
        assert_eq!(
            m.get(OsStr::new("d")),
            s(GitState::Modified, GitState::Deleted)
        );
        let order = [
            GitState::Clean,
            GitState::Ignored,
            GitState::New,
            GitState::Renamed,
            GitState::Modified,
            GitState::Deleted,
            GitState::Conflict,
        ];
        assert!(order.windows(2).all(|w| w[0] < w[1]));
    }
}
