//! Search for files in a directory tree.
//!
//! [`run`] walks a local tree in a blocking call. Run it in a background
//! thread. [`run_vfs`] walks a tree in a different VFS, for example an
//! archive or a server. The two functions send the results in batches
//! to a sink. A stop flag stops the search. [`FuzzyFilter`] does the
//! fuzzy match of the result window and of the quick filter.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use tokio::io::AsyncReadExt;

use crate::config::pattern_set;
use crate::entry::{Entry, EntryKind};
use crate::location::Location;

/// The maximum number of hits in one batch.
pub const MAX_BATCH: usize = 256;
/// The maximum time in milliseconds that a hit waits for its batch.
pub const FLUSH_MS: u64 = 50;
/// The default size of a read block in bytes.
pub const DEFAULT_BLOCK: usize = 64 * 1024;

/// The parameters of a search.
#[derive(Debug, Clone)]
pub struct FindSpec {
    /// The directory where the search starts.
    pub start: PathBuf,
    /// The name patterns. A `;` separates the patterns. An empty text
    /// matches all names.
    pub names: String,
    /// The text in the content of the file. Empty text matches all
    /// files. Lower-case text ignores the case of ASCII letters.
    pub text: String,
    /// True when `text` is hexadecimal bytes, for example `7f 45 4c 46`.
    pub hex: bool,
    /// True to find the files that do not contain the text.
    pub without_text: bool,
    /// The maximum depth. The entries in the start directory have the
    /// depth 1. `None` has no limit.
    pub max_depth: Option<usize>,
    /// The filters for the size, the age and the permissions.
    pub filter: EntryFilter,
    /// The size of a read block in bytes.
    pub block_size: usize,
}

impl FindSpec {
    /// Make a spec that finds all entries below `start`.
    pub fn new(start: impl Into<PathBuf>) -> Self {
        Self {
            start: start.into(),
            names: "*".to_string(),
            text: String::new(),
            hex: false,
            without_text: false,
            max_depth: None,
            filter: EntryFilter::default(),
            block_size: DEFAULT_BLOCK,
        }
    }
}

/// The filters for the metadata of an entry. A filter with the value
/// `None` matches all entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryFilter {
    /// The size must be more than this number of bytes.
    pub larger: Option<u64>,
    /// The size must be less than this number of bytes.
    pub smaller: Option<u64>,
    /// The entry must be newer than this age.
    pub newer: Option<Duration>,
    /// The entry must be older than this age.
    pub older: Option<Duration>,
    /// The permissions must match this pattern.
    pub perms: Option<PermPattern>,
}

impl EntryFilter {
    /// Return true when the filter has no condition.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Return true when the entry matches all conditions. A size
    /// condition matches only regular files. `now` is the time of the
    /// start of the search.
    pub fn matches(
        &self,
        kind: EntryKind,
        size: u64,
        mtime: SystemTime,
        mode: u32,
        now: SystemTime,
    ) -> bool {
        if (self.larger.is_some() || self.smaller.is_some()) && kind != EntryKind::File {
            return false;
        }
        if self.larger.is_some_and(|n| size <= n) || self.smaller.is_some_and(|n| size >= n) {
            return false;
        }
        let age = now.duration_since(mtime).unwrap_or(Duration::ZERO);
        if self.newer.is_some_and(|a| age >= a) || self.older.is_some_and(|a| age <= a) {
            return false;
        }
        self.perms.as_ref().is_none_or(|p| p.matches(mode))
    }
}

/// A pattern for the permission bits. It has nine characters in the
/// form of `ls`, for example `rwxr-x---`. The character `?` matches
/// all values. Three octal digits, for example `755`, are also correct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermPattern {
    /// The bits that the pattern examines.
    mask: u32,
    /// The value of these bits.
    value: u32,
}

impl PermPattern {
    /// Parse a pattern. Give an error text for a bad pattern.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.len() == 3 && text.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
            let value = u32::from_str_radix(text, 8).map_err(|e| e.to_string())?;
            return Ok(Self { mask: 0o777, value });
        }
        let chars: Vec<char> = text.chars().collect();
        if chars.len() != 9 {
            return Err(format!(
                "Permissions \"{text}\": use 9 characters, for example rwxr-x--- or ??x??????, or 3 octal digits"
            ));
        }
        let (mut mask, mut value) = (0, 0);
        for (i, c) in chars.iter().enumerate() {
            let bit = 1 << (8 - i);
            let letter = ['r', 'w', 'x'][i % 3];
            match *c {
                '?' => {}
                '-' => mask |= bit,
                c if c == letter => {
                    mask |= bit;
                    value |= bit;
                }
                c => {
                    return Err(format!(
                        "Permissions \"{text}\": the character {c} is not correct at position {}",
                        i + 1
                    ));
                }
            }
        }
        Ok(Self { mask, value })
    }

    /// Return true when the permission bits of `mode` match.
    pub fn matches(&self, mode: u32) -> bool {
        mode & self.mask == self.value
    }
}

/// Parse a size filter, for example `>10K <2M`. The units K, M, G and T
/// use the base of [`crate::size::base`]. Give the limits `(larger,
/// smaller)`.
pub fn parse_size_filter(text: &str) -> Result<(Option<u64>, Option<u64>), String> {
    let base = u64::from(crate::size::base());
    parse_limits(text, "Size", |n| {
        let (digits, unit) = split_unit(n);
        let value: u64 = digits.parse().map_err(|_| ())?;
        let factor = match unit {
            "" | "B" | "b" => 1,
            "K" | "k" => base,
            "M" | "m" => base.pow(2),
            "G" | "g" => base.pow(3),
            "T" | "t" => base.pow(4),
            _ => return Err(()),
        };
        value.checked_mul(factor).ok_or(())
    })
}

/// Parse an age filter, for example `<7d` or `>1y`. The units are `s`,
/// `m` (minutes), `h`, `d`, `w` and `y`. Give the limits `(older,
/// newer)`: `>` gives the minimum age and `<` gives the maximum age.
pub fn parse_age_filter(text: &str) -> Result<(Option<Duration>, Option<Duration>), String> {
    let (older, newer) = parse_limits(text, "Age", |n| {
        let (digits, unit) = split_unit(n);
        let value: u64 = digits.parse().map_err(|_| ())?;
        let factor = match unit {
            "s" => 1,
            "m" => 60,
            "h" => 3600,
            "" | "d" => 86_400,
            "w" => 7 * 86_400,
            "y" => 365 * 86_400,
            _ => return Err(()),
        };
        value.checked_mul(factor).ok_or(())
    })?;
    Ok((
        older.map(Duration::from_secs),
        newer.map(Duration::from_secs),
    ))
}

fn split_unit(text: &str) -> (&str, &str) {
    let at = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    text.split_at(at)
}

/// Parse words of the form `>N` and `<N`. Give `(more, less)`.
fn parse_limits(
    text: &str,
    what: &str,
    value: impl Fn(&str) -> Result<u64, ()>,
) -> Result<(Option<u64>, Option<u64>), String> {
    let (mut more, mut less) = (None, None);
    for word in text.split_whitespace() {
        let bad = || format!("{what} \"{word}\": use >N or <N, for example >10K or <7d");
        let (slot, rest) = if let Some(r) = word.strip_prefix('>') {
            (&mut more, r)
        } else if let Some(r) = word.strip_prefix('<') {
            (&mut less, r)
        } else {
            return Err(bad());
        };
        *slot = Some(value(rest.trim()).map_err(|()| bad())?);
    }
    Ok((more, less))
}

/// Parse hexadecimal bytes, for example `7f 45 4C46`. Spaces between
/// the bytes are optional.
pub fn parse_hex(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !digits.len().is_multiple_of(2) {
        return Err(format!("Hex \"{text}\": the number of digits must be even"));
    }
    digits
        .chunks(2)
        .map(|p| {
            std::str::from_utf8(p)
                .ok()
                .and_then(|s| u8::from_str_radix(s, 16).ok())
                .ok_or_else(|| format!("Hex \"{text}\": use only the digits 0-9 and a-f"))
        })
        .collect()
}

/// Check a spec before the search. Give an error text for a bad name
/// pattern or bad hexadecimal bytes.
pub fn check(spec: &FindSpec) -> Result<(), String> {
    if !spec.names.trim().is_empty() {
        pattern_set(&spec.names)?;
    }
    Needle::new(spec)?;
    Ok(())
}

/// One entry that matches the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindHit {
    /// The full path of the entry.
    pub path: PathBuf,
    /// True when the entry is a directory.
    pub is_dir: bool,
    /// The metadata of the entry. [`run_vfs`] gives it. [`run`] does
    /// not.
    pub entry: Option<Entry>,
}

/// A message from the search to its sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindEvent {
    /// A batch of new hits.
    Hits(Vec<FindHit>),
    /// The total number of errors up to now. The search sends this
    /// event only when the number changes.
    Errors(u64),
    /// The search ends. This is the last event.
    Done {
        /// The number of hits.
        found: u64,
        /// The number of errors.
        errors: u64,
        /// True when the stop flag ended the search.
        stopped: bool,
    },
}

struct Batcher<F: FnMut(FindEvent)> {
    sink: F,
    hits: Vec<FindHit>,
    found: u64,
    errors: u64,
    sent_errors: u64,
    last: Instant,
}

impl<F: FnMut(FindEvent)> Batcher<F> {
    fn new(sink: F) -> Self {
        Self {
            sink,
            hits: Vec::new(),
            found: 0,
            errors: 0,
            sent_errors: 0,
            last: Instant::now(),
        }
    }

    fn flush(&mut self) {
        if !self.hits.is_empty() {
            let hits = std::mem::take(&mut self.hits);
            (self.sink)(FindEvent::Hits(hits));
        }
        if self.errors != self.sent_errors {
            self.sent_errors = self.errors;
            (self.sink)(FindEvent::Errors(self.errors));
        }
        self.last = Instant::now();
    }

    fn tick(&mut self) {
        if self.hits.len() >= MAX_BATCH || self.last.elapsed() >= Duration::from_millis(FLUSH_MS) {
            self.flush();
        }
    }

    fn hit(&mut self, path: PathBuf, is_dir: bool, entry: Option<Entry>) {
        self.found += 1;
        self.hits.push(FindHit {
            path,
            is_dir,
            entry,
        });
        self.tick();
    }

    fn error(&mut self) {
        self.errors += 1;
        self.tick();
    }

    fn done(mut self, stopped: bool) {
        self.flush();
        let (found, errors) = (self.found, self.errors);
        (self.sink)(FindEvent::Done {
            found,
            errors,
            stopped,
        });
    }
}

/// The checks of a search that do not read the content.
struct Matchers {
    names: Option<globset::GlobSet>,
    needle: Needle,
    without_text: bool,
    max_depth: usize,
    filter: EntryFilter,
    now: SystemTime,
}

impl Matchers {
    fn new(spec: &FindSpec) -> Result<Self, String> {
        let names = if spec.names.trim().is_empty() {
            None
        } else {
            Some(pattern_set(&spec.names)?)
        };
        Ok(Self {
            names,
            needle: Needle::new(spec)?,
            without_text: spec.without_text && !spec.text.is_empty(),
            max_depth: spec.max_depth.unwrap_or(usize::MAX),
            filter: spec.filter.clone(),
            now: SystemTime::now(),
        })
    }

    fn name_ok(&self, name: &std::ffi::OsStr) -> bool {
        self.names
            .as_ref()
            .is_none_or(|set| set.is_match(Path::new(name)))
    }

    /// Return true when the content of the entry must be read.
    fn needs_content(&self) -> bool {
        !self.needle.is_empty()
    }

    /// The result for a file after the read of its content.
    fn content_ok(&self, found: bool) -> bool {
        found != self.without_text
    }
}

/// Run the search. The call blocks until the search ends or the stop
/// flag is set. The sink gets the events in order. The last event is
/// always [`FindEvent::Done`]. An invalid spec gives an error text and
/// no events.
pub fn run(spec: &FindSpec, stop: &AtomicBool, sink: impl FnMut(FindEvent)) -> Result<(), String> {
    let m = Matchers::new(spec)?;
    let block = spec.block_size.max(m.needle.len().max(1));
    let mut out = Batcher::new(sink);
    let mut stopped = false;
    let mut stack = vec![(spec.start.clone(), 1usize)];
    'walk: while let Some((dir, depth)) = stack.pop() {
        let read = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => {
                out.error();
                continue;
            }
        };
        for item in read {
            if stop.load(Ordering::Relaxed) {
                stopped = true;
                break 'walk;
            }
            let item = match item {
                Ok(i) => i,
                Err(_) => {
                    out.error();
                    continue;
                }
            };
            let file_type = match item.file_type() {
                Ok(t) => t,
                Err(_) => {
                    out.error();
                    continue;
                }
            };
            let path = item.path();
            if file_type.is_dir() && depth < m.max_depth {
                stack.push((path.clone(), depth + 1));
            }
            if !m.name_ok(&item.file_name()) {
                continue;
            }
            if !m.filter.is_empty() {
                let meta = match item.metadata() {
                    Ok(meta) => meta,
                    Err(_) => {
                        out.error();
                        continue;
                    }
                };
                let entry = Entry::from_metadata(item.file_name(), &meta, None, false);
                if !m.filter.matches(
                    entry.kind(),
                    entry.size(),
                    entry.mtime(),
                    entry.mode(),
                    m.now,
                ) {
                    out.tick();
                    continue;
                }
            }
            if !m.needs_content() {
                out.hit(path, file_type.is_dir(), None);
            } else if file_type.is_file() {
                match file_has_text(&path, &m.needle, block, stop) {
                    Ok(Some(found)) if m.content_ok(found) => out.hit(path, false, None),
                    Ok(Some(_)) => out.tick(),
                    Ok(None) => {
                        stopped = true;
                        break 'walk;
                    }
                    Err(_) => out.error(),
                }
            }
        }
    }
    out.done(stopped);
    Ok(())
}

/// Run the search in the VFS of `base`. The search starts at
/// `base.path`. The field `start` of the spec has no function here. The
/// hits have the paths in the VFS and the metadata of the entries.
///
/// The rules of [`run`] apply. The walk does not follow links to
/// directories. An invalid spec gives an error text and no events.
pub async fn run_vfs(
    spec: &FindSpec,
    base: &Location,
    stop: &AtomicBool,
    sink: impl FnMut(FindEvent),
) -> Result<(), String> {
    let m = Matchers::new(spec)?;
    let block = spec.block_size.max(m.needle.len().max(1));
    let mut out = Batcher::new(sink);
    let mut stopped = false;
    let mut stack = vec![(base.path.clone(), 1usize)];
    'walk: while let Some((dir, depth)) = stack.pop() {
        let mut rx = base.vfs.read_dir(&dir, crate::vfs::DEFAULT_BATCH);
        while let Some(batch) = rx.recv().await {
            let Ok(batch) = batch else {
                out.error();
                continue 'walk;
            };
            for entry in batch {
                if stop.load(Ordering::Relaxed) {
                    stopped = true;
                    break 'walk;
                }
                let path = dir.join(entry.name());
                let is_dir = entry.kind() == EntryKind::Dir;
                if is_dir && depth < m.max_depth {
                    stack.push((path.clone(), depth + 1));
                }
                if !m.name_ok(entry.name())
                    || !m.filter.matches(
                        entry.kind(),
                        entry.size(),
                        entry.mtime(),
                        entry.mode(),
                        m.now,
                    )
                {
                    out.tick();
                    continue;
                }
                if !m.needs_content() {
                    out.hit(path, is_dir, Some(entry));
                } else if entry.kind() == EntryKind::File {
                    match vfs_has_text(base, &path, &m.needle, block, stop).await {
                        Ok(Some(found)) if m.content_ok(found) => out.hit(path, false, Some(entry)),
                        Ok(Some(_)) => out.tick(),
                        Ok(None) => {
                            stopped = true;
                            break 'walk;
                        }
                        Err(()) => out.error(),
                    }
                }
            }
        }
    }
    out.done(stopped);
    Ok(())
}

struct Needle {
    bytes: Vec<u8>,
    ignore_case: bool,
}

impl Needle {
    fn new(spec: &FindSpec) -> Result<Self, String> {
        if spec.hex {
            return Ok(Self {
                bytes: parse_hex(&spec.text)?,
                ignore_case: false,
            });
        }
        let text = &spec.text;
        let ignore_case = *text == text.to_lowercase();
        let mut bytes = text.as_bytes().to_vec();
        if ignore_case {
            bytes.make_ascii_lowercase();
        }
        Ok(Self { bytes, ignore_case })
    }

    fn len(&self) -> usize {
        self.bytes.len()
    }

    fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    fn found_in(&self, hay: &[u8]) -> bool {
        let first = self.bytes[0];
        let mut from = 0;
        while let Some(p) = hay[from..].iter().position(|b| *b == first) {
            let at = from + p;
            if hay[at..].starts_with(&self.bytes) {
                return true;
            }
            from = at + 1;
        }
        false
    }
}

/// A scan of a stream of blocks for a needle. A match can cross the end
/// of a block.
struct Scan<'a> {
    needle: &'a Needle,
    buf: Vec<u8>,
    carry: usize,
}

impl<'a> Scan<'a> {
    fn new(needle: &'a Needle, block: usize) -> Self {
        Self {
            needle,
            buf: vec![0u8; needle.len() - 1 + block],
            carry: 0,
        }
    }

    /// The free part of the buffer for the next read.
    fn space(&mut self) -> &mut [u8] {
        &mut self.buf[self.carry..]
    }

    /// Examine the `n` new bytes. Return true at a match.
    fn advance(&mut self, n: usize) -> bool {
        let end = self.carry + n;
        if self.needle.ignore_case {
            self.buf[self.carry..end].make_ascii_lowercase();
        }
        if self.needle.found_in(&self.buf[..end]) {
            return true;
        }
        self.carry = (self.needle.len() - 1).min(end);
        self.buf.copy_within(end - self.carry..end, 0);
        false
    }
}

/// Read a file in blocks. Return `Ok(None)` when the stop flag is set.
fn file_has_text(
    path: &Path,
    needle: &Needle,
    block: usize,
    stop: &AtomicBool,
) -> std::io::Result<Option<bool>> {
    let mut file = File::open(path)?;
    let mut scan = Scan::new(needle, block);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = file.read(scan.space())?;
        if n == 0 {
            return Ok(Some(false));
        }
        if scan.advance(n) {
            return Ok(Some(true));
        }
    }
}

/// Read a file of a VFS in blocks. Return `Ok(None)` when the stop flag
/// is set.
async fn vfs_has_text(
    base: &Location,
    path: &Path,
    needle: &Needle,
    block: usize,
    stop: &AtomicBool,
) -> Result<Option<bool>, ()> {
    let mut file = base.vfs.open_read(path).await.map_err(|_| ())?;
    let mut scan = Scan::new(needle, block);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = file.read(scan.space()).await.map_err(|_| ())?;
        if n == 0 {
            return Ok(Some(false));
        }
        if scan.advance(n) {
            return Ok(Some(true));
        }
    }
}

/// A fuzzy match of a query against strings. The case rule is smart
/// case: a query in lower case ignores the case.
pub struct FuzzyFilter {
    pattern: Pattern,
    matcher: Matcher,
    buf: Vec<char>,
    empty: bool,
}

impl FuzzyFilter {
    /// Make a filter for `query`. White space separates the words of
    /// the query. Each word must match.
    pub fn new(query: &str) -> Self {
        Self {
            pattern: Pattern::new(
                query,
                CaseMatching::Smart,
                Normalization::Smart,
                AtomKind::Fuzzy,
            ),
            matcher: Matcher::new(Config::DEFAULT),
            buf: Vec::new(),
            empty: query.trim().is_empty(),
        }
    }

    /// True when the query has no words. An empty query matches all.
    pub fn is_empty(&self) -> bool {
        self.empty
    }

    /// Give the score of `haystack`. A higher score is a better match.
    /// Give `None` when the haystack does not match.
    pub fn score(&mut self, haystack: &str) -> Option<u32> {
        if self.empty {
            return Some(0);
        }
        let text = Utf32Str::new(haystack, &mut self.buf);
        self.pattern.score(text, &mut self.matcher)
    }

    /// Return true when `haystack` matches.
    pub fn matches(&mut self, haystack: &str) -> bool {
        self.score(haystack).is_some()
    }
}

/// Return the indices of the strings that match `query`. The order of
/// the indices is the original order.
pub fn fuzzy_matches<S: AsRef<str>>(query: &str, items: &[S]) -> Vec<usize> {
    let mut filter = FuzzyFilter::new(query);
    (0..items.len())
        .filter(|i| filter.matches(items[*i].as_ref()))
        .collect()
}

/// Return the indices of the strings that match `query`. The best
/// match is first. Equal scores keep the original order.
pub fn fuzzy_rank<S: AsRef<str>>(query: &str, items: &[S]) -> Vec<usize> {
    let mut filter = FuzzyFilter::new(query);
    let mut scored: Vec<(usize, u32)> = (0..items.len())
        .filter_map(|i| filter.score(items[i].as_ref()).map(|s| (i, s)))
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(i, _)| i).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn search(spec: &FindSpec) -> (Vec<FindHit>, u64, u64, bool, usize) {
        let stop = AtomicBool::new(false);
        search_with(spec, &stop)
    }

    fn search_with(spec: &FindSpec, stop: &AtomicBool) -> (Vec<FindHit>, u64, u64, bool, usize) {
        let mut hits = Vec::new();
        let mut batches = 0;
        let mut done = (0, 0, false);
        run(spec, stop, |e| match e {
            FindEvent::Hits(h) => {
                batches += 1;
                hits.extend(h);
            }
            FindEvent::Errors(_) => {}
            FindEvent::Done {
                found,
                errors,
                stopped,
            } => done = (found, errors, stopped),
        })
        .unwrap();
        (hits, done.0, done.1, done.2, batches)
    }

    fn names(hits: &[FindHit], root: &Path) -> Vec<String> {
        let mut v: Vec<String> = hits
            .iter()
            .map(|h| h.path.strip_prefix(root).unwrap().display().to_string())
            .collect();
        v.sort();
        v
    }

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::create_dir_all(p.join("sub/deep")).unwrap();
        fs::write(p.join("a.txt"), "hello World").unwrap();
        fs::write(p.join("b.rs"), "fn main() {}").unwrap();
        fs::write(p.join("sub/c.TXT"), "nothing").unwrap();
        fs::write(p.join("sub/deep/d.md"), "hello").unwrap();
        d
    }

    #[test]
    fn all_entries_by_default() {
        let d = tree();
        let (hits, found, errors, stopped, _) = search(&FindSpec::new(d.path()));
        assert_eq!(found, 6);
        assert_eq!(hits.len(), 6);
        assert_eq!((errors, stopped), (0, false));
        assert!(hits.iter().any(|h| h.is_dir && h.path.ends_with("deep")));
    }

    #[test]
    fn name_patterns() {
        let d = tree();
        let mut spec = FindSpec::new(d.path());
        spec.names = "*.txt".into();
        let (hits, ..) = search(&spec);
        assert_eq!(names(&hits, d.path()), ["a.txt", "sub/c.TXT"]);
        spec.names = "*.rs; *.md".into();
        let (hits, ..) = search(&spec);
        assert_eq!(names(&hits, d.path()), ["b.rs", "sub/deep/d.md"]);
        spec.names = "sub".into();
        let (hits, ..) = search(&spec);
        assert!(hits.len() == 1 && hits[0].is_dir);
        spec.names = "[".into();
        assert!(run(&spec, &AtomicBool::new(false), |_| {}).is_err());
    }

    #[test]
    fn text_case_rules() {
        let d = tree();
        let mut spec = FindSpec::new(d.path());
        spec.text = "hello".into();
        let (hits, ..) = search(&spec);
        assert_eq!(names(&hits, d.path()), ["a.txt", "sub/deep/d.md"]);
        spec.text = "world".into();
        assert_eq!(search(&spec).0.len(), 1);
        spec.text = "World".into();
        assert_eq!(search(&spec).0.len(), 1);
        spec.text = "WORLD".into();
        assert_eq!(search(&spec).0.len(), 0);
    }

    #[test]
    fn text_across_blocks() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("f"), "xxxxabcdefxxxx").unwrap();
        for size in [1, 2, 3, 4, 5, 7] {
            let mut spec = FindSpec::new(d.path());
            spec.text = "abcdef".into();
            spec.block_size = size;
            assert_eq!(search(&spec).0.len(), 1, "block {size}");
            spec.text = "abcdeg".into();
            assert_eq!(search(&spec).0.len(), 0, "block {size}");
        }
    }

    #[test]
    fn symlink_to_dir_not_followed() {
        let d = tree();
        std::os::unix::fs::symlink(d.path().join("sub"), d.path().join("link")).unwrap();
        let (hits, ..) = search(&FindSpec::new(d.path()));
        let n = names(&hits, d.path());
        assert!(n.contains(&"link".to_string()));
        assert!(!n.iter().any(|s| s.starts_with("link/")));
        let link = hits.iter().find(|h| h.path.ends_with("link")).unwrap();
        assert!(!link.is_dir);
    }

    #[test]
    fn unreadable_file_counts_error() {
        use std::os::unix::fs::PermissionsExt;
        let d = tree();
        let secret = d.path().join("secret");
        fs::write(&secret, "hello").unwrap();
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(&secret).is_ok() {
            return;
        }
        let mut spec = FindSpec::new(d.path());
        spec.text = "hello".into();
        let (hits, found, errors, stopped, _) = search(&spec);
        assert_eq!((found, errors, stopped), (2, 1, false));
        assert_eq!(hits.len(), 2);
    }

    #[test]
    fn stop_flag_stops() {
        let d = tree();
        let stop = AtomicBool::new(true);
        let (hits, found, _, stopped, _) = search_with(&FindSpec::new(d.path()), &stop);
        assert!(stopped);
        assert_eq!((hits.len(), found), (0, 0));
    }

    #[test]
    fn batches_deliver_all_hits() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..600 {
            fs::write(d.path().join(format!("f{i}")), "").unwrap();
        }
        let (hits, found, _, _, batches) = search(&FindSpec::new(d.path()));
        assert_eq!((hits.len(), found), (600, 600));
        assert!(batches >= 3);
    }

    #[test]
    fn fuzzy_rank_and_empty() {
        let items = ["xaxbxc", "abc", "zzz", "a_b_c"];
        let r = fuzzy_rank("abc", &items);
        assert_eq!(r[0], 1);
        assert!(!r.contains(&2));
        assert_eq!(fuzzy_rank("", &items), [0, 1, 2, 3]);
        assert_eq!(fuzzy_matches("", &items), [0, 1, 2, 3]);
        let m = fuzzy_matches("abc", &items);
        assert_eq!(m, [0, 1, 3]);
    }

    #[test]
    fn fuzzy_smart_case_and_stable() {
        let mut f = FuzzyFilter::new("abc");
        assert!(f.matches("ABC"));
        let mut f = FuzzyFilter::new("Abc");
        assert!(!f.matches("abc"));
        assert!(f.matches("Abc"));
        let items = ["same", "same", "same"];
        assert_eq!(fuzzy_rank("same", &items), [0, 1, 2]);
    }

    #[test]
    fn depth_limit() {
        let d = tree();
        let mut spec = FindSpec::new(d.path());
        spec.max_depth = Some(1);
        let (hits, ..) = search(&spec);
        assert_eq!(names(&hits, d.path()), ["a.txt", "b.rs", "sub"]);
        spec.max_depth = Some(2);
        let (hits, ..) = search(&spec);
        assert_eq!(hits.len(), 5);
    }

    #[test]
    fn without_text_and_hex() {
        let d = tree();
        let mut spec = FindSpec::new(d.path());
        spec.text = "hello".into();
        spec.without_text = true;
        let (hits, ..) = search(&spec);
        assert_eq!(names(&hits, d.path()), ["b.rs", "sub/c.TXT"]);
        spec.without_text = false;
        spec.hex = true;
        spec.text = "66 6e 20".into();
        let (hits, ..) = search(&spec);
        assert_eq!(names(&hits, d.path()), ["b.rs"]);
        spec.text = "6".into();
        assert!(check(&spec).is_err());
        spec.text = "zz".into();
        assert!(run(&spec, &AtomicBool::new(false), |_| {}).is_err());
    }

    #[test]
    fn size_age_and_permission_filters() {
        use std::os::unix::fs::PermissionsExt;
        let d = tree();
        fs::write(d.path().join("big"), vec![0u8; 3000]).unwrap();
        fs::set_permissions(d.path().join("b.rs"), fs::Permissions::from_mode(0o755)).unwrap();
        let mut spec = FindSpec::new(d.path());
        (spec.filter.larger, spec.filter.smaller) = parse_size_filter(">2K").unwrap();
        assert_eq!(names(&search(&spec).0, d.path()), ["big"]);
        (spec.filter.larger, spec.filter.smaller) = parse_size_filter("<8 >5").unwrap();
        assert_eq!(names(&search(&spec).0, d.path()), ["sub/c.TXT"]);
        spec.filter = EntryFilter::default();
        spec.filter.perms = Some(PermPattern::parse("??x??????").unwrap());
        assert_eq!(
            names(&search(&spec).0, d.path()),
            ["b.rs", "sub", "sub/deep"]
        );
        spec.filter.perms = Some(PermPattern::parse("755").unwrap());
        assert!(names(&search(&spec).0, d.path()).contains(&"b.rs".to_string()));
        spec.filter = EntryFilter::default();
        (spec.filter.older, spec.filter.newer) = parse_age_filter("<1h").unwrap();
        assert_eq!(search(&spec).0.len(), 7);
        (spec.filter.older, spec.filter.newer) = parse_age_filter(">1d").unwrap();
        assert_eq!(search(&spec).0.len(), 0);
    }

    #[test]
    fn filter_parsers() {
        assert_eq!(parse_size_filter("").unwrap(), (None, None));
        assert_eq!(parse_size_filter(">1M").unwrap().0, Some(1024 * 1024));
        assert!(parse_size_filter("10K").is_err());
        assert!(parse_size_filter(">10X").is_err());
        assert_eq!(
            parse_age_filter(">2w <1y").unwrap(),
            (
                Some(Duration::from_secs(14 * 86_400)),
                Some(Duration::from_secs(365 * 86_400))
            )
        );
        assert!(parse_age_filter("<").is_err());
        assert!(PermPattern::parse("rwx").is_err());
        assert!(PermPattern::parse("rwxrwxrwz").is_err());
        let p = PermPattern::parse("rw-r--r--").unwrap();
        assert!(p.matches(0o100644));
        assert!(!p.matches(0o100664));
        assert_eq!(parse_hex("7f454C46").unwrap(), [0x7f, 0x45, 0x4c, 0x46]);
    }

    #[tokio::test]
    async fn vfs_search_matches_local_search() {
        let d = tree();
        let base = Location::local(d.path());
        let mut spec = FindSpec::new(d.path());
        spec.text = "hello".into();
        let mut hits = Vec::new();
        let mut done = None;
        run_vfs(&spec, &base, &AtomicBool::new(false), |e| match e {
            FindEvent::Hits(h) => hits.extend(h),
            FindEvent::Done { found, stopped, .. } => done = Some((found, stopped)),
            FindEvent::Errors(_) => {}
        })
        .await
        .unwrap();
        assert_eq!(done, Some((2, false)));
        assert_eq!(names(&hits, d.path()), ["a.txt", "sub/deep/d.md"]);
        assert!(hits.iter().all(|h| h.entry.is_some()));
        spec.text.clear();
        spec.max_depth = Some(1);
        hits.clear();
        run_vfs(&spec, &base, &AtomicBool::new(false), |e| {
            if let FindEvent::Hits(h) = e {
                hits.extend(h);
            }
        })
        .await
        .unwrap();
        assert_eq!(names(&hits, d.path()), ["a.txt", "b.rs", "sub"]);
    }
}
