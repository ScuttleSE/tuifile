//! The IPC protocol between tuifile and tuifile-view.
//!
//! tuifile makes a Unix socket at `$XDG_RUNTIME_DIR/tuifile-<pid>.sock`
//! and starts the viewer. The viewer connects to the socket. Each
//! message is one line of JSON. The viewer stops when the socket closes.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::archive::ArchiveVfs;
use crate::location::Location;
use crate::theme::{Rgb, Theme};

/// The name of the environment variable that gives the socket path to
/// the viewer.
pub const SOCKET_ENV: &str = "TUIFILE_VIEW_SOCKET";

/// Make the path of the socket for the process `pid`.
///
/// The path is in `$XDG_RUNTIME_DIR`. When the variable is not set, the
/// path is in the directory `tuifile-<uid>` of the temporary directory
/// of the system. Call [`prepare_socket_dir`] before you bind the socket.
pub fn socket_path(pid: u32) -> PathBuf {
    let name = format!("tuifile-{pid}.sock");
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d).join(name),
        None => std::env::temp_dir()
            .join(format!("tuifile-{}", rustix::process::getuid().as_raw()))
            .join(name),
    }
}

/// Make sure that the directory of a socket is private.
///
/// `$XDG_RUNTIME_DIR` is private by definition. Any other directory
/// must belong to the user and must have mode 0700. The function makes
/// it when it does not exist.
pub fn prepare_socket_dir(socket: &Path) -> std::io::Result<()> {
    let Some(dir) = socket.parent() else {
        return Ok(());
    };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty());
    if runtime.is_some_and(|r| Path::new(&r) == dir) {
        return Ok(());
    }
    crate::safe_fs::ensure_private_dir(dir)
}

/// A path in a message. Valid UTF-8 is a JSON string. Other paths are a
/// list of bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WirePath {
    /// A path that is valid UTF-8.
    Text(String),
    /// A path that is not valid UTF-8.
    Bytes(Vec<u8>),
}

impl WirePath {
    /// Make a wire path from a path.
    pub fn new(path: &Path) -> Self {
        match path.to_str() {
            Some(s) => WirePath::Text(s.to_string()),
            None => WirePath::Bytes(path.as_os_str().as_bytes().to_vec()),
        }
    }

    /// Make the path again.
    pub fn to_path(&self) -> PathBuf {
        match self {
            WirePath::Text(s) => PathBuf::from(s),
            WirePath::Bytes(b) => PathBuf::from(OsString::from_vec(b.clone())),
        }
    }
}

/// A location as a chain of paths.
///
/// The first path is a local path. Each next path is a path in the
/// archive that the previous path gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain(pub Vec<WirePath>);

impl Chain {
    /// Make the chain of a location.
    ///
    /// The function returns `None` when a VFS in the chain is not local
    /// and is not an archive.
    pub fn from_location(location: &Location) -> Option<Chain> {
        let mut paths = vec![WirePath::new(&location.path)];
        let mut cur = location.clone();
        while !cur.is_local() {
            cur = cur.vfs.source()?.clone();
            paths.push(WirePath::new(&cur.path));
        }
        paths.reverse();
        Some(Chain(paths))
    }

    /// Make the location again. Each archive gets a new archive VFS.
    ///
    /// The function returns `None` when the chain is empty.
    pub fn to_location(&self) -> Option<Location> {
        let (first, rest) = self.0.split_first()?;
        let mut location = Location::local(first.to_path());
        for path in rest {
            location = Location::new(Arc::new(ArchiveVfs::new(location)), path.to_path());
        }
        Some(location)
    }
}

/// The colors that the viewer uses. Each color has the form `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerColors {
    /// Normal text.
    pub fg: String,
    /// Less important text, for example line numbers.
    pub muted: String,
    /// The accent color, for example the title and the search matches.
    pub accent: String,
    /// The background.
    pub bg: String,
    /// The background of the current line and of the bars.
    pub cursor: String,
    /// Directories.
    pub dir: String,
    /// Errors.
    pub crit: String,
    /// The border lines and the background of the top bar.
    pub border: String,
    /// Text of inactive elements.
    pub dim: String,
    /// Warnings.
    pub warn: String,
}

impl ViewerColors {
    /// Make the viewer colors from a theme. A theme without a background
    /// gives black.
    pub fn from_theme(theme: &Theme) -> Self {
        let c = |rgb: Rgb| rgb.to_string();
        ViewerColors {
            fg: c(theme.fg),
            muted: c(theme.muted),
            accent: c(theme.accent),
            bg: c(theme.bg.unwrap_or(Rgb(0, 0, 0))),
            cursor: c(theme.cursor),
            dir: c(theme.dir),
            crit: c(theme.crit),
            border: c(theme.border),
            dim: c(theme.dim),
            warn: c(theme.warn),
        }
    }
}

/// A message from tuifile to the viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
// The message has few values and goes through a socket. A box does not help.
#[allow(clippy::large_enum_variant)]
pub enum Message {
    /// Show a file or a directory. A new `show` stops the load of the
    /// previous file.
    Show {
        /// The location of the file.
        location: Chain,
        /// Ask the compositor to give the keyboard focus to the viewer.
        focus: bool,
    },
    /// Show an empty window.
    Clear,
    /// Use these colors.
    Colors(ViewerColors),
    /// Stop the viewer.
    Quit,
}

impl Message {
    /// Make one line of JSON with a line feed at the end.
    pub fn encode(&self) -> String {
        // A message has only strings, lists and booleans. Thus the
        // conversion to JSON cannot fail.
        let mut line = serde_json::to_string(self).unwrap_or_default();
        line.push('\n');
        line
    }

    /// Read a message from one line of JSON.
    pub fn decode(line: &str) -> Result<Message, String> {
        serde_json::from_str(line.trim_end()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn socket_dir_must_be_private() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("tuifile-1");
        let socket = dir.join("tuifile-2.sock");
        prepare_socket_dir(&socket).unwrap();
        assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(prepare_socket_dir(&socket).is_err());
    }

    #[test]
    fn socket_path_has_pid() {
        let p = socket_path(42);
        assert_eq!(
            p.file_name().and_then(|n| n.to_str()),
            Some("tuifile-42.sock")
        );
    }

    #[test]
    fn messages_round_trip_as_one_line() {
        let bad = PathBuf::from(OsString::from_vec(vec![b'/', 0xff, b'x']));
        let messages = [
            Message::Show {
                location: Chain(vec![WirePath::new(Path::new("/a b/c.txt"))]),
                focus: true,
            },
            Message::Show {
                location: Chain(vec![WirePath::new(&bad)]),
                focus: false,
            },
            Message::Clear,
            Message::Colors(ViewerColors::from_theme(&Theme::phosphor())),
            Message::Quit,
        ];
        for m in messages {
            let line = m.encode();
            assert!(line.ends_with('\n'));
            assert_eq!(line.matches('\n').count(), 1);
            assert_eq!(Message::decode(&line), Ok(m));
        }
        assert!(Message::decode("{\"type\":\"nothing\"}").is_err());
        assert_eq!(WirePath::new(&bad).to_path(), bad);
    }

    #[test]
    fn chain_round_trips_through_nested_archives() {
        let local = Location::local("/data/outer.zip");
        let outer = Location::new(Arc::new(ArchiveVfs::new(local)), "/inner.tar");
        let inner = Location::new(Arc::new(ArchiveVfs::new(outer)), "/dir/file.txt");
        let chain = Chain::from_location(&inner).unwrap();
        assert_eq!(
            chain.0,
            vec![
                WirePath::Text("/data/outer.zip".into()),
                WirePath::Text("/inner.tar".into()),
                WirePath::Text("/dir/file.txt".into()),
            ]
        );
        let back = chain.to_location().unwrap();
        assert_eq!(back.display(), inner.display());
        assert_eq!(back.path, inner.path);
        assert!(Chain(vec![]).to_location().is_none());
        let plain = Chain::from_location(&Location::local("/x")).unwrap();
        assert_eq!(plain.to_location(), Some(Location::local("/x")));
    }
}
