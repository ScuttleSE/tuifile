//! Search with smart case in a text document.

use crate::load::LineSource;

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
) -> Option<Match> {
    let n = doc.len();
    if n == 0 || needle.is_empty() {
        return None;
    }
    let (line0, col0) = from.unwrap_or((0, 0));
    let line0 = line0.min(n - 1);
    for k in 0..=n {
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
            return Some(Match { line, start, end });
        }
    }
    None
}

/// Find the previous match before `from`. The search wraps around.
pub fn find_backward(doc: &LineSource, needle: &Needle, from: (usize, usize)) -> Option<Match> {
    let n = doc.len();
    if n == 0 || needle.is_empty() {
        return None;
    }
    let (line0, col0) = (from.0.min(n - 1), from.1);
    for k in 0..=n {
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
            return Some(Match { line, start, end });
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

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
        let m1 = find_forward(&d, &n, None).unwrap();
        assert_eq!((m1.line, m1.start), (0, 0));
        let m2 = find_forward(&d, &n, Some((m1.line, m1.start))).unwrap();
        assert_eq!((m2.line, m2.start), (1, 6));
        let m3 = find_forward(&d, &n, Some((m2.line, m2.start))).unwrap();
        assert_eq!(m3.line, 3);
        let m4 = find_forward(&d, &n, Some((m3.line, m3.start))).unwrap();
        assert_eq!(m4.line, 0);
        assert!(find_forward(&d, &Needle::new("zzz"), None).is_none());
    }

    #[test]
    fn backward_and_wrap() {
        let d = doc();
        let n = Needle::new("alpha");
        let m = find_backward(&d, &n, (1, 6)).unwrap();
        assert_eq!((m.line, m.start), (0, 0));
        let m = find_backward(&d, &n, (0, 0)).unwrap();
        assert_eq!(m.line, 3);
    }
}
