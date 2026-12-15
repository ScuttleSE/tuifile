//! Search with smart case in a text document.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

use crate::load::LineSource;

/// The search stopped because a new search or a new file cancelled it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// The result of a search. `Ok(None)` means that no line matches.
pub type Outcome = Result<Option<Match>, Cancelled>;

/// The number of lines between two checks of the cancel flag.
const CHECK_EVERY: usize = 512;

/// Where a search starts and in which direction it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Find the next match after the position, or the first match.
    Forward(Option<(usize, usize)>),
    /// Find the previous match before the position.
    Backward((usize, usize)),
}

/// A search that runs in a worker thread.
pub struct Job {
    cancel: Arc<AtomicBool>,
    rx: Receiver<Outcome>,
}

impl Job {
    /// Start a search in a worker thread. `wake` runs after the search
    /// sends its result. The view uses it to request a repaint.
    pub fn spawn(
        source: LineSource,
        needle: Needle,
        request: Request,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let flag = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new()
            .name("search".into())
            .spawn(move || {
                let outcome = match request {
                    Request::Forward(from) => find_forward(&source, &needle, from, &flag),
                    Request::Backward(from) => find_backward(&source, &needle, from, &flag),
                };
                // The receiver is gone when a newer search replaced this one.
                let _ = tx.send(outcome);
                wake();
            });
        if let Err(e) = spawned {
            tracing::warn!("cannot start the search thread: {e}");
        }
        Job { cancel, rx }
    }

    /// The result, when the search is complete. A search whose thread
    /// did not start gives `Err(Cancelled)`.
    pub fn poll(&self) -> Option<Outcome> {
        match self.rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(Cancelled)),
        }
    }

    /// Stop the search.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// A match in the document. The offsets are byte offsets in the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

/// The text to find. The search is case-insensitive unless the text
/// has an upper case letter (smart case).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Needle {
    chars: Vec<char>,
    sensitive: bool,
}

impl Needle {
    /// Make a needle from the text of the user.
    pub fn new(text: &str) -> Self {
        let sensitive = text.chars().any(char::is_uppercase);
        let chars = if sensitive {
            text.chars().collect()
        } else {
            text.chars()
                .flat_map(|c| c.to_lowercase().take(1))
                .collect()
        };
        Needle { chars, sensitive }
    }

    /// The number of characters in the needle.
    pub fn len(&self) -> usize {
        self.chars.len()
    }

    /// True when the needle has no characters.
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    fn fold(&self, c: char) -> char {
        if self.sensitive {
            c
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    }
}

/// Find all matches of `needle` in `line`.
pub fn matches_in_line(line: &str, needle: &Needle) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let n = needle.chars.len();
    if n == 0 {
        return found;
    }
    let chars: Vec<(usize, char)> = line
        .char_indices()
        .map(|(i, c)| (i, needle.fold(c)))
        .collect();
    if chars.len() < n {
        return found;
    }
    for i in 0..=chars.len() - n {
        if chars[i..i + n]
            .iter()
            .zip(&needle.chars)
            .all(|((_, a), b)| a == b)
        {
            let end = chars.get(i + n).map_or(line.len(), |(pos, _)| *pos);
            found.push((chars[i].0, end));
        }
    }
    found
}

/// Find the next match after `from`, or the first match when `from` is
/// `None`. The search wraps around at the end of the document.
pub fn find_forward(
    doc: &LineSource,
    needle: &Needle,
    from: Option<(usize, usize)>,
    cancel: &AtomicBool,
) -> Outcome {
    let n = doc.len();
    if n == 0 || needle.is_empty() {
        return Ok(None);
    }
    let (line0, col0) = from.unwrap_or((0, 0));
    let line0 = line0.min(n - 1);
    for k in 0..=n {
        if k % CHECK_EVERY == 0 && cancel.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        let line = (line0 + k) % n;
        let found = matches_in_line(&doc.line(line), needle);
        let hit = found.into_iter().find(|&(s, _)| {
            if k == 0 {
                match from {
                    Some(_) => s > col0,
                    None => true,
                }
            } else if k == n {
                s <= col0
            } else {
                true
            }
        });
        if let Some((start, end)) = hit {
            return Ok(Some(Match { line, start, end }));
        }
    }
    Ok(None)
}

/// Find the previous match before `from`. The search wraps around.
pub fn find_backward(
    doc: &LineSource,
    needle: &Needle,
    from: (usize, usize),
    cancel: &AtomicBool,
) -> Outcome {
    let n = doc.len();
    if n == 0 || needle.is_empty() {
        return Ok(None);
    }
    let (line0, col0) = (from.0.min(n - 1), from.1);
    for k in 0..=n {
        if k % CHECK_EVERY == 0 && cancel.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        let line = (line0 + n - (k % n)) % n;
        let found = matches_in_line(&doc.line(line), needle);
        let hit = found.into_iter().rev().find(|&(s, _)| {
            if k == 0 {
                s < col0
            } else if k == n {
                s >= col0
            } else {
                true
            }
        });
        if let Some((start, end)) = hit {
            return Ok(Some(Match { line, start, end }));
        }
    }
    Ok(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn fwd(d: &LineSource, n: &Needle, from: Option<(usize, usize)>) -> Option<Match> {
        find_forward(d, n, from, &AtomicBool::new(false)).unwrap()
    }

    fn bwd(d: &LineSource, n: &Needle, from: (usize, usize)) -> Option<Match> {
        find_backward(d, n, from, &AtomicBool::new(false)).unwrap()
    }

    fn wait(job: &Job) -> Outcome {
        for _ in 0..2000 {
            if let Some(o) = job.poll() {
                return o;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the search did not end");
    }

    fn big() -> LineSource {
        let mut text = "filler line without the word\n".repeat(300_000);
        text.push_str("the NEEDLE is here\n");
        text.push_str("filler\n");
        LineSource::from_text(text)
    }

    #[test]
    fn cancelled_search_gives_cancelled() {
        let d = big();
        let n = Needle::new("NEEDLE");
        let stop = AtomicBool::new(true);
        assert_eq!(find_forward(&d, &n, None, &stop), Err(Cancelled));
        assert_eq!(find_backward(&d, &n, (5, 0), &stop), Err(Cancelled));
    }

    #[test]
    fn job_finds_a_match_in_a_large_source() {
        let job = Job::spawn(big(), Needle::new("NEEDLE"), Request::Forward(None), || {});
        let m = wait(&job).unwrap().unwrap();
        assert_eq!((m.line, m.start, m.end), (300_000, 4, 10));
        let job = Job::spawn(
            big(),
            Needle::new("NEEDLE"),
            Request::Backward((5, 0)),
            || {},
        );
        assert_eq!(wait(&job).unwrap().unwrap().line, 300_000);
        let job = Job::spawn(big(), Needle::new("absent"), Request::Forward(None), || {});
        assert_eq!(wait(&job), Ok(None));
    }

    #[test]
    fn job_can_be_cancelled_and_wakes_the_view() {
        let (tx, rx) = std::sync::mpsc::channel();
        let job = Job::spawn(
            big(),
            Needle::new("absent"),
            Request::Forward(None),
            move || {
                let _ = tx.send(());
            },
        );
        job.cancel();
        assert!(matches!(wait(&job), Err(Cancelled) | Ok(None)));
        assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok());
    }

    fn doc() -> LineSource {
        LineSource::from_text("Alpha beta\nGamma ALPHA\nnothing\nalpha\n".to_string())
    }

    #[test]
    fn line_matches_ignore_case() {
        assert_eq!(
            matches_in_line("Alpha alpha", &Needle::new("alpha")),
            [(0, 5), (6, 11)]
        );
        assert_eq!(
            matches_in_line("Ünï ünï", &Needle::new("ünï")),
            [(0, 5), (6, 11)]
        );
        assert!(matches_in_line("abc", &Needle::new("")).is_empty());
    }

    #[test]
    fn upper_case_makes_the_search_exact() {
        assert_eq!(
            matches_in_line("Alpha alpha", &Needle::new("Alpha")),
            [(0, 5)]
        );
        assert_eq!(
            matches_in_line("Alpha alpha", &Needle::new("alpha")),
            [(0, 5), (6, 11)]
        );
    }

    #[test]
    fn forward_and_wrap() {
        let d = doc();
        let n = Needle::new("alpha");
        let m1 = fwd(&d, &n, None).unwrap();
        assert_eq!((m1.line, m1.start), (0, 0));
        let m2 = fwd(&d, &n, Some((m1.line, m1.start))).unwrap();
        assert_eq!((m2.line, m2.start), (1, 6));
        let m3 = fwd(&d, &n, Some((m2.line, m2.start))).unwrap();
        assert_eq!(m3.line, 3);
        let m4 = fwd(&d, &n, Some((m3.line, m3.start))).unwrap();
        assert_eq!(m4.line, 0);
        assert!(fwd(&d, &Needle::new("zzz"), None).is_none());
    }

    #[test]
    fn backward_and_wrap() {
        let d = doc();
        let n = Needle::new("alpha");
        let m = bwd(&d, &n, (1, 6)).unwrap();
        assert_eq!((m.line, m.start), (0, 0));
        let m = bwd(&d, &n, (0, 0)).unwrap();
        assert_eq!(m.line, 3);
    }
}
