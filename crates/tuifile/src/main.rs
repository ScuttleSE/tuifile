//! tuifile: a terminal file manager with two panels.

use std::{
    env,
    path::{Path, PathBuf},
};

use anyhow::Context;
use tuifile::{
    app, process_start,
    state::{self, StartPlan},
    terminal, window,
};
use tuifile_core::config::{Settings, config_dir};

const HELP: &str = "tuifile: a terminal file manager with two panels

Usage: tuifile [OPTIONS] [DIRECTORY]

Without DIRECTORY, tuifile opens the directories of the last run.
When the variable WAYLAND_DISPLAY is set, tuifile opens its own
window. Otherwise it runs in the terminal. In an SSH session, it runs
in the terminal. Use --window to open a window.

Options:
  --window       Open a window. Stop with an error when Wayland is not
                 available.
  --terminal     Run in the terminal. Do not open a window.
  -h, --help     Show this text.
  -V, --version  Show the version.
";

fn init_logging() -> anyhow::Result<()> {
    let dir = state::state_dir().context("HOME is not set")?;
    state::create_state_dir(&dir)?;
    let file = tuifile_core::safe_fs::open_append_private(&dir.join("tuifile.log"))?;
    let filter = tracing_subscriber::EnvFilter::try_from_env("TUIFILE_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_writer(std::sync::Mutex::new(file))
        .with_ansi(false)
        .with_env_filter(filter)
        .init();
    Ok(())
}

/// Where the program shows the TUI.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Auto,
    Terminal,
    Window,
}

fn main() -> anyhow::Result<()> {
    process_start();
    let mut start: Option<PathBuf> = None;
    let mut mode = Mode::Auto;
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
            "--window" => mode = Mode::Window,
            "--terminal" => mode = Mode::Terminal,
            other if other.starts_with('-') && other.len() > 1 => {
                anyhow::bail!("Unknown option {other}. Use --help.")
            }
            _ => start = Some(PathBuf::from(arg)),
        }
    }
    let window_mode = match mode {
        Mode::Terminal => false,
        Mode::Window if !window::is_available() => {
            anyhow::bail!("Wayland is not available. Set WAYLAND_DISPLAY or use --terminal.")
        }
        Mode::Window => true,
        Mode::Auto => window::auto_window(window::is_available(), window::is_ssh()),
    };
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
    let settings = Settings::load(config_dir().as_deref());
    tracing::info!(
        "start in {} and {} ({} mode)",
        plan.left.display(),
        plan.right.display(),
        if window_mode { "window" } else { "terminal" }
    );
    if window_mode {
        window::run(plan, settings, state_path)
    } else {
        run_terminal(&plan, settings, state_path.as_deref())
    }
}

fn run_terminal(
    plan: &StartPlan,
    settings: Settings,
    state_path: Option<&Path>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    terminal::install_panic_hook();
    let guard = terminal::TerminalGuard::new()?;
    let mut tui = guard.terminal()?;
    let (mut app, rx) = app::App::from_plan(plan);
    app.terminal_mode = true;
    app.configure(settings, plan.theme.as_deref());
    let result = runtime.block_on(app.run(&mut tui, app::terminal_input(), rx));
    drop(guard);
    // A blocked task must not hold the exit. Wait at most one second.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    if let Some(path) = state_path
        && let Err(e) = state::save(path, &app.snapshot())
    {
        tracing::error!("cannot save {}: {e}", path.display());
    }
    if let Err(e) = &result {
        tracing::error!("exit with error: {e:#}");
    }
    result
}
