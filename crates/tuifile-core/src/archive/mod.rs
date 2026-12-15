//! Read access to archives through the VFS trait.
//!
//! An archive VFS shows the members of an archive as a tree of files.
//! The VFS builds an index of the members on first use. It keeps the
//! index for later calls. All paths in an archive VFS are absolute. The
//! root `/` is the top of the archive.

mod external;
mod index;
mod sevenz;
mod single;
mod tar;
mod zip;

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::sync::OnceCell;
use tokio::sync::mpsc::{self, Receiver};

use crate::entry::{Entry, EntryKind};
use crate::location::Location;
use crate::vfs::{Vfs, VfsError, VfsResult};
use index::{Builder, Index, Loc, Source, clean_query};

/// The format of an archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarLzma,
    TarZst,
    SevenZ,
    /// One file that gzip compressed.
    Gz,
    /// One file that bzip2 compressed.
    Bz2,
    /// One file that xz compressed.
    Xz,
    /// One file that zstd compressed.
    Zst,
    /// A rar archive. An external tool reads it.
    Rar,
    /// An ISO 9660 disk image. An external tool reads it.
    Iso,
    /// A cpio archive. An external tool reads it.
    Cpio,
    /// A cabinet archive. An external tool reads it.
    Cab,
    /// A Debian package. An external tool reads it.
    Deb,
    /// An RPM package. An external tool reads it.
    Rpm,
    /// A Windows installer package. An external tool reads it.
    Msi,
    /// A Windows imaging archive. An external tool reads it.
    Wim,
    /// An LZH archive. An external tool reads it.
    Lzh,
    /// An ARJ archive. An external tool reads it.
    Arj,
}

/// The compression of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    None,
    Gz,
    Bz2,
    Xz,
    Zst,
    Lzma,
}

impl Format {
    /// The short name of the format, for example `tar.gz`.
    pub fn name(&self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::Tar => "tar",
            Format::TarGz => "tar.gz",
            Format::TarBz2 => "tar.bz2",
            Format::TarXz => "tar.xz",
            Format::TarLzma => "tar.lzma",
            Format::TarZst => "tar.zst",
            Format::SevenZ => "7z",
            Format::Gz => "gz",
            Format::Bz2 => "bz2",
            Format::Xz => "xz",
            Format::Zst => "zst",
            Format::Rar => "rar",
            Format::Iso => "iso",
            Format::Cpio => "cpio",
            Format::Cab => "cab",
            Format::Deb => "deb",
            Format::Rpm => "rpm",
            Format::Msi => "msi",
            Format::Wim => "wim",
            Format::Lzh => "lzh",
            Format::Arj => "arj",
        }
    }

    fn is_external(self) -> bool {
        matches!(
            self,
            Format::Rar
                | Format::Iso
                | Format::Cpio
                | Format::Cab
                | Format::Deb
                | Format::Rpm
                | Format::Msi
                | Format::Wim
                | Format::Lzh
                | Format::Arj
        )
    }

    fn codec(self) -> Codec {
        match self {
            Format::Zip | Format::SevenZ | Format::Tar => Codec::None,
            Format::TarGz | Format::Gz => Codec::Gz,
            Format::TarBz2 | Format::Bz2 => Codec::Bz2,
            Format::TarXz | Format::Xz => Codec::Xz,
            Format::TarLzma => Codec::Lzma,
            Format::TarZst | Format::Zst => Codec::Zst,
            _ => Codec::None,
        }
    }

    fn is_tar(self) -> bool {
        matches!(
            self,
            Format::Tar
                | Format::TarGz
                | Format::TarBz2
                | Format::TarXz
                | Format::TarLzma
                | Format::TarZst
        )
    }
}

impl Codec {
    fn tar(self) -> Format {
        match self {
            Codec::None => Format::Tar,
            Codec::Gz => Format::TarGz,
            Codec::Bz2 => Format::TarBz2,
            Codec::Xz => Format::TarXz,
            Codec::Lzma => Format::TarLzma,
            Codec::Zst => Format::TarZst,
        }
    }

    fn single(self) -> Option<Format> {
        match self {
            Codec::Gz => Some(Format::Gz),
            Codec::Bz2 => Some(Format::Bz2),
            Codec::Xz => Some(Format::Xz),
            Codec::Zst => Some(Format::Zst),
            Codec::None | Codec::Lzma => None,
        }
    }
}

const SUFFIXES: &[(&str, Format)] = &[
    (".tar.gz", Format::TarGz),
    (".tgz", Format::TarGz),
    (".tar.bz2", Format::TarBz2),
    (".tbz2", Format::TarBz2),
    (".tbz", Format::TarBz2),
    (".tar.xz", Format::TarXz),
    (".txz", Format::TarXz),
    (".tar.lzma", Format::TarLzma),
    (".tar.zst", Format::TarZst),
    (".tzst", Format::TarZst),
    (".tar", Format::Tar),
    (".zip", Format::Zip),
    (".jar", Format::Zip),
    (".apk", Format::Zip),
    (".7z", Format::SevenZ),
    (".gz", Format::Gz),
    (".bz2", Format::Bz2),
    (".xz", Format::Xz),
    (".zst", Format::Zst),
    (".rar", Format::Rar),
    (".iso", Format::Iso),
    (".cpio", Format::Cpio),
    (".cab", Format::Cab),
    (".deb", Format::Deb),
    (".rpm", Format::Rpm),
    (".msi", Format::Msi),
    (".wim", Format::Wim),
    (".lzh", Format::Lzh),
    (".lha", Format::Lzh),
    (".arj", Format::Arj),
];

/// Find the format from the extension of a file name.
///
/// The function does not read the file. It ignores the case of the name.
pub fn format_from_name(name: &OsStr) -> Option<Format> {
    let lower = name.as_bytes().to_ascii_lowercase();
    SUFFIXES
        .iter()
        .find(|(suffix, _)| lower.len() > suffix.len() && lower.ends_with(suffix.as_bytes()))
        .map(|(_, f)| *f)
}

fn decompress<'a, R: Read + 'a>(codec: Codec, r: R) -> io::Result<Box<dyn Read + 'a>> {
    Ok(match codec {
        Codec::None => Box::new(r),
        Codec::Gz => Box::new(flate2::read::MultiGzDecoder::new(r)),
        Codec::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(r)),
        Codec::Xz => Box::new(lzma_rust2::XzReader::new(r, true)),
        Codec::Lzma => Box::new(lzma_rust2::LzmaReader::new_mem_limit(r, u32::MAX, None)?),
        Codec::Zst => Box::new(ZstFrames::new(r)?),
    })
}

/// A reader for all frames of a Zstandard stream.
///
/// One `StreamingDecoder` reads only one frame. This reader starts the
/// next frame at the end of each frame until the input has no more bytes.
/// It skips skippable frames. An incomplete frame causes an error.
struct ZstFrames<R: Read> {
    input: R,
    frame: ruzstd::decoding::FrameDecoder,
    /// True while the input has more frames.
    more: bool,
    /// True when the reader skipped at least one skippable frame.
    skipped: bool,
}

impl<R: Read> ZstFrames<R> {
    fn new(input: R) -> io::Result<Self> {
        let mut z = Self {
            input,
            frame: ruzstd::decoding::FrameDecoder::new(),
            more: true,
            skipped: false,
        };
        // An input with no frame is not a Zstandard stream. An input
        // with only skippable frames is a stream with no content.
        if !z.next_frame()? && !z.skipped {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "empty Zstandard stream",
            ));
        }
        Ok(z)
    }

    /// Compare the checksum in the frame with the checksum of the
    /// decoded bytes. A frame without a checksum is always valid.
    fn verify_checksum(&self) -> io::Result<()> {
        match (
            self.frame.get_checksum_from_data(),
            self.frame.get_calculated_checksum(),
        ) {
            (Some(stored), Some(calculated)) if stored != calculated => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Zstandard checksum does not match",
            )),
            _ => Ok(()),
        }
    }

    /// Read the header of the next frame. Return false at the end of the
    /// input.
    fn next_frame(&mut self) -> io::Result<bool> {
        use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
        loop {
            let mut first = [0u8; 1];
            if read_up_to(&mut self.input, &mut first)? == 0 {
                self.more = false;
                return Ok(false);
            }
            let mut input = io::Read::chain(&first[..], &mut self.input);
            match self.frame.reset(&mut input) {
                Ok(()) => return Ok(true),
                Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                    length,
                    ..
                })) => {
                    self.skipped = true;
                    let want = u64::from(length);
                    let skipped = io::copy(&mut (&mut self.input).take(want), &mut io::sink())?;
                    if skipped != want {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "incomplete skippable Zstandard frame",
                        ));
                    }
                }
                Err(e) => return Err(io::Error::other(e)),
            }
        }
    }
}

impl<R: Read> Read for ZstFrames<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use ruzstd::decoding::BlockDecodingStrategy;
        if buf.is_empty() {
            return Ok(0);
        }
        while self.more {
            while self.frame.can_collect() == 0 && !self.frame.is_finished() {
                self.frame
                    .decode_blocks(&mut self.input, BlockDecodingStrategy::UptoBlocks(1))
                    .map_err(io::Error::other)?;
            }
            let n = self.frame.read(buf)?;
            if self.frame.is_finished() && self.frame.can_collect() == 0 {
                self.verify_checksum()?;
            }
            if n > 0 {
                return Ok(n);
            }
            self.next_frame()?;
        }
        Ok(0)
    }
}

fn read_up_to(r: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

fn has_ustar(block: &[u8]) -> bool {
    block.len() >= 262 && &block[257..262] == b"ustar"
}

fn detect_reader<R: Read + Seek>(r: &mut R, name: &OsStr) -> io::Result<Option<Format>> {
    let mut head = [0u8; 512];
    r.seek(SeekFrom::Start(0))?;
    let n = read_up_to(r, &mut head)?;
    let head = &head[..n];
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Ok(Some(Format::Zip));
    }
    if head.starts_with(b"7z\xBC\xAF\x27\x1C") {
        return Ok(Some(Format::SevenZ));
    }
    if has_ustar(head) {
        return Ok(Some(Format::Tar));
    }
    let codec = if head.starts_with(&[0x1f, 0x8b]) {
        Codec::Gz
    } else if head.starts_with(b"BZh") {
        Codec::Bz2
    } else if head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00]) {
        Codec::Xz
    } else if head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        Codec::Zst
    } else {
        return Ok(detect_other(r, head, name)?.or_else(|| format_from_name(name)));
    };
    r.seek(SeekFrom::Start(0))?;
    let mut inner = [0u8; 512];
    let tar = decompress(codec, io::BufReader::new(&mut *r))
        .and_then(|mut d| read_up_to(&mut d, &mut inner))
        .is_ok_and(|k| has_ustar(&inner[..k]));
    let by_name = format_from_name(name).is_some_and(Format::is_tar);
    Ok(if tar || by_name {
        Some(codec.tar())
    } else {
        codec.single()
    })
}

/// Find a format that an external tool reads from the magic bytes.
fn detect_other<R: Read + Seek>(
    r: &mut R,
    head: &[u8],
    name: &OsStr,
) -> io::Result<Option<Format>> {
    let found = if head.starts_with(b"Rar!\x1a\x07") {
        Some(Format::Rar)
    } else if head.starts_with(b"070701")
        || head.starts_with(b"070702")
        || head.starts_with(b"070707")
        || head.starts_with(&[0x71, 0xC7])
        || head.starts_with(&[0xC7, 0x71])
    {
        Some(Format::Cpio)
    } else if head.starts_with(b"MSCF") {
        Some(Format::Cab)
    } else if head.starts_with(b"!<arch>\ndebian") {
        Some(Format::Deb)
    } else if head.starts_with(&[0xED, 0xAB, 0xEE, 0xDB]) {
        Some(Format::Rpm)
    } else if head.starts_with(b"MSWIM\0\0\0") {
        Some(Format::Wim)
    } else if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
        && format_from_name(name) == Some(Format::Msi)
    {
        Some(Format::Msi)
    } else {
        None
    };
    if found.is_some() {
        return Ok(found);
    }
    let mut id = [0u8; 5];
    r.seek(SeekFrom::Start(0x8001))?;
    let n = read_up_to(r, &mut id)?;
    Ok((&id[..n] == b"CD001").then_some(Format::Iso))
}

/// Find the format of a file.
///
/// The function reads the magic bytes first. It uses the extension when
/// the magic bytes do not give a format. It returns `None` for a file
/// that is not an archive.
pub fn detect(path: &Path) -> io::Result<Option<Format>> {
    let mut f = File::open(path)?;
    detect_reader(&mut f, path.file_name().unwrap_or_default())
}

fn build_index(source: Source) -> Result<Index, String> {
    let mut reader = source.open();
    let format = detect_reader(&mut reader, &source.name)
        .map_err(|e| e.to_string())?
        .ok_or("unknown archive format")?;
    let mut b = Builder::default();
    let mut sevenz = None;
    match format {
        Format::Zip => zip::list(&source, &mut b)?,
        Format::SevenZ => sevenz = Some(sevenz::list(&source, &mut b)?),
        f if f.is_tar() => tar::list(&source, f.codec(), &mut b)?,
        f if f.is_external() => external::list(&source, f, &mut b)?,
        f => single::list(&source, f.codec(), &mut b)?,
    }
    Ok(b.finish(format, source, sevenz))
}

fn extract(index: &Index, loc: Loc, w: &mut dyn io::Write) -> io::Result<()> {
    let source = &index.source;
    match loc {
        Loc::None => Ok(()),
        Loc::Zip(i) => zip::extract(source, i, w),
        Loc::Seq(n) => tar::extract(source, index.format.codec(), n, w),
        Loc::Single => single::extract(source, index.format.codec(), w),
        Loc::External { tool, name } => external::extract(source, &tool, &name, w),
        Loc::SevenZ(i) => match &index.sevenz {
            Some(a) => sevenz::extract(source, a, i, w),
            None => Err(io::Error::other("missing 7z index")),
        },
    }
}

#[derive(Debug)]
struct Inner {
    id: String,
    source: Location,
    cell: OnceCell<Result<Arc<Index>, String>>,
}

async fn open_source(location: &Location) -> Result<File, String> {
    if location.is_local() {
        let path = location.path.clone();
        return match tokio::task::spawn_blocking(move || File::open(path)).await {
            Ok(r) => r.map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
    }
    let mut src = location
        .vfs
        .open_read(&location.path)
        .await
        .map_err(|e| e.to_string())?;
    let temp = tempfile::tempfile().map_err(|e| e.to_string())?;
    let writer = temp.try_clone().map_err(|e| e.to_string())?;
    let mut writer = tokio::fs::File::from_std(writer);
    tokio::io::copy(&mut src, &mut writer)
        .await
        .map_err(|e| e.to_string())?;
    writer.flush().await.map_err(|e| e.to_string())?;
    Ok(temp)
}

impl Inner {
    async fn index(&self) -> Result<Arc<Index>, String> {
        self.cell
            .get_or_init(|| async {
                let file = open_source(&self.source).await?;
                let name = self.source.path.file_name().unwrap_or_default().to_owned();
                let local = self.source.is_local().then(|| self.source.path.clone());
                let make = move || {
                    let source = Source::new(file, &name);
                    build_index(match local {
                        Some(p) => source.with_path(p),
                        None => source,
                    })
                };
                match tokio::task::spawn_blocking(make).await {
                    Ok(r) => r.map(Arc::new),
                    Err(e) => Err(e.to_string()),
                }
            })
            .await
            .clone()
    }

    fn error(&self, message: String) -> VfsError {
        VfsError::Archive {
            path: self.source.path.clone(),
            message,
        }
    }
}

/// The VFS of one archive. It is read only.
#[derive(Debug, Clone)]
pub struct ArchiveVfs {
    inner: Arc<Inner>,
}

impl ArchiveVfs {
    /// Make a VFS for the archive at `source`.
    ///
    /// The function does not read the archive. The VFS reads the archive
    /// and builds the index when the first call needs it.
    pub fn new(source: Location) -> ArchiveVfs {
        ArchiveVfs {
            inner: Arc::new(Inner {
                id: format!("archive:{}", source.display()),
                source,
                cell: OnceCell::new(),
            }),
        }
    }
}

struct PipeWriter {
    handle: tokio::runtime::Handle,
    writer: DuplexStream,
}

impl io::Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.handle.block_on(self.writer.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A reader that gives the error of the decoder at the end of the data.
struct MemberReader {
    inner: DuplexStream,
    error: Arc<Mutex<Option<String>>>,
}

impl AsyncRead for MemberReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let res = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = res
            && buf.filled().len() == before
            && buf.remaining() > 0
        {
            let msg = self.error.lock().ok().and_then(|mut g| g.take());
            if let Some(msg) = msg {
                return Poll::Ready(Err(io::Error::other(msg)));
            }
        }
        res
    }
}

#[async_trait]
impl Vfs for ArchiveVfs {
    fn id(&self) -> &str {
        &self.inner.id
    }

    fn source(&self) -> Option<&Location> {
        Some(&self.inner.source)
    }

    fn read_dir(&self, path: &Path, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>> {
        let (tx, rx) = mpsc::channel(4);
        let inner = Arc::clone(&self.inner);
        let path = clean_query(path);
        let batch_size = batch_size.max(1);
        tokio::spawn(async move {
            let index = match inner.index().await {
                Ok(i) => i,
                Err(m) => {
                    let _ = tx.send(Err(inner.error(m))).await;
                    return;
                }
            };
            let Some(children) = index.dirs.get(&path) else {
                let err = if index.members.contains_key(&path) {
                    inner.error(format!("{}: not a directory", path.display()))
                } else {
                    VfsError::NotFound(path)
                };
                let _ = tx.send(Err(err)).await;
                return;
            };
            for chunk in children.chunks(batch_size) {
                if tx.send(Ok(chunk.to_vec())).await.is_err() {
                    return;
                }
            }
        });
        rx
    }

    async fn metadata(&self, path: &Path) -> VfsResult<Entry> {
        let index = self.inner.index().await.map_err(|m| self.inner.error(m))?;
        let path = clean_query(path);
        if path == Path::new("/") {
            return Ok(Index::root_entry());
        }
        match index.members.get(&path) {
            Some(m) => Ok(m.entry.clone()),
            None => Err(VfsError::NotFound(path)),
        }
    }

    async fn open_read(&self, path: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
        let index = self.inner.index().await.map_err(|m| self.inner.error(m))?;
        let path = clean_query(path);
        let Some(member) = index.members.get(&path) else {
            return Err(if path == Path::new("/") {
                self.inner.error("is a directory".to_string())
            } else {
                VfsError::NotFound(path)
            });
        };
        if member.entry.kind() == EntryKind::Dir {
            return Err(self
                .inner
                .error(format!("{}: is a directory", path.display())));
        }
        let loc = member.loc.clone();
        let (reader, writer) = tokio::io::duplex(64 * 1024);
        let error = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&error);
        let handle = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            let mut w = PipeWriter { handle, writer };
            if let Err(e) = extract(&index, loc, &mut w)
                && e.kind() != io::ErrorKind::BrokenPipe
                && let Ok(mut g) = slot.lock()
            {
                *g = Some(e.to_string());
            }
        });
        Ok(Box::new(MemberReader {
            inner: reader,
            error,
        }))
    }
}
