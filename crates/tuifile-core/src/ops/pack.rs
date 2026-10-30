//! The pack runner: write local files and directories to an archive.
//!
//! The runner writes the archive to a temporary file in the target
//! directory. It finishes the encoder and calls `fsync` on the file.
//! Then it renames the file to its final name and calls `fsync` on the
//! directory. An archive that exists is not replaced before the user
//! decides. When the job fails or stops, the runner removes the
//! temporary file. The runner does not change the sources.
//!
//! Decisions and limits:
//!
//! - Member names are relative to the parent directory of the source.
//! - The runner never follows a link. Tar and zip keep a link as a link.
//!   A 7z archive cannot store a link. A special file is not possible in
//!   any format. In these cases the user can skip the entry.
//! - Retry applies to errors before the runner writes an entry: a
//!   failure to scan a directory or to open a file. A read error in
//!   the middle of an entry makes the archive incomplete. The runner
//!   shows the error and stops, for any choice.
//! - The free space check applies to tar only. The other formats
//!   compress the data, thus the size of the archive is not known. A
//!   write error because of a full disk stops the job.
//! - Tar with zstd uses the external tool `zstd`. The pure Rust encoder
//!   of `ruzstd` panics on a write error.
//! - The archive gets the permissions `0644`.

use std::fs::{self, File, Metadata};
use std::io::{self, BufWriter, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

use chrono::{Datelike, Local, TimeZone, Timelike};

use super::copy::{create_temp, install, sync_dir};
use super::run::{ConflictChoice, ErrorChoice, Handler, Progress, Report, free_space};
use super::{Control, OpError};

/// The size of a step between two progress reports.
const CHUNK: u64 = 256 * 1024;

/// The format of an archive that the runner can write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackFormat {
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    SevenZ,
}

impl PackFormat {
    /// All formats.
    pub const ALL: [PackFormat; 7] = [
        PackFormat::Zip,
        PackFormat::Tar,
        PackFormat::TarGz,
        PackFormat::TarBz2,
        PackFormat::TarXz,
        PackFormat::TarZst,
        PackFormat::SevenZ,
    ];

    /// The extension of the archive file name, without a dot.
    pub fn extension(self) -> &'static str {
        match self {
            PackFormat::Zip => "zip",
            PackFormat::Tar => "tar",
            PackFormat::TarGz => "tar.gz",
            PackFormat::TarBz2 => "tar.bz2",
            PackFormat::TarXz => "tar.xz",
            PackFormat::TarZst => "tar.zst",
            PackFormat::SevenZ => "7z",
        }
    }

    /// Find the format from the name of an archive file. The check ignores the case.
    pub fn from_name(name: &str) -> Option<PackFormat> {
        let lower = name.to_ascii_lowercase();
        let ends = |s: &str| lower.ends_with(s);
        if ends(".tar.gz") || ends(".tgz") {
            Some(PackFormat::TarGz)
        } else if ends(".tar.bz2") || ends(".tbz2") {
            Some(PackFormat::TarBz2)
        } else if ends(".tar.xz") || ends(".txz") {
            Some(PackFormat::TarXz)
        } else if ends(".tar.zst") || ends(".tzst") {
            Some(PackFormat::TarZst)
        } else if ends(".tar") {
            Some(PackFormat::Tar)
        } else if ends(".zip") {
            Some(PackFormat::Zip)
        } else if ends(".7z") {
            Some(PackFormat::SevenZ)
        } else {
            None
        }
    }
}

/// A writer that finishes its encoder at the end.
trait FinishWrite: Write {
    fn finish(self: Box<Self>) -> io::Result<()>;
}

impl FinishWrite for BufWriter<File> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).into_inner().map_err(|e| e.into_error()).map(drop)
    }
}

impl FinishWrite for flate2::write::GzEncoder<File> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).finish().map(drop)
    }
}

impl FinishWrite for bzip2::write::BzEncoder<File> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).finish().map(drop)
    }
}

impl FinishWrite for lzma_rust2::XzWriter<File> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).finish().map(drop)
    }
}

/// The external tool `zstd`. It reads the tar data and writes to the temporary file.
struct ZstdPipe {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl ZstdPipe {
    fn start(out: File) -> io::Result<Self> {
        let mut child = Command::new("zstd")
            .args(["-q", "-c", "-T0", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::from(out))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    io::Error::other("Install zstd to write tar.zst archives")
                } else {
                    e
                }
            })?;
        let stdin = child.stdin.take();
        Ok(Self { child, stdin })
    }
}

impl Write for ZstdPipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.stdin.as_mut() {
            Some(s) => s.write(buf),
            None => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self.stdin.as_mut() {
            Some(s) => s.flush(),
            None => Ok(()),
        }
    }
}

impl FinishWrite for ZstdPipe {
    fn finish(mut self: Box<Self>) -> io::Result<()> {
        drop(self.stdin.take());
        let status = self.child.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("zstd failed: {status}")))
        }
    }
}

impl Drop for ZstdPipe {
    fn drop(&mut self) {
        drop(self.stdin.take());
        // The process can be finished already. The result is not important.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// An archive writer for one format.
trait Sink {
    fn dir(&mut self, name: &Path, meta: &Metadata) -> io::Result<()>;
    fn link(&mut self, name: &Path, target: &Path, meta: &Metadata) -> io::Result<()>;
    fn file(&mut self, name: &Path, meta: &Metadata, data: &mut dyn Read) -> io::Result<()>;
    fn finish(self: Box<Self>) -> io::Result<()>;
}

struct TarSink(tar::Builder<Box<dyn FinishWrite>>);

impl TarSink {
    fn header(meta: &Metadata) -> tar::Header {
        let mut h = tar::Header::new_gnu();
        h.set_metadata_in_mode(meta, tar::HeaderMode::Complete);
        h
    }
}

impl Sink for TarSink {
    fn dir(&mut self, name: &Path, meta: &Metadata) -> io::Result<()> {
        let mut h = Self::header(meta);
        h.set_entry_type(tar::EntryType::Directory);
        h.set_size(0);
        self.0.append_data(&mut h, name.join(""), io::empty())
    }
    fn link(&mut self, name: &Path, target: &Path, meta: &Metadata) -> io::Result<()> {
        let mut h = Self::header(meta);
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        self.0.append_link(&mut h, name, target)
    }
    fn file(&mut self, name: &Path, meta: &Metadata, data: &mut dyn Read) -> io::Result<()> {
        let mut h = Self::header(meta);
        self.0.append_data(&mut h, name, data)
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.0.into_inner()?.finish()
    }
}

struct ZipSink(zip::ZipWriter<File>);

fn zip_options(meta: &Metadata) -> zip::write::SimpleFileOptions {
    let mut o = zip::write::SimpleFileOptions::default()
        .unix_permissions(meta.mode() & 0o7777)
        .large_file(meta.len() >= u64::from(u32::MAX));
    let local = Local.timestamp_opt(meta.mtime(), 0).single().and_then(|t| {
        let year = u16::try_from(t.year()).ok()?;
        zip::DateTime::from_date_and_time(
            year,
            u8::try_from(t.month()).ok()?,
            u8::try_from(t.day()).ok()?,
            u8::try_from(t.hour()).ok()?,
            u8::try_from(t.minute()).ok()?,
            u8::try_from(t.second()).ok()?,
        )
        .ok()
    });
    if let Some(t) = local {
        o = o.last_modified_time(t);
    }
    o
}

fn zip_err(e: zip::result::ZipError) -> io::Error {
    match e {
        zip::result::ZipError::Io(e) => e,
        e => io::Error::other(e.to_string()),
    }
}

impl Sink for ZipSink {
    fn dir(&mut self, name: &Path, meta: &Metadata) -> io::Result<()> {
        self.0
            .add_directory(name.to_string_lossy(), zip_options(meta))
            .map_err(zip_err)
    }
    fn link(&mut self, name: &Path, target: &Path, meta: &Metadata) -> io::Result<()> {
        self.0
            .add_symlink(
                name.to_string_lossy(),
                target.to_string_lossy(),
                zip_options(meta),
            )
            .map_err(zip_err)
    }
    fn file(&mut self, name: &Path, meta: &Metadata, data: &mut dyn Read) -> io::Result<()> {
        self.0
            .start_file(name.to_string_lossy(), zip_options(meta))
            .map_err(zip_err)?;
        io::copy(data, &mut self.0).map(drop)
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).0.finish().map(drop).map_err(zip_err)
    }
}

struct SevenSink(sevenz_rust2::ArchiveWriter<File>);

fn seven_err(e: sevenz_rust2::Error) -> io::Error {
    io::Error::other(e.to_string())
}

impl Sink for SevenSink {
    fn dir(&mut self, name: &Path, _meta: &Metadata) -> io::Result<()> {
        let entry = sevenz_rust2::ArchiveEntry::new_directory(&name.to_string_lossy());
        self.0
            .push_archive_entry(entry, None::<&[u8]>)
            .map(drop)
            .map_err(seven_err)
    }
    fn link(&mut self, _name: &Path, _target: &Path, _meta: &Metadata) -> io::Result<()> {
        Err(io::Error::other("A 7z archive cannot store links"))
    }
    fn file(&mut self, name: &Path, _meta: &Metadata, data: &mut dyn Read) -> io::Result<()> {
        let entry = sevenz_rust2::ArchiveEntry::new_file(&name.to_string_lossy());
        self.0
            .push_archive_entry(entry, Some(data))
            .map(drop)
            .map_err(seven_err)
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).0.finish().map(drop)
    }
}

fn make_sink(format: PackFormat, file: File) -> io::Result<Box<dyn Sink>> {
    fn tar(w: Box<dyn FinishWrite>) -> io::Result<Box<dyn Sink>> {
        Ok(Box::new(TarSink(tar::Builder::new(w))))
    }
    match format {
        PackFormat::Zip => Ok(Box::new(ZipSink(zip::ZipWriter::new(file)))),
        PackFormat::SevenZ => {
            let w = sevenz_rust2::ArchiveWriter::new(file).map_err(seven_err)?;
            Ok(Box::new(SevenSink(w)))
        }
        PackFormat::Tar => tar(Box::new(BufWriter::with_capacity(256 * 1024, file))),
        PackFormat::TarGz => tar(Box::new(flate2::write::GzEncoder::new(
            file,
            flate2::Compression::default(),
        ))),
        PackFormat::TarBz2 => tar(Box::new(bzip2::write::BzEncoder::new(
            file,
            bzip2::Compression::default(),
        ))),
        PackFormat::TarXz => tar(Box::new(lzma_rust2::XzWriter::new(
            file,
            lzma_rust2::XzOptions::with_preset(6),
        )?)),
        PackFormat::TarZst => tar(Box::new(ZstdPipe::start(file)?)),
    }
}

/// Removes the temporary file when it goes out of scope.
struct TempGuard(Option<PathBuf>);

impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_file(p);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Dir,
    File,
    Link,
}

/// One entry to write.
struct Node {
    path: PathBuf,
    name: PathBuf,
    meta: Metadata,
    kind: Kind,
}

/// The state of the decisions and of the counters.
struct Ctx<'a> {
    ctl: &'a Control,
    h: &'a mut dyn Handler,
    skip_errors: bool,
    report: Report,
}

enum Next {
    Retry,
    Skip,
}

impl Ctx<'_> {
    fn check(&self) -> Result<(), OpError> {
        if self.ctl.is_stopped() {
            Err(OpError::Stopped)
        } else {
            Ok(())
        }
    }

    /// Show an error. Return `Stopped` when the user selects stop.
    fn ask(&mut self, error: &OpError) -> Result<Next, OpError> {
        if self.skip_errors {
            return Ok(Next::Skip);
        }
        match self.h.error(error) {
            ErrorChoice::Retry => Ok(Next::Retry),
            ErrorChoice::Skip => Ok(Next::Skip),
            ErrorChoice::SkipAll => {
                self.skip_errors = true;
                Ok(Next::Skip)
            }
            ErrorChoice::Stop => Err(OpError::Stopped),
        }
    }
}

fn parent_of(p: &Path) -> &Path {
    match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    }
}

/// Read the tree of the sources. Directories come before their content.
fn scan(sources: &[PathBuf], format: PackFormat, cx: &mut Ctx) -> Result<Vec<Node>, OpError> {
    let mut nodes = Vec::new();
    for src in sources {
        let Some(base) = src.file_name() else {
            let e = OpError::Io {
                op: "read",
                path: src.clone(),
                source: io::Error::from(io::ErrorKind::InvalidInput),
            };
            cx.ask(&e)?;
            cx.report.skipped += 1;
            continue;
        };
        let mut stack = vec![(src.clone(), PathBuf::from(base))];
        while let Some((path, name)) = stack.pop() {
            cx.check()?;
            let meta = loop {
                match fs::symlink_metadata(&path) {
                    Ok(m) => break Some(m),
                    Err(e) => match cx.ask(&OpError::io("read", &path)(e))? {
                        Next::Retry => {}
                        Next::Skip => break None,
                    },
                }
            };
            let Some(meta) = meta else {
                cx.report.skipped += 1;
                continue;
            };
            let ft = meta.file_type();
            let kind = if ft.is_dir() {
                Kind::Dir
            } else if ft.is_symlink() && format != PackFormat::SevenZ {
                Kind::Link
            } else if ft.is_file() {
                Kind::File
            } else {
                let what = if ft.is_symlink() {
                    "a link"
                } else if ft.is_fifo() || ft.is_char_device() || ft.is_block_device() {
                    "a special file"
                } else {
                    "this type of file"
                };
                let e = OpError::Unsupported {
                    what,
                    path: path.clone(),
                };
                cx.ask(&e)?;
                cx.report.skipped += 1;
                continue;
            };
            if kind == Kind::Dir {
                let listing = loop {
                    match read_names(&path) {
                        Ok(v) => break Some(v),
                        Err(e) => match cx.ask(&OpError::io("read", &path)(e))? {
                            Next::Retry => {}
                            Next::Skip => break None,
                        },
                    }
                };
                for child in listing.into_iter().flatten().rev() {
                    stack.push((path.join(&child), name.join(&child)));
                }
            }
            nodes.push(Node {
                path,
                name,
                meta,
                kind,
            });
        }
    }
    Ok(nodes)
}

fn read_names(dir: &Path) -> io::Result<Vec<std::ffi::OsString>> {
    let mut v = fs::read_dir(dir)?
        .map(|e| e.map(|e| e.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    v.sort();
    Ok(v)
}

/// A reader that counts the bytes, reports the progress and obeys the stop signal.
struct Feed<'a> {
    file: File,
    ctl: &'a Control,
    h: &'a mut dyn Handler,
    progress: &'a mut Progress,
    since: u64,
    read_error: Option<io::Error>,
    stopped: bool,
}

impl Read for Feed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.ctl.is_stopped() {
            self.stopped = true;
            return Err(io::Error::other("The job is stopped"));
        }
        match self.file.read(buf) {
            Ok(n) => {
                self.progress.bytes_done += n as u64;
                self.since += n as u64;
                if self.since >= CHUNK {
                    self.since = 0;
                    self.h.progress(self.progress);
                }
                Ok(n)
            }
            Err(e) => {
                self.read_error = Some(io::Error::new(e.kind(), e.to_string()));
                Err(e)
            }
        }
    }
}

/// Write the sources to the archive `archive`.
///
/// The function blocks. Run it in a blocking task. Each entry has a name
/// relative to the parent directory of its source. See the module
/// documentation for the decisions and the limits.
pub fn run_pack(
    sources: &[PathBuf],
    archive: &Path,
    format: PackFormat,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Report {
    let mut cx = Ctx {
        ctl,
        h,
        skip_errors: false,
        report: Report::default(),
    };
    match pack(sources, archive, format, &mut cx) {
        Ok(()) => {}
        Err(OpError::Stopped) => cx.report.stopped = true,
        Err(e) => {
            // Each choice ends the job. The archive is not complete.
            cx.h.error(&e);
            cx.report.stopped = true;
        }
    }
    cx.report
}

fn pack(
    sources: &[PathBuf],
    archive: &Path,
    format: PackFormat,
    cx: &mut Ctx,
) -> Result<(), OpError> {
    let dir = parent_of(archive);
    let name = archive.file_name().ok_or_else(|| OpError::Io {
        op: "write",
        path: archive.to_path_buf(),
        source: io::Error::from(io::ErrorKind::InvalidInput),
    })?;
    let final_path = fs::canonicalize(dir)
        .map_err(OpError::io("read", dir))?
        .join(name);
    for src in sources {
        let meta = fs::symlink_metadata(src).map_err(OpError::io("read", src))?;
        let Some(base) = src.file_name() else {
            continue;
        };
        let real = fs::canonicalize(parent_of(src))
            .map_err(OpError::io("read", src))?
            .join(base);
        if real == final_path {
            return Err(OpError::SameFile(src.clone()));
        }
        if meta.is_dir() && final_path.starts_with(&real) {
            return Err(OpError::IntoItself {
                src: src.clone(),
                dst: archive.to_path_buf(),
            });
        }
    }

    let nodes = scan(sources, format, cx)?;
    let bytes_total: u64 = nodes
        .iter()
        .filter(|n| n.kind == Kind::File)
        .map(|n| n.meta.len())
        .sum();
    let mut progress = Progress {
        bytes_total,
        files_total: nodes.iter().filter(|n| n.kind != Kind::Dir).count(),
        ..Progress::default()
    };

    if format == PackFormat::Tar {
        let needed = bytes_total + 1024 * (nodes.len() as u64 + 1);
        loop {
            let free = free_space(dir).map_err(OpError::io("read", dir))?;
            if free >= needed {
                break;
            }
            match cx.h.error(&OpError::NoSpace { needed, free }) {
                ErrorChoice::Retry => cx.check()?,
                _ => return Err(OpError::Stopped),
            }
        }
    }

    let (file, tmp) = create_temp(dir)?;
    let mut guard = TempGuard(Some(tmp.clone()));
    let out = file.try_clone().map_err(OpError::io("write", archive))?;
    let mut sink = make_sink(format, file).map_err(OpError::io("write", archive))?;

    for node in &nodes {
        cx.check()?;
        progress.current.clone_from(&node.path);
        match node.kind {
            Kind::Dir => sink
                .dir(&node.name, &node.meta)
                .map_err(OpError::io("write", archive))?,
            Kind::Link => {
                let target = loop {
                    match fs::read_link(&node.path) {
                        Ok(t) => break Some(t),
                        Err(e) => match cx.ask(&OpError::io("read", &node.path)(e))? {
                            Next::Retry => {}
                            Next::Skip => break None,
                        },
                    }
                };
                let Some(target) = target else {
                    cx.report.skipped += 1;
                    continue;
                };
                sink.link(&node.name, &target, &node.meta)
                    .map_err(OpError::io("write", archive))?;
            }
            Kind::File => {
                let file = loop {
                    match File::open(&node.path) {
                        Ok(f) => break Some(f),
                        Err(e) => match cx.ask(&OpError::io("read", &node.path)(e))? {
                            Next::Retry => {}
                            Next::Skip => break None,
                        },
                    }
                };
                let Some(file) = file else {
                    cx.report.skipped += 1;
                    continue;
                };
                let mut feed = Feed {
                    file,
                    ctl: cx.ctl,
                    h: &mut *cx.h,
                    progress: &mut progress,
                    since: 0,
                    read_error: None,
                    stopped: false,
                };
                let result = sink.file(&node.name, &node.meta, &mut feed);
                let (stopped, read_error) = (feed.stopped, feed.read_error.take());
                if let Err(e) = result {
                    if stopped {
                        return Err(OpError::Stopped);
                    }
                    return Err(match read_error {
                        Some(e) => OpError::io("read", &node.path)(e),
                        None => OpError::io("write", archive)(e),
                    });
                }
                progress.files_done += 1;
            }
        }
        if node.kind == Kind::Link {
            progress.files_done += 1;
        }
        cx.report.done += 1;
        cx.h.progress(&progress);
    }

    cx.check()?;
    sink.finish().map_err(OpError::io("write", archive))?;
    out.set_permissions(fs::Permissions::from_mode(0o644))
        .map_err(OpError::io("write", archive))?;
    out.sync_all().map_err(OpError::io("sync", archive))?;
    drop(out);

    match install(&tmp, archive, false) {
        Ok(()) => {}
        Err(OpError::Exists(_)) => {
            let first = sources.first().map_or(archive, PathBuf::as_path);
            match cx.h.conflict(first, archive) {
                ConflictChoice::Overwrite | ConflictChoice::OverwriteAll => {
                    install(&tmp, archive, true)?;
                }
                ConflictChoice::Skip | ConflictChoice::SkipAll => {
                    cx.report.skipped += 1;
                    return Ok(());
                }
                ConflictChoice::Stop => return Err(OpError::Stopped),
            }
        }
        Err(e) => return Err(e),
    }
    guard.0 = None;
    sync_dir(dir)?;
    cx.h.progress(&progress);
    Ok(())
}
