//! Search for files in a local directory tree.
//!
//! [`run`] walks the tree in a blocking call. Run it in a background
//! thread. It sends the results in batches to a sink. A stop flag stops
//! the search. [`FuzzyFilter`] does the fuzzy match of the result window
//! and of the quick filter.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::config::pattern_set;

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
            block_size: DEFAULT_BLOCK,
        }
    }
}

/// One entry that matches the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindHit {
    /// The full path of the entry.
    pub path: PathBuf,
    /// True when the entry is a directory.
    pub is_dir: bool,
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

    fn hit(&mut self, path: PathBuf, is_dir: bool) {
        self.found += 1;
        self.hits.push(FindHit { path, is_dir });
        self.tick();
    }

    fn error(&mut self) {
        self.errors += 1;
        self.tick();
    }
}

/// Run the search. The call blocks until the search ends or the stop
/// flag is set. The sink gets the events in order. The last event is
/// always [`FindEvent::Done`]. An invalid name pattern gives an error
/// text and no events.
pub fn run(spec: &FindSpec, stop: &AtomicBool, sink: impl FnMut(FindEvent)) -> Result<(), String> {
    let names = if spec.names.trim().is_empty() {
        None
    } else {
        Some(pattern_set(&spec.names)?)
    };
    let needle = Needle::new(&spec.text);
    let block = spec.block_size.max(needle.len().max(1));
    let mut out = Batcher {
        sink,
        hits: Vec::new(),
        found: 0,
        errors: 0,
        sent_errors: 0,
        last: Instant::now(),
    };
    let mut stopped = false;
    let mut stack = vec![spec.start.clone()];
    'walk: while let Some(dir) = stack.pop() {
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
            if file_type.is_dir() {
                stack.push(path.clone());
            }
            let name = item.file_name();
            let name_ok = names
                .as_ref()
                .is_none_or(|set| set.is_match(Path::new(&name)));
            if !name_ok {
                continue;
            }
            if needle.is_empty() {
                out.hit(path, file_type.is_dir());
            } else if file_type.is_file() {
                match file_has_text(&path, &needle, block, stop) {
                    Ok(Some(true)) => out.hit(path, false),
                    Ok(Some(false)) => out.tick(),
                    Ok(None) => {
                        stopped = true;
                        break 'walk;
                    }
                    Err(_) => out.error(),
                }
            }
        }
    }
    out.flush();
    let (found, errors) = (out.found, out.errors);
    (out.sink)(FindEvent::Done {
        found,
        errors,
        stopped,
    });
    Ok(())
}

struct Needle {
    bytes: Vec<u8>,
    ignore_case: bool,
}

impl Needle {
    fn new(text: &str) -> Self {
        let ignore_case = text == text.to_lowercase();
        let mut bytes = text.as_bytes().to_vec();
        if ignore_case {
            bytes.make_ascii_lowercase();
        }
        Self { bytes, ignore_case }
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

/// Read a file in blocks. Return `Ok(None)` when the stop flag is set.
fn file_has_text(
    path: &Path,
    needle: &Needle,
    block: usize,
    stop: &AtomicBool,
) -> std::io::Result<Option<bool>> {
    let mut file = File::open(path)?;
    let keep = needle.len() - 1;
    let mut buf = vec![0u8; keep + block];
    let mut carry = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = file.read(&mut buf[carry..])?;
        if n == 0 {
            return Ok(Some(false));
        }
        let end = carry + n;
        if needle.ignore_case {
            buf[carry..end].make_ascii_lowercase();
        }
        if needle.found_in(&buf[..end]) {
            return Ok(Some(true));
        }
        carry = keep.min(end);
        buf.copy_within(end - carry..end, 0);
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
}
