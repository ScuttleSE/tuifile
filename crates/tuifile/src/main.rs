//! tuifile: a terminal file manager with two panels.

use std::{
    env,
    fs::OpenOptions,
    path::{Path, PathBuf},
};

use anyhow::Context;
use tuifile::{app, process_start, state, terminal};

const HELP: &str = "tuifile: a terminal file manager with two panels

Usage: tuifile [DIRECTORY]

Without DIRECTORY, tuifile opens the directories of the last run.

Options:
  -h, --help     Show this text.
  -V, --version  Show the version.
";

fn init_logging() -> anyhow::Result<()> {
    let dir = state::state_dir().context("HOME is not set")?;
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
    process_start();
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
    let cwd = env::current_dir()?;
    let arg = match start {
        Some(p) => Some(
            std::fs::canonicalize(&p)
                .with_context(|| format!("Cannot open directory {}", p.display()))?,
        ),
        None => None,
    };

    init_logging()?;
    let state_path = state::state_path();
    let saved = state_path.as_deref().and_then(state::load);
    let plan = state::plan_start(saved.as_ref(), arg.as_deref(), &cwd, Path::is_dir);
    tracing::info!(
        "start in {} and {}",
        plan.left.display(),
        plan.right.display()
    );
    terminal::install_panic_hook();

    let guard = terminal::TerminalGuard::new()?;
    let mut tui = guard.terminal()?;
    let (mut app, rx) = app::App::from_plan(&plan);
    let result = app.run(&mut tui, app::terminal_input(), rx).await;
    drop(guard);
    if let Some(path) = &state_path
        && let Err(e) = state::save(path, &app.snapshot())
    {
        tracing::error!("cannot save {}: {e}", path.display());
    }
    if let Err(e) = &result {
        tracing::error!("exit with error: {e:#}");
    }
    result
}
