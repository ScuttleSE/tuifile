//! Read access to archives through external tools.
//!
//! The tools are `7z` (or `7zz`, `7za`), `bsdtar` and `unrar`. The code
//! runs a tool to list the members. It runs the tool again to read the
//! content of one member. It never uses a shell.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use super::Format;
use super::index::{Builder, Info, Loc, S_DIR, S_FILE, S_LINK, Source, kind_from_mode, normalize};
use crate::entry::EntryKind;

/// The kind of an external tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolKind {
    SevenZip,
    Bsdtar,
    Unrar,
}

/// An external tool and its path.
#[derive(Debug, Clone)]
pub(crate) struct Tool {
    pub(crate) kind: ToolKind,
    pub(crate) path: PathBuf,
}

struct Tools {
    sevenzip: Option<PathBuf>,
    bsdtar: Option<PathBuf>,
    unrar: Option<PathBuf>,
}

fn is_exec(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn find_in(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    // An empty or relative entry of `PATH` means the current directory.
    // The program does not run a file from there.
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(name))
        .find(|p| is_exec(p))
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    find_in(name, &std::env::var_os("PATH")?)
}

fn tools() -> &'static Tools {
    static TOOLS: OnceLock<Tools> = OnceLock::new();
    TOOLS.get_or_init(|| Tools {
        sevenzip: ["7z", "7zz", "7za"].iter().find_map(|n| find_in_path(n)),
        bsdtar: find_in_path("bsdtar"),
        unrar: find_in_path("unrar"),
    })
}

/// The tools that can read `format`, in order of preference.
fn candidates(format: Format) -> Vec<Tool> {
    let t = tools();
    let mut out = Vec::new();
    if let Some(p) = &t.sevenzip {
        out.push(Tool {
            kind: ToolKind::SevenZip,
            path: p.clone(),
        });
    }
    if let Some(p) = &t.bsdtar {
        out.push(Tool {
            kind: ToolKind::Bsdtar,
            path: p.clone(),
        });
    }
    if format == Format::Rar
        && let Some(p) = &t.unrar
    {
        out.push(Tool {
            kind: ToolKind::Unrar,
            path: p.clone(),
        });
    }
    out
}

/// The message for the user when no tool can read `format`.
pub(crate) fn missing_tool_message(format: Format) -> String {
    if format == Format::Rar {
        "Install 7z, bsdtar or unrar to read rar archives".to_string()
    } else {
        format!("Install 7z or bsdtar to read {} archives", format.name())
    }
}

/// A member that a tool listed. The name is the name that the tool shows.
pub(crate) struct Item {
    pub(crate) name: Vec<u8>,
    pub(crate) info: Info,
}

fn status_text(out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let text = text.trim();
    if text.is_empty() {
        format!("the tool stopped with {}", out.status)
    } else {
        text.chars().take(300).collect()
    }
}

fn run(cmd: &mut Command) -> Result<Output, String> {
    cmd.stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cmd.get_program().to_string_lossy()))
}

fn locale(cmd: &mut Command) -> &mut Command {
    cmd.env("LC_ALL", "C.UTF-8")
}

/// List the members of the archive at `path` with `tool`.
pub(crate) fn list_tool(tool: &Tool, path: &Path) -> Result<Vec<Item>, String> {
    match tool.kind {
        ToolKind::SevenZip => {
            let out = run(Command::new(&tool.path)
                .args(["l", "-slt", "-ba", "-bd", "-sccUTF-8", "--"])
                .arg(path))?;
            let items = parse_7z(&out.stdout);
            let fatal = out.status.code().is_none_or(|c| c >= 2);
            if fatal || (!out.status.success() && items.is_empty()) {
                return Err(status_text(&out));
            }
            Ok(items)
        }
        ToolKind::Bsdtar => {
            let out = run(locale(&mut Command::new(&tool.path)).arg("-tvf").arg(path))?;
            if !out.status.success() {
                return Err(status_text(&out));
            }
            Ok(parse_bsdtar(&out.stdout))
        }
        ToolKind::Unrar => {
            let out = run(Command::new(&tool.path)
                .args(["lt", "-c-", "-p-", "--"])
                .arg(path))?;
            if !out.status.success() {
                return Err(status_text(&out));
            }
            Ok(parse_unrar(&out.stdout))
        }
    }
}

/// Add the members of the archive to the builder.
pub(crate) fn list(source: &Source, format: Format, b: &mut Builder) -> Result<(), String> {
    let tools = candidates(format);
    if tools.is_empty() {
        return Err(missing_tool_message(format));
    }
    let path = source.tool_path();
    let mut last = String::new();
    for tool in tools {
        match list_tool(&tool, &path) {
            Ok(items) => {
                for item in items {
                    if let Some(p) = normalize(&item.name) {
                        let loc = Loc::External {
                            tool: tool.clone(),
                            name: OsString::from_vec(item.name),
                        };
                        b.add(p, item.info, loc)?;
                    }
                }
                return Ok(());
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Escape the characters that bsdtar uses as pattern characters.
fn escape_pattern(name: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len());
    for &c in name {
        if matches!(c, b'*' | b'?' | b'[' | b'\\') {
            out.push(b'\\');
        }
        out.push(c);
    }
    out
}

/// Write the content of one member to `w`.
pub(crate) fn extract(
    source: &Source,
    tool: &Tool,
    name: &OsStr,
    w: &mut dyn Write,
) -> io::Result<()> {
    let path = source.tool_path();
    let mut cmd = Command::new(&tool.path);
    match tool.kind {
        ToolKind::SevenZip => {
            cmd.args(["x", "-so", "-bd", "-sccUTF-8", "-spd", "--"])
                .arg(&path)
                .arg(name);
        }
        ToolKind::Bsdtar => {
            locale(&mut cmd)
                .arg("-xOf")
                .arg(&path)
                .arg("--")
                .arg(OsString::from_vec(escape_pattern(name.as_bytes())));
        }
        ToolKind::Unrar => {
            cmd.args(["p", "-inul", "-p-", "--"]).arg(&path).arg(name);
        }
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stderr = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(mut e) = stderr {
            let _ = (&mut e).take(64 * 1024).read_to_end(&mut text);
            let _ = io::copy(&mut e, &mut io::sink());
        }
        text
    });
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("no output pipe"))?;
    let mut buf = vec![0u8; 64 * 1024];
    let copied = loop {
        match stdout.read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(e) = w.write_all(&buf[..n]) {
                    break Err(e);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => break Err(e),
        }
    };
    if copied.is_err() {
        let _ = child.kill();
    }
    drop(stdout);
    let status = child.wait()?;
    let text = reader.join().unwrap_or_default();
    copied?;
    if status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&text);
    let text = text.trim();
    Err(io::Error::other(if text.is_empty() {
        format!("the tool stopped with {status}")
    } else {
        text.chars().take(300).collect::<String>()
    }))
}

fn perm_default(kind: EntryKind) -> u32 {
    if kind == EntryKind::Dir { 0o755 } else { 0o644 }
}

/// Read the mode from a text like `drwxr-xr-x`. The result has the type bits.
fn parse_mode(s: &[u8]) -> Option<u32> {
    if !(s.len() == 10 || (s.len() == 11 && matches!(s[10], b'+' | b'@' | b'.'))) {
        return None;
    }
    let mut mode = match s[0] {
        b'-' => S_FILE,
        b'd' => S_DIR,
        b'l' => S_LINK,
        b'p' => 0o010000,
        b'c' => 0o020000,
        b'b' => 0o060000,
        b's' => 0o140000,
        _ => return None,
    };
    for i in 0..9 {
        let c = s[1 + i];
        let bit = 0o400 >> i;
        let (letter, special) = match i % 3 {
            0 => (b'r', 0),
            1 => (b'w', 0),
            _ => (b'x', [0o4000, 0o2000, 0o1000][i / 3]),
        };
        if c == b'-' {
            continue;
        } else if c == letter {
            mode |= bit;
        } else if i % 3 == 2 && matches!(c, b's' | b't') {
            mode |= bit | special;
        } else if i % 3 == 2 && matches!(c, b'S' | b'T') {
            mode |= special;
        } else {
            return None;
        }
    }
    Some(mode)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn num(b: &[u8]) -> Option<i64> {
    std::str::from_utf8(b).ok()?.trim().parse().ok()
}

/// Read a time like `2026-10-30 15:04:49`. A fraction is ignored.
fn parse_datetime(s: &[u8]) -> i64 {
    let date = s.get(..10).unwrap_or_default();
    let mut it = date.split(|&c| c == b'-');
    let (Some(y), Some(m), Some(d)) = (
        it.next().and_then(num),
        it.next().and_then(num),
        it.next().and_then(num),
    ) else {
        return 0;
    };
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return 0;
    }
    let mut secs = days_from_civil(y, m, d) * 86_400;
    if let Some(time) = s.get(11..19) {
        let mut t = time.split(|&c| c == b':');
        if let (Some(h), Some(mi), Some(se)) = (
            t.next().and_then(num),
            t.next().and_then(num),
            t.next().and_then(num),
        ) && (0..=24).contains(&h)
            && (0..=60).contains(&mi)
            && (0..=61).contains(&se)
        {
            secs += h * 3600 + mi * 60 + se;
        }
    }
    secs
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Read a date of `ls` style: `Oct 30 15:04` or `Oct 30  2020`.
fn parse_ls_date(month: &[u8], day: &[u8], third: &[u8], now: i64) -> i64 {
    const MONTHS: [&[u8]; 12] = [
        b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov",
        b"Dec",
    ];
    let Some(m) = MONTHS.iter().position(|x| *x == month) else {
        return 0;
    };
    let (m, Some(d)) = (m as i64 + 1, num(day).filter(|d| (1..=31).contains(d))) else {
        return 0;
    };
    if let Some(colon) = third.iter().position(|&c| c == b':') {
        let h = num(&third[..colon]).filter(|h| (0..=24).contains(h));
        let mi = num(&third[colon + 1..]).filter(|m| (0..=60).contains(m));
        let secs = h.unwrap_or(0) * 3600 + mi.unwrap_or(0) * 60;
        let guess = 1970 + now / 31_556_952;
        (guess - 1..=guess + 1)
            .map(|y| days_from_civil(y, m, d) * 86_400 + secs)
            .filter(|&t| t <= now + 86_400)
            .max()
            .unwrap_or(0)
    } else {
        num(third)
            .filter(|y| (1..=9999).contains(y))
            .map_or(0, |y| days_from_civil(y, m, d) * 86_400)
    }
}

fn lines(out: &[u8]) -> impl Iterator<Item = &[u8]> {
    out.split(|&c| c == b'\n')
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
}

fn split_key(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let pos = line.windows(2).position(|w| w == b" =")?;
    let value = &line[pos + 2..];
    Some((&line[..pos], value.strip_prefix(b" ").unwrap_or(value)))
}

#[derive(Default)]
struct Block {
    path: Option<Vec<u8>>,
    size: u64,
    mtime: i64,
    mode: Option<u32>,
    dir: bool,
    link: Vec<u8>,
}

impl Block {
    fn into_item(self) -> Option<Item> {
        let name = self.path?;
        let kind = match self.mode {
            Some(m) => kind_from_mode(m),
            None if !self.link.is_empty() => EntryKind::Symlink,
            None if self.dir => EntryKind::Dir,
            None => EntryKind::File,
        };
        let kind = if self.dir && kind == EntryKind::File {
            EntryKind::Dir
        } else {
            kind
        };
        let perm = self.mode.map_or(perm_default(kind), |m| m & 0o7777);
        let link = (kind == EntryKind::Symlink && !self.link.is_empty()).then_some(self.link);
        Some(Item {
            name,
            info: Info {
                kind,
                size: self.size,
                mtime: self.mtime,
                perm,
                link,
            },
        })
    }
}

/// Read the output of `7z l -slt -ba`.
fn parse_7z(out: &[u8]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut cur = Block::default();
    for line in lines(out) {
        if line.is_empty() {
            items.extend(std::mem::take(&mut cur).into_item());
            continue;
        }
        let Some((key, value)) = split_key(line) else {
            continue;
        };
        match key {
            b"Path" => {
                if cur.path.is_some() {
                    items.extend(std::mem::take(&mut cur).into_item());
                }
                cur.path = Some(value.to_vec());
            }
            b"Size" => cur.size = num(value).map_or(0, |n| n.max(0) as u64),
            b"Modified" => cur.mtime = parse_datetime(value),
            b"Folder" => cur.dir = value == b"+",
            b"Symbolic Link" => cur.link = value.to_vec(),
            b"Mode" | b"Attributes" => {
                for tok in value.split(|&c| c == b' ') {
                    if let Some(m) = parse_mode(tok) {
                        cur.mode = Some(m);
                    } else if key == b"Attributes" && tok.contains(&b'D') {
                        cur.dir = true;
                    }
                }
            }
            _ => {}
        }
    }
    items.extend(cur.into_item());
    items
}

fn next_token(s: &[u8]) -> Option<(&[u8], &[u8])> {
    let start = s.iter().position(|&c| c != b' ')?;
    let s = &s[start..];
    let end = s.iter().position(|&c| c == b' ').unwrap_or(s.len());
    Some((&s[..end], &s[end..]))
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn parse_bsdtar_line(line: &[u8], now: i64) -> Option<Item> {
    let (mode, rest) = next_token(line)?;
    let mode = parse_mode(mode)?;
    let (_links, rest) = next_token(rest)?;
    let (_owner, rest) = next_token(rest)?;
    let (_group, rest) = next_token(rest)?;
    let (mut size, mut rest) = next_token(rest)?;
    if size.ends_with(b",") {
        (size, rest) = next_token(rest)?;
    }
    let (month, rest) = next_token(rest)?;
    let (day, rest) = next_token(rest)?;
    let (third, rest) = next_token(rest)?;
    let rest = rest.strip_prefix(b" ")?;
    let kind = kind_from_mode(mode);
    let (name, link) = if kind == EntryKind::Symlink {
        match find_sub(rest, b" -> ") {
            Some(p) => (&rest[..p], Some(rest[p + 4..].to_vec())),
            None => (rest, None),
        }
    } else {
        match find_sub(rest, b" link to ") {
            Some(p) => (&rest[..p], None),
            None => (rest, None),
        }
    };
    Some(Item {
        name: name.to_vec(),
        info: Info {
            kind,
            size: num(size).map_or(0, |n| n.max(0) as u64),
            mtime: parse_ls_date(month, day, third, now),
            perm: mode & 0o7777,
            link,
        },
    })
}

/// Read the output of `bsdtar -tvf`.
fn parse_bsdtar(out: &[u8]) -> Vec<Item> {
    let now = now_secs();
    lines(out)
        .filter_map(|l| parse_bsdtar_line(l, now))
        .collect()
}

/// Read the output of `unrar lt`.
fn parse_unrar(out: &[u8]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut cur = Block::default();
    for line in lines(out) {
        let Some(pos) = line.windows(2).position(|w| w == b": ") else {
            continue;
        };
        let (key, value) = (&line[..pos], &line[pos + 2..]);
        match key {
            b"Name" => {
                items.extend(std::mem::take(&mut cur).into_item());
                cur.path = Some(value.to_vec());
            }
            b"Type" => cur.dir = value == b"Directory",
            b"Size" => cur.size = num(value).map_or(0, |n| n.max(0) as u64),
            b"mtime" => cur.mtime = parse_datetime(value),
            b"Attributes" => cur.mode = parse_mode(value.trim_ascii()),
            _ => {}
        }
    }
    items.extend(cur.into_item());
    items
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn path_search_skips_relative_and_empty_entries() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("my-tool");
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let abs = std::env::join_paths([dir.path()]).unwrap();
        assert_eq!(find_in("my-tool", &abs), Some(file));
        let rel = std::ffi::OsStr::new(":.:bin");
        assert_eq!(find_in("my-tool", rel), None);
        assert_eq!(find_in("sh", rel), None);
    }
    use std::collections::BTreeMap;

    #[test]
    fn missing_tool_texts() {
        assert_eq!(
            missing_tool_message(Format::Rar),
            "Install 7z, bsdtar or unrar to read rar archives"
        );
        assert_eq!(
            missing_tool_message(Format::Iso),
            "Install 7z or bsdtar to read iso archives"
        );
    }

    #[test]
    fn modes() {
        assert_eq!(parse_mode(b"drwxr-xr-x"), Some(S_DIR | 0o755));
        assert_eq!(parse_mode(b"-rwsr-xr-t"), Some(S_FILE | 0o4755 | 0o1000));
        assert_eq!(parse_mode(b"lrwxrwxrwx+"), Some(S_LINK | 0o777));
        assert_eq!(parse_mode(b"A"), None);
        assert_eq!(parse_mode(b"hello"), None);
    }

    #[test]
    fn datetime() {
        assert_eq!(parse_datetime(b"1970-01-02 00:00:01.5"), 86_401);
        assert_eq!(parse_datetime(b"2000-03-01"), 951_868_800);
        assert_eq!(parse_datetime(b""), 0);
        assert_eq!(parse_ls_date(b"Mar", b"1", b"2000", 0), 951_868_800);
    }

    #[test]
    fn bsdtar_lines() {
        let out = b"drwxr-xr-x  2 1000   1000        0 Oct 30 15:04 d\n\
lrwxrwxrwx  1 1000   1000        7 Oct 30 15:04 d/l -> a b.txt\n\
-rw-r--r--  1 1000   1000        3 Oct 30  2020 d/a b.txt\n";
        let items = parse_bsdtar(out);
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].info.link.as_deref(), Some(&b"a b.txt"[..]));
        assert_eq!(items[2].name, b"d/a b.txt");
        assert_eq!(items[2].info.size, 3);
        assert_eq!(items[2].info.perm, 0o644);
    }

    #[test]
    fn sevenzip_blocks() {
        let out = b"Path = d\nFolder = +\nSize = 0\nModified = 2026-10-30 15:04:49\n\
Mode = drwxr-xr-x\n\nPath = d/a b.txt\nFolder = -\nSize = 3\n\
Attributes = A -rw-r--r--\nSymbolic Link = \n\nPath = w.txt\nAttributes = A\nSize = 1\n";
        let items = parse_7z(out);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].info.kind, EntryKind::Dir);
        assert_eq!(items[1].info.perm, 0o644);
        assert_eq!(items[2].info.kind, EntryKind::File);
    }

    #[test]
    fn malformed_listing_lines() {
        let long = "x".repeat(100_000);
        let table: Vec<&[u8]> = vec![
            b"",
            b" ",
            b"\xff\xfe\xfd",
            b"drwxr-xr-x",
            b"drwxr-xr-x  2",
            b"drwxr-xr-x  2 a b",
            b"drwxr-xr-x  2 a b 5 Oct",
            b"drwxr-xr-x  2 a b 5 Oct 30",
            b"drwxr-xr-x  2 a b 5 Oct 30 15:04",
            b"drwxr-xr-x  2 a b 5 Oct 30 15:04 ",
            b"-rw-r--r--  1 a b 99999999999999999999999 Oct 99999999999999999999 99999999999999999999:5 f",
            b"-rw-r--r--  1 a b 5 Oct 30 :: f",
            b"-rw-r--r--  1 a b 5 Oct 1 99999999999999999999 f",
            b"-rw-r--r--  1 a b 5 Oct 1 -9223372036854775808 f",
            b"lrwxrwxrwx  1 a b 5 Oct 30 15:04 l ->",
            b"lrwxrwxrwx  1 a b 5 Oct 30 15:04 l -> ",
            b"brw-r--r--  1 a b 8, 1 Oct 30 15:04 dev",
            b"brw-r--r--  1 a b 8,",
            b"\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff \xff \xff",
            b"Path = ",
            b" = ",
            b"=",
            b"Name: ",
            b": ",
            b"mtime: 99999999999999999999-99-99 99:99:99",
            b"Attributes: \xff",
            b"Path = \xff\xfe\nSize = \xff\nModified = \xff\nMode = \xff",
            b"Path = a\nModified = -9999999999-1-1 00:00:00\n",
            b"Path = a\nModified = 2026-10-30 99999999999:99999999999:99999999999\n",
        ];
        for line in &table {
            let _ = parse_bsdtar(line);
            let _ = parse_7z(line);
            let _ = parse_unrar(line);
        }
        let _ = parse_bsdtar(long.as_bytes());
        let _ = parse_7z(format!("Path = {long}").as_bytes());
        let _ = parse_unrar(format!("Name: {long}").as_bytes());
        let (m, d, t) = (&b"Oct"[..], &b"99999999999999"[..], &b"2020"[..]);
        assert_eq!(parse_ls_date(m, d, t, 0), 0);
        assert_eq!(parse_ls_date(b"Oct", b"1", b"99999999999999", 0), 0);
        assert_eq!(parse_datetime(b"99999999-1-1"), 0);
    }

    #[test]
    fn listing_names_are_normalized() {
        // The builder gets only names that `normalize` accepts.
        let out = b"Path = ../x\n\nPath = /abs/y\n\nPath = a/../../z\n\nPath = ok/f\n";
        let ok: Vec<_> = parse_7z(out)
            .into_iter()
            .filter_map(|i| normalize(&i.name))
            .collect();
        assert_eq!(ok, vec![PathBuf::from("/abs/y"), PathBuf::from("/ok/f")]);
    }

    type Tree = BTreeMap<PathBuf, (bool, u64)>;

    fn tree(items: Vec<Item>) -> Tree {
        items
            .into_iter()
            .filter_map(|i| {
                let dir = i.info.kind == EntryKind::Dir;
                let size = if i.info.kind == EntryKind::File {
                    i.info.size
                } else {
                    0
                };
                normalize(&i.name).map(|p| (p, (dir, size)))
            })
            .collect()
    }

    #[test]
    fn tools_give_the_same_tree() {
        let t = tools();
        let (Some(z), Some(b)) = (&t.sevenzip, &t.bsdtar) else {
            eprintln!("skipped: 7z or bsdtar is not installed");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(src.join("d/sub")).unwrap();
        std::fs::write(src.join("d/a b.txt"), b"abc").unwrap();
        std::fs::write(src.join("d/sub/x*.txt"), b"12345").unwrap();
        let arc = dir.path().join("t.cpio");
        let ok = Command::new(b)
            .args(["--format=cpio", "-cf"])
            .arg(&arc)
            .arg("-C")
            .arg(&src)
            .arg("d")
            .status()
            .is_ok_and(|s| s.success());
        assert!(ok);
        let seven = Tool {
            kind: ToolKind::SevenZip,
            path: z.clone(),
        };
        let bsd = Tool {
            kind: ToolKind::Bsdtar,
            path: b.clone(),
        };
        let a = tree(list_tool(&seven, &arc).unwrap());
        let c = tree(list_tool(&bsd, &arc).unwrap());
        assert_eq!(a.len(), 4);
        assert_eq!(a, c);
    }
}
