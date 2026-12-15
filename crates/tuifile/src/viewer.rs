//! The terminal viewer (F3). It shows a file as text or as hex.
//!
//! A background task reads the file with [`load`]. This module keeps the
//! state: the content, the mode, the scroll position and the search. The
//! `ui` module draws it.

use std::path::Path;

use tokio::io::AsyncReadExt;
use tuifile_core::{Location, VfsError};
use unicode_width::UnicodeWidthChar;

/// The largest part of a file that the viewer reads.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// The number of bytes in one hex row.
pub const HEX_WIDTH: usize = 16;
/// The tab stop width.
const TAB: usize = 8;
/// The number of bytes that the binary check examines.
const SNIFF: usize = 8192;
/// The character for a control character.
const CONTROL: char = '·';

/// The content of a file in the viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    data: Vec<u8>,
    /// The byte offset of the start of each line.
    starts: Vec<usize>,
    /// The size of the file. It is larger than the data when the file is too large.
    size: u64,
    binary: bool,
}

impl Content {
    /// Make the content from the bytes of a file of `size` bytes.
    pub fn new(data: Vec<u8>, size: u64) -> Self {
        let mut starts = vec![0];
        starts.extend(
            data.iter()
                .enumerate()
                .filter(|(_, b)| **b == b'\n')
                .map(|(i, _)| i + 1)
                .filter(|&i| i < data.len()),
        );
        let binary = data[..data.len().min(SNIFF)].contains(&0);
        Self {
            data,
            starts,
            size,
            binary,
        }
    }

    /// The bytes of the file that the viewer read.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// The size of the file.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// True when the viewer read only the start of the file.
    pub fn truncated(&self) -> bool {
        (self.data.len() as u64) < self.size
    }

    /// True when the start of the file has a zero byte.
    pub fn is_binary(&self) -> bool {
        self.binary
    }

    /// The number of text lines.
    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// The number of hex rows.
    pub fn hex_rows(&self) -> usize {
        self.data.len().div_ceil(HEX_WIDTH).max(1)
    }

    /// The byte range of a line, without the line end.
    fn line_range(&self, line: usize) -> (usize, usize) {
        let start = self.starts.get(line).copied().unwrap_or(self.data.len());
        let mut end = self
            .starts
            .get(line + 1)
            .map_or(self.data.len(), |&n| n - 1);
        if end > start && self.data[end - 1] == b'\n' {
            end -= 1;
        }
        if end > start && self.data[end - 1] == b'\r' {
            end -= 1;
        }
        (start, end)
    }

    /// The line that contains a byte offset.
    fn line_of(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|&s| s <= offset)
            .saturating_sub(1)
    }

    /// The cells of a line: each character on the screen and the byte
    /// offset of its source. A tab gives some spaces. A control character
    /// gives `·`. A byte that is not UTF-8 gives `�`.
    pub fn line_cells(&self, line: usize) -> Vec<(char, usize)> {
        let (start, end) = self.line_range(line);
        let mut out = Vec::with_capacity(end - start);
        let mut col = 0;
        let mut offset = start;
        for chunk in self.data[start..end].utf8_chunks() {
            for (i, c) in chunk.valid().char_indices() {
                let at = offset + i;
                if c == '\t' {
                    let n = TAB - col % TAB;
                    out.extend(std::iter::repeat_n((' ', at), n));
                    col += n;
                    continue;
                }
                let c = if c.is_control() { CONTROL } else { c };
                out.push((c, at));
                col += c.width().unwrap_or(1);
            }
            offset += chunk.valid().len();
            for k in 0..chunk.invalid().len() {
                out.push(('\u{fffd}', offset + k));
                col += 1;
            }
            offset += chunk.invalid().len();
        }
        out
    }
}

/// Split cells into rows of at most `width` columns. An empty line gives one row.
pub fn wrap_cells(cells: &[(char, usize)], width: usize) -> Vec<&[(char, usize)]> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut start = 0;
    let mut used = 0;
    for (i, (c, _)) in cells.iter().enumerate() {
        let w = c.width().unwrap_or(1);
        if used + w > width && i > start {
            rows.push(&cells[start..i]);
            start = i;
            used = 0;
        }
        used += w;
    }
    rows.push(&cells[start..]);
    rows
}

/// Read the start of a file for the viewer. Call it in a background task.
pub async fn load(location: &Location) -> Result<Content, String> {
    load_limited(location, MAX_BYTES).await
}

/// Read a maximum of `limit` bytes from the start of a file. Call it in
/// a background task. The preview panel uses a smaller limit than the viewer.
pub async fn load_limited(location: &Location, limit: u64) -> Result<Content, String> {
    let path = &location.path;
    let fail = |e: VfsError| error_text(path, &e);
    let size = location.vfs.metadata(path).await.map_err(fail)?.size();
    let reader = location.vfs.open_read(path).await.map_err(fail)?;
    let mut data = Vec::with_capacity(size.min(limit) as usize);
    reader
        .take(limit)
        .read_to_end(&mut data)
        .await
        .map_err(|e| fail(VfsError::from_io(path, e)))?;
    let size = size.max(data.len() as u64);
    Ok(Content::new(data, size))
}

fn error_text(path: &Path, e: &VfsError) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let text = match e {
        VfsError::Io { source, .. } => source.to_string(),
        other => other.to_string(),
    };
    let cut = text.find(" (os error").unwrap_or(text.len());
    format!("Cannot read {name}: {}", &text[..cut])
}

/// How the viewer shows the content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// Lines of text.
    Text,
    /// Hex bytes and characters.
    Hex,
}

/// An action of the terminal viewer. The viewer keymap gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerAction {
    /// Close the viewer.
    Close,
    /// Scroll by a number of rows. A negative number scrolls up.
    Scroll(isize),
    /// Scroll one page up.
    PageUp,
    /// Scroll one page down.
    PageDown,
    /// Go to the start of the file.
    Home,
    /// Go to the end of the file.
    End,
    /// Scroll the text left.
    Left,
    /// Scroll the text right.
    Right,
    /// Start or stop the wrap of long lines.
    ToggleWrap,
    /// Change between text and hex.
    ToggleHex,
    /// Ask for a text to search.
    Search,
    /// Find the next match.
    SearchNext,
    /// Find the previous match.
    SearchPrev,
}

/// The number of columns that Left and Right scroll.
const SIDE_STEP: usize = 8;

/// The state of the terminal viewer.
#[derive(Debug, Clone)]
pub struct Viewer {
    /// The title: the path of the file, or the command of the output.
    pub title: String,
    /// The content. It is `None` while the file loads.
    pub content: Option<Content>,
    /// The read error.
    pub error: Option<String>,
    /// Text or hex.
    pub mode: ViewMode,
    /// True when long lines wrap.
    pub wrap: bool,
    /// The first line (text) or row (hex) on the screen.
    pub top: usize,
    /// The first wrapped row of the line `top`.
    pub top_sub: usize,
    /// The first column on the screen when lines do not wrap.
    pub left: usize,
    /// The last search text.
    pub needle: String,
    /// The byte range of the last match.
    pub found: Option<(usize, usize)>,
    /// The number of the load. Older numbers are stale.
    pub generation: u64,
}

impl Viewer {
    /// Make a viewer for a file that loads.
    pub fn new(path: &Path, generation: u64) -> Self {
        Self {
            title: path.to_string_lossy().into_owned(),
            content: None,
            error: None,
            mode: ViewMode::Text,
            wrap: true,
            top: 0,
            top_sub: 0,
            left: 0,
            needle: String::new(),
            found: None,
            generation,
        }
    }

    /// Put the result of the load in the viewer. A binary file shows as hex.
    pub fn loaded(&mut self, result: Result<Content, String>) {
        match result {
            Ok(c) => {
                if c.is_binary() {
                    self.mode = ViewMode::Hex;
                }
                self.content = Some(c);
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The number of rows of a line on a screen of `width` columns.
    fn rows_of(&self, c: &Content, line: usize, width: usize) -> usize {
        if self.mode == ViewMode::Hex || !self.wrap {
            return 1;
        }
        wrap_cells(&c.line_cells(line), width).len()
    }

    fn last_line(&self, c: &Content) -> usize {
        match self.mode {
            ViewMode::Text => c.line_count() - 1,
            ViewMode::Hex => c.hex_rows() - 1,
        }
    }

    /// Move the top down by one row. Return false at the last row.
    fn step_down(&mut self, c: &Content, width: usize) -> bool {
        if self.top_sub + 1 < self.rows_of(c, self.top, width) {
            self.top_sub += 1;
            true
        } else if self.top < self.last_line(c) {
            self.top += 1;
            self.top_sub = 0;
            true
        } else {
            false
        }
    }

    /// Move the top up by one row. Return false at the first row.
    fn step_up(&mut self, c: &Content, width: usize) -> bool {
        if self.top_sub > 0 {
            self.top_sub -= 1;
            true
        } else if self.top > 0 {
            self.top -= 1;
            self.top_sub = self.rows_of(c, self.top, width) - 1;
            true
        } else {
            false
        }
    }

    /// True when the rows from the top to the end fill a screen of `height` rows.
    fn fills(&self, c: &Content, width: usize, height: usize) -> bool {
        let mut rows = self.rows_of(c, self.top, width) - self.top_sub;
        let mut line = self.top;
        while rows < height {
            if line >= self.last_line(c) {
                return false;
            }
            line += 1;
            rows += self.rows_of(c, line, width);
        }
        true
    }

    /// Go to the end, so that the last row is at the bottom of the screen.
    fn go_end(&mut self, c: &Content, width: usize, height: usize) {
        self.top = self.last_line(c);
        self.top_sub = self.rows_of(c, self.top, width) - 1;
        for _ in 1..height.max(1) {
            if !self.step_up(c, width) {
                break;
            }
        }
    }

    /// Scroll by `delta` rows on a screen of `width` columns and `height` rows.
    pub fn scroll(&mut self, delta: isize, width: usize, height: usize) {
        let Some(c) = self.content.take() else {
            return;
        };
        if delta < 0 {
            for _ in 0..delta.unsigned_abs() {
                if !self.step_up(&c, width) {
                    break;
                }
            }
        } else {
            for _ in 0..delta {
                if !self.fills(&c, width, height) || !self.step_down(&c, width) {
                    break;
                }
            }
            if !self.fills(&c, width, height) {
                self.go_end(&c, width, height);
            }
        }
        self.content = Some(c);
    }

    /// Change the state for an action on a screen of `width` columns and
    /// `height` rows. `Close` and `Search` need the app and do nothing here.
    pub fn handle(&mut self, action: ViewerAction, width: usize, height: usize) {
        let page = height.saturating_sub(1).max(1) as isize;
        match action {
            ViewerAction::Scroll(n) => self.scroll(n, width, height),
            ViewerAction::PageUp => self.scroll(-page, width, height),
            ViewerAction::PageDown => self.scroll(page, width, height),
            ViewerAction::Home => {
                self.top = 0;
                self.top_sub = 0;
                self.left = 0;
            }
            ViewerAction::End => {
                if let Some(c) = self.content.take() {
                    self.go_end(&c, width, height);
                    self.content = Some(c);
                }
            }
            ViewerAction::Left => self.left = self.left.saturating_sub(SIDE_STEP),
            ViewerAction::Right => {
                if !self.wrap && self.mode == ViewMode::Text {
                    self.left += SIDE_STEP;
                }
            }
            ViewerAction::ToggleWrap => {
                self.wrap = !self.wrap;
                self.top_sub = 0;
                self.left = 0;
            }
            ViewerAction::ToggleHex => {
                let offset = self.top_offset();
                self.mode = match self.mode {
                    ViewMode::Text => ViewMode::Hex,
                    ViewMode::Hex => ViewMode::Text,
                };
                self.show_offset(offset, width);
            }
            ViewerAction::SearchNext => {
                self.find(true, width);
            }
            ViewerAction::SearchPrev => {
                self.find(false, width);
            }
            ViewerAction::Close | ViewerAction::Search => {}
        }
    }

    /// The byte offset of the first byte on the screen.
    fn top_offset(&self) -> usize {
        let Some(c) = &self.content else {
            return 0;
        };
        match self.mode {
            ViewMode::Text => c.line_range(self.top).0,
            ViewMode::Hex => self.top * HEX_WIDTH,
        }
    }

    /// Scroll so that the byte at `offset` is on the first row.
    fn show_offset(&mut self, offset: usize, width: usize) {
        let Some(c) = &self.content else {
            return;
        };
        self.top_sub = 0;
        match self.mode {
            ViewMode::Hex => self.top = offset / HEX_WIDTH,
            ViewMode::Text => {
                self.top = c.line_of(offset);
                let cells = c.line_cells(self.top);
                let col = cells.iter().position(|(_, o)| *o >= offset).unwrap_or(0);
                if self.wrap {
                    let mut seen = 0;
                    for (i, row) in wrap_cells(&cells, width).iter().enumerate() {
                        seen += row.len();
                        if col < seen {
                            self.top_sub = i;
                            break;
                        }
                    }
                } else if col < self.left || col >= self.left + width {
                    self.left = col.saturating_sub(width / 2);
                }
            }
        }
    }

    /// Find the needle after (or before) the last match or the top. Return
    /// true when a match exists. Lower-case needles ignore the case.
    pub fn find(&mut self, forward: bool, width: usize) -> bool {
        let Some(c) = &self.content else {
            return false;
        };
        let needle = self.needle.as_bytes();
        if needle.is_empty() {
            return false;
        }
        let fold = !self.needle.chars().any(char::is_uppercase);
        let eq = |a: &[u8]| {
            if fold {
                a.eq_ignore_ascii_case(needle)
            } else {
                a == needle
            }
        };
        let data = c.data();
        let n = needle.len();
        // `last` is the last start offset that has room for the needle.
        let Some(last) = data.len().checked_sub(n) else {
            return false;
        };
        let hit = if forward {
            let from = self.found.map_or_else(|| self.top_offset(), |(s, _)| s + 1);
            (from..=last).find(|&i| eq(&data[i..i + n]))
        } else {
            let before = self.found.map_or_else(|| self.top_offset(), |(s, _)| s);
            (0..before.min(last + 1))
                .rev()
                .find(|&i| eq(&data[i..i + n]))
        };
        match hit {
            Some(i) => {
                self.found = Some((i, i + n));
                self.show_offset(i, width);
                true
            }
            _ => false,
        }
    }

    /// The position in the file in percent, from the top of the screen.
    pub fn percent(&self) -> usize {
        let Some(c) = &self.content else {
            return 0;
        };
        let last = self.last_line(c);
        (self.top * 100).checked_div(last).unwrap_or(100)
    }
}

impl ViewerAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Close => "Close the viewer.",
            Self::Scroll(_) => "Scroll the text by one line.",
            Self::PageUp => "Scroll one page up.",
            Self::PageDown => "Scroll one page down.",
            Self::Home => "Go to the start of the file.",
            Self::End => "Go to the end of the file.",
            Self::Left => "Scroll the text to the left.",
            Self::Right => "Scroll the text to the right.",
            Self::ToggleWrap => "Turn the wrap of long lines on or off.",
            Self::ToggleHex => "Switch between text mode and hex mode.",
            Self::Search => "Search for text in the file.",
            Self::SearchNext => "Go to the next match.",
            Self::SearchPrev => "Go to the previous match.",
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn viewer(text: &[u8]) -> Viewer {
        let mut v = Viewer::new(Path::new("/x"), 1);
        v.loaded(Ok(Content::new(text.to_vec(), text.len() as u64)));
        v
    }

    fn row_text(cells: &[(char, usize)]) -> String {
        cells.iter().map(|(c, _)| c).collect()
    }

    #[test]
    fn lines_and_cells() {
        let c = Content::new(b"a\tb\r\n\x01\xffz\n".to_vec(), 7);
        assert_eq!(c.line_count(), 2);
        assert_eq!(row_text(&c.line_cells(0)), "a       b");
        assert_eq!(row_text(&c.line_cells(1)), "·\u{fffd}z");
        assert_eq!(c.line_cells(1)[2], ('z', 7));
        assert!(!c.is_binary());
        assert!(Content::new(b"a\0b".to_vec(), 3).is_binary());
        assert_eq!(Content::new(Vec::new(), 0).line_count(), 1);
        assert!(Content::new(b"ab".to_vec(), 10).truncated());
    }

    #[test]
    fn wrap_rows() {
        let c = Content::new("abcdef日本".as_bytes().to_vec(), 12);
        let cells = c.line_cells(0);
        let rows: Vec<String> = wrap_cells(&cells, 4).iter().map(|r| row_text(r)).collect();
        assert_eq!(rows, ["abcd", "ef日", "本"]);
        assert_eq!(wrap_cells(&[], 4).len(), 1);
    }

    #[test]
    fn scroll_stops_at_the_end() {
        let text: String = (0..30).map(|i| format!("line {i}\n")).collect();
        let mut v = viewer(text.as_bytes());
        v.handle(ViewerAction::PageDown, 80, 10);
        assert_eq!(v.top, 9);
        v.handle(ViewerAction::Scroll(100), 80, 10);
        assert_eq!(v.top, 20);
        v.handle(ViewerAction::Home, 80, 10);
        assert_eq!(v.top, 0);
        v.handle(ViewerAction::End, 80, 10);
        assert_eq!(v.top, 20);
        assert_eq!(v.percent(), 68);
        // A short file does not scroll.
        let mut v = viewer(b"a\nb\n");
        v.handle(ViewerAction::PageDown, 80, 10);
        assert_eq!(v.top, 0);
    }

    #[test]
    fn scroll_in_wrapped_rows() {
        let mut v = viewer(b"abcdefghij\nk\nl\nm\n");
        // Width 4: the first line has 3 rows. The file has 6 rows.
        v.handle(ViewerAction::Scroll(1), 4, 3);
        assert_eq!((v.top, v.top_sub), (0, 1));
        v.handle(ViewerAction::Scroll(10), 4, 3);
        assert_eq!((v.top, v.top_sub), (1, 0));
        v.handle(ViewerAction::Scroll(-2), 4, 3);
        assert_eq!((v.top, v.top_sub), (0, 1));
    }

    #[test]
    fn search_forward_backward_and_case() {
        let text: String = (0..50).map(|i| format!("row {i} Foo\n")).collect();
        let mut v = viewer(text.as_bytes());
        v.needle = "foo".into();
        assert!(v.find(true, 80));
        assert_eq!(v.top, 0);
        assert!(v.find(true, 80));
        assert_eq!(v.top, 1);
        assert!(v.find(false, 80));
        assert_eq!(v.top, 0);
        assert!(!v.find(false, 80));
        v.needle = "foo".into();
        v.found = None;
        v.needle = "FOO".into();
        assert!(!v.find(true, 80));
        v.needle = "row 42".into();
        assert!(v.find(true, 80));
        assert_eq!(v.top, 42);
        v.handle(ViewerAction::ToggleHex, 80, 10);
        assert_eq!(v.mode, ViewMode::Hex);
        assert_eq!(v.top, v.found.unwrap().0 / HEX_WIDTH);
    }

    #[test]
    fn search_needle_longer_than_or_equal_to_the_file() {
        for forward in [true, false] {
            for (data, needle, hit) in [
                (&b""[..], "a", false),
                (b"abc", "abcdef", false),
                (b"abc", "abc", true),
            ] {
                let mut v = viewer(data);
                v.needle = needle.into();
                assert_eq!(v.find(forward, 80), hit && forward, "{forward} {needle}");
                assert_eq!(v.found, (hit && forward).then_some((0, 3)));
                assert_eq!((v.top, v.top_sub), (0, 0));
            }
        }
        // Backward from the end finds an exact match at offset 0.
        let mut v = viewer(b"abc");
        v.needle = "abc".into();
        v.found = Some((3, 3));
        assert!(v.find(false, 80));
        assert_eq!(v.found, Some((0, 3)));
        assert_eq!((v.top, v.top_sub), (0, 0));
    }

    #[test]
    fn search_in_long_line_moves_left() {
        let mut text = "x".repeat(200);
        text.push_str("needle");
        let mut v = viewer(text.as_bytes());
        v.wrap = false;
        v.needle = "needle".into();
        assert!(v.find(true, 40));
        assert_eq!(v.left, 180);
        v.wrap = true;
        v.found = None;
        assert!(v.find(true, 40));
        assert_eq!(v.top_sub, 5);
    }

    #[test]
    fn binary_shows_as_hex_and_errors_show() {
        let mut v = Viewer::new(Path::new("/x"), 1);
        v.loaded(Ok(Content::new(vec![0, 1, 2], 3)));
        assert_eq!(v.mode, ViewMode::Hex);
        let mut v = Viewer::new(Path::new("/x"), 1);
        v.loaded(Err("Cannot read x".into()));
        assert_eq!(v.error.as_deref(), Some("Cannot read x"));
    }

    #[tokio::test]
    async fn load_reads_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, b"hello\nworld\n").unwrap();
        let c = load(&Location::local(p)).await.unwrap();
        assert_eq!(c.line_count(), 2);
        assert_eq!(c.size(), 12);
        let missing = Location::local(dir.path().join("no"));
        let e = load(&missing).await.unwrap_err();
        assert!(e.starts_with("Cannot read no: "), "{e}");
    }

    #[test]
    fn bad_bytes_do_not_panic() {
        let mut x = 12345u64;
        let noise: Vec<u8> = (0..20_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect();
        let long = vec![b'x'; 1024 * 1024];
        let cases: Vec<Vec<u8>> = vec![
            Vec::new(),
            vec![0xff],
            vec![0xe2, 0x82],
            b"\r\r\r\n\n\r".to_vec(),
            vec![0; 5000],
            noise,
            long,
            "é".repeat(100_000).into_bytes(),
            b"\x1b[2J\x1b]0;x\x07".to_vec(),
        ];
        for data in cases {
            let size = data.len() as u64;
            let c = Content::new(data, size);
            for line in 0..c.line_count().min(50) {
                let cells = c.line_cells(line);
                let _ = wrap_cells(&cells, 80);
            }
            assert!(c.hex_rows() >= 1);
            let mut v = Viewer::new(Path::new("/x"), 1);
            v.loaded(Ok(c));
            let _ = v.find(true, 40);
        }
    }

    #[tokio::test]
    async fn load_limited_stops_at_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.txt");
        std::fs::write(&p, vec![b'a'; 3000]).unwrap();
        let c = load_limited(&Location::local(p.clone()), 1000)
            .await
            .unwrap();
        assert_eq!(c.data().len(), 1000);
        assert_eq!(c.size(), 3000);
        assert!(c.truncated());
        let c = load(&Location::local(p)).await.unwrap();
        assert_eq!(c.data().len(), 3000);
        assert!(!c.truncated());
    }
}
