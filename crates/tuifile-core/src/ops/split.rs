//! Split a file into parts and combine the parts into one file.
//!
//! The names of the parts are the names of Double Commander:
//! `name.001`, `name.002` and so on. The split also writes the checksum
//! file `name.blake3`. Each line of the checksum file has a BLAKE3 hash
//! in hexadecimal, two spaces and a file name. The first line is the
//! full file. The other lines are the parts in their sequence. This is
//! the format of `b3sum`. Thus `b3sum --check` can check the parts.
//!
//! The jobs write each file to a temporary file, call `fsync` and then
//! rename it. They do not change the source. A combine compares the
//! hashes before the rename. Thus a combine with a bad part does not
//! make a target file.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::copy::{TempGuard, create_temp, default_file_mode, install, sync_dir};
use super::run::{ConflictChoice, ErrorChoice, Handler, Progress, Report, free_space};
use super::{Control, OpError};

/// The extension of the checksum file, without the dot.
pub const CHECKSUM_EXT: &str = "blake3";
/// The maximum number of parts of a split.
pub const MAX_PARTS: u64 = 9999;
/// The maximum size of a checksum file that a combine reads.
const MAX_CHECKSUM_FILE: u64 = 4 << 20;
/// The size of the buffer.
const BUFFER: usize = 1 << 20;

/// Read a part size, for example `700M` or `1.5G`.
///
/// The units are K, M, G and T. `base` is 1000 or 1024. The text can
/// end with `B` or `iB`, for example `100MiB`. A number without a unit
/// is a number of bytes. The size must be one byte or more.
pub fn parse_size(text: &str, base: u16) -> Result<u64, String> {
    let bad = || format!("\"{text}\" is not a size. Use a number and K, M or G, for example 100M");
    let mut s = text.trim().to_ascii_uppercase();
    if s.ends_with("IB") {
        s.truncate(s.len() - 2);
    } else if s.ends_with('B') {
        s.truncate(s.len() - 1);
    }
    let s = s.trim_end();
    let (num, exp) = match s.chars().last() {
        Some('K') => (&s[..s.len() - 1], 1),
        Some('M') => (&s[..s.len() - 1], 2),
        Some('G') => (&s[..s.len() - 1], 3),
        Some('T') => (&s[..s.len() - 1], 4),
        _ => (s, 0),
    };
    let num = num.trim();
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(bad());
    }
    let mult = u64::from(base).pow(exp);
    let size = if let Ok(n) = num.parse::<u64>() {
        n.checked_mul(mult).ok_or_else(bad)?
    } else {
        let v: f64 = num.parse().map_err(|_| bad())?;
        let v = (v * mult as f64).round();
        if !v.is_finite() || v >= u64::MAX as f64 {
            return Err(bad());
        }
        v as u64
    };
    if size == 0 {
        return Err("The part size must be one byte or more".into());
    }
    Ok(size)
}

/// The name of the part `index` (1 is the first part), for example
/// `name.001`. The number has three digits or more.
pub fn part_name(name: &OsStr, index: u64) -> OsString {
    let mut s = name.to_os_string();
    s.push(format!(".{index:03}"));
    s
}

/// The name of the checksum file of `name`, for example `name.blake3`.
pub fn checksum_name(name: &OsStr) -> OsString {
    let mut s = name.to_os_string();
    s.push(".");
    s.push(CHECKSUM_EXT);
    s
}

/// The number of parts for a file of `size` bytes.
pub fn part_count(size: u64, part_size: u64) -> u64 {
    size.div_ceil(part_size.max(1)).max(1)
}

/// The checksum file for a part or for a checksum file.
///
/// `name.001` and `name.blake3` give `name.blake3`. Other names give
/// `None`.
pub fn checksum_for(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.as_bytes();
    let ext = format!(".{CHECKSUM_EXT}");
    if name.len() > ext.len() && name.ends_with(ext.as_bytes()) {
        return Some(path.to_path_buf());
    }
    let dot = name.iter().rposition(|&b| b == b'.')?;
    let digits = &name[dot + 1..];
    if dot == 0 || digits.len() < 3 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let base = OsStr::from_bytes(&name[..dot]);
    Some(path.with_file_name(checksum_name(base)))
}

/// True when the name can be a line of a checksum file and a file in
/// the same directory.
fn plain_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name != b"."
        && name != b".."
        && !name
            .iter()
            .any(|&b| matches!(b, b'/' | b'\\' | b'\n' | b'\r' | 0))
}

/// The content of a checksum file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checksums {
    /// The name and the hash of the full file.
    pub file: (OsString, blake3::Hash),
    /// The name and the hash of each part, in sequence.
    pub parts: Vec<(OsString, blake3::Hash)>,
}

impl Checksums {
    /// The text of the checksum file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, hash) in std::iter::once(&self.file).chain(&self.parts) {
            out.extend_from_slice(hash.to_hex().as_bytes());
            out.extend_from_slice(b"  ");
            out.extend_from_slice(name.as_bytes());
            out.push(b'\n');
        }
        out
    }

    /// Read the text of a checksum file. The error tells the problem.
    pub fn parse(data: &[u8]) -> Result<Self, &'static str> {
        let mut lines = Vec::new();
        for line in data.split(|&b| b == b'\n') {
            if line.is_empty() {
                continue;
            }
            if line.len() < 67 || &line[64..66] != b"  " {
                return Err("a line does not have a hash and a name");
            }
            let hex = std::str::from_utf8(&line[..64]).map_err(|_| "a hash is not correct")?;
            let hash = blake3::Hash::from_hex(hex).map_err(|_| "a hash is not correct")?;
            let name = &line[66..];
            if !plain_name(name) {
                return Err("a name is not a file name in the directory");
            }
            lines.push((OsString::from_vec(name.to_vec()), hash));
        }
        if lines.len() < 2 {
            return Err("the file has no parts");
        }
        let file = lines.remove(0);
        Ok(Self { file, parts: lines })
    }
}

/// Read until `buf` is full or the file ends. Return the number of bytes.
fn fill(f: &mut File, buf: &mut [u8], path: &Path) -> Result<usize, OpError> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(OpError::io("read", path)(e)),
        }
    }
    Ok(n)
}

fn check(ctl: &Control) -> Result<(), OpError> {
    if ctl.is_stopped() {
        Err(OpError::Stopped)
    } else {
        Ok(())
    }
}

/// The path of `name` in `dir`, with the real path of `dir`.
fn real_join(dir: &Path, name: &OsStr) -> Result<PathBuf, OpError> {
    Ok(fs::canonicalize(dir)
        .map_err(OpError::io("read", dir))?
        .join(name))
}

/// Ask the user about each target that exists. Return the `replace`
/// flag of each target, or `None` when the user skips the job.
fn ask_conflicts(
    src: &Path,
    targets: &[PathBuf],
    h: &mut dyn Handler,
) -> Result<Option<Vec<bool>>, OpError> {
    let mut all = false;
    let mut out = Vec::with_capacity(targets.len());
    for t in targets {
        if fs::symlink_metadata(t).is_err() {
            out.push(false);
            continue;
        }
        if all {
            out.push(true);
            continue;
        }
        match h.conflict(src, t) {
            ConflictChoice::Overwrite => out.push(true),
            ConflictChoice::OverwriteAll => {
                all = true;
                out.push(true);
            }
            ConflictChoice::Skip | ConflictChoice::SkipAll => return Ok(None),
            ConflictChoice::Stop => return Err(OpError::Stopped),
        }
    }
    Ok(Some(out))
}

/// Ask the user until the free space in `dir` is sufficient.
fn ensure_space(
    dir: &Path,
    needed: u64,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Result<(), OpError> {
    loop {
        let free = free_space(dir).map_err(OpError::io("read", dir))?;
        if free >= needed {
            return Ok(());
        }
        match h.error(&OpError::NoSpace { needed, free }) {
            ErrorChoice::Retry => check(ctl)?,
            _ => return Err(OpError::Stopped),
        }
    }
}

/// Make a temporary file in `dir`, write `data`, set the mode and call
/// `fsync`.
fn write_temp(dir: &Path, data: &[u8], dst: &Path) -> Result<TempGuard, OpError> {
    let (mut f, tmp) = create_temp(dir)?;
    let guard = TempGuard(Some(tmp));
    f.write_all(data).map_err(OpError::io("write", dst))?;
    f.set_permissions(Permissions::from_mode(default_file_mode()))
        .map_err(OpError::io("set the permissions of", dst))?;
    f.sync_all().map_err(OpError::io("sync", dst))?;
    Ok(guard)
}

/// End a job: an error shows to the user and stops the job.
fn finish(result: Result<bool, OpError>, h: &mut dyn Handler) -> Report {
    let mut report = Report::default();
    match result {
        Ok(true) => report.done = 1,
        Ok(false) => report.skipped = 1,
        Err(OpError::Stopped) => report.stopped = true,
        Err(e) => {
            // Each choice ends the job. No target is complete.
            h.error(&e);
            report.stopped = true;
        }
    }
    report
}

/// Split the file `src` into parts of `part_size` bytes in the
/// directory `dest_dir`. Also write the checksum file.
///
/// The job writes all parts and the checksum file to temporary files
/// first. Then it renames the parts and, last, the checksum file. A stop
/// or an error before the renames removes all temporary files. The job
/// does not change `src`. A target that exists gives a conflict
/// question. Skip ends the job without a change.
pub fn run_split(
    src: &Path,
    dest_dir: &Path,
    part_size: u64,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Report {
    let r = split(src, dest_dir, part_size, ctl, h);
    finish(r, h)
}

fn split(
    src: &Path,
    dest_dir: &Path,
    part_size: u64,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Result<bool, OpError> {
    check(ctl)?;
    let name = src
        .file_name()
        .ok_or_else(|| OpError::BadName(src.to_path_buf()))?;
    if !plain_name(name.as_bytes()) {
        return Err(OpError::BadName(src.to_path_buf()));
    }
    let mut from = File::open(src).map_err(OpError::io("read", src))?;
    let meta = from.metadata().map_err(OpError::io("read", src))?;
    if !meta.is_file() {
        return Err(OpError::Special(src.to_path_buf()));
    }
    let size = meta.len();
    let part_size = part_size.max(1);
    let count = part_count(size, part_size);
    if count > MAX_PARTS {
        return Err(OpError::TooManyParts(count));
    }

    let names: Vec<OsString> = (1..=count)
        .map(|i| part_name(name, i))
        .chain(std::iter::once(checksum_name(name)))
        .collect();
    let targets: Vec<PathBuf> = names.iter().map(|n| dest_dir.join(n)).collect();
    let real_src = fs::canonicalize(src).map_err(OpError::io("read", src))?;
    for n in &names {
        if real_join(dest_dir, n)? == real_src {
            return Err(OpError::SameFile(src.to_path_buf()));
        }
    }
    let Some(replace) = ask_conflicts(src, &targets, h)? else {
        return Ok(false);
    };
    ensure_space(dest_dir, size, ctl, h)?;

    let mut progress = Progress {
        bytes_total: size,
        files_total: count as usize,
        current: src.to_path_buf(),
        ..Progress::default()
    };
    h.progress(&progress);
    let mut whole = blake3::Hasher::new();
    let mut guards = Vec::with_capacity(names.len());
    let mut sums = Vec::with_capacity(count as usize);
    let mut buf = vec![0u8; BUFFER];
    for i in 0..count {
        let dst = &targets[i as usize];
        let (mut out, tmp) = create_temp(dest_dir)?;
        guards.push(TempGuard(Some(tmp)));
        let mut left = if i + 1 == count {
            size - part_size * (count - 1)
        } else {
            part_size
        };
        let mut hasher = blake3::Hasher::new();
        while left > 0 {
            check(ctl)?;
            let k = left.min(BUFFER as u64) as usize;
            let got = fill(&mut from, &mut buf[..k], src)?;
            if got == 0 {
                return Err(OpError::SourceChanged(src.to_path_buf()));
            }
            whole.update(&buf[..got]);
            hasher.update(&buf[..got]);
            out.write_all(&buf[..got])
                .map_err(OpError::io("write", dst))?;
            left -= got as u64;
            progress.bytes_done += got as u64;
            h.progress(&progress);
        }
        out.set_permissions(Permissions::from_mode(default_file_mode()))
            .map_err(OpError::io("set the permissions of", dst))?;
        out.sync_all().map_err(OpError::io("sync", dst))?;
        sums.push((names[i as usize].clone(), hasher.finalize()));
        progress.files_done += 1;
        h.progress(&progress);
    }
    if fill(&mut from, &mut buf[..1], src)? != 0 {
        return Err(OpError::SourceChanged(src.to_path_buf()));
    }
    drop(from);

    let sums = Checksums {
        file: (name.to_os_string(), whole.finalize()),
        parts: sums,
    };
    let sum_path = &targets[count as usize];
    guards.push(write_temp(dest_dir, &sums.to_bytes(), sum_path)?);
    check(ctl)?;

    // The checksum file is the last rename. Without it, a combine does
    // not start.
    for ((guard, dst), replace) in guards.iter_mut().zip(&targets).zip(replace) {
        if let Some(tmp) = &guard.0 {
            install(tmp, dst, replace)?;
        }
        guard.disarm();
    }
    sync_dir(dest_dir)?;
    Ok(true)
}

/// Combine the parts in the checksum file `checksum` into one file in
/// the directory `dest_dir`.
///
/// The parts are in the directory of the checksum file. The job writes
/// the target to a temporary file and compares the hash of each part
/// and of the full file. Only when all hashes are correct does it
/// rename the temporary file to the target. A bad hash, a missing part,
/// a stop or an error removes the temporary file. The job does not
/// change the parts and the checksum file.
pub fn run_combine(checksum: &Path, dest_dir: &Path, ctl: &Control, h: &mut dyn Handler) -> Report {
    let r = combine(checksum, dest_dir, ctl, h);
    finish(r, h)
}

fn read_checksums(path: &Path) -> Result<Checksums, OpError> {
    let f = File::open(path).map_err(OpError::io("read", path))?;
    let mut data = Vec::new();
    f.take(MAX_CHECKSUM_FILE + 1)
        .read_to_end(&mut data)
        .map_err(OpError::io("read", path))?;
    if data.len() as u64 > MAX_CHECKSUM_FILE {
        return Err(OpError::ChecksumFile {
            path: path.to_path_buf(),
            reason: "the file is too large",
        });
    }
    Checksums::parse(&data).map_err(|reason| OpError::ChecksumFile {
        path: path.to_path_buf(),
        reason,
    })
}

fn combine(
    checksum: &Path,
    dest_dir: &Path,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Result<bool, OpError> {
    check(ctl)?;
    let sums = read_checksums(checksum)?;
    let dir = match checksum.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let mut parts = Vec::with_capacity(sums.parts.len());
    let mut total = 0u64;
    for (name, _) in &sums.parts {
        let p = dir.join(name);
        match fs::metadata(&p) {
            Ok(m) if m.is_file() => total += m.len(),
            Ok(_) => return Err(OpError::Special(p)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(OpError::MissingPart(p)),
            Err(e) => return Err(OpError::io("read", &p)(e)),
        }
        parts.push(p);
    }
    let target = dest_dir.join(&sums.file.0);
    let real_target = real_join(dest_dir, &sums.file.0)?;
    for p in parts.iter().map(PathBuf::as_path).chain([checksum]) {
        if fs::canonicalize(p).map_err(OpError::io("read", p))? == real_target {
            return Err(OpError::TargetClash(target));
        }
    }
    let Some(replace) = ask_conflicts(checksum, std::slice::from_ref(&target), h)? else {
        return Ok(false);
    };
    ensure_space(dest_dir, total, ctl, h)?;

    let mut progress = Progress {
        bytes_total: total,
        files_total: parts.len(),
        ..Progress::default()
    };
    let (mut out, tmp) = create_temp(dest_dir)?;
    let mut guard = TempGuard(Some(tmp.clone()));
    let mut whole = blake3::Hasher::new();
    let mut buf = vec![0u8; BUFFER];
    for (p, (_, want)) in parts.iter().zip(&sums.parts) {
        progress.current = p.clone();
        h.progress(&progress);
        let mut f = File::open(p).map_err(OpError::io("read", p))?;
        let mut hasher = blake3::Hasher::new();
        loop {
            check(ctl)?;
            let got = fill(&mut f, &mut buf, p)?;
            if got == 0 {
                break;
            }
            whole.update(&buf[..got]);
            hasher.update(&buf[..got]);
            out.write_all(&buf[..got])
                .map_err(OpError::io("write", &target))?;
            progress.bytes_done += got as u64;
            h.progress(&progress);
        }
        if hasher.finalize() != *want {
            return Err(OpError::ChecksumMismatch(p.clone()));
        }
        progress.files_done += 1;
        h.progress(&progress);
    }
    out.set_permissions(Permissions::from_mode(default_file_mode()))
        .map_err(OpError::io("set the permissions of", &target))?;
    out.sync_all().map_err(OpError::io("sync", &target))?;
    drop(out);
    if whole.finalize() != sums.file.1 {
        return Err(OpError::ChecksumMismatch(target));
    }
    check(ctl)?;
    install(&tmp, &target, replace[0])?;
    guard.disarm();
    sync_dir(dest_dir)?;
    Ok(true)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::ops::TEMP_PREFIX;

    #[derive(Default)]
    struct H {
        conflict: Option<ConflictChoice>,
        conflicts: usize,
        errors: Vec<String>,
        /// Stop the job after this number of bytes.
        stop_at: Option<(u64, Control)>,
    }

    impl Handler for H {
        fn progress(&mut self, p: &Progress) {
            if let Some((n, ctl)) = &self.stop_at
                && p.bytes_done >= *n
            {
                ctl.stop();
            }
        }
        fn error(&mut self, e: &OpError) -> ErrorChoice {
            self.errors.push(e.to_string());
            ErrorChoice::Stop
        }
        fn conflict(&mut self, _: &Path, _: &Path) -> ConflictChoice {
            self.conflicts += 1;
            self.conflict.unwrap_or(ConflictChoice::Stop)
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn no_temp(dir: &Path) {
        assert!(
            !names(dir).iter().any(|n| n.starts_with(TEMP_PREFIX)),
            "{:?}",
            names(dir)
        );
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i % 251) as u8).collect()
    }

    /// Make `a.bin` with `n` bytes in `src`, split it into `dst`.
    fn split_file(n: usize, part: u64) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let src_dir = d.path().join("src");
        let dst = d.path().join("dst");
        fs::create_dir(&src_dir).unwrap();
        fs::create_dir(&dst).unwrap();
        let src = src_dir.join("a.bin");
        fs::write(&src, data(n)).unwrap();
        let mut h = H::default();
        let r = run_split(&src, &dst, part, &Control::new(), &mut h);
        assert_eq!(r.done, 1, "{:?}", h.errors);
        (d, src, dst)
    }

    #[test]
    fn parse_size_with_units_and_bases() {
        assert_eq!(parse_size("700", 1024), Ok(700));
        assert_eq!(parse_size("100K", 1024), Ok(102_400));
        assert_eq!(parse_size("100k", 1000), Ok(100_000));
        assert_eq!(parse_size("1M", 1024), Ok(1 << 20));
        assert_eq!(parse_size("1.5 MB", 1000), Ok(1_500_000));
        assert_eq!(parse_size("2MiB", 1024), Ok(2 << 20));
        assert_eq!(parse_size(" 4G ", 1024), Ok(4 << 30));
        assert_eq!(parse_size("4G", 1000), Ok(4_000_000_000));
        assert_eq!(parse_size("1T", 1000), Ok(1_000_000_000_000));
        assert!(parse_size("", 1024).is_err());
        assert!(parse_size("0", 1024).is_err());
        assert!(parse_size("M", 1024).is_err());
        assert!(parse_size("-1M", 1024).is_err());
        assert!(parse_size("1X", 1024).is_err());
        assert!(parse_size("1.2.3K", 1024).is_err());
        assert!(parse_size("99999999999999999999", 1024).is_err());
    }

    #[test]
    fn part_and_checksum_names() {
        let n = OsStr::new("disk.img");
        assert_eq!(part_name(n, 1), "disk.img.001");
        assert_eq!(part_name(n, 42), "disk.img.042");
        assert_eq!(part_name(n, 1234), "disk.img.1234");
        assert_eq!(checksum_name(n), "disk.img.blake3");
        assert_eq!(
            checksum_for(Path::new("/x/disk.img.002")),
            Some(PathBuf::from("/x/disk.img.blake3"))
        );
        assert_eq!(
            checksum_for(Path::new("/x/disk.img.blake3")),
            Some(PathBuf::from("/x/disk.img.blake3"))
        );
        assert_eq!(checksum_for(Path::new("/x/disk.img")), None);
        assert_eq!(checksum_for(Path::new("/x/a.12")), None);
        assert_eq!(checksum_for(Path::new("/x/.001")), None);
        assert_eq!(part_count(0, 10), 1);
        assert_eq!(part_count(10, 10), 1);
        assert_eq!(part_count(11, 10), 2);
    }

    #[test]
    fn checksum_file_round_trip_and_errors() {
        let h = blake3::hash(b"x");
        let c = Checksums {
            file: ("a".into(), h),
            parts: vec![("a.001".into(), h)],
        };
        assert_eq!(Checksums::parse(&c.to_bytes()), Ok(c));
        assert!(Checksums::parse(b"").is_err());
        let bad = format!("{}  ../a\n{}  a.001\n", h.to_hex(), h.to_hex());
        assert!(Checksums::parse(bad.as_bytes()).is_err());
        let one = format!("{}  a\n", h.to_hex());
        assert!(Checksums::parse(one.as_bytes()).is_err());
    }

    #[test]
    fn split_and_combine_give_the_same_file() {
        let (d, src, dst) = split_file(2_500_000, 1_000_000);
        assert_eq!(
            names(&dst),
            ["a.bin.001", "a.bin.002", "a.bin.003", "a.bin.blake3"]
        );
        assert_eq!(fs::metadata(dst.join("a.bin.003")).unwrap().len(), 500_000);
        assert_eq!(fs::read(&src).unwrap(), data(2_500_000));
        let text = fs::read_to_string(dst.join("a.bin.blake3")).unwrap();
        assert!(text.starts_with(&format!("{}  a.bin\n", blake3::hash(&data(2_500_000)))));

        let out = d.path().join("out");
        fs::create_dir(&out).unwrap();
        let mut h = H::default();
        let r = run_combine(&dst.join("a.bin.blake3"), &out, &Control::new(), &mut h);
        assert_eq!(r.done, 1, "{:?}", h.errors);
        assert_eq!(fs::read(out.join("a.bin")).unwrap(), data(2_500_000));
        no_temp(&out);
        no_temp(&dst);
    }

    #[test]
    fn split_of_an_empty_file_gives_one_part() {
        let (_d, _src, dst) = split_file(0, 100);
        assert_eq!(names(&dst), ["a.bin.001", "a.bin.blake3"]);
    }

    #[test]
    fn stop_in_split_leaves_no_files_and_the_source() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.bin");
        fs::write(&src, data(3_000_000)).unwrap();
        let dst = d.path().join("dst");
        fs::create_dir(&dst).unwrap();
        let ctl = Control::new();
        let mut h = H {
            stop_at: Some((1_500_000, ctl.clone())),
            ..H::default()
        };
        let r = run_split(&src, &dst, 1_000_000, &ctl, &mut h);
        assert!(r.stopped);
        assert!(names(&dst).is_empty(), "{:?}", names(&dst));
        assert_eq!(fs::read(&src).unwrap(), data(3_000_000));
    }

    #[test]
    fn stop_in_combine_leaves_no_target() {
        let (d, _src, dst) = split_file(3_000_000, 1_000_000);
        let out = d.path().join("out");
        fs::create_dir(&out).unwrap();
        let ctl = Control::new();
        let mut h = H {
            stop_at: Some((1_500_000, ctl.clone())),
            ..H::default()
        };
        let r = run_combine(&dst.join("a.bin.blake3"), &out, &ctl, &mut h);
        assert!(r.stopped);
        assert!(names(&out).is_empty());
        assert_eq!(names(&dst).len(), 4);
    }

    #[test]
    fn bad_part_gives_an_error_and_no_target() {
        let (d, _src, dst) = split_file(2_000, 1_000);
        let part = dst.join("a.bin.002");
        let mut bytes = fs::read(&part).unwrap();
        bytes[10] ^= 1;
        fs::write(&part, &bytes).unwrap();
        let out = d.path().join("out");
        fs::create_dir(&out).unwrap();
        let mut h = H::default();
        let r = run_combine(&dst.join("a.bin.blake3"), &out, &Control::new(), &mut h);
        assert!(r.stopped);
        assert_eq!(h.errors.len(), 1);
        assert!(h.errors[0].contains("a.bin.002"), "{:?}", h.errors);
        assert!(names(&out).is_empty());
        assert_eq!(fs::read(&part).unwrap(), bytes);
    }

    #[test]
    fn bad_full_hash_gives_an_error_and_no_target() {
        let (d, _src, dst) = split_file(2_000, 1_000);
        let sum = dst.join("a.bin.blake3");
        let text = fs::read_to_string(&sum).unwrap();
        let wrong = blake3::hash(b"other").to_hex().to_string();
        fs::write(&sum, format!("{wrong}{}", &text[64..])).unwrap();
        let out = d.path().join("out");
        fs::create_dir(&out).unwrap();
        let mut h = H::default();
        let r = run_combine(&sum, &out, &Control::new(), &mut h);
        assert!(r.stopped);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert!(names(&out).is_empty());
    }

    #[test]
    fn missing_part_gives_an_error() {
        let (d, _src, dst) = split_file(3_000, 1_000);
        fs::remove_file(dst.join("a.bin.003")).unwrap();
        let out = d.path().join("out");
        fs::create_dir(&out).unwrap();
        let mut h = H::default();
        let r = run_combine(&dst.join("a.bin.blake3"), &out, &Control::new(), &mut h);
        assert!(r.stopped);
        assert!(h.errors[0].contains("a.bin.003"), "{:?}", h.errors);
        assert!(names(&out).is_empty());
    }

    #[test]
    fn split_conflict_skip_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.bin");
        fs::write(&src, data(2_000)).unwrap();
        let dst = d.path().join("dst");
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join("a.bin.002"), b"old").unwrap();
        let mut h = H {
            conflict: Some(ConflictChoice::Skip),
            ..H::default()
        };
        let r = run_split(&src, &dst, 1_000, &Control::new(), &mut h);
        assert_eq!(r.skipped, 1);
        assert_eq!(h.conflicts, 1);
        assert_eq!(names(&dst), ["a.bin.002"]);
        assert_eq!(fs::read(dst.join("a.bin.002")).unwrap(), b"old");
    }

    #[test]
    fn split_conflict_overwrite_replaces_the_part() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.bin");
        fs::write(&src, data(2_000)).unwrap();
        let dst = d.path().join("dst");
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join("a.bin.002"), b"old").unwrap();
        let mut h = H {
            conflict: Some(ConflictChoice::Overwrite),
            ..H::default()
        };
        let r = run_split(&src, &dst, 1_000, &Control::new(), &mut h);
        assert_eq!(r.done, 1);
        assert_eq!(
            fs::read(dst.join("a.bin.002")).unwrap(),
            &data(2_000)[1_000..]
        );
        no_temp(&dst);
    }

    #[test]
    fn combine_conflict_stop_keeps_the_old_target() {
        let (d, _src, dst) = split_file(2_000, 1_000);
        let out = d.path().join("out");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("a.bin"), b"old").unwrap();
        let mut h = H::default();
        let r = run_combine(&dst.join("a.bin.blake3"), &out, &Control::new(), &mut h);
        assert!(r.stopped);
        assert_eq!(fs::read(out.join("a.bin")).unwrap(), b"old");
        no_temp(&out);
    }

    #[test]
    fn split_into_the_same_directory_keeps_the_source() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.bin");
        fs::write(&src, data(2_000)).unwrap();
        let mut h = H::default();
        let r = run_split(&src, d.path(), 1_500, &Control::new(), &mut h);
        assert_eq!(r.done, 1, "{:?}", h.errors);
        assert_eq!(fs::read(&src).unwrap(), data(2_000));
        assert_eq!(
            names(d.path()),
            ["a.bin", "a.bin.001", "a.bin.002", "a.bin.blake3"]
        );
    }

    #[test]
    fn combine_cannot_write_onto_a_part() {
        let (_d, _src, dst) = split_file(2_000, 1_000);
        let sum = dst.join("a.bin.blake3");
        let text = fs::read_to_string(&sum).unwrap();
        let first = text.lines().next().unwrap();
        let text = text.replacen(first, &format!("{}  a.bin.001", &first[..64]), 1);
        fs::write(&sum, text).unwrap();
        let mut h = H::default();
        let r = run_combine(&sum, &dst, &Control::new(), &mut h);
        assert!(r.stopped);
        assert_eq!(fs::metadata(dst.join("a.bin.001")).unwrap().len(), 1_000);
    }

    #[test]
    fn too_many_parts_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a");
        fs::write(&src, data(10_000)).unwrap();
        let mut h = H::default();
        let r = run_split(&src, d.path(), 1, &Control::new(), &mut h);
        assert!(r.stopped);
        assert_eq!(names(d.path()), ["a"]);
    }
}
