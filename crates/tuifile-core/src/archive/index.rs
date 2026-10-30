//! The index of an archive: the members, the directories and the source.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::Format;
use crate::entry::{Entry, EntryKind};

pub(crate) const S_FILE: u32 = 0o100000;
pub(crate) const S_DIR: u32 = 0o040000;
pub(crate) const S_LINK: u32 = 0o120000;

/// A file that supports reads at an offset. Each reader has its own position.
#[derive(Debug, Clone)]
pub(crate) struct PosFile {
    file: Arc<File>,
    pos: u64,
}

impl PosFile {
    pub(crate) fn len(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len())
    }

    pub(crate) fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        self.file.read_exact_at(buf, offset)
    }

    pub(crate) fn new(file: Arc<File>) -> Self {
        PosFile { file, pos: 0 }
    }
}

impl Read for PosFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read_at(buf, self.pos)?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for PosFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let new = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
            SeekFrom::End(d) => self.file.metadata()?.len().checked_add_signed(d),
        };
        match new {
            Some(n) => {
                self.pos = n;
                Ok(n)
            }
            None => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the file",
            )),
        }
    }
}

/// The file that holds the archive data.
#[derive(Debug, Clone)]
pub(crate) struct Source {
    file: Arc<File>,
    pub(crate) name: Box<OsStr>,
    path: Option<PathBuf>,
}

impl Source {
    pub(crate) fn new(file: File, name: &OsStr) -> Self {
        Source {
            file: Arc::new(file),
            name: name.into(),
            path: None,
        }
    }

    /// Set the path of the file in the local file system.
    pub(crate) fn with_path(mut self, path: PathBuf) -> Self {
        self.path = Some(path);
        self
    }

    /// A path that an external tool can open.
    ///
    /// The path is the local path, or the path of the open file in `/proc`.
    /// The source must stay alive while the tool runs.
    pub(crate) fn tool_path(&self) -> PathBuf {
        match &self.path {
            Some(p) => p.clone(),
            None => PathBuf::from(format!(
                "/proc/{}/fd/{}",
                std::process::id(),
                self.file.as_raw_fd()
            )),
        }
    }

    pub(crate) fn open(&self) -> PosFile {
        PosFile::new(Arc::clone(&self.file))
    }
}

/// Where the content of a member is in the archive.
#[derive(Debug, Clone)]
pub(crate) enum Loc {
    None,
    Zip(usize),
    Seq(usize),
    SevenZ(usize),
    Single,
    /// The name of the member as the external tool shows it.
    External {
        tool: super::external::Tool,
        name: OsString,
    },
}

#[derive(Debug)]
pub(crate) struct Member {
    pub(crate) entry: Entry,
    pub(crate) loc: Loc,
}

/// The index of an archive. All paths are absolute and start at the root.
#[derive(Debug)]
pub(crate) struct Index {
    pub(crate) format: Format,
    pub(crate) source: Source,
    pub(crate) members: HashMap<PathBuf, Member>,
    pub(crate) dirs: HashMap<PathBuf, Vec<Entry>>,
    pub(crate) sevenz: Option<sevenz_rust2::Archive>,
}

/// Collects members while a reader scans an archive.
#[derive(Default)]
pub(crate) struct Builder {
    members: BTreeMap<PathBuf, Member>,
}

/// Make a safe absolute path from the name of a member.
///
/// Return `None` when the name has a `..` component or no name.
pub(crate) fn normalize(name: &[u8]) -> Option<PathBuf> {
    let mut out = PathBuf::from("/");
    let mut any = false;
    for part in name.split(|&c| c == b'/') {
        match part {
            b"" | b"." => {}
            b".." => return None,
            p => {
                out.push(OsStr::from_bytes(p));
                any = true;
            }
        }
    }
    any.then_some(out)
}

pub(crate) fn kind_from_mode(mode: u32) -> EntryKind {
    match mode & 0o170000 {
        S_DIR => EntryKind::Dir,
        S_LINK => EntryKind::Symlink,
        0o010000 => EntryKind::Fifo,
        0o140000 => EntryKind::Socket,
        0o020000 => EntryKind::CharDevice,
        0o060000 => EntryKind::BlockDevice,
        S_FILE => EntryKind::File,
        _ => EntryKind::Unknown,
    }
}

/// The data of a member that the format readers give to the builder.
pub(crate) struct Info {
    pub(crate) kind: EntryKind,
    pub(crate) size: u64,
    pub(crate) mtime: i64,
    pub(crate) perm: u32,
    pub(crate) link: Option<Vec<u8>>,
}

fn type_bits(kind: EntryKind) -> u32 {
    match kind {
        EntryKind::File | EntryKind::Unknown => S_FILE,
        EntryKind::Dir => S_DIR,
        EntryKind::Symlink => S_LINK,
        EntryKind::Fifo => 0o010000,
        EntryKind::Socket => 0o140000,
        EntryKind::CharDevice => 0o020000,
        EntryKind::BlockDevice => 0o060000,
    }
}

impl Builder {
    /// Add a member. A later member with the same path replaces the earlier one.
    pub(crate) fn add(&mut self, path: PathBuf, info: Info, loc: Loc) {
        self.add_parents(&path);
        let name = path.file_name().unwrap_or(path.as_os_str()).to_os_string();
        let mode = type_bits(info.kind) | (info.perm & 0o7777);
        let entry = Entry::new(
            name.into_boxed_os_str(),
            info.kind,
            info.size,
            info.mtime,
            0,
            mode,
        )
        .with_link(
            info.link
                .map(|l| OsStr::from_bytes(&l).to_os_string().into_boxed_os_str()),
            false,
        );
        self.members.insert(path, Member { entry, loc });
    }

    fn add_parents(&mut self, path: &Path) {
        let mut cur = path.parent();
        while let Some(p) = cur {
            if p == Path::new("/") || self.members.contains_key(p) {
                break;
            }
            let name = p.file_name().unwrap_or(p.as_os_str()).to_os_string();
            let entry = Entry::new(
                name.into_boxed_os_str(),
                EntryKind::Dir,
                0,
                0,
                0,
                S_DIR | 0o755,
            );
            self.members.insert(
                p.to_path_buf(),
                Member {
                    entry,
                    loc: Loc::None,
                },
            );
            cur = p.parent();
        }
    }

    pub(crate) fn finish(
        self,
        format: Format,
        source: Source,
        sevenz: Option<sevenz_rust2::Archive>,
    ) -> Index {
        let mut dirs: HashMap<PathBuf, Vec<Entry>> = HashMap::new();
        dirs.insert(PathBuf::from("/"), Vec::new());
        let mut members = HashMap::with_capacity(self.members.len());
        for (path, m) in self.members {
            if let Some(parent) = path.parent() {
                dirs.entry(parent.to_path_buf())
                    .or_default()
                    .push(m.entry.clone());
            }
            if m.entry.kind() == EntryKind::Dir {
                dirs.entry(path.clone()).or_default();
            }
            members.insert(path, m);
        }
        Index {
            format,
            source,
            members,
            dirs,
            sevenz,
        }
    }
}

impl Index {
    pub(crate) fn root_entry() -> Entry {
        Entry::new(
            Box::<OsStr>::from(OsStr::new("/")),
            EntryKind::Dir,
            0,
            0,
            0,
            S_DIR | 0o755,
        )
    }
}

/// Make an absolute path without `.` and `..` components. `..` never leaves the root.
pub(crate) fn clean_query(path: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for c in path.components() {
        match c {
            std::path::Component::Normal(n) => out.push(n),
            std::path::Component::ParentDir => {
                out.pop();
            }
            _ => {}
        }
    }
    out
}
