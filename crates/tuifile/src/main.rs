//! tuifile: a terminal file manager with two panels.

mod action;
mod app;
mod keymap;
mod panel;
mod terminal;
mod theme;
mod ui;

use std::{env, fs::OpenOptions, path::PathBuf};

use anyhow::Context;

const HELP: &str = "tuifile: a terminal file manager with two panels

Usage: tuifile [DIRECTORY]

Options:
  -h, --help     Show this text.
  -V, --version  Show the version.
";

fn init_logging() -> anyhow::Result<()> {
    let base = match env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => PathBuf::from(env::var_os("HOME").context("HOME is not set")?).join(".local/state"),
    };
    let dir = base.join("tuifile");
    std::fs::create_dir_all(&dir)?;
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("tuifile.log"))?;
    let filter = tracing_subscriber::EnvFilter::try_from_env("TUIFILE_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_writer(std::sync::Mutex::new(file))
        .with_ansi(false)
        .with_env_filter(filter)
        .init();
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut start: Option<PathBuf> = None;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("tuifile {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => start = Some(PathBuf::from(arg)),
        }
    }
    let start = match start {
        Some(p) => p,
        None => env::current_dir()?,
    };
    let start = std::fs::canonicalize(&start)
        .with_context(|| format!("Cannot open directory {}", start.display()))?;

    init_logging()?;
    tracing::info!("start in {}", start.display());
    terminal::install_panic_hook();

    let guard = terminal::TerminalGuard::new()?;
    let mut tui = guard.terminal()?;
    let (mut app, rx) = app::App::new(start);
    let result = app.run(&mut tui, rx).await;
    drop(guard);
    if let Err(e) = &result {
        tracing::error!("exit with error: {e:#}");
    }
    result
}
