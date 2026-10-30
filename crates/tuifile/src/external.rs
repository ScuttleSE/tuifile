//! External programs: the editor and the commands of the command line.
//!
//! The functions in this module block. Call them in `spawn_blocking`.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
};

/// The editor when `VISUAL` and `EDITOR` are not set.
const DEFAULT_EDITOR: &str = "vi";

/// The largest output of a command that the program keeps.
pub const MAX_OUTPUT: usize = 16 * 1024 * 1024;

/// A request to run an external program. The event loop runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum External {
    /// Edit a file with the editor.
    Edit {
        /// The file.
        path: PathBuf,
    },
    /// Open a file with the program of the file associations.
    Open {
        /// The file.
        path: PathBuf,
    },
    /// Open a file with a chosen command line. The path is the last
    /// argument.
    OpenWith {
        /// The file.
        path: PathBuf,
        /// The command line, without the file.
        command: String,
    },
    /// Run a command of the command line with `sh -c`.
    Shell {
        /// The command.
        command: String,
        /// The directory where the command runs.
        dir: PathBuf,
    },
}

/// The argument for a file name. A relative name that starts with `-`
/// gets the prefix `./`. Then no program reads it as an option.
pub fn path_arg(path: &Path) -> OsString {
    if path.is_relative() && path.as_os_str().as_encoded_bytes().first() == Some(&b'-') {
        Path::new(".").join(path).into_os_string()
    } else {
        path.as_os_str().to_os_string()
    }
}

/// The command line of the editor for a file.
///
/// `visual` and `editor` are the values of `VISUAL` and `EDITOR`. The
/// first value that is not empty wins. The value can have arguments,
/// for example `code -w`.
pub fn editor_argv(visual: Option<&OsStr>, editor: Option<&OsStr>, path: &Path) -> Vec<OsString> {
    let value = [visual, editor]
        .into_iter()
        .flatten()
        .map(|v| v.to_string_lossy().into_owned())
        .find(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_EDITOR.to_string());
    let mut argv: Vec<OsString> = value.split_whitespace().map(OsString::from).collect();
    argv.push(path_arg(path));
    argv
}

pub use tuifile_core::config::pattern_set;

/// The indices of the lines that match a file name, in the order of the
/// lines. A line with a bad pattern or an empty command does not match.
pub fn matching_lines(pairs: &[(String, String)], name: &str) -> Vec<usize> {
    pairs
        .iter()
        .enumerate()
        .filter(|(_, (pattern, command))| {
            !command.trim().is_empty() && pattern_set(pattern).is_ok_and(|set| set.is_match(name))
        })
        .map(|(i, _)| i)
        .collect()
}

/// A file association: a set of patterns and a command line.
#[derive(Debug, Clone)]
pub struct Association {
    patterns: globset::GlobSet,
    command: String,
}

/// The settings of the config file for external programs.
#[derive(Debug, Clone, Default)]
pub struct Programs {
    /// The editor command line. It has priority over `VISUAL` and `EDITOR`.
    pub editor: Option<String>,
    /// More editors with their own window.
    pub gui_editors: Vec<String>,
    /// Terminal emulators to try before [`TERMINALS`].
    pub terminals: Vec<String>,
    /// The file associations, in the order of the config.
    pub open: Vec<Association>,
}

impl Programs {
    /// Make the settings from the config. Return the errors of the
    /// section `[open]`. A bad line has no effect.
    pub fn new(c: &tuifile_core::config::Config) -> (Self, Vec<String>) {
        let (open, errors) = build_open(&c.open);
        let programs = Self {
            editor: c.editor.clone(),
            gui_editors: c.gui_editors.clone(),
            terminals: c.terminals.clone(),
            open,
        };
        (programs, errors)
    }

    /// Use new file associations. A bad line has no effect.
    pub fn set_open(&mut self, pairs: &[(String, String)]) {
        self.open = build_open(pairs).0;
    }

    /// The command line that opens a file with a chosen command, and
    /// true when the command needs a terminal.
    pub fn open_with_argv(&self, command: &str, path: &Path) -> (Vec<OsString>, bool) {
        let mut argv: Vec<OsString> = command.split_whitespace().map(OsString::from).collect();
        argv.push(path_arg(path));
        let terminal = !self.is_gui_program(&argv);
        (argv, terminal)
    }

    /// The command line that opens a file, and true when the command
    /// needs a terminal. The first association that matches the name
    /// wins. Without a match, the command is `xdg-open`.
    pub fn open_argv(&self, path: &Path) -> (Vec<OsString>, bool) {
        let name = path.file_name().unwrap_or_default();
        match self.open.iter().find(|a| a.patterns.is_match(name)) {
            Some(a) => {
                let mut argv: Vec<OsString> =
                    a.command.split_whitespace().map(OsString::from).collect();
                argv.push(path_arg(path));
                let terminal = !self.is_gui_program(&argv);
                (argv, terminal)
            }
            None => (xdg_open_argv(path), false),
        }
    }

    /// True when a command line starts a program with its own window.
    /// The built-in lists and the list `gui_editors` of the config apply.
    pub fn is_gui_program(&self, argv: &[OsString]) -> bool {
        self.is_gui_editor(argv)
            || program_name(argv).is_some_and(|name| GUI_PROGRAMS.contains(&name))
    }

    /// The editor command line for a file. The config comes first,
    /// then `VISUAL`, then `EDITOR`.
    pub fn editor(&self, path: &Path) -> Vec<OsString> {
        let visual = std::env::var_os("VISUAL");
        let config = self.editor.as_deref().map(OsStr::new);
        editor_argv(
            config.or(visual.as_deref()),
            std::env::var_os("EDITOR").as_deref(),
            path,
        )
    }

    /// True when the editor command line starts a program with its own
    /// window. The list of the config adds to the built-in list.
    pub fn is_gui_editor(&self, argv: &[OsString]) -> bool {
        program_name(argv).is_some_and(|name| {
            GUI_EDITORS.contains(&name) || self.gui_editors.iter().any(|g| g == name)
        })
    }

    /// Find a terminal emulator. `TERMINAL` comes first, then the list
    /// of the config, then [`TERMINALS`].
    pub fn find_terminal(&self) -> Option<String> {
        let path = std::env::var_os("PATH")?;
        let from_env = std::env::var("TERMINAL")
            .ok()
            .filter(|t| !t.trim().is_empty());
        from_env
            .into_iter()
            .chain(self.terminals.iter().cloned())
            .chain(TERMINALS.iter().map(|s| (*s).to_string()))
            .find(|t| in_path(t, &path).is_some())
    }
}

/// Make the associations from the lines of `[open]`. Return the errors.
fn build_open(pairs: &[(String, String)]) -> (Vec<Association>, Vec<String>) {
    let mut errors = Vec::new();
    let mut open = Vec::new();
    for (pattern, command) in pairs {
        if command.trim().is_empty() {
            errors.push(format!("[open] \"{pattern}\": the command is empty"));
            continue;
        }
        match pattern_set(pattern) {
            Ok(patterns) => open.push(Association {
                patterns,
                command: command.clone(),
            }),
            Err(e) => errors.push(format!("[open] \"{pattern}\": {e}")),
        }
    }
    (open, errors)
}

/// The file name of the program of a command line.
fn program_name(argv: &[OsString]) -> Option<&str> {
    argv.first()
        .and_then(|p| Path::new(p).file_name())
        .and_then(OsStr::to_str)
}

/// Editors with their own window. They do not need a terminal.
const GUI_EDITORS: [&str; 14] = [
    "code",
    "codium",
    "code-insiders",
    "subl",
    "sublime_text",
    "zed",
    "zeditor",
    "gedit",
    "gnome-text-editor",
    "kate",
    "kwrite",
    "mousepad",
    "xed",
    "gvim",
];

/// Programs other than editors with their own window. They do not
/// need a terminal.
const GUI_PROGRAMS: [&str; 30] = [
    "xdg-open",
    "gio",
    "zathura",
    "evince",
    "okular",
    "sioyek",
    "papers",
    "mupdf",
    "qpdfview",
    "imv",
    "feh",
    "eog",
    "loupe",
    "gwenview",
    "nsxiv",
    "sxiv",
    "gimp",
    "krita",
    "inkscape",
    "mpv",
    "vlc",
    "celluloid",
    "totem",
    "firefox",
    "chromium",
    "google-chrome",
    "libreoffice",
    "soffice",
    "nautilus",
    "dolphin",
];

/// Editors of the VS Code family. They accept `-r` (reuse the window).
const VSCODE_FAMILY: [&str; 3] = ["code", "codium", "code-insiders"];
/// The window options of the VS Code family.
const VSCODE_WINDOW_OPTIONS: [&str; 4] = ["-r", "--reuse-window", "-n", "--new-window"];

/// The command line of a graphical editor.
///
/// An editor of the VS Code family gets `-r`, so that the file opens in
/// the last window and not in a new window. An editor command line with
/// a window option does not change.
pub fn gui_editor_argv(mut argv: Vec<OsString>) -> Vec<OsString> {
    let name = program_name(&argv).unwrap_or("");
    let has_option = argv
        .iter()
        .any(|a| VSCODE_WINDOW_OPTIONS.iter().any(|o| a == *o));
    if VSCODE_FAMILY.contains(&name) && !has_option {
        argv.insert(1, OsString::from("-r"));
    }
    argv
}

/// The terminal emulators that window mode tries, in this order.
const TERMINALS: [&str; 8] = [
    "xdg-terminal-exec",
    "foot",
    "kitty",
    "alacritty",
    "wezterm",
    "konsole",
    "gnome-terminal",
    "xterm",
];

/// The command line that runs `argv` in the terminal emulator `terminal`.
///
/// Each emulator has its own syntax. An unknown emulator gets `-e`.
pub fn terminal_argv(terminal: &str, argv: Vec<OsString>) -> Vec<OsString> {
    let name = Path::new(terminal)
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let prefix: &[&str] = match name.as_str() {
        "xdg-terminal-exec" | "foot" | "kitty" => &[],
        "wezterm" => &["start", "--"],
        "gnome-terminal" => &["--"],
        _ => &["-e"],
    };
    let mut out = vec![OsString::from(terminal)];
    out.extend(prefix.iter().map(OsString::from));
    out.extend(argv);
    out
}

/// The path of `name` when it is an executable file in a directory of `path`.
fn in_path(name: &str, path: &OsStr) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    if name.contains('/') {
        return Some(PathBuf::from(name));
    }
    // An empty or relative entry of `PATH` means the current directory.
    // The program does not run a file from there.
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

fn command(argv: &[OsString], dir: Option<&Path>) -> std::io::Result<Command> {
    let Some((program, args)) = argv.split_first() else {
        return Err(std::io::Error::other("The command is empty"));
    };
    let mut c = Command::new(program);
    c.args(args);
    if let Some(d) = dir {
        c.current_dir(d);
    }
    Ok(c)
}

/// Run a program with the terminal as its input and output. Wait for it.
pub fn run_in_terminal(argv: &[OsString], dir: Option<&Path>) -> std::io::Result<ExitStatus> {
    command(argv, dir)?.status()
}

/// Start a program that has no input and output. Wait for it, so that
/// no zombie process stays.
pub fn run_detached(argv: &[OsString], dir: Option<&Path>) -> std::io::Result<ExitStatus> {
    command(argv, dir)?
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
}

/// The result of a command with captured output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    /// The standard output and the standard error, in this order.
    pub output: Vec<u8>,
    /// The exit code. A signal gives `None`.
    pub code: Option<i32>,
}

/// Run a shell command in `dir` and keep its output. The input is empty.
pub fn capture(command_text: &str, dir: &Path) -> std::io::Result<Captured> {
    let out = Command::new("sh")
        .arg("-c")
        .arg(command_text)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()?;
    let mut output = out.stdout;
    output.extend_from_slice(&out.stderr);
    output.truncate(MAX_OUTPUT);
    Ok(Captured {
        output,
        code: out.status.code(),
    })
}

/// The desktop file of the default program of the system for a file.
///
/// The function runs `xdg-mime` and blocks. It returns `None` for each
/// error.
pub fn default_desktop_file(path: &Path) -> Option<String> {
    let query = |args: &[&OsStr]| -> Option<String> {
        let out = Command::new("xdg-mime")
            .arg("query")
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8(out.stdout).ok()?.trim().to_string();
        (out.status.success() && !text.is_empty()).then_some(text)
    };
    let mime = query(&[OsStr::new("filetype"), path.as_os_str()])?;
    query(&[OsStr::new("default"), OsStr::new(&mime)])
}

/// The command line that opens a file with the default program of the system.
pub fn xdg_open_argv(path: &Path) -> Vec<OsString> {
    vec!["xdg-open".into(), path_arg(path)]
}

/// The command line of `sh -c` for a command.
pub fn shell_argv(command_text: &str) -> Vec<OsString> {
    vec!["sh".into(), "-c".into(), command_text.into()]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn matching_lines_and_open_with() {
        let pairs: Vec<(String, String)> = [
            ("*.md;*.txt", "hx"),
            ("[", "bad"),
            ("*.pdf", " "),
            ("*.TXT", "kate"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .to_vec();
        assert_eq!(matching_lines(&pairs, "a.txt"), [0, 3]);
        assert!(matching_lines(&pairs, "a.pdf").is_empty());
        let mut p = Programs::default();
        p.set_open(&pairs);
        assert_eq!(p.open.len(), 2);
        let (argv, terminal) = p.open_with_argv("hx -w", Path::new("/a/b.txt"));
        assert_eq!(strs(&argv), ["hx", "-w", "/a/b.txt"]);
        assert!(terminal);
        assert!(!p.open_with_argv("xdg-open", Path::new("/a")).1);
    }

    const NASTY: [&str; 9] = [
        "a;touch pwned",
        "$(touch pwned)",
        "`touch pwned`",
        "it's",
        "say \"hi\"",
        "line\nbreak",
        "-rf",
        "--help",
        "a b && touch pwned",
    ];

    #[test]
    fn names_are_one_argument() {
        let p = Programs {
            open: build_open(&[("*".into(), "viewer -x".into())]).0,
            ..Programs::default()
        };
        for name in NASTY {
            let path = Path::new(name);
            let expect = if name.starts_with('-') {
                format!("./{name}")
            } else {
                name.to_string()
            };
            let (argv, _) = p.open_argv(path);
            assert_eq!(strs(&argv), ["viewer", "-x", expect.as_str()]);
            let (argv, _) = p.open_with_argv("hx -w", path);
            assert_eq!(strs(&argv), ["hx", "-w", expect.as_str()]);
            let argv = editor_argv(None, Some(OsStr::new("vi")), path);
            assert_eq!(strs(&argv), ["vi", expect.as_str()]);
            let argv = Programs::default().open_argv(path).0;
            assert_eq!(strs(&argv), ["xdg-open", expect.as_str()]);
        }
        assert_eq!(path_arg(Path::new("/-a")), OsString::from("/-a"));
    }

    #[test]
    fn nasty_names_run_no_command() {
        let dir = tempfile::tempdir().unwrap();
        let p = Programs::default();
        for name in NASTY {
            let path = dir.path().join(name);
            let (mut argv, _) = p.open_with_argv("echo", &path);
            run_detached(&argv, Some(dir.path())).unwrap();
            argv = terminal_argv("echo", editor_argv(None, Some(OsStr::new("echo")), &path));
            run_detached(&argv, Some(dir.path())).unwrap();
        }
        assert!(!dir.path().join("pwned").exists());
    }

    fn strs(v: &[OsString]) -> Vec<&str> {
        v.iter().map(|s| s.to_str().unwrap()).collect()
    }

    #[test]
    fn editor_from_variables() {
        let p = Path::new("/a b/f.txt");
        let v = editor_argv(Some(OsStr::new("code -w")), Some(OsStr::new("vim")), p);
        assert_eq!(strs(&v), ["code", "-w", "/a b/f.txt"]);
        let v = editor_argv(Some(OsStr::new(" ")), Some(OsStr::new("hx")), p);
        assert_eq!(strs(&v), ["hx", "/a b/f.txt"]);
        let v = editor_argv(None, None, p);
        assert_eq!(strs(&v), ["vi", "/a b/f.txt"]);
    }

    #[test]
    fn gui_editors() {
        let p = Path::new("f");
        let programs = Programs {
            gui_editors: vec!["lite-xl".into()],
            ..Programs::default()
        };
        let is_gui_editor = |argv: &[OsString]| programs.is_gui_editor(argv);
        assert!(is_gui_editor(&editor_argv(
            None,
            Some(OsStr::new("/opt/lite-xl")),
            p
        )));
        assert!(is_gui_editor(&editor_argv(
            None,
            Some(OsStr::new("code -w")),
            p
        )));
        assert!(is_gui_editor(&editor_argv(
            None,
            Some(OsStr::new("/usr/bin/zed")),
            p
        )));
        assert!(!is_gui_editor(&editor_argv(
            None,
            Some(OsStr::new("vim")),
            p
        )));
        assert!(!is_gui_editor(&[]));
        let argv = |s: &str| editor_argv(None, Some(OsStr::new(s)), p);
        assert_eq!(strs(&gui_editor_argv(argv("code"))), ["code", "-r", "f"]);
        assert_eq!(strs(&gui_editor_argv(argv("code -n"))), ["code", "-n", "f"]);
        assert_eq!(strs(&gui_editor_argv(argv("gedit"))), ["gedit", "f"]);
    }

    #[test]
    fn open_associations() {
        let config = tuifile_core::config::Config {
            open: vec![
                ("*.pdf".into(), "zathura --fork".into()),
                ("*.md;*.TXT".into(), "hx".into()),
                ("[".into(), "bad".into()),
                ("*.x".into(), " ".into()),
            ],
            ..Default::default()
        };
        let (p, errors) = Programs::new(&config);
        assert_eq!(errors.len(), 2);
        let (argv, terminal) = p.open_argv(Path::new("/d/A.PDF"));
        assert_eq!(strs(&argv), ["zathura", "--fork", "/d/A.PDF"]);
        assert!(!terminal);
        let (argv, terminal) = p.open_argv(Path::new("/d/notes.txt"));
        assert_eq!(strs(&argv), ["hx", "/d/notes.txt"]);
        assert!(terminal);
        let (argv, terminal) = p.open_argv(Path::new("/d/a.png"));
        assert_eq!(strs(&argv), ["xdg-open", "/d/a.png"]);
        assert!(!terminal);
    }

    #[test]
    fn terminal_syntax() {
        let cmd = || vec![OsString::from("vi"), OsString::from("f")];
        assert_eq!(strs(&terminal_argv("foot", cmd())), ["foot", "vi", "f"]);
        assert_eq!(
            strs(&terminal_argv("/usr/bin/wezterm", cmd())),
            ["/usr/bin/wezterm", "start", "--", "vi", "f"]
        );
        assert_eq!(strs(&terminal_argv("st", cmd())), ["st", "-e", "vi", "f"]);
    }

    #[test]
    fn capture_keeps_output_and_code() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x"), b"").unwrap();
        let c = capture("ls; echo err >&2; exit 3", dir.path()).unwrap();
        assert_eq!(c.output, b"x\nerr\n");
        assert_eq!(c.code, Some(3));
    }

    #[test]
    fn programs_run() {
        let dir = tempfile::tempdir().unwrap();
        let argv = shell_argv("touch made");
        assert!(run_detached(&argv, Some(dir.path())).unwrap().success());
        assert!(dir.path().join("made").exists());
        assert!(run_detached(&[], None).is_err());
        assert!(in_path("sh", &std::env::var_os("PATH").unwrap()).is_some());
        assert!(in_path("no-such-program-x", OsStr::new("/usr/bin")).is_none());
        // A relative or empty entry of `PATH` is not used.
        assert!(in_path("sh", OsStr::new(":usr/bin:.")).is_none());
    }
}
