//! Text helpers for the documentation linter.
//!
//! These functions replace regular expressions. Each function does one clean step.

pub const CODE_MARK: char = '\u{E000}';
pub const QUOTE_MARK: char = '\u{E001}';

/// Remove the text that the rules must not check. Return the rest.
pub fn clean_text(s: &str) -> String {
    let s = replace_code_spans(s);
    let s = replace_links(&s);
    let s = remove_urls(&s);
    let s = replace_pairs(&s, '"', '"');
    let s = replace_pairs(&s, '\u{201C}', '\u{201D}');
    s.trim().trim_start_matches(['>', ' ']).to_string()
}

/// Remove HTML comments from a line. The flag tracks a comment that continues on the next line.
pub fn strip_html_comments(line: &str, in_comment: &mut bool) -> String {
    let mut out = String::new();
    let mut rest = line;
    loop {
        if *in_comment {
            match rest.find("-->") {
                None => return out,
                Some(end) => {
                    rest = &rest[end + 3..];
                    *in_comment = false;
                }
            }
        }
        match rest.find("<!--") {
            None => {
                out.push_str(rest);
                return out;
            }
            Some(start) => {
                out.push_str(&rest[..start]);
                rest = &rest[start + 4..];
                *in_comment = true;
            }
        }
    }
}

/// Return the text after a list marker, or `None` if the line is not a list entry.
pub fn strip_list_marker(s: &str) -> Option<&str> {
    let after = if let Some(rest) = s.strip_prefix(['-', '*', '+']) {
        rest
    } else {
        let digits = s.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        s[digits..].strip_prefix('.')?
    };
    let trimmed = after.trim_start_matches(['\t', '\n', '\u{c}', '\r', ' ']);
    if trimmed.len() == after.len() {
        return None;
    }
    Some(trimmed)
}

/// Return true if the line holds only dashes, colons and pipes.
pub fn is_separator_row(s: &str) -> bool {
    s.contains('-') && s.trim_matches(['|', '-', ':', ' ', '\t']).is_empty()
}

/// Return true if the character can be inside a word token.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '\u{2019}' || c == '-'
}

/// Split text into lower-case word tokens. Each mark is a token.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        if is_word_char(c) {
            cur.extend(c.to_lowercase());
            continue;
        }
        if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
        if c == CODE_MARK || c == QUOTE_MARK {
            tokens.push(c.to_string());
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

/// Return true if the text is one word.
pub fn is_word(w: &str) -> bool {
    let mut chars = w.chars();
    chars.next().is_some_and(char::is_alphanumeric) && chars.all(is_word_char)
}

fn code_span_end(chars: &[char], start: usize) -> Option<usize> {
    let mut j = start;
    while chars.get(j) == Some(&'`') {
        j += 1;
    }
    let body = j;
    while chars.get(j).is_some_and(|c| *c != '`') {
        j += 1;
    }
    if j == body {
        return None;
    }
    let close = j;
    while chars.get(j) == Some(&'`') {
        j += 1;
    }
    (j > close).then_some(j)
}

fn replace_code_spans(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        if c == '`'
            && let Some(end) = code_span_end(&chars, i)
        {
            out.push(CODE_MARK);
            i = end;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn link_end(chars: &[char], start: usize) -> Option<(usize, usize)> {
    let close = start + 1 + chars.get(start + 1..)?.iter().position(|c| *c == ']')?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let paren = close + 2 + chars.get(close + 2..)?.iter().position(|c| *c == ')')?;
    Some((close, paren + 1))
}

fn replace_links(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        if c == '['
            && let Some((close, end)) = link_end(&chars, i)
        {
            out.extend(&chars[i + 1..close]);
            i = end;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn remove_urls(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(p) = rest.find("http") {
        let after = &rest[p + 4..];
        let after = after.strip_prefix('s').unwrap_or(after);
        if let Some(tail) = after.strip_prefix("://")
            && tail.chars().next().is_some_and(|c| !c.is_whitespace())
        {
            out.push_str(&rest[..p]);
            let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
            rest = &tail[end..];
            continue;
        }
        out.push_str(&rest[..p + 4]);
        rest = &rest[p + 4..];
    }
    out.push_str(rest);
    out
}

fn replace_pairs(s: &str, open: char, close: char) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find(open) {
        let body = &rest[a + open.len_utf8()..];
        let Some(b) = body.find(close) else { break };
        out.push_str(&rest[..a]);
        out.push(QUOTE_MARK);
        rest = &body[b + close.len_utf8()..];
    }
    out.push_str(rest);
    out
}
