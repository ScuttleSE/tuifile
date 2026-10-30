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
    /// Run a command of the command line with `sh -c`.
    Shell {
        /// The command.
        command: String,
        /// The directory where the command runs.
        dir: PathBuf,
    },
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
    argv.push(path.as_os_str().to_os_string());
    argv
}

/// The settings of the config file for external programs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Programs {
    /// The editor command line. It has priority over `VISUAL` and `EDITOR`.
    pub editor: Option<String>,
    /// More editors with their own window.
    pub gui_editors: Vec<String>,
    /// Terminal emulators to try before [`TERMINALS`].
    pub terminals: Vec<String>,
}

impl From<&tuifile_core::config::Config> for Programs {
    fn from(c: &tuifile_core::config::Config) -> Self {
        Self {
            editor: c.editor.clone(),
            gui_editors: c.gui_editors.clone(),
            terminals: c.terminals.clone(),
        }
    }
}

impl Programs {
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
    std::env::split_paths(path).map(|d| d.join(name)).find(|p| {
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

/// The command line that opens a file with the default program of the system.
pub fn xdg_open_argv(path: &Path) -> Vec<OsString> {
    vec!["xdg-open".into(), path.as_os_str().to_os_string()]
}

/// The command line of `sh -c` for a command.
pub fn shell_argv(command_text: &str) -> Vec<OsString> {
    vec!["sh".into(), "-c".into(), command_text.into()]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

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
    }
}
