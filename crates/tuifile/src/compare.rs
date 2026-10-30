//! The state of a directory compare (Shift+F2).
//!
//! The compare has two phases. A background task compares the names, the
//! times and the sizes with [`tuifile_core::compare::compare`]. For the
//! method Content, a job then compares the bytes of the files that have
//! the same size. The run keeps the data between the two phases. The
//! numbers of the reads (generations) show if a panel changed meanwhile.

use std::sync::Arc;

use tuifile_core::Entry;
use tuifile_core::compare::{Diff, Method};

use crate::app::Severity;

/// A compare that runs.
#[derive(Debug)]
pub struct CompareRun {
    /// The number of the run. A result with another number is stale.
    pub serial: u64,
    /// The generations of the active tabs when the run started.
    pub generations: [u64; 2],
    /// The method.
    pub method: Method,
    /// The entries of the two tabs when the run started.
    pub entries: [Arc<Vec<Entry>>; 2],
    /// The result of the first phase, while the job runs.
    pub diff: Option<Diff>,
}

/// The entries to mark after a compare, as indices in the entry lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    /// The left entries.
    pub left: Vec<usize>,
    /// The right entries.
    pub right: Vec<usize>,
    /// The number of files that the job could not read.
    pub errors: usize,
}

/// Add the files that the content job found as different. `differ` has
/// indices in `diff.pairs`.
pub fn merge(diff: Diff, differ: &[usize], errors: usize) -> Marks {
    let Diff {
        mut left,
        mut right,
        pairs,
    } = diff;
    for &j in differ {
        if let Some(&(l, r)) = pairs.get(j) {
            left.push(l);
            right.push(r);
        }
    }
    left.sort_unstable();
    right.sort_unstable();
    Marks {
        left,
        right,
        errors,
    }
}

/// The text for the status bar after a compare. `set_left` and
/// `set_right` are the numbers of marks that the panels set.
pub fn summary(marks: &Marks, set_left: usize, set_right: usize) -> (String, Severity) {
    let errors = if marks.errors > 0 {
        format!(", {} not readable", marks.errors)
    } else {
        String::new()
    };
    let severity = if marks.errors > 0 {
        Severity::Warn
    } else {
        Severity::Info
    };
    if marks.left.is_empty() && marks.right.is_empty() {
        return (format!("The directories are equal{errors}"), severity);
    }
    (
        format!("Compare: {set_left} marked left, {set_right} marked right{errors}"),
        severity,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_adds_the_pairs_that_differ() {
        let diff = Diff {
            left: vec![5],
            right: vec![2],
            pairs: vec![(1, 7), (3, 4), (6, 0)],
        };
        let m = merge(diff, &[0, 2], 1);
        assert_eq!(m.left, vec![1, 5, 6]);
        assert_eq!(m.right, vec![0, 2, 7]);
        assert_eq!(m.errors, 1);
    }

    #[test]
    fn summary_texts() {
        let none = Marks::default();
        assert_eq!(summary(&none, 0, 0).0, "The directories are equal");
        let m = Marks {
            left: vec![1, 2, 3],
            right: vec![1],
            errors: 0,
        };
        assert_eq!(
            summary(&m, 3, 1).0,
            "Compare: 3 marked left, 1 marked right"
        );
        let m = Marks { errors: 2, ..m };
        let (text, sev) = summary(&m, 3, 0);
        assert_eq!(
            text,
            "Compare: 3 marked left, 0 marked right, 2 not readable"
        );
        assert_eq!(sev, Severity::Warn);
    }
}
