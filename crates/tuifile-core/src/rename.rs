//! The name patterns of the multi-rename and the check of the new names.
//!
//! `plan` computes the new name of each entry. It does not change the
//! file system. The rules are in "Multi-rename" in `docs/PLAN.md`.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fmt;
use std::os::unix::ffi::OsStrExt;
use std::time::SystemTime;

use chrono::{DateTime, Local};
use regex::Regex;

/// The longest name that the file system accepts, in bytes.
const MAX_NAME: usize = 255;

/// An error in the options. The new names are not available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternError {
    /// The name pattern has a `[` without a `]`.
    Unclosed,
    /// The name pattern has a placeholder that does not exist.
    UnknownPlaceholder(String),
    /// The range of `[N]` is not correct. The first character is 1.
    BadRange(String),
    /// The regular expression in Search is not correct.
    Regex(String),
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PatternError::Unclosed => write!(f, "The name pattern has a [ without a ]"),
            PatternError::UnknownPlaceholder(p) => {
                write!(f, "Unknown placeholder in the name pattern: [{p}]")
            }
            PatternError::BadRange(p) => write!(f, "Incorrect range in the name pattern: [{p}]"),
            PatternError::Regex(m) => write!(f, "Incorrect regular expression: {m}"),
        }
    }
}

impl std::error::Error for PatternError {}

/// The change of the letters of a new name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Case {
    /// Do not change the letters.
    #[default]
    Keep,
    /// Change all letters to lower case.
    Lower,
    /// Change all letters to upper case.
    Upper,
    /// Change the first character to upper case and all other characters to lower case.
    FirstUpper,
}

/// The options of a multi-rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The name pattern, for example `[N].[E]`.
    pub pattern: String,
    /// The text to find in the new name. Empty text finds nothing.
    pub search: String,
    /// The text that replaces each match of `search`.
    pub replace: String,
    /// When true, `search` is a regular expression and `replace` can use `$1`.
    pub regex: bool,
    /// The change of the letters. The program applies it last.
    pub case: Case,
    /// The value of `[C]` for the first entry.
    pub counter_start: i64,
    /// The value that `[C]` adds for each next entry.
    pub counter_step: i64,
    /// The minimum number of digits of `[C]`. The program adds zeros at the left.
    pub counter_digits: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            pattern: "[N].[E]".to_string(),
            search: String::new(),
            replace: String::new(),
            regex: false,
            case: Case::Keep,
            counter_start: 1,
            counter_step: 1,
            counter_digits: 1,
        }
    }
}

/// An entry to rename.
#[derive(Debug, Clone)]
pub struct RenameInput {
    /// The old name.
    pub name: OsString,
    /// True when the entry is a directory.
    pub is_dir: bool,
    /// The modification time, for `[D]`. When it is not known, `[D]` is empty.
    pub mtime: Option<SystemTime>,
}

/// A problem of a new name. An entry with a problem must not be renamed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// The new name is empty.
    Empty,
    /// The new name is `.` or `..`.
    DotName,
    /// The new name has a `/` or a null character.
    InvalidChar,
    /// The new name is longer than 255 bytes.
    TooLong,
    /// Two entries get this new name.
    Duplicate,
    /// The new name is the name of an entry that the job does not rename.
    Exists,
    /// The old name is not UTF-8. The name pattern cannot use it.
    NonUtf8,
}

/// The old name and the new name of an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedName {
    /// The old name.
    pub old: OsString,
    /// The new name. For an old name that is not UTF-8, it has replacement characters.
    pub new: OsString,
    /// The problem of the new name, when there is one.
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Lit(String),
    /// `[N]`, `[Nx]`, `[Nx-]` and `[Nx-y]`. The values are 1-based.
    Name(Option<(usize, Option<usize>)>),
    Ext,
    Counter,
    Parent,
    Date,
}

fn push_lit(tokens: &mut Vec<Token>, s: &str) {
    if let Some(Token::Lit(last)) = tokens.last_mut() {
        last.push_str(s);
    } else {
        tokens.push(Token::Lit(s.to_string()));
    }
}

fn parse_range(body: &str) -> Result<(usize, Option<usize>), PatternError> {
    let bad = || PatternError::BadRange(format!("N{body}"));
    let num = |s: &str| s.parse::<usize>().map_err(|_| bad());
    let (start, end) = match body.split_once('-') {
        None => {
            let x = num(body)?;
            (x, Some(x))
        }
        Some((x, "")) => (num(x)?, None),
        Some((x, y)) => (num(x)?, Some(num(y)?)),
    };
    if start == 0 || end == Some(0) {
        return Err(bad());
    }
    Ok((start, end))
}

fn parse(pattern: &str) -> Result<Vec<Token>, PatternError> {
    let mut tokens = Vec::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if c == '[' {
            if let Some(r) = rest.strip_prefix("[[") {
                push_lit(&mut tokens, "[");
                rest = r;
                continue;
            }
            let inner = &rest[1..];
            let close = inner.find(']').ok_or(PatternError::Unclosed)?;
            let body = &inner[..close];
            tokens.push(match body {
                "N" => Token::Name(None),
                "E" => Token::Ext,
                "C" => Token::Counter,
                "P" => Token::Parent,
                "D" => Token::Date,
                _ => match body.strip_prefix('N') {
                    Some(r) if r.starts_with(|c: char| c.is_ascii_digit()) => {
                        Token::Name(Some(parse_range(r)?))
                    }
                    _ => return Err(PatternError::UnknownPlaceholder(body.to_string())),
                },
            });
            rest = &inner[close + 1..];
        } else if let Some(r) = rest.strip_prefix("]]") {
            push_lit(&mut tokens, "]");
            rest = r;
        } else {
            push_lit(&mut tokens, &rest[..c.len_utf8()]);
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(tokens)
}

/// Split a name into the name without extension and the extension.
///
/// The extension is the text after the last dot. A dot at the start of
/// the name does not start an extension, so `.bashrc` has no extension.
/// Directories split in the same way as files.
pub fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

fn clip(stem: &str, range: Option<(usize, Option<usize>)>) -> String {
    match range {
        None => stem.to_string(),
        Some((x, y)) => {
            let count = y.map_or(usize::MAX, |y| y.saturating_add(1).saturating_sub(x));
            stem.chars().skip(x - 1).take(count).collect()
        }
    }
}

fn expand(
    tokens: &[Token],
    input: &str,
    mtime: Option<SystemTime>,
    parent: &str,
    counter: &str,
) -> String {
    let (stem, ext) = split_name(input);
    let mut out = String::new();
    for (i, t) in tokens.iter().enumerate() {
        match t {
            Token::Lit(s) => out.push_str(s),
            Token::Name(r) => out.push_str(&clip(stem, *r)),
            Token::Ext => {
                // An empty extension removes the dot before `[E]`.
                if ext.is_empty()
                    && i > 0
                    && matches!(&tokens[i - 1], Token::Lit(s) if s.ends_with('.'))
                {
                    out.pop();
                }
                out.push_str(ext);
            }
            Token::Counter => out.push_str(counter),
            Token::Parent => out.push_str(parent),
            Token::Date => {
                if let Some(t) = mtime {
                    out.push_str(&DateTime::<Local>::from(t).format("%Y-%m-%d").to_string());
                }
            }
        }
    }
    out
}

fn apply_case(s: &str, case: Case) -> String {
    match case {
        Case::Keep => s.to_string(),
        Case::Lower => s.to_lowercase(),
        Case::Upper => s.to_uppercase(),
        Case::FirstUpper => {
            let mut chars = s.chars();
            match chars.next() {
                None => String::new(),
                Some(c) => c
                    .to_uppercase()
                    .chain(chars.as_str().to_lowercase().chars())
                    .collect(),
            }
        }
    }
}

fn check(new: &str) -> Option<Problem> {
    if new.is_empty() {
        Some(Problem::Empty)
    } else if new == "." || new == ".." {
        Some(Problem::DotName)
    } else if new.contains(['/', '\0']) {
        Some(Problem::InvalidChar)
    } else if new.len() > MAX_NAME {
        Some(Problem::TooLong)
    } else {
        None
    }
}

/// Compute the new names of `entries`.
///
/// `parent_name` is the value of `[P]`. `others` has the names in the
/// directory that the job does not rename. The counter of the first
/// entry is `counter_start`. The order of the new names is the order of
/// `entries`. A new name that is equal to the old name has no problem,
/// but it can cause `Duplicate` for another entry. An entry whose old
/// name is not UTF-8 gets the problem `NonUtf8`.
pub fn plan(
    entries: &[RenameInput],
    parent_name: &str,
    others: &HashSet<OsString>,
    options: &Options,
) -> Result<Vec<PlannedName>, PatternError> {
    let tokens = parse(&options.pattern)?;
    let regex = if options.regex && !options.search.is_empty() {
        Some(Regex::new(&options.search).map_err(|e| PatternError::Regex(e.to_string()))?)
    } else {
        None
    };
    let mut out = Vec::with_capacity(entries.len());
    for (i, e) in entries.iter().enumerate() {
        let lossy = e.name.to_string_lossy();
        let n = options
            .counter_start
            .saturating_add(options.counter_step.saturating_mul(i as i64));
        let counter = format!("{n:0width$}", width = options.counter_digits);
        let mut new = expand(&tokens, &lossy, e.mtime, parent_name, &counter);
        if let Some(re) = &regex {
            new = re.replace_all(&new, options.replace.as_str()).into_owned();
        } else if !options.regex && !options.search.is_empty() {
            new = new.replace(&options.search, &options.replace);
        }
        let new = apply_case(&new, options.case);
        let problem = if std::str::from_utf8(e.name.as_bytes()).is_err() {
            Some(Problem::NonUtf8)
        } else if new.as_bytes() == e.name.as_bytes() {
            None
        } else {
            check(&new)
        };
        out.push(PlannedName {
            old: e.name.clone(),
            new: OsString::from(new),
            problem,
        });
    }
    let mut count: HashMap<&OsString, usize> = HashMap::new();
    for p in &out {
        *count.entry(&p.new).or_default() += 1;
    }
    let dup: HashSet<OsString> = count
        .into_iter()
        .filter(|(_, c)| *c > 1)
        .map(|(n, _)| n.clone())
        .collect();
    for p in &mut out {
        if p.problem.is_some() || p.new == p.old {
            continue;
        }
        if dup.contains(&p.new) {
            p.problem = Some(Problem::Duplicate);
        } else if others.contains(&p.new) {
            p.problem = Some(Problem::Exists);
        }
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn input(name: &str) -> RenameInput {
        RenameInput {
            name: name.into(),
            is_dir: false,
            mtime: None,
        }
    }

    fn opts(pattern: &str) -> Options {
        Options {
            pattern: pattern.to_string(),
            ..Options::default()
        }
    }

    fn news(names: &[&str], o: &Options) -> Vec<String> {
        let entries: Vec<_> = names.iter().map(|n| input(n)).collect();
        plan(&entries, "dir", &HashSet::new(), o)
            .unwrap()
            .into_iter()
            .map(|p| p.new.into_string().unwrap())
            .collect()
    }

    fn one(name: &str, o: &Options) -> String {
        news(&[name], o).remove(0)
    }

    #[test]
    fn pattern_table() {
        let t = [
            ("[N].[E]", "photo.jpg", "photo.jpg"),
            ("[N]", "photo.jpg", "photo"),
            ("[N2-4]", "photo.jpg", "hot"),
            ("[N2-4].[E]", "photo.jpg", "hot.jpg"),
            ("[N3]", "photo.jpg", "o"),
            ("[N3-]", "photo.jpg", "oto"),
            ("[N4-99]", "photo.jpg", "to"),
            ("[N9-12]", "photo.jpg", ""),
            ("[N4-2]", "photo.jpg", ""),
            ("[N2-3]", "äöüß.txt", "öü"),
            ("[E]", "photo.jpg", "jpg"),
            ("[E]", "a.tar.gz", "gz"),
            ("[N]", "a.tar.gz", "a.tar"),
            ("[N]", ".bashrc", ".bashrc"),
            ("[E]", ".bashrc", ""),
            ("[N]", ".a.b", ".a"),
            ("[P]_[N]", "x.txt", "dir_x"),
            ("[[N]]", "x.txt", "[N]"),
            ("a[[b]]c", "x", "a[b]c"),
            ("x]y", "x", "x]y"),
            ("[N]-[C]", "x.txt", "x-1"),
        ];
        for (p, name, want) in t {
            assert_eq!(one(name, &opts(p)), want, "{p} on {name}");
        }
    }

    #[test]
    fn pattern_errors() {
        let t = [
            ("[N", PatternError::Unclosed),
            ("a[", PatternError::Unclosed),
            ("[X]", PatternError::UnknownPlaceholder("X".into())),
            ("[]", PatternError::UnknownPlaceholder(String::new())),
            ("[n]", PatternError::UnknownPlaceholder("n".into())),
            ("[Nx]", PatternError::UnknownPlaceholder("Nx".into())),
            ("[N0]", PatternError::BadRange("N0".into())),
            ("[N0-3]", PatternError::BadRange("N0-3".into())),
            ("[N2-0]", PatternError::BadRange("N2-0".into())),
            ("[N2-x]", PatternError::BadRange("N2-x".into())),
        ];
        for (p, want) in t {
            let r = plan(&[input("a")], "d", &HashSet::new(), &opts(p));
            assert_eq!(r.unwrap_err(), want, "{p}");
        }
        assert!(!PatternError::Unclosed.to_string().is_empty());
    }

    #[test]
    fn empty_extension_removes_the_dot() {
        assert_eq!(one("README", &opts("[N].[E]")), "README");
        assert_eq!(one("a.txt", &opts("[N].[E]")), "a.txt");
        assert_eq!(one("README", &opts("[N]-x.[E]")), "README-x");
        assert_eq!(one("README", &opts("[N]..[E]")), "README.");
        assert_eq!(one("README", &opts("[N].bak.[E]")), "README.bak");
        assert_eq!(one("README", &opts("[N].[N]")), "README.README");
        assert_eq!(one("README", &opts("[N]-[E]")), "README-");
        assert_eq!(one("README", &opts("[N].[[.[E]")), "README.[");
    }

    #[test]
    fn counter_start_step_digits() {
        let mut o = opts("f[C]");
        o.counter_start = 8;
        o.counter_step = 2;
        o.counter_digits = 3;
        assert_eq!(news(&["a", "b", "c"], &o), ["f008", "f010", "f012"]);
        o.counter_digits = 1;
        o.counter_start = 99;
        o.counter_step = 1;
        assert_eq!(news(&["a", "b"], &o), ["f99", "f100"]);
    }

    #[test]
    fn date_uses_local_time() {
        let t = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut e = input("a.txt");
        e.mtime = Some(t);
        let want = DateTime::<Local>::from(t).format("%Y-%m-%d").to_string();
        let r = plan(&[e], "d", &HashSet::new(), &opts("[D]_[N]")).unwrap();
        assert_eq!(r[0].new, OsString::from(format!("{want}_a")));
        assert_eq!(want.len(), 10);
        assert_eq!(one("a", &opts("[D]")), "");
    }

    #[test]
    fn search_and_replace() {
        let mut o = opts("[N].[E]");
        o.search = "a".into();
        o.replace = "AA".into();
        assert_eq!(one("banana.txt", &o), "bAAnAAnAA.txt");
        o.search = ".".into();
        o.replace = "_".into();
        assert_eq!(one("a.b.txt", &o), "a_b_txt");
        o.search = String::new();
        assert_eq!(one("a.txt", &o), "a.txt");
    }

    #[test]
    fn regex_with_groups() {
        let mut o = opts("[N].[E]");
        o.regex = true;
        o.search = r"(\d+)-(\w+)".into();
        o.replace = "${2}_${1}".into();
        assert_eq!(one("12-abc.txt", &o), "abc_12.txt");
        o.search = "a.".into();
        o.replace = String::new();
        assert_eq!(one("xabyac.txt", &o), "xy.txt");
        o.search = "(".into();
        let e = plan(&[input("a")], "d", &HashSet::new(), &o).unwrap_err();
        assert!(matches!(e, PatternError::Regex(_)));
        o.regex = false;
        assert_eq!(one("a(b", &o), "ab");
    }

    #[test]
    fn case_modes() {
        let mut o = opts("[N].[E]");
        o.case = Case::Lower;
        assert_eq!(one("AbC.TXT", &o), "abc.txt");
        o.case = Case::Upper;
        assert_eq!(one("AbC.txt", &o), "ABC.TXT");
        o.case = Case::FirstUpper;
        assert_eq!(one("aBC dEF.TXT", &o), "Abc def.txt");
        assert_eq!(one("élan.txt", &o), "Élan.txt");
        o.case = Case::Keep;
        assert_eq!(one("aBC.txt", &o), "aBC.txt");
    }

    #[test]
    fn order_is_pattern_then_search_then_case() {
        let mut o = opts("X[N].[E]");
        o.search = "X".into();
        o.replace = "y".into();
        o.case = Case::Upper;
        assert_eq!(one("a.txt", &o), "YA.TXT");
    }

    fn problems(names: &[&str], others: &[&str], o: &Options) -> Vec<Option<Problem>> {
        let entries: Vec<_> = names.iter().map(|n| input(n)).collect();
        let others = others.iter().map(OsString::from).collect();
        plan(&entries, "d", &others, o)
            .unwrap()
            .into_iter()
            .map(|p| p.problem)
            .collect()
    }

    #[test]
    fn problem_detection() {
        assert_eq!(problems(&["a"], &[], &opts("")), [Some(Problem::Empty)]);
        assert_eq!(problems(&["a"], &[], &opts("[[")), [None]);
        assert_eq!(problems(&["a"], &[], &opts(".")), [Some(Problem::DotName)]);
        assert_eq!(problems(&["a"], &[], &opts("..")), [Some(Problem::DotName)]);
        assert_eq!(
            problems(&["a"], &[], &opts("x/y")),
            [Some(Problem::InvalidChar)]
        );
        assert_eq!(
            problems(&["a"], &[], &opts(&"x".repeat(256))),
            [Some(Problem::TooLong)]
        );
        assert_eq!(problems(&["a"], &[], &opts("z")), [None]);
        assert_eq!(
            problems(&["a", "b"], &[], &opts("z")),
            [Some(Problem::Duplicate); 2]
        );
        assert_eq!(
            problems(&["a"], &["z"], &opts("z")),
            [Some(Problem::Exists)]
        );
    }

    #[test]
    fn unchanged_name_is_not_a_problem() {
        assert_eq!(problems(&["a"], &["a"], &opts("[N]")), [None]);
    }

    #[test]
    fn new_name_may_be_the_old_name_of_another_entry() {
        let e = [input("a"), input("b")];
        let mut o = opts("[C]");
        o.counter_start = 1;
        let r = plan(&e, "d", &HashSet::new(), &o).unwrap();
        assert!(r.iter().all(|p| p.problem.is_none()));
        let e = [input("2"), input("1")];
        let r = plan(&e, "d", &HashSet::new(), &o).unwrap();
        assert_eq!(r[0].new, "1");
        assert_eq!(r[1].new, "2");
        assert!(r.iter().all(|p| p.problem.is_none()));
    }

    #[test]
    fn non_utf8_name_is_a_problem() {
        let name = OsString::from(std::ffi::OsStr::from_bytes(b"a\xff.txt"));
        let e = RenameInput {
            name: name.clone(),
            is_dir: false,
            mtime: None,
        };
        let r = plan(&[e], "d", &HashSet::new(), &opts("x[N]")).unwrap();
        assert_eq!(r[0].old, name);
        assert_eq!(r[0].problem, Some(Problem::NonUtf8));
        assert_eq!(r[0].new, "xa\u{fffd}");
    }

    #[test]
    fn directories_split_like_files() {
        let mut e = input("v1.2");
        e.is_dir = true;
        let r = plan(&[e], "d", &HashSet::new(), &opts("[N]_[E]")).unwrap();
        assert_eq!(r[0].new, "v1_2");
    }
}
