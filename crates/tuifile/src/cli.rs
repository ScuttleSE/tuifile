//! The parser of the command line.

use std::path::{Path, PathBuf};

use tuifile_core::instance::{OpenRequest, PanelSide};
use tuifile_core::ipc::WirePath;

/// The text of `--help`.
pub const HELP: &str = "tuifile: a terminal file manager with two panels

Usage: tuifile [OPTIONS] [PATH...]

Without a PATH, -L and -R, tuifile opens the directories of the last
run. The first PATH goes to the active panel. The second PATH goes to
the inactive panel. For a file, the panel shows its directory and puts
the cursor on the file.

When the variable WAYLAND_DISPLAY is set, tuifile opens its own
window. Otherwise it runs in the terminal. In an SSH session, it runs
in the terminal. Use --window to open a window.

Options:
  -L, --left PATH           Show PATH in the left panel.
  -R, --right PATH          Show PATH in the right panel.
  -P, --active-panel SIDE   Make SIDE the active panel: left or right.
  -T, --new-tab             Open each path in a new tab.
  -c, --client              Send the paths to the tuifile that runs.
      --new-instance        Start a new tuifile. Do not send the paths.
      --window              Open a window. Stop with an error when
                            Wayland is not available.
      --terminal            Run in the terminal. Do not open a window.
  -h, --help                Show this text.
  -V, --version             Show the version.

The config key single_instance = true sends the paths to the tuifile
that runs, as -c does.
";

/// Where the program shows the TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The window when Wayland is available, else the terminal.
    #[default]
    Auto,
    /// The terminal.
    Terminal,
    /// The window.
    Window,
}

/// The options of the command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cli {
    /// Show the help text.
    pub help: bool,
    /// Show the version.
    pub version: bool,
    /// The mode.
    pub mode: Mode,
    /// Send the paths to the tuifile that runs.
    pub client: bool,
    /// Do not send the paths.
    pub new_instance: bool,
    /// The path of `-L`.
    pub left: Option<PathBuf>,
    /// The path of `-R`.
    pub right: Option<PathBuf>,
    /// The panel of `-P`.
    pub active: Option<PanelSide>,
    /// The option `-T`.
    pub new_tab: bool,
    /// The paths without an option.
    pub paths: Vec<PathBuf>,
}

/// Read the arguments, without the name of the program.
pub fn parse<I: IntoIterator<Item = std::ffi::OsString>>(args: I) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut args = args.into_iter();
    let mut only_paths = false;
    while let Some(arg) = args.next() {
        if only_paths {
            cli.paths.push(PathBuf::from(arg));
            continue;
        }
        let text = arg.to_string_lossy().into_owned();
        let mut value = |name: &str| {
            args.next()
                .ok_or_else(|| format!("The option {name} needs a value. Use --help."))
        };
        match text.as_str() {
            "-h" | "--help" => cli.help = true,
            "-V" | "--version" => cli.version = true,
            "--window" => cli.mode = Mode::Window,
            "--terminal" => cli.mode = Mode::Terminal,
            "-c" | "--client" => cli.client = true,
            "--new-instance" => cli.new_instance = true,
            "-T" | "--new-tab" => cli.new_tab = true,
            "-L" | "--left" => cli.left = Some(PathBuf::from(value(&text)?)),
            "-R" | "--right" => cli.right = Some(PathBuf::from(value(&text)?)),
            "-P" | "--active-panel" => {
                let v = value(&text)?;
                cli.active = Some(match v.to_string_lossy().to_lowercase().as_str() {
                    "l" | "left" => PanelSide::Left,
                    "r" | "right" => PanelSide::Right,
                    other => {
                        return Err(format!("Unknown panel {other}. Use left or right."));
                    }
                });
            }
            "--" => only_paths = true,
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(format!("Unknown option {other}. Use --help."));
            }
            _ => cli.paths.push(PathBuf::from(arg)),
        }
    }
    if cli.client && cli.new_instance {
        return Err("Use only one of --client and --new-instance.".to_string());
    }
    if !cli.new_tab && cli.paths.len() > 2 {
        return Err("Give a maximum of two paths, or use -T.".to_string());
    }
    Ok(cli)
}

impl Cli {
    /// Make the request. `cwd` makes relative paths absolute.
    pub fn request(&self, cwd: &Path) -> OpenRequest {
        let abs = |p: &PathBuf| WirePath::new(&cwd.join(p));
        OpenRequest {
            left: self.left.as_ref().map(abs),
            right: self.right.as_ref().map(abs),
            paths: self.paths.iter().map(abs).collect(),
            active: self.active,
            new_tab: self.new_tab,
        }
    }

    /// True when the start sends its paths to the tuifile that runs.
    pub fn sends(&self, single_instance: bool) -> bool {
        self.client || (single_instance && !self.new_instance)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Cli, String> {
        parse(args.iter().map(std::ffi::OsString::from))
    }

    #[test]
    fn parse_options() {
        let c = p(&[
            "-L", "a", "--right", "b", "-P", "right", "-T", "x", "y", "z",
        ])
        .unwrap();
        assert_eq!(c.left, Some(PathBuf::from("a")));
        assert_eq!(c.right, Some(PathBuf::from("b")));
        assert_eq!(c.active, Some(PanelSide::Right));
        assert!(c.new_tab);
        assert_eq!(c.paths.len(), 3);
        assert_eq!(p(&["--terminal"]).unwrap().mode, Mode::Terminal);
        assert_eq!(p(&["--", "-x"]).unwrap().paths, [PathBuf::from("-x")]);
    }

    #[test]
    fn parse_errors() {
        assert!(p(&["-L"]).is_err());
        assert!(p(&["-P", "up"]).is_err());
        assert!(p(&["--bad"]).is_err());
        assert!(p(&["a", "b", "c"]).is_err());
        assert!(p(&["-c", "--new-instance"]).is_err());
    }

    #[test]
    fn request_and_send() {
        let c = p(&["a", "/b"]).unwrap();
        let r = c.request(Path::new("/w"));
        assert_eq!(
            r.paths,
            [WirePath::Text("/w/a".into()), WirePath::Text("/b".into())]
        );
        assert!(!c.sends(false));
        assert!(c.sends(true));
        assert!(p(&["-c"]).unwrap().sends(false));
        assert!(!p(&["--new-instance"]).unwrap().sends(true));
    }
}
