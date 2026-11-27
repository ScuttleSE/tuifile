//! The window mode. The program shows the TUI in a Wayland window.
//!
//! eframe runs on the main thread. The application runs on a second
//! thread with its own tokio runtime. The window sends inputs to the
//! application. The application sends snapshots of the screen back. See
//! [`grid`] for the snapshots.

pub mod dnd;
pub mod fonts;
pub mod grid;
pub mod keys;
pub mod paint;

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Instant,
};

use anyhow::anyhow;
use eframe::egui::{
    self, Color32, FontId, Id, Pos2, Rect, Sense, ViewportBuilder, ViewportCommand, text::LayoutJob,
};
use ratatui::Terminal;
use tokio::sync::mpsc;
use tuifile_core::config::{DEFAULT_FONT_SIZE, Settings};
use tuifile_core::ops::Mode;

use crate::{
    app::{App, DropTarget, Input, InputStream},
    state::{self, StartPlan},
    theme::Theme,
};
use grid::{Grid, GridBackend, Shared};
use paint::{Palette, convert_color, row_runs};

const FALLBACK_BG: Color32 = Color32::from_rgb(0x05, 0x0a, 0x07);

/// True when a Wayland compositor is available.
///
/// The socket of the compositor must exist. Without this check, the
/// window mode stops with an error when `XDG_RUNTIME_DIR` is not set.
pub fn is_available() -> bool {
    let display = std::env::var_os("WAYLAND_DISPLAY");
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    wayland_socket(display.as_deref(), runtime.as_deref()).is_some_and(|p| p.exists())
}

/// The path of the Wayland socket, as the Wayland client library finds it.
///
/// An absolute `WAYLAND_DISPLAY` is the path. A relative name is in
/// `XDG_RUNTIME_DIR`.
fn wayland_socket(
    display: Option<&std::ffi::OsStr>,
    runtime: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    let display = std::path::Path::new(display.filter(|v| !v.is_empty())?);
    if display.is_absolute() {
        return Some(display.to_path_buf());
    }
    let runtime = std::path::Path::new(runtime.filter(|v| !v.is_empty())?);
    Some(runtime.join(display))
}

/// True when the program runs in an SSH session.
pub fn is_ssh() -> bool {
    ["SSH_CONNECTION", "SSH_TTY", "SSH_CLIENT"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

/// True when the automatic mode opens a window.
///
/// In an SSH session, the program uses the terminal. A window can open
/// on the remote desktop, which the user cannot see.
pub fn auto_window(wayland: bool, ssh: bool) -> bool {
    wayland && !ssh
}

#[cfg(test)]
mod mode_tests {
    use super::{auto_window, wayland_socket};
    use std::ffi::OsStr;
    use std::path::PathBuf;

    #[test]
    fn wayland_socket_paths() {
        let s =
            |d: Option<&str>, r: Option<&str>| wayland_socket(d.map(OsStr::new), r.map(OsStr::new));
        assert_eq!(
            s(Some("wayland-1"), Some("/run/user/1")),
            Some(PathBuf::from("/run/user/1/wayland-1"))
        );
        assert_eq!(
            s(Some("/run/w/sock"), None),
            Some(PathBuf::from("/run/w/sock"))
        );
        assert_eq!(s(Some("wayland-1"), None), None);
        assert_eq!(s(Some("wayland-1"), Some("")), None);
        assert_eq!(s(None, Some("/run/user/1")), None);
        assert_eq!(s(Some(""), Some("/run/user/1")), None);
    }

    #[test]
    fn ssh_selects_terminal() {
        assert!(auto_window(true, false));
        assert!(!auto_window(true, true));
        assert!(!auto_window(false, false));
        assert!(!auto_window(false, true));
    }
}

/// The size of the cells of the grid in points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Metrics {
    width: f32,
    height: f32,
}

/// What the application thread needs. The window starts the thread at the first frame.
struct Launch {
    open: Option<crate::app::OpenPaths>,
    plan: StartPlan,
    settings: Settings,
    state_path: Option<PathBuf>,
    input: mpsc::UnboundedReceiver<Input>,
    drag: Option<dnd::DragHandle>,
}

struct WindowApp {
    font: FontId,
    /// The font size of `TUIFILE_FONT_SIZE`. It has priority over the config.
    env_font_size: Option<f32>,
    id: Id,
    shared: Arc<Shared>,
    input: mpsc::UnboundedSender<Input>,
    last_size: (u16, u16),
    mouse: keys::MouseState,
    launch: Option<Launch>,
    done: Arc<AtomicBool>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
    /// Drag and drop. `None` when the Wayland data device is not available.
    dnd: Option<dnd::Dnd>,
    dnd_events: Arc<Mutex<Vec<dnd::DndEvent>>>,
}

/// Start drag and drop for the window of `cc`. Errors go to the log.
fn start_dnd(
    cc: &eframe::CreationContext<'_>,
    events: &Arc<Mutex<Vec<dnd::DndEvent>>>,
) -> Option<dnd::Dnd> {
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    let display = match cc.display_handle().map(|h| h.as_raw()) {
        Ok(RawDisplayHandle::Wayland(h)) => h.display,
        _ => return None,
    };
    let surface = match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Wayland(h)) => h.surface,
        _ => return None,
    };
    let events = Arc::clone(events);
    let ctx = cc.egui_ctx.clone();
    let notify = move |e| {
        events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(e);
        ctx.request_repaint();
    };
    match dnd::Dnd::start(display, surface, notify) {
        Ok(d) => Some(d),
        Err(e) => {
            tracing::warn!("drag and drop is not available: {e:#}");
            None
        }
    }
}

/// Show the TUI in a window. The function returns when the window closes.
pub fn run(
    plan: StartPlan,
    open: Option<crate::app::OpenPaths>,
    settings: Settings,
    state_path: Option<PathBuf>,
) -> anyhow::Result<()> {
    let env_font_size = std::env::var("TUIFILE_FONT_SIZE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|s| (4.0..=100.0).contains(s));
    let (input_tx, input_rx) = mpsc::unbounded_channel();
    let thread = Arc::new(Mutex::new(None));
    let thread_slot = Arc::clone(&thread);
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_app_id("tuifile")
            .with_title("tuifile")
            .with_inner_size([1400.0, 900.0]),
        // The keymap gets Ctrl+C, Ctrl+X and Ctrl+V as keys. egui does
        // not read the clipboard.
        clipboard_shortcuts: false,
        ..Default::default()
    };
    let result = eframe::run_native(
        "tuifile",
        options,
        Box::new(move |cc| {
            let t = Instant::now();
            cc.egui_ctx.set_fonts(fonts::definitions());
            tracing::info!("fonts loaded in {} ms", t.elapsed().as_millis());
            let dnd_events = Arc::new(Mutex::new(Vec::new()));
            let dnd = start_dnd(cc, &dnd_events);
            Ok(Box::new(WindowApp {
                font: FontId::monospace(env_font_size.unwrap_or(DEFAULT_FONT_SIZE)),
                env_font_size,
                id: Id::unique("tuifile-grid"),
                shared: Shared::new(0, 0),
                input: input_tx,
                last_size: (0, 0),
                mouse: keys::MouseState::default(),
                launch: Some(Launch {
                    open,
                    plan,
                    settings,
                    state_path,
                    input: input_rx,
                    drag: dnd.as_ref().map(dnd::Dnd::handle),
                }),
                done: Arc::new(AtomicBool::new(false)),
                thread: thread_slot,
                dnd,
                dnd_events,
            }))
        }),
    );
    let handle = thread.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(h) = handle {
        let _ = h.join();
    }
    result.map_err(|e| anyhow!("{e}"))
}

/// Run the application on a thread with its own runtime.
fn app_thread(launch: Launch, shared: Arc<Shared>, ctx: egui::Context, done: Arc<AtomicBool>) {
    let Launch {
        open,
        plan,
        settings,
        state_path,
        input,
        drag,
    } = launch;
    let result = (|| -> anyhow::Result<()> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let (mut app, rx) = App::from_plan(&plan);
            let palette_shared = Arc::clone(&shared);
            let palette_ctx = ctx.clone();
            app.theme_listener = Some(Box::new(move |t| {
                palette_shared.set_palette(palette_of(t));
                palette_ctx.request_repaint();
            }));
            let font_shared = Arc::clone(&shared);
            let font_ctx = ctx.clone();
            app.font_listener = Some(Box::new(move |size| {
                font_shared.set_font_size(size);
                font_ctx.request_repaint();
            }));
            // The window has a built-in Nerd Font.
            app.icon_font = true;
            app.configure(settings, plan.theme.as_deref());
            app.start_paths = open;
            app.listen_instance = true;
            app.drag_out =
                drag.map(|d| -> crate::app::DragOut { Box::new(move |paths| d.start_drag(paths)) });
            let notify_ctx = ctx.clone();
            let backend = GridBackend::new(shared, move || notify_ctx.request_repaint());
            let mut terminal = Terminal::new(backend)?;
            let stream: InputStream = Box::pin(futures::stream::unfold(input, |mut rx| async {
                rx.recv().await.map(|i| (Ok(i), rx))
            }));
            let result = app.run(&mut terminal, stream, rx).await;
            if let Some(path) = &state_path
                && let Err(e) = state::save(path, &app.snapshot())
            {
                tracing::error!("cannot save {}: {e}", path.display());
            }
            result
        })
    })();
    if let Err(e) = result {
        tracing::error!("exit with error: {e:#}");
    }
    done.store(true, Ordering::Relaxed);
    ctx.send_viewport_cmd(ViewportCommand::Close);
    ctx.request_repaint();
}

impl WindowApp {
    fn metrics(&self, ui: &egui::Ui) -> Metrics {
        let ppp = ui.ctx().pixels_per_point();
        let (width, height) = ui
            .ctx()
            .fonts_mut(|f| (f.glyph_width(&self.font, 'M'), f.row_height(&self.font)));
        Metrics {
            width,
            height: (height * ppp).ceil() / ppp,
        }
    }

    fn start_thread(&mut self, ctx: &egui::Context) {
        let Some(launch) = self.launch.take() else {
            return;
        };
        let shared = Arc::clone(&self.shared);
        let ctx = ctx.clone();
        let done = Arc::clone(&self.done);
        let spawned = std::thread::Builder::new()
            .name("tuifile-app".into())
            .spawn(move || app_thread(launch, shared, ctx, done));
        match spawned {
            Ok(h) => *self.thread.lock().unwrap_or_else(PoisonError::into_inner) = Some(h),
            Err(e) => tracing::error!("cannot start the application thread: {e}"),
        }
    }

    fn send_size(&mut self, ctx: &egui::Context, cols: u16, rows: u16) {
        if (cols, rows) == self.last_size {
            return;
        }
        self.last_size = (cols, rows);
        self.shared.set_size(cols, rows);
        if self.launch.is_some() {
            self.start_thread(ctx);
        } else {
            let _ = self.input.send(Input::Resize { cols, rows });
        }
    }
}

/// The default colors of the window for a theme.
fn palette_of(theme: &Theme) -> Palette {
    Palette {
        fg: convert_color(theme.fg).unwrap_or(Color32::WHITE),
        bg: theme.bg.and_then(convert_color).unwrap_or(FALLBACK_BG),
    }
}

impl WindowApp {
    /// Send a drop to the application, or forget the button after a drag.
    fn dnd_event(
        &mut self,
        event: dnd::DndEvent,
        ctx: &egui::Context,
        origin: Pos2,
        cell: egui::Vec2,
        modifiers: egui::Modifiers,
    ) {
        match event {
            dnd::DndEvent::Drop { x, y, paths } => {
                // Wayland gives logical pixels. egui points are logical
                // pixels divided by the zoom factor.
                let zoom = ctx.zoom_factor();
                let pos = Pos2::new(x as f32 / zoom, y as f32 / zoom);
                let Some((col, row)) = keys::cell_at(pos, origin, cell) else {
                    return;
                };
                let mode = if modifiers.shift {
                    Mode::Move
                } else {
                    Mode::Copy
                };
                let _ = self.input.send(Input::Drop {
                    target: DropTarget::Cell { col, row },
                    paths,
                    mode,
                });
            }
            dnd::DndEvent::DragEnded => self.mouse.left = None,
        }
    }

    fn palette(&self) -> Palette {
        self.shared
            .palette()
            .unwrap_or_else(|| palette_of(&Theme::phosphor()))
    }
}

impl eframe::App for WindowApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Stop the thread while the surface of the window exists.
        self.dnd = None;
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.palette().bg.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let started = Instant::now();
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        self.font.size = self
            .env_font_size
            .or_else(|| self.shared.font_size())
            .unwrap_or(DEFAULT_FONT_SIZE);
        let metrics = self.metrics(ui);
        let cols = (rect.width() / metrics.width).floor().clamp(0.0, 1000.0) as u16;
        let rows = (rect.height() / metrics.height).floor().clamp(0.0, 1000.0) as u16;
        self.send_size(&ctx, cols, rows);

        // One focused widget keeps Tab and the arrow keys for the program.
        let id = self.id;
        let _ = ui.interact(rect, id, Sense::click());
        ui.memory_mut(|m| {
            m.request_focus(id);
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });

        let (events, modifiers, close, hover) = ui.input(|i| {
            (
                i.events.clone(),
                i.modifiers,
                i.viewport().close_requested(),
                i.pointer.hover_pos(),
            )
        });
        for key in keys::key_events(&events, &modifiers) {
            let _ = self.input.send(Input::Key(key));
        }
        let cell = egui::vec2(metrics.width, metrics.height);
        for m in keys::mouse_inputs(&events, rect.min, cell, hover, &mut self.mouse) {
            let _ = self.input.send(Input::Mouse(m));
        }
        let dnd_events = std::mem::take(
            &mut *self
                .dnd_events
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for e in dnd_events {
            self.dnd_event(e, &ctx, rect.min, cell, modifiers);
        }
        if close && !self.done.load(Ordering::Relaxed) {
            // The application saves its state and then closes the window.
            let _ = self.input.send(Input::Close);
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }

        let painter = ui.painter_at(rect);
        let palette = self.palette();
        painter.rect_filled(rect, 0.0, palette.bg);
        if let Some(grid) = self.shared.latest() {
            paint_grid(&painter, rect.min, &grid, metrics, &self.font, palette);
        }
        tracing::debug!("paint took {} us", started.elapsed().as_micros());
    }
}

impl Drop for WindowApp {
    fn drop(&mut self) {
        self.dnd = None;
        let _ = self.input.send(Input::Close);
    }
}

fn snap(v: f32, ppp: f32) -> f32 {
    (v * ppp).round() / ppp
}

fn paint_grid(
    painter: &egui::Painter,
    origin: Pos2,
    grid: &Grid,
    m: Metrics,
    font: &FontId,
    palette: Palette,
) {
    let ppp = painter.ctx().pixels_per_point();
    let buffer = &grid.buffer;
    for y in 0..buffer.area.height {
        let top = origin.y + f32::from(y) * m.height;
        let runs = row_runs(buffer, y, palette);
        // Paint all backgrounds first. A wide glyph can go into the next
        // cell, and a background of the next run must not cover it.
        for run in &runs {
            let Some(bg) = run.bg else { continue };
            let x0 = origin.x + f32::from(run.col) * m.width;
            let x1 = origin.x + f32::from(run.col + run.cols) * m.width;
            let r = Rect::from_min_max(
                Pos2::new(snap(x0, ppp), snap(top, ppp)),
                Pos2::new(snap(x1, ppp), snap(top + m.height, ppp)),
            );
            painter.rect_filled(r, 0.0, bg);
        }
        for run in runs {
            let x0 = origin.x + f32::from(run.col) * m.width;
            let x1 = origin.x + f32::from(run.col + run.cols) * m.width;
            if run.text.trim().is_empty() {
                continue;
            }
            let words: Vec<(u16, &str)> = if run.wide {
                vec![(0, run.text.as_str())]
            } else {
                paint::run_words(&run.text).collect()
            };
            for (col, word) in words {
                let mut job = LayoutJob::simple_singleline(word.to_string(), font.clone(), run.fg);
                job.wrap.max_width = f32::INFINITY;
                let galley = painter.layout_job(job);
                let x = origin.x + f32::from(run.col + col) * m.width;
                painter.galley(Pos2::new(x, top), galley, run.fg);
            }
            if run.underline {
                let y = snap(top + m.height - 1.5, ppp);
                painter.line_segment(
                    [Pos2::new(x0, y), Pos2::new(x1, y)],
                    egui::Stroke::new(1.0, run.fg),
                );
            }
        }
    }
}
