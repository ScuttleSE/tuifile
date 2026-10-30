//! Sort code. The sort uses a cache of folded names.

use std::cmp::Ordering;

use crate::entry::{Entry, extension_of};

/// The key of a sort.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Extension,
    Size,
    Time,
}

/// The key and the direction of a sort.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SortOrder {
    pub key: SortKey,
    pub descending: bool,
}

/// Compare two names in natural order, without case.
///
/// A run of digits compares as a number. The run can have any length.
/// When two names are equal in this order, the function compares the
/// zeros and then the bytes. Thus the order is total.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let si = i;
            let sj = j;
            while i < x.len() && x[i].is_ascii_digit() {
                i += 1;
            }
            while j < y.len() && y[j].is_ascii_digit() {
                j += 1;
            }
            let da = trim_zeros(&x[si..i]);
            let db = trim_zeros(&y[sj..j]);
            let ord = da.len().cmp(&db.len()).then_with(|| da.cmp(db));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            let (ca, cb) = (x[i].to_ascii_lowercase(), y[j].to_ascii_lowercase());
            if ca != cb {
                return ca.cmp(&cb);
            }
            i += 1;
            j += 1;
        }
    }
    (x.len() - i)
        .cmp(&(y.len() - j))
        .then_with(|| zero_count(x).cmp(&zero_count(y)))
        .then_with(|| x.cmp(y))
}

fn trim_zeros(d: &[u8]) -> &[u8] {
    let n = d.iter().take_while(|&&c| c == b'0').count();
    &d[n..]
}

fn zero_count(s: &[u8]) -> usize {
    s.iter().filter(|&&c| c == b'0').count()
}

/// A cache of folded names. It has one key for each entry.
#[derive(Debug, Default, Clone)]
pub struct SortCache {
    keys: Vec<Box<str>>,
}

impl SortCache {
    /// Make a cache for `entries`.
    pub fn new(entries: &[Entry]) -> Self {
        let mut c = SortCache {
            keys: Vec::with_capacity(entries.len()),
        };
        c.push_batch(entries);
        c
    }

    /// Add the keys of a new batch of entries.
    pub fn push_batch(&mut self, entries: &[Entry]) {
        self.keys.extend(
            entries
                .iter()
                .map(|e| e.name().to_string_lossy().to_lowercase().into_boxed_str()),
        );
    }

    /// The number of keys.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Return true when the cache has no keys.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn ext(&self, i: usize) -> &str {
        extension_of(std::ffi::OsStr::new(&*self.keys[i]))
            .and_then(|e| e.to_str())
            .unwrap_or("")
    }
}

/// Sort `entries` and return the new order as a list of indices.
///
/// Directories come first in both directions. A descending sort
/// reverses only the order inside each group. The cache must have one
/// key for each entry.
pub fn sort_indices(entries: &[Entry], cache: &SortCache, order: SortOrder) -> Vec<u32> {
    debug_assert_eq!(entries.len(), cache.len());
    let mut idx: Vec<u32> = (0..entries.len() as u32).collect();
    idx.sort_unstable_by(|&a, &b| {
        let (ia, ib) = (a as usize, b as usize);
        let (ea, eb) = (&entries[ia], &entries[ib]);
        let by_name = || natural_cmp(&cache.keys[ia], &cache.keys[ib]);
        let primary = match order.key {
            SortKey::Name => by_name(),
            SortKey::Extension => cache.ext(ia).cmp(cache.ext(ib)).then_with(by_name),
            SortKey::Size => ea.size().cmp(&eb.size()).then_with(by_name),
            SortKey::Time => ea.mtime().cmp(&eb.mtime()).then_with(by_name),
        };
        let primary = if order.descending {
            primary.reverse()
        } else {
            primary
        };
        eb.is_dir_like()
            .cmp(&ea.is_dir_like())
            .then(primary)
            .then(a.cmp(&b))
    });
    idx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::EntryKind;
    use std::ffi::OsStr;

    fn ent(name: &str, kind: EntryKind, size: u64, t: i64) -> Entry {
        Entry::new(Box::<OsStr>::from(OsStr::new(name)), kind, size, t, 0, 0)
    }

    #[test]
    fn natural() {
        assert_eq!(natural_cmp("file2", "file10"), Ordering::Less);
        assert_eq!(natural_cmp("a", "B"), Ordering::Less);
        assert_eq!(natural_cmp("x01", "x1"), natural_cmp("x1", "x01").reverse());
        assert_ne!(natural_cmp("x01", "x1"), Ordering::Equal);
        let big_a = format!("n{}1", "9".repeat(50));
        let big_b = format!("n{}", "9".repeat(52));
        assert_eq!(natural_cmp(&big_a, &big_b), Ordering::Less);
        assert_eq!(natural_cmp("same", "same"), Ordering::Equal);
        assert_eq!(natural_cmp("a", "ab"), Ordering::Less);
    }

    fn sample() -> Vec<Entry> {
        vec![
            ent("b.txt", EntryKind::File, 30, 300),
            ent("a.rs", EntryKind::File, 10, 100),
            ent("zdir", EntryKind::Dir, 0, 50),
            ent("c.md", EntryKind::File, 20, 200),
            ent("adir", EntryKind::Dir, 0, 60),
        ]
    }

    fn names(e: &[Entry], idx: &[u32]) -> Vec<String> {
        idx.iter()
            .map(|&i| e[i as usize].name().to_string_lossy().into_owned())
            .collect()
    }

    fn run(key: SortKey, descending: bool) -> Vec<String> {
        let e = sample();
        let c = SortCache::new(&e);
        names(&e, &sort_indices(&e, &c, SortOrder { key, descending }))
    }

    #[test]
    fn by_name() {
        assert_eq!(
            run(SortKey::Name, false),
            ["adir", "zdir", "a.rs", "b.txt", "c.md"]
        );
        assert_eq!(
            run(SortKey::Name, true),
            ["zdir", "adir", "c.md", "b.txt", "a.rs"]
        );
    }

    #[test]
    fn by_extension() {
        assert_eq!(
            run(SortKey::Extension, false),
            ["adir", "zdir", "c.md", "a.rs", "b.txt"]
        );
        assert_eq!(
            run(SortKey::Extension, true),
            ["zdir", "adir", "b.txt", "a.rs", "c.md"]
        );
    }

    #[test]
    fn by_size() {
        assert_eq!(
            run(SortKey::Size, false),
            ["adir", "zdir", "a.rs", "c.md", "b.txt"]
        );
        assert_eq!(
            run(SortKey::Size, true),
            ["zdir", "adir", "b.txt", "c.md", "a.rs"]
        );
    }

    #[test]
    fn by_time() {
        assert_eq!(
            run(SortKey::Time, false),
            ["zdir", "adir", "a.rs", "c.md", "b.txt"]
        );
        assert_eq!(
            run(SortKey::Time, true),
            ["adir", "zdir", "b.txt", "c.md", "a.rs"]
        );
    }

    #[test]
    fn batches_extend_cache() {
        let e = sample();
        let mut c = SortCache::new(&e[..2]);
        c.push_batch(&e[2..]);
        assert_eq!(c.len(), 5);
    }
}
