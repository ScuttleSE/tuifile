//! The compare of two directories by name, time, size and content.
//!
//! [`compare`] is a pure function. It reads two lists of entries and
//! gives the entries to mark. It does not read files. For the method
//! [`Method::Content`] it also gives the pairs of files that have the
//! same size. The caller compares the bytes of these files, for example
//! with [`crate::ops::run_compare`].
//!
//! Rules:
//!
//! - The compare matches the entries by name. The names are exact bytes.
//! - An entry that is only on one side gets a mark. This applies to
//!   files and to directories.
//! - A directory on both sides gets no mark. The compare does not go
//!   into subdirectories.
//! - A symbolic link is an entry. The compare uses the link itself and
//!   not its target. For the method Content, two links are equal when
//!   their targets have the same text.
//! - Two entries with the same name but different types get a mark on
//!   both sides, for example a file and a directory. This applies to
//!   all methods.
//! - Time: the side with the newer modification time gets the mark. The
//!   difference must be more than 2 seconds.
//! - Size: both sides get the mark when the sizes are different.
//! - Content: both sides get the mark when the sizes are different.
//!   Files with the same size need a compare of the bytes.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::time::Duration;

use crate::entry::{Entry, EntryKind};

/// The difference in time that the method Time ignores.
pub const TIME_TOLERANCE: Duration = Duration::from_secs(2);

/// The method of a compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Compare the modification times.
    Time,
    /// Compare the sizes.
    Size,
    /// Compare the sizes, then the bytes of the files.
    Content,
}

/// The result of [`compare`]. All numbers are indices in the lists that
/// the caller gave. The lists are in the order of the entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diff {
    /// The entries of the left list to mark.
    pub left: Vec<usize>,
    /// The entries of the right list to mark.
    pub right: Vec<usize>,
    /// The pairs of files (left index, right index) that have the same
    /// size and need a compare of the bytes. Only the method Content
    /// gives pairs.
    pub pairs: Vec<(usize, usize)>,
}

/// The state of a pair of entries with the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The entries are equal.
    Equal,
    /// The left entry is newer. Only the method Time gives this.
    Left,
    /// The right entry is newer. Only the method Time gives this.
    Right,
    /// The entries are different and no side is newer. The types can
    /// be different.
    Both,
    /// The sizes are equal. The caller must compare the bytes.
    Check,
}

/// Judge a pair of entries with the same name. The rules in the
/// description of the module apply.
pub fn judge_pair(l: &Entry, r: &Entry, method: Method) -> Verdict {
    if l.kind() != r.kind() {
        return Verdict::Both;
    }
    if l.kind() == EntryKind::Dir {
        return Verdict::Equal;
    }
    match method {
        Method::Time => match l.mtime().duration_since(r.mtime()) {
            Ok(d) if d > TIME_TOLERANCE => Verdict::Left,
            Ok(_) => Verdict::Equal,
            Err(e) if e.duration() > TIME_TOLERANCE => Verdict::Right,
            Err(_) => Verdict::Equal,
        },
        Method::Size => {
            if l.size() == r.size() {
                Verdict::Equal
            } else {
                Verdict::Both
            }
        }
        Method::Content => match l.kind() {
            EntryKind::File if l.size() != r.size() => Verdict::Both,
            EntryKind::File => Verdict::Check,
            EntryKind::Symlink if l.link_target() != r.link_target() => Verdict::Both,
            EntryKind::Symlink => Verdict::Equal,
            _ if l.size() != r.size() => Verdict::Both,
            _ => Verdict::Equal,
        },
    }
}

/// Compare two lists of entries.
///
/// The cost is linear in the number of entries. A name that is twice in
/// one list is a case that a directory does not give.
pub fn compare(left: &[Entry], right: &[Entry], method: Method) -> Diff {
    let by_name: HashMap<&OsStr, usize> = right
        .iter()
        .enumerate()
        .map(|(i, e)| (e.name(), i))
        .collect();
    let mut seen = vec![false; right.len()];
    let mut diff = Diff::default();
    for (li, l) in left.iter().enumerate() {
        let Some(&ri) = by_name.get(l.name()) else {
            diff.left.push(li);
            continue;
        };
        seen[ri] = true;
        match judge_pair(l, &right[ri], method) {
            Verdict::Equal => {}
            Verdict::Left => diff.left.push(li),
            Verdict::Right => diff.right.push(ri),
            Verdict::Both => {
                diff.left.push(li);
                diff.right.push(ri);
            }
            Verdict::Check => diff.pairs.push((li, ri)),
        }
    }
    diff.right.extend(
        seen.iter()
            .enumerate()
            .filter(|(_, s)| !**s)
            .map(|(i, _)| i),
    );
    diff.right.sort_unstable();
    diff.right.dedup();
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ent(name: &str, kind: EntryKind, size: u64, mtime: i64) -> Entry {
        Entry::new(
            Box::<OsStr>::from(OsStr::new(name)),
            kind,
            size,
            mtime,
            0,
            0o644,
        )
    }

    fn file(name: &str, size: u64, mtime: i64) -> Entry {
        ent(name, EntryKind::File, size, mtime)
    }

    fn dir(name: &str) -> Entry {
        ent(name, EntryKind::Dir, 0, 0)
    }

    fn link(name: &str, target: &str) -> Entry {
        ent(name, EntryKind::Symlink, target.len() as u64, 0)
            .with_link(Some(Box::<OsStr>::from(OsStr::new(target))), false)
    }

    struct Case {
        name: &'static str,
        method: Method,
        left: Vec<Entry>,
        right: Vec<Entry>,
        marks_left: Vec<usize>,
        marks_right: Vec<usize>,
        pairs: Vec<(usize, usize)>,
    }

    #[test]
    fn table() {
        use Method::{Content, Size, Time};
        let cases = vec![
            Case {
                name: "only on one side, all methods and kinds",
                method: Size,
                left: vec![file("a", 1, 0), dir("d")],
                right: vec![file("b", 1, 0), dir("e")],
                marks_left: vec![0, 1],
                marks_right: vec![0, 1],
                pairs: vec![],
            },
            Case {
                name: "directories on both sides",
                method: Content,
                left: vec![dir("d")],
                right: vec![dir("d")],
                marks_left: vec![],
                marks_right: vec![],
                pairs: vec![],
            },
            Case {
                name: "names are exact: case matters",
                method: Size,
                left: vec![file("A", 1, 0)],
                right: vec![file("a", 1, 0)],
                marks_left: vec![0],
                marks_right: vec![0],
                pairs: vec![],
            },
            Case {
                name: "time: left newer by 3 s",
                method: Time,
                left: vec![file("a", 1, 103)],
                right: vec![file("a", 1, 100)],
                marks_left: vec![0],
                marks_right: vec![],
                pairs: vec![],
            },
            Case {
                name: "time: right newer by 3 s",
                method: Time,
                left: vec![file("a", 1, 100)],
                right: vec![file("a", 1, 103)],
                marks_left: vec![],
                marks_right: vec![0],
                pairs: vec![],
            },
            Case {
                name: "time: exactly 2 s is equal",
                method: Time,
                left: vec![file("a", 1, 102)],
                right: vec![file("a", 1, 100)],
                marks_left: vec![],
                marks_right: vec![],
                pairs: vec![],
            },
            Case {
                name: "time: size is not important",
                method: Time,
                left: vec![file("a", 1, 100)],
                right: vec![file("a", 9, 100)],
                marks_left: vec![],
                marks_right: vec![],
                pairs: vec![],
            },
            Case {
                name: "size: different sizes mark both",
                method: Size,
                left: vec![file("a", 1, 0), file("b", 2, 0)],
                right: vec![file("b", 2, 50), file("a", 5, 0)],
                marks_left: vec![0],
                marks_right: vec![1],
                pairs: vec![],
            },
            Case {
                name: "content: different sizes mark both",
                method: Content,
                left: vec![file("a", 1, 0)],
                right: vec![file("a", 2, 0)],
                marks_left: vec![0],
                marks_right: vec![0],
                pairs: vec![],
            },
            Case {
                name: "content: same size needs a compare",
                method: Content,
                left: vec![file("x", 3, 0), file("a", 4, 0)],
                right: vec![file("a", 4, 9)],
                marks_left: vec![0],
                marks_right: vec![],
                pairs: vec![(1, 0)],
            },
            Case {
                name: "file and directory mark both",
                method: Time,
                left: vec![file("a", 1, 0)],
                right: vec![dir("a")],
                marks_left: vec![0],
                marks_right: vec![0],
                pairs: vec![],
            },
            Case {
                name: "links: same target is equal",
                method: Content,
                left: vec![link("l", "t")],
                right: vec![link("l", "t")],
                marks_left: vec![],
                marks_right: vec![],
                pairs: vec![],
            },
            Case {
                name: "links: different targets mark both",
                method: Content,
                left: vec![link("l", "t")],
                right: vec![link("l", "u")],
                marks_left: vec![0],
                marks_right: vec![0],
                pairs: vec![],
            },
            Case {
                name: "link and file mark both",
                method: Size,
                left: vec![link("l", "t")],
                right: vec![file("l", 1, 0)],
                marks_left: vec![0],
                marks_right: vec![0],
                pairs: vec![],
            },
            Case {
                name: "empty lists",
                method: Content,
                left: vec![],
                right: vec![],
                marks_left: vec![],
                marks_right: vec![],
                pairs: vec![],
            },
        ];
        for c in cases {
            let d = compare(&c.left, &c.right, c.method);
            assert_eq!(d.left, c.marks_left, "{}: left", c.name);
            assert_eq!(d.right, c.marks_right, "{}: right", c.name);
            assert_eq!(d.pairs, c.pairs, "{}: pairs", c.name);
        }
    }

    #[test]
    fn non_utf8_names_match_by_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let n = OsStr::from_bytes(b"a\xff");
        let m = OsStr::from_bytes(b"a\xfe");
        let mk = |n: &OsStr| Entry::new(Box::<OsStr>::from(n), EntryKind::File, 1, 0, 0, 0o644);
        let d = compare(&[mk(n)], &[mk(m)], Method::Size);
        assert_eq!((d.left, d.right), (vec![0], vec![0]));
        let d = compare(&[mk(n)], &[mk(n)], Method::Size);
        assert_eq!((d.left, d.right), (vec![], vec![]));
    }

    #[test]
    fn large_lists_are_fast() {
        let l: Vec<Entry> = (0..100_000).map(|i| file(&format!("f{i}"), 1, 0)).collect();
        let r: Vec<Entry> = (50_000..150_000)
            .map(|i| file(&format!("f{i}"), 1, 0))
            .collect();
        let t = std::time::Instant::now();
        let d = compare(&l, &r, Method::Content);
        assert_eq!(d.left.len(), 50_000);
        assert_eq!(d.right.len(), 50_000);
        assert_eq!(d.pairs.len(), 50_000);
        assert!(t.elapsed() < Duration::from_secs(2));
    }
}
