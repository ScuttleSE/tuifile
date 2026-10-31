//! Documentation linter. It checks documents against some rules of ASD-STE100.
//!
//! The rules are `length`, `semicolon`, `phrasal`, `marketing`, `perfect` and `term`.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

use crate::text::{
    clean_text, is_separator_row, is_word, strip_html_comments, strip_list_marker, tokenize,
};

const IGNORE_MARKER: &str = "<!-- doclint:ignore -->";
const MAX_WORDS: usize = 25;

const MARKETING: &[&str] = &[
    "seamless",
    "seamlessly",
    "robust",
    "powerful",
    "cutting-edge",
    "effortless",
    "effortlessly",
    "blazing",
    "simply",
    "basically",
    "actually",
    "really",
    "very",
    "utilize",
    "utilise",
    "leverage",
];

const PAST_PARTICIPLES: &[&str] = &[
    "been", "done", "gone", "made", "seen", "written", "given", "taken", "become", "begun", "run",
    "set", "put", "found", "got", "gotten", "shown", "known", "left", "kept", "built", "sent",
    "read", "held",
];

const BETWEEN_WORDS: &[&str] = &["not", "already", "never", "just", "since"];

const ABBREVIATIONS: &[&str] = &["e.g.", "i.e.", "etc.", "vs."];

const PHRASAL_VERBS: &[&str] = &[
    "set up",
    "log in",
    "log out",
    "sign in",
    "sign up",
    "spin up",
    "start up",
    "shut down",
    "look up",
    "find out",
    "carry out",
    "check out",
    "fill in",
    "fill out",
    "pick up",
    "turn on",
    "turn off",
    "switch on",
    "switch off",
    "figure out",
    "point out",
    "back up",
    "reach out",
    "dive into",
    "kick off",
    "end up",
    "take over",
    "hand over",
    "bring up",
    "show up",
    "give up",
    "run out",
];

/// Map each inflected phrase, such as "logged in", to its base form.
static PHRASAL_FORMS: LazyLock<HashMap<String, &'static str>> = LazyLock::new(|| {
    let mut forms = HashMap::new();
    for phrase in PHRASAL_VERBS {
        let (first, rest) = phrase.split_once(' ').unwrap_or((phrase, ""));
        for form in inflections(first) {
            forms.insert(format!("{form} {rest}"), *phrase);
        }
    }
    forms
});

/// One rule violation or warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub file: String,
    /// The line number. The first line is 1.
    pub line: usize,
    pub rule: &'static str,
    pub msg: String,
    /// A warning does not cause a failure.
    pub warn: bool,
}

/// A paragraph, a list entry, a heading or a table cell.
struct Unit {
    segs: Vec<Segment>,
    /// Headings have no length check.
    no_length: bool,
}

struct Segment {
    line: usize,
    text: String,
}

fn segment(line: usize, text: String) -> Segment {
    Segment { line, text }
}

/// Check the prose of a Markdown document.
pub fn check_markdown(file: &str, src: &str, rejected: &HashMap<String, String>) -> Vec<Finding> {
    let mut units: Vec<Unit> = Vec::new();
    let mut cur: Option<Unit> = None;
    let mut in_list = false;
    let mut in_fence = false;
    let mut in_comment = false;
    let mut skip_next = false;

    let flush = |cur: &mut Option<Unit>, in_list: &mut bool, units: &mut Vec<Unit>| {
        if let Some(unit) = cur.take() {
            units.push(unit);
        }
        *in_list = false;
    };

    for (i, raw) in src.split('\n').enumerate() {
        let no = i + 1;
        if skip_next {
            skip_next = false;
            flush(&mut cur, &mut in_list, &mut units);
            continue;
        }
        if raw.contains(IGNORE_MARKER) {
            skip_next = true;
            flush(&mut cur, &mut in_list, &mut units);
            continue;
        }
        if raw.trim().starts_with("```") {
            flush(&mut cur, &mut in_list, &mut units);
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        let line = strip_html_comments(raw, &mut in_comment);
        let s = line.trim();
        if s.is_empty() {
            flush(&mut cur, &mut in_list, &mut units);
        } else if s.starts_with('#') {
            flush(&mut cur, &mut in_list, &mut units);
            let text = clean_text(s.trim_start_matches('#'));
            if !text.is_empty() {
                units.push(Unit {
                    segs: vec![segment(no, text)],
                    no_length: true,
                });
            }
        } else if s.starts_with('|') {
            flush(&mut cur, &mut in_list, &mut units);
            if is_separator_row(s) {
                continue;
            }
            for cell in s.trim_matches('|').split('|') {
                let text = clean_text(cell);
                if !text.is_empty() {
                    units.push(Unit {
                        segs: vec![segment(no, text)],
                        no_length: false,
                    });
                }
            }
        } else if let Some(item) = strip_list_marker(s) {
            flush(&mut cur, &mut in_list, &mut units);
            cur = Some(Unit {
                segs: vec![segment(no, clean_text(item))],
                no_length: false,
            });
            in_list = true;
        } else {
            let indented = line.starts_with([' ', '\t']);
            if in_list && !indented {
                flush(&mut cur, &mut in_list, &mut units);
            }
            cur.get_or_insert_with(|| Unit {
                segs: Vec::new(),
                no_length: false,
            })
            .segs
            .push(segment(no, clean_text(s)));
        }
    }
    flush(&mut cur, &mut in_list, &mut units);
    check_units(file, &units, rejected)
}

/// Check the comment lines of a TOML file.
pub fn check_toml_comments(
    file: &str,
    src: &str,
    rejected: &HashMap<String, String>,
) -> Vec<Finding> {
    let mut units = Vec::new();
    let mut skip_next = false;
    for (i, line) in src.split('\n').enumerate() {
        if skip_next {
            skip_next = false;
            continue;
        }
        if line.contains(IGNORE_MARKER) {
            skip_next = true;
            continue;
        }
        let s = line.trim();
        if !s.starts_with('#') {
            continue;
        }
        let text = clean_text(s.trim_start_matches('#'));
        if !text.is_empty() {
            units.push(Unit {
                segs: vec![segment(i + 1, text)],
                no_length: false,
            });
        }
    }
    check_units(file, &units, rejected)
}

/// Check the Rust doc comments of a file. All findings are warnings.
///
/// The text of each `///` and `//!` line goes to the Markdown checker. Other lines become empty.
/// Line numbers stay the same.
pub fn check_rust_comments(
    file: &str,
    src: &str,
    rejected: &HashMap<String, String>,
) -> Vec<Finding> {
    let lines: Vec<&str> = src
        .split('\n')
        .map(|line| {
            let t = line.trim_start();
            if t.starts_with("////") {
                ""
            } else {
                t.strip_prefix("///")
                    .or_else(|| t.strip_prefix("//!"))
                    .unwrap_or("")
            }
        })
        .collect();
    let mut findings = check_markdown(file, &lines.join("\n"), rejected);
    for finding in &mut findings {
        finding.warn = true;
    }
    findings
}

/// Run the checker for the file type of the file.
pub fn check_file(
    file: &str,
    src: &str,
    rejected: &HashMap<String, String>,
) -> Result<Vec<Finding>, String> {
    match Path::new(file).extension().and_then(|e| e.to_str()) {
        Some("md") => Ok(check_markdown(file, src, rejected)),
        Some("toml") => Ok(check_toml_comments(file, src, rejected)),
        Some("rs") => Ok(check_rust_comments(file, src, rejected)),
        _ => Err(format!("no checker for {file}")),
    }
}

/// Read the "Do not use" column of the Terms section of the glossary.
///
/// Return a map from each rejected word, in lower case, to the term to use.
pub fn rejected_terms(glossary: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut in_terms = false;
    for line in glossary.split('\n') {
        if line.starts_with("## ") {
            in_terms = line.trim() == "## Terms";
            continue;
        }
        let t = line.trim();
        if !in_terms || !t.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = t.trim_matches('|').split('|').collect();
        let (Some(first), Some(third)) = (cells.first(), cells.get(2)) else {
            continue;
        };
        let term = first.replace(['*', '`'], "");
        let term = term.trim();
        if term.is_empty() {
            continue;
        }
        for w in third.split(',') {
            let w = w
                .trim_matches([' ', '\t', '`', '"', '\'', '*'])
                .to_lowercase();
            if is_word(&w) {
                out.insert(w, term.to_string());
            }
        }
    }
    out
}

/// Return the files that match the patterns in `root/.doclint`.
///
/// The paths are sorted and unique. Directories are skipped.
pub fn listed_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let list = root.join(".doclint");
    let data = std::fs::read_to_string(&list)
        .map_err(|e| format!("cannot read {}: {e}", list.display()))?;
    let mut files = Vec::new();
    for line in data.split('\n') {
        let pat = line.trim();
        if pat.is_empty() || pat.starts_with('#') {
            continue;
        }
        files.extend(glob_files(root, pat)?);
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// Return the files that match a glob pattern below the root. Directories are skipped.
fn glob_files(root: &Path, pat: &str) -> Result<Vec<PathBuf>, String> {
    let full = format!("{}/{pat}", glob::Pattern::escape(&root.to_string_lossy()));
    let paths = glob::glob(&full).map_err(|e| format!("bad pattern {pat}: {e}"))?;
    Ok(paths
        .flatten()
        .filter(|p| p.is_file() && !p.components().any(|c| c.as_os_str() == "target"))
        .collect())
}

/// Return the nearest directory at or above `dir` that holds a `.doclint` file.
pub fn find_root(dir: &Path) -> Result<PathBuf, String> {
    dir.ancestors()
        .find(|d| d.join(".doclint").is_file())
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("no .doclint above {}", dir.display()))
}

fn check_units(file: &str, units: &[Unit], rejected: &HashMap<String, String>) -> Vec<Finding> {
    let mut out = Vec::new();
    for u in units {
        let mut starts = Vec::new();
        let mut parts = Vec::new();
        let mut off = 0;
        for sg in &u.segs {
            starts.push(off);
            parts.push(sg.text.as_str());
            off += sg.text.len() + 1;
        }
        let joined = parts.join(" ");
        for (sp_start, sp_end) in split_sentences(&joined) {
            let mut start = sp_start;
            while start < sp_end && joined.as_bytes().get(start).is_some_and(is_space) {
                start += 1;
            }
            let text = joined.get(start..sp_end).unwrap_or("").trim();
            if text.is_empty() {
                continue;
            }
            let idx = segment_at(&starts, start);
            let line = u.segs.get(idx).map_or(0, |s| s.line);
            out.extend(check_sentence(file, line, text, u.no_length, rejected));
        }
    }
    out
}

fn check_sentence(
    file: &str,
    line: usize,
    text: &str,
    no_length: bool,
    rejected: &HashMap<String, String>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |rule: &'static str, msg: String, warn: bool| {
        out.push(Finding {
            file: file.to_string(),
            line,
            rule,
            msg,
            warn,
        });
    };

    let n = text.split_whitespace().count();
    if !no_length && n > MAX_WORDS {
        add(
            "length",
            format!("sentence has {n} words (max {MAX_WORDS})"),
            false,
        );
    }
    if text.contains(';') {
        add("semicolon", "write two sentences".to_string(), false);
    }

    let tokens = tokenize(text);

    for pair in tokens.windows(2) {
        if let [a, b] = pair
            && let Some(p) = PHRASAL_FORMS.get(&format!("{a} {b}"))
        {
            add(
                "phrasal",
                format!("phrasal verb \"{p}\": use one verb"),
                false,
            );
        }
    }

    for t in &tokens {
        if MARKETING.contains(&t.as_str()) {
            add("marketing", format!("avoid \"{t}\""), false);
        }
        if let Some((word, term)) = rejected_word(t, rejected) {
            add("term", format!("use \"{term}\", not \"{word}\""), false);
        }
    }

    for (i, t) in tokens.iter().enumerate() {
        if t != "has" && t != "have" {
            continue;
        }
        let mut j = i + 1;
        if tokens
            .get(j)
            .is_some_and(|n| BETWEEN_WORDS.contains(&n.as_str()) || n.ends_with("ly"))
        {
            j += 1;
        }
        if tokens
            .get(j)
            .is_some_and(|n| n.ends_with("ed") || PAST_PARTICIPLES.contains(&n.as_str()))
        {
            add(
                "perfect",
                "present perfect \"has been\": use a simple tense if possible".to_string(),
                true,
            );
        }
    }
    out
}

/// Return the byte ranges of the sentences in the text.
fn split_sentences(s: &str) -> Vec<(usize, usize)> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    for (i, &c) in bytes.iter().enumerate() {
        if c != b'.' && c != b'?' && c != b'!' {
            continue;
        }
        if bytes.get(i + 1).is_some_and(|n| !is_space(n)) {
            continue;
        }
        if c == b'.' && s.get(..=i).is_some_and(is_abbreviation) {
            continue;
        }
        out.push((start, i + 1));
        start = i + 1;
    }
    if start < s.len() {
        out.push((start, s.len()));
    }
    out
}

/// Return true if the text ends in a known abbreviation.
fn is_abbreviation(s: &str) -> bool {
    let word = s.rfind([' ', '\t', '\n']).map_or(s, |i| &s[i + 1..]);
    let word = word
        .trim_start_matches(['(', '"', '\'', '[', '*', '_'])
        .to_lowercase();
    ABBREVIATIONS.contains(&word.as_str())
}

/// Return the index of the segment that holds the byte position.
fn segment_at(starts: &[usize], pos: usize) -> usize {
    starts.iter().rposition(|&st| st <= pos).unwrap_or(0)
}

/// Return the rejected word and its term if the token is a rejected word or its plural.
fn rejected_word<'a>(
    t: &'a str,
    rejected: &'a HashMap<String, String>,
) -> Option<(&'a str, &'a str)> {
    if let Some(term) = rejected.get(t) {
        return Some((t, term));
    }
    let base = t.strip_suffix('s')?;
    rejected.get(base).map(|term| (base, term.as_str()))
}

fn is_space(c: &u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

/// Return the forms of a verb with the endings -s, -ed and -ing.
fn inflections(w: &str) -> Vec<String> {
    let mut out: Vec<String> = [w.to_string()]
        .into_iter()
        .chain(["s", "es", "ed", "ing"].iter().map(|e| format!("{w}{e}")))
        .collect();
    let b = w.as_bytes();
    let n = b.len();
    let stem = &w[..n.saturating_sub(1)];
    if w.ends_with('e') {
        out.push(format!("{w}d"));
        out.push(format!("{stem}ing"));
    }
    if w.ends_with('y') {
        out.push(format!("{stem}ies"));
        out.push(format!("{stem}ied"));
    }
    let vowels = b"aeiou";
    if let (Some(&last), Some(&mid), Some(&first)) = (
        b.last(),
        n.checked_sub(2).and_then(|i| b.get(i)),
        n.checked_sub(3).and_then(|i| b.get(i)),
    ) && vowels.contains(&mid)
        && !b"aeiouwxy".contains(&last)
        && !vowels.contains(&first)
    {
        let c = char::from(last);
        out.push(format!("{w}{c}ed"));
        out.push(format!("{w}{c}ing"));
    }
    out
}

/// Run the `doclint` command. Return the exit code.
pub fn run(args: &[String]) -> ExitCode {
    match run_inner(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("doclint: {e}");
            ExitCode::from(2)
        }
    }
}

/// Return `Ok(true)` if there are no errors.
pub(crate) fn run_inner(args: &[String]) -> Result<bool, String> {
    let mut comments = false;
    let mut given = Vec::new();
    for a in args {
        match a.as_str() {
            "--comments" => comments = true,
            s if s.starts_with("--") => {
                return Err(format!(
                    "unknown option {s}\nusage: cargo xtask doclint [--comments] [FILE...]"
                ));
            }
            _ => given.push(a.as_str()),
        }
    }

    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let root = find_root(&cwd)?;
    let glossary_path = root.join("docs").join("glossary.md");
    let glossary = match std::fs::read_to_string(&glossary_path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("cannot read {}: {e}", glossary_path.display())),
    };
    let rejected = rejected_terms(&glossary);

    let files = targets(&root, &cwd, &given, comments)?;
    let mut errs = 0;
    let mut warns = 0;
    let mut report = String::new();
    for file in &files {
        let src = std::fs::read_to_string(file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let name = file.to_string_lossy();
        for f in check_file(&name, &src, &rejected)? {
            let prefix = if f.warn {
                warns += 1;
                "warning: "
            } else {
                errs += 1;
                ""
            };
            let shown = file.strip_prefix(&root).unwrap_or(file).display();
            let _ = writeln!(report, "{shown}:{}: {prefix}{}: {}", f.line, f.rule, f.msg);
        }
    }
    print!("{report}");
    eprintln!("{errs} errors, {warns} warnings");
    Ok(errs == 0)
}

/// Return the files to check. Without arguments, use `.doclint`.
fn targets(
    root: &Path,
    cwd: &Path,
    given: &[&str],
    comments: bool,
) -> Result<Vec<PathBuf>, String> {
    let mut files = if given.is_empty() {
        listed_files(root)?
    } else {
        given.iter().map(|a| cwd.join(a)).collect()
    };
    if comments {
        for dir in ["crates", "xtask"] {
            files.extend(glob_files(root, &format!("{dir}/**/*.rs"))?);
        }
    }
    let mut seen = HashSet::new();
    files.retain(|f| seen.insert(f.clone()));
    Ok(files)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn words(n: usize) -> String {
        vec!["a"; n].join(" ")
    }

    fn describe(findings: &[Finding]) -> Vec<String> {
        findings
            .iter()
            .map(|f| {
                let warn = if f.warn { " (warn)" } else { "" };
                format!("{}:{}{warn}", f.line, f.rule)
            })
            .collect()
    }

    fn module_term() -> HashMap<String, String> {
        HashMap::from([("tile".to_string(), "module".to_string())])
    }

    fn run_cases(rejected: &HashMap<String, String>, cases: &[(&str, String, &[&str])]) {
        for (name, src, want) in cases {
            let got = describe(&check_markdown("test.md", src, rejected));
            assert_eq!(&got, want, "case: {name}");
        }
    }

    fn plain(cases: &[(&str, String, &[&str])]) {
        run_cases(&HashMap::new(), cases);
    }

    fn s(x: &str) -> String {
        x.to_string()
    }

    #[test]
    fn length_rule() {
        plain(&[
            ("25 words", words(25) + ".", &[]),
            ("26 words", words(26) + ".", &["1:length"]),
            ("code span", format!("Run `{}` now.", words(30)), &[]),
            ("quote", format!("Say \"{}\" now.", words(30)), &[]),
            ("heading", format!("# {}", words(30)), &[]),
            (
                "own line",
                format!("Short one.\n{}.", words(26)),
                &["2:length"],
            ),
        ]);
    }

    #[test]
    fn semicolon_rule() {
        plain(&[
            ("semicolon", s("Open the file; save it."), &["1:semicolon"]),
            ("two sentences", s("Open the file. Save it."), &[]),
        ]);
    }

    #[test]
    fn phrasal_rule() {
        plain(&[
            ("base", s("Set up the module."), &["1:phrasal"]),
            ("-s", s("The app sets up the module."), &["1:phrasal"]),
            ("-ed", s("She logged in."), &["1:phrasal"]),
            ("-ing", s("Setting up takes time."), &["1:phrasal"]),
            ("doubled", s("Shutting down is safe."), &["1:phrasal"]),
            ("y to ie", s("They carried out the test."), &["1:phrasal"]),
            ("upper", s("SET UP the module."), &["1:phrasal"]),
            ("joined lines", s("Set\nup the tool."), &["1:phrasal"]),
            ("boundary", s("Setup is fast."), &[]),
            ("one verb", s("Set the value."), &[]),
        ]);
    }

    #[test]
    fn marketing_rule() {
        plain(&[
            ("simply", s("This is simply fine."), &["1:marketing"]),
            ("upper", s("This is SIMPLY fine."), &["1:marketing"]),
            ("hyphen", s("It is cutting-edge."), &["1:marketing"]),
            ("utilize", s("We utilize the tool."), &["1:marketing"]),
            ("not listed", s("This is simple."), &[]),
            ("code span", s("Run `simply` now."), &[]),
        ]);
    }

    #[test]
    fn perfect_rule() {
        plain(&[
            (
                "has been",
                s("The build has been done."),
                &["1:perfect (warn)"],
            ),
            (
                "have not",
                s("We have not tested it."),
                &["1:perfect (warn)"],
            ),
            ("adverb", s("It has nearly failed."), &["1:perfect (warn)"]),
            ("irregular", s("The part has gone."), &["1:perfect (warn)"]),
            (
                "has not been",
                s("The build has not been tested."),
                &["1:perfect (warn)"],
            ),
            ("simple", s("The build is done."), &[]),
            ("have as verb", s("We have two modules."), &[]),
        ]);
    }

    #[test]
    fn term_rule() {
        let m = module_term();
        run_cases(
            &m,
            &[
                ("singular", s("Each tile is a unit."), &["1:term"]),
                ("plural", s("Each tiles is a unit."), &["1:term"]),
                ("upper", s("A Tile is here."), &["1:term"]),
                ("other word", s("A tilemap is here."), &[]),
                ("code span", s("Set `tile` here."), &[]),
            ],
        );
        plain(&[("no glossary", s("Each tile is a unit."), &[])]);
    }

    #[test]
    fn skipped_text() {
        plain(&[
            (
                "code block",
                s("Start:\n```\nSet up; simply.\n```\nDone."),
                &[],
            ),
            ("code span", s("Run `set up; simply` now."), &[]),
            ("straight quotes", s("Type \"set up; simply\" here."), &[]),
            (
                "curly quotes",
                s("Type \u{201C}set up; simply\u{201D} here."),
                &[],
            ),
            ("URL", s("See https://example.com/a;b/set-up now."), &[]),
            (
                "link target",
                s("See [the guide](https://example.com/set;up) now."),
                &[],
            ),
            (
                "link text",
                s("See [set up](https://example.com) now."),
                &["1:phrasal"],
            ),
            ("HTML comment", s("Text <!-- set up; simply --> here."), &[]),
            (
                "multi-line comment",
                s("Text.\n<!--\nset up; simply\n-->\nMore."),
                &[],
            ),
            ("heading length", format!("## {}", words(30)), &[]),
            (
                "heading other rules",
                s("## Set up; now"),
                &["1:semicolon", "1:phrasal"],
            ),
            (
                "ignore marker",
                s("Set up one.\n<!-- doclint:ignore -->\nSet up two.\nSet up three."),
                &["1:phrasal", "4:phrasal"],
            ),
            (
                "ignore marker on text line",
                s("Set up. <!-- doclint:ignore -->\nText.\nSet up three."),
                &["3:phrasal"],
            ),
        ]);
    }

    #[test]
    fn sentence_units() {
        plain(&[
            (
                "abbreviation",
                format!("{} e.g. {}.", words(13), words(12)),
                &["1:length"],
            ),
            ("start line", s("Line one.\nLine two; x."), &["2:semicolon"]),
            ("question", s("Ready? Set up!"), &["1:phrasal"]),
            (
                "list continuation",
                s("- Set up the tool.\n  Then; save."),
                &["1:phrasal", "2:semicolon"],
            ),
            (
                "list no indent",
                s("- Set up.\nThen; save."),
                &["1:phrasal", "2:semicolon"],
            ),
            ("numbered", s("1. Set up."), &["1:phrasal"]),
            (
                "table cell",
                s("| Name | Note |\n|---|---|\n| a | Set up it |"),
                &["3:phrasal"],
            ),
            ("table separator", s("|---|---|"), &[]),
            ("blockquote", s("> Set up."), &["1:phrasal"]),
        ]);
    }

    #[test]
    fn messages() {
        let m = module_term();
        let cases = [
            (words(26) + ".", "sentence has 26 words (max 25)"),
            (s("Open the file; save."), "write two sentences"),
            (
                s("Set up the module."),
                "phrasal verb \"set up\": use one verb",
            ),
            (s("This is simply fine."), "avoid \"simply\""),
            (
                s("The build has been done."),
                "present perfect \"has been\": use a simple tense if possible",
            ),
            (s("Each tile is a unit."), "use \"module\", not \"tile\""),
        ];
        for (src, want) in cases {
            let findings = check_markdown("test.md", &src, &m);
            assert_eq!(findings.len(), 1, "{src}");
            assert_eq!(findings[0].msg, want);
            assert_eq!(findings[0].file, "test.md");
        }
    }

    #[test]
    fn toml_comments() {
        let mut src = s("key = \"value\"\n# Set up the tool.\nx = 1 # Set up here\n");
        src.push_str(
            "# Open it; save.\n# doclint:ignore\n<!-- doclint:ignore -->\n# Set up three.\n",
        );
        let got = describe(&check_toml_comments("x.toml", &src, &HashMap::new()));
        assert_eq!(got, ["2:phrasal", "4:semicolon"]);
    }

    #[test]
    fn rust_comments() {
        let src = "//! Set up the tool; then run.\nfn f() {\n    /// simply\n    let _ = 1; // Set up here.\n    //// Log in.\n}\n";
        let findings = check_rust_comments("x.rs", src, &HashMap::new());
        assert_eq!(
            describe(&findings),
            [
                "1:semicolon (warn)",
                "1:phrasal (warn)",
                "3:marketing (warn)"
            ]
        );
    }

    #[test]
    fn check_file_types() {
        assert!(check_file("x.txt", "x", &HashMap::new()).is_err());
        let findings = check_file("x.md", "Set up.", &HashMap::new()).unwrap();
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn rejected_terms_table() {
        let glossary = "# Glossary\n\n## Terms\n\n| Term | Meaning | Do not use |\n|---|---|---|\n\
            | **Module** | A unit of the layout | `tile`, \"box\", Block |\n\
            | `canvas` | A page | |\n\
            | **Empty** | No rejected words | - |\n\n\
            ## Other\n\n| Term | Meaning | Do not use |\n|---|---|---|\n| Other | Not a term | widget |\n";
        let want = HashMap::from([
            (s("tile"), s("Module")),
            (s("box"), s("Module")),
            (s("block"), s("Module")),
        ]);
        assert_eq!(rejected_terms(glossary), want);
    }

    #[test]
    fn rejected_terms_without_terms() {
        assert!(rejected_terms("# Glossary\n\n## Other\n\n| a | b | c |\n").is_empty());
        assert!(rejected_terms("").is_empty());
    }

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtask-doclint-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn listed_files_patterns() {
        let root = temp_root("files");
        for name in ["a.md", "sub/y.md", "sub/x.md", "other.txt"] {
            let p = root.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        std::fs::create_dir_all(root.join("dir.md")).unwrap();
        let list = "# comment\n\na.md\nsub/*.md\nmissing.md\nsub/x.md\ndir.md\n";
        std::fs::write(root.join(".doclint"), list).unwrap();

        let got = listed_files(&root).unwrap();
        let want = [
            root.join("a.md"),
            root.join("sub").join("x.md"),
            root.join("sub").join("y.md"),
        ];
        assert_eq!(got, want);
        assert_eq!(find_root(&root.join("sub")).unwrap(), root);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn listed_files_without_list() {
        let root = temp_root("nolist");
        assert!(listed_files(&root).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
