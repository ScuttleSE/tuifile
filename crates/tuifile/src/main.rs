//! tuifile: a terminal file manager with two panels.

use std::{env, path::Path};

use anyhow::Context;
use tuifile::{
    app::{self, OpenPaths},
    cli::{self, Mode},
    process_start,
    state::{self, StartPlan},
    terminal, window,
};
use tuifile_core::config::{Settings, config_dir};
use tuifile_core::instance::{self, PanelSide};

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

fn main() -> anyhow::Result<()> {
    process_start();
    let cli = cli::parse(env::args_os().skip(1)).map_err(anyhow::Error::msg)?;
    if cli.help {
        print!("{}", cli::HELP);
        return Ok(());
    }
    if cli.version {
        println!("tuifile {}", env!("TUIFILE_VERSION"));
        return Ok(());
    }
    let cwd = env::current_dir()?;
    let request = cli.request(&cwd);
    let settings = Settings::load(config_dir().as_deref());
    if cli.sends(settings.config.single_instance == Some(true)) {
        match instance::send(&instance::socket_path(), &request) {
            Ok(true) => {
                println!("tuifile: Sent the paths to the tuifile that runs.");
                return Ok(());
            }
            Ok(false) => {}
            Err(e) => eprintln!("tuifile: Cannot send the paths ({e}). Start a new tuifile."),
        }
    }
    let window_mode = match cli.mode {
        Mode::Terminal => false,
        Mode::Window if !window::is_available() => {
            anyhow::bail!("Wayland is not available. Set WAYLAND_DISPLAY or use --terminal.")
        }
        Mode::Window => true,
        Mode::Auto => window::auto_window(window::is_available(), window::is_ssh()),
    };
    let open = if request.is_empty() {
        None
    } else {
        request.place(PanelSide::Left).map_err(anyhow::Error::msg)?;
        let open = OpenPaths::resolve(request);
        if let Some((path, Err(e))) = open.targets.iter().find(|(_, t)| t.is_err()) {
            anyhow::bail!("Cannot open {}: {e}", path.display());
        }
        Some(open)
    };

    init_logging()?;
    let state_path = state::state_path();
    let saved = state_path.as_deref().and_then(state::load);
    let plan = state::plan_start(saved.as_ref(), None, &cwd, Path::is_dir);
    tracing::info!(
        "start in {} and {} ({} mode)",
        plan.left.display(),
        plan.right.display(),
        if window_mode { "window" } else { "terminal" }
    );
    if window_mode {
        window::run(plan, open, settings, state_path)
    } else {
        run_terminal(&plan, open, settings, state_path.as_deref())
    }
}

fn run_terminal(
    plan: &StartPlan,
    open: Option<OpenPaths>,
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
    app.start_paths = open;
    app.listen_instance = true;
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
