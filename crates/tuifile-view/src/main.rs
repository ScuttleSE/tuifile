//! tuifile-view: a window that shows files for tuifile.
//!
//! tuifile starts the viewer with `--socket <path>`. The viewer reads
//! messages from the socket. Without a socket, the viewer opens one
//! local file from the command line.

mod app;
mod chrome;
mod colors;
mod encodings;
mod fonts;
mod highlight;
mod ipc;
mod load;
mod neighbor;
mod search;
mod views;

use std::path::PathBuf;
use std::sync::mpsc::channel;

use eframe::egui::ViewportBuilder;
use tuifile_core::ipc::{Chain, Message, SOCKET_ENV, WirePath};

const HELP: &str = "tuifile-view: a window that shows files for tuifile

Usage: tuifile-view [--socket PATH] [FILE]

With --socket, the viewer connects to tuifile and shows the files that
tuifile sends. The variable TUIFILE_VIEW_SOCKET gives the same path.
Without a socket, the viewer opens FILE.

Options:
  --socket PATH  The socket of tuifile.
  -h, --help     Show this text.
  -V, --version  Show the version.
";

/// The directory of the log file: `$XDG_STATE_HOME/tuifile`.
fn log_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => {
            PathBuf::from(std::env::var_os("HOME").filter(|v| !v.is_empty())?).join(".local/state")
        }
    };
    Some(base.join("tuifile"))
}

fn init_logging() {
    let Some(dir) = log_dir() else {
        return;
    };
    if tuifile_core::safe_fs::make_private_dir(&dir).is_err() {
        return;
    }
    let Ok(file) = tuifile_core::safe_fs::open_append_private(&dir.join("tuifile-view.log")) else {
        return;
    };
    let filter = tracing_subscriber::EnvFilter::try_from_env("TUIFILE_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_writer(std::sync::Mutex::new(file))
        .with_ansi(false)
        .with_env_filter(filter)
        .init();
}

/// The arguments of the program.
#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    socket: Option<PathBuf>,
    file: Option<PathBuf>,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => {
                let value = args.next().ok_or("--socket needs a path")?;
                out.socket = Some(PathBuf::from(value));
            }
            s if s.starts_with("--socket=") => {
                out.socket = Some(PathBuf::from(&s["--socket=".len()..]));
            }
            s if s.starts_with('-') && s.len() > 1 => {
                return Err(format!("unknown option: {s}"));
            }
            _ => {
                if out.file.replace(PathBuf::from(arg)).is_some() {
                    return Err("only one file is allowed".to_string());
                }
            }
        }
    }
    Ok(out)
}

fn main() -> anyhow::Result<()> {
    let mut raw = std::env::args().skip(1).peekable();
    match raw.peek().map(String::as_str) {
        Some("-h" | "--help") => {
            print!("{HELP}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("tuifile-view {}", env!("TUIFILE_VERSION"));
            return Ok(());
        }
        _ => {}
    }
    let mut args = match parse_args(raw) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("tuifile-view: {e}");
            std::process::exit(2);
        }
    };
    if args.socket.is_none() {
        args.socket = std::env::var_os(SOCKET_ENV)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
    }
    if args.socket.is_none() && args.file.is_none() {
        eprintln!("tuifile-view: give --socket or a file\n\n{HELP}");
        std::process::exit(2);
    }
    init_logging();

    let stream = match &args.socket {
        Some(path) => match ipc::connect(path) {
            Ok(s) => Some(s),
            Err(e) => {
                tracing::error!("cannot connect to {}: {e}", path.display());
                eprintln!("tuifile-view: cannot connect to {}: {e}", path.display());
                std::process::exit(1);
            }
        },
        None => None,
    };

    let title = match &args.file {
        Some(f) => format!("tuifile-view — {}", f.display()),
        None => "tuifile-view".to_string(),
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_app_id("tuifile-view")
            .with_title(title)
            .with_inner_size([900.0, 700.0]),
        ..Default::default()
    };
    let config = load::preview::configured();
    views::set_font_size(config.font_size());
    tuifile_core::size::set_base(config.size_base);
    let file = args.file;
    eframe::run_native(
        "tuifile-view",
        options,
        Box::new(move |cc| {
            let (tx, rx) = channel();
            if let Some(file) = &file {
                let _ = tx.send(Message::Show {
                    location: Chain(vec![WirePath::new(file)]),
                    focus: false,
                });
            }
            if let Some(stream) = stream {
                ipc::spawn_reader(stream, tx, cc.egui_ctx.clone())?;
            }
            Ok(Box::new(app::ViewerApp::new(&cc.egui_ctx, rx)))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_arguments() {
        assert_eq!(
            args(&["--socket", "/s"]).unwrap_or_default().socket,
            Some(PathBuf::from("/s"))
        );
        assert_eq!(
            args(&["--socket=/s", "f"]).unwrap_or_default(),
            Args {
                socket: Some(PathBuf::from("/s")),
                file: Some(PathBuf::from("f"))
            }
        );
        assert!(args(&["--socket"]).is_err());
        assert!(args(&["--bad"]).is_err());
        assert!(args(&["a", "b"]).is_err());
    }
}
