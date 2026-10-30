//! The window of the viewer: messages, loads and keys.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, RichText, TextureHandle, TextureOptions, ViewportCommand};
use tuifile_core::ipc::{Chain, Message};
use tuifile_core::location::Location;

use crate::colors::Palette;
use crate::load::{self, Content, LoadError, Loaded};
use crate::search::{self, Match};
use crate::views::{self, ScrollCmd, Scroller, TextState};

/// Show "Loading" only after this time.
const LOADING_DELAY: Duration = Duration::from_millis(150);
const HELP: &str = "Esc close  / search  n next  w wrap  h hex  +/- zoom";

type LoadResult = (u64, Result<Loaded, LoadError>);

enum State {
    Empty,
    Loading { since: Instant },
    Failed(String),
    Ready(Box<Ready>),
}

/// A loaded file with its texture.
pub struct Ready {
    pub loaded: Loaded,
    pub texture: Option<TextureHandle>,
}

/// An action of the user that a key starts.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Close,
    Wrap,
    Hex,
    Search,
    Next,
    Prev,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    Scroll(ScrollCmd),
}

/// The state of the view of the current file.
pub struct ViewState {
    pub wrap: bool,
    pub hex: bool,
    pub search_open: bool,
    pub focus_search: bool,
    pub query: String,
    pub status: String,
    pub current: Option<Match>,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub text: TextState,
}

impl ViewState {
    fn new(wrap: bool) -> Self {
        ViewState {
            wrap,
            hex: false,
            search_open: false,
            focus_search: false,
            query: String::new(),
            status: String::new(),
            current: None,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            text: TextState::default(),
        }
    }
}

/// The viewer application.
pub struct ViewerApp {
    messages: Receiver<Message>,
    load_tx: Sender<LoadResult>,
    load_rx: Receiver<LoadResult>,
    generation: u64,
    cancel: Arc<AtomicBool>,
    location: Option<Location>,
    palette: Palette,
    state: State,
    view: ViewState,
    scroller: Scroller,
    quit: bool,
}

impl ViewerApp {
    /// Make the application. `messages` gives the messages of tuifile.
    pub fn new(ctx: &egui::Context, messages: Receiver<Message>) -> Self {
        let (load_tx, load_rx) = channel();
        let palette = Palette::default();
        ctx.set_visuals(palette.visuals());
        ViewerApp {
            messages,
            load_tx,
            load_rx,
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            location: None,
            palette,
            state: State::Empty,
            view: ViewState::new(false),
            scroller: Scroller::default(),
            quit: false,
        }
    }

    fn handle_message(&mut self, ctx: &egui::Context, message: Message) {
        match message {
            Message::Show { location, focus } => self.show(ctx, &location, focus),
            Message::Clear => {
                self.cancel_load();
                self.location = None;
                self.state = State::Empty;
                ctx.send_viewport_cmd(ViewportCommand::Title("tuifile-view".into()));
            }
            Message::Colors(colors) => {
                let old_dark = self.palette.is_dark();
                self.palette = self.palette.with_colors(&colors);
                ctx.set_visuals(self.palette.visuals());
                if old_dark != self.palette.is_dark()
                    && let Some(location) = self.location.clone()
                {
                    self.start_load(ctx, location);
                }
            }
            Message::Quit => self.quit = true,
        }
    }

    fn show(&mut self, ctx: &egui::Context, chain: &Chain, focus: bool) {
        let Some(location) = chain.to_location() else {
            tracing::warn!("show with an empty location");
            return;
        };
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "tuifile-view — {}",
            location.display()
        )));
        if focus {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        self.view = ViewState::new(self.view.wrap);
        self.start_load(ctx, location);
    }

    fn cancel_load(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.generation += 1;
    }

    fn start_load(&mut self, ctx: &egui::Context, location: Location) {
        self.cancel_load();
        self.location = Some(location.clone());
        self.state = State::Loading {
            since: Instant::now(),
        };
        self.scroller = Scroller::default();
        let generation = self.generation;
        let cancel = Arc::clone(&self.cancel);
        let tx = self.load_tx.clone();
        let ctx = ctx.clone();
        let options = load::Options {
            dark: self.palette.is_dark(),
        };
        let spawned = std::thread::Builder::new()
            .name("loader".into())
            .spawn(move || {
                let result = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt.block_on(load::load(&location, options, &cancel)),
                    Err(e) => Err(LoadError::Failed(e.to_string())),
                };
                let _ = tx.send((generation, result));
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            self.state = State::Failed(format!("cannot start the loader: {e}"));
        }
    }

    fn handle_result(
        &mut self,
        ctx: &egui::Context,
        generation: u64,
        result: Result<Loaded, LoadError>,
    ) {
        if generation != self.generation {
            return;
        }
        match result {
            Err(LoadError::Cancelled) => {}
            Err(LoadError::Failed(e)) => {
                tracing::info!("load failed: {e}");
                self.state = State::Failed(e);
            }
            Ok(mut loaded) => {
                let texture = match &mut loaded.content {
                    Content::Image(doc) => {
                        let pixels = std::mem::take(&mut doc.pixels);
                        Some(ctx.load_texture("image", pixels, TextureOptions::LINEAR))
                    }
                    _ => None,
                };
                self.state = State::Ready(Box::new(Ready { loaded, texture }));
            }
        }
    }

    fn actions(&self, ctx: &egui::Context) -> Vec<Action> {
        if ctx.egui_wants_keyboard_input() {
            return Vec::new();
        }
        ctx.input(|i| {
            let mut out = Vec::new();
            if i.modifiers.command || i.modifiers.alt {
                return out;
            }
            let k = |key| i.key_pressed(key);
            let shift = i.modifiers.shift;
            if k(Key::Escape) || k(Key::Q) {
                out.push(Action::Close);
            }
            if k(Key::W) {
                out.push(Action::Wrap);
            }
            if k(Key::H) || k(Key::F4) {
                out.push(Action::Hex);
            }
            if k(Key::Slash) || k(Key::F7) {
                out.push(Action::Search);
            }
            if k(Key::N) {
                out.push(if shift { Action::Prev } else { Action::Next });
            }
            if k(Key::P) {
                out.push(Action::Prev);
            }
            if k(Key::Plus) || k(Key::Equals) {
                out.push(Action::ZoomIn);
            }
            if k(Key::Minus) {
                out.push(Action::ZoomOut);
            }
            if k(Key::Num0) {
                out.push(Action::ZoomFit);
            }
            if k(Key::ArrowUp) {
                out.push(Action::Scroll(ScrollCmd::Rows(-1.0)));
            }
            if k(Key::ArrowDown) {
                out.push(Action::Scroll(ScrollCmd::Rows(1.0)));
            }
            if k(Key::PageUp) || (k(Key::Space) && shift) {
                out.push(Action::Scroll(ScrollCmd::Pages(-1.0)));
            }
            if k(Key::PageDown) || (k(Key::Space) && !shift) {
                out.push(Action::Scroll(ScrollCmd::Pages(1.0)));
            }
            if k(Key::Home) {
                out.push(Action::Scroll(ScrollCmd::Home));
            }
            if k(Key::End) {
                out.push(Action::Scroll(ScrollCmd::End));
            }
            out
        })
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Close => self.quit = true,
            Action::Wrap => self.view.wrap = !self.view.wrap,
            Action::Hex => self.view.hex = !self.view.hex,
            Action::Search => {
                self.view.search_open = true;
                self.view.focus_search = true;
            }
            Action::Next => self.search(true),
            Action::Prev => self.search(false),
            Action::ZoomIn => self.view.zoom = (self.view.zoom * 1.25).min(64.0),
            Action::ZoomOut => self.view.zoom = (self.view.zoom / 1.25).max(0.05),
            Action::ZoomFit => {
                self.view.zoom = 1.0;
                self.view.pan = egui::Vec2::ZERO;
            }
            Action::Scroll(cmd) => self.scroller.cmd = Some(cmd),
        }
        ctx.request_repaint();
    }

    /// Search in the text. `forward` selects the direction.
    pub fn search(&mut self, forward: bool) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let Content::Text(doc) = &ready.loaded.content else {
            self.view.status = "Search works in the text view.".into();
            return;
        };
        if self.view.hex {
            self.view.status = "Search works in the text view.".into();
            return;
        }
        let needle = search::needle(&self.view.query);
        if needle.is_empty() {
            return;
        }
        let top_line = self.view.text.top_line;
        let found = match (self.view.current, forward) {
            (Some(m), true) => search::find_forward(doc, &needle, Some((m.line, m.start))),
            (Some(m), false) => search::find_backward(doc, &needle, (m.line, m.start)),
            (None, true) if top_line == 0 => search::find_forward(doc, &needle, None),
            (None, true) => search::find_forward(doc, &needle, Some((top_line - 1, usize::MAX))),
            (None, false) => search::find_backward(doc, &needle, (top_line, usize::MAX)),
        };
        match found {
            Some(m) => {
                self.view.current = Some(m);
                self.view.status.clear();
                self.view.text.reveal = Some(m);
            }
            None => {
                self.view.current = None;
                self.view.status = "Not found.".into();
            }
        }
    }

    fn top_bar(&self, ui: &mut egui::Ui) {
        let p = self.palette;
        egui::Panel::top("top")
            .frame(egui::Frame::new().fill(p.cursor).inner_margin(6.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let title = self
                    .location
                    .as_ref()
                    .map(Location::display)
                    .unwrap_or_default();
                ui.add(egui::Label::new(RichText::new(title).color(p.accent).strong()).truncate());
                if let State::Ready(r) = &self.state {
                    let mut line = r.loaded.kind.clone();
                    if let Some(size) = r.loaded.size {
                        line.push_str(&format!("  ·  {}", load::format_size(size)));
                    }
                    ui.label(line);
                    if let Some(note) = &r.loaded.note {
                        ui.add(egui::Label::new(RichText::new(note).color(p.muted)).truncate());
                    }
                }
            });
    }

    fn bottom_bar(&self, ui: &mut egui::Ui) {
        let p = self.palette;
        egui::Panel::bottom("help")
            .frame(egui::Frame::new().fill(p.cursor).inner_margin(4.0))
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(HELP).color(p.muted)).truncate());
            });
    }

    fn search_bar(&mut self, ui: &mut egui::Ui) {
        if !self.view.search_open {
            return;
        }
        let p = self.palette;
        let mut run = None;
        let mut close = false;
        egui::Panel::bottom("search")
            .frame(egui::Frame::new().fill(p.cursor).inner_margin(4.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Search:").color(p.accent));
                    let edit = egui::TextEdit::singleline(&mut self.view.query)
                        .id_salt("search-field")
                        .desired_width(300.0);
                    let response = ui.add(edit);
                    if self.view.focus_search {
                        response.request_focus();
                        self.view.focus_search = false;
                    }
                    if response.changed() {
                        self.view.current = None;
                    }
                    if response.lost_focus() {
                        let (enter, esc, shift) = ui.input(|i| {
                            (
                                i.key_pressed(Key::Enter),
                                i.key_pressed(Key::Escape),
                                i.modifiers.shift,
                            )
                        });
                        if enter {
                            run = Some(!shift);
                        } else if esc {
                            close = true;
                        }
                    }
                    if !self.view.status.is_empty() {
                        ui.label(RichText::new(&self.view.status).color(p.crit));
                    }
                });
            });
        if let Some(forward) = run {
            self.search(forward);
        }
        if close {
            self.view.search_open = false;
            self.view.status.clear();
        }
    }
}

impl eframe::App for ViewerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.palette.bg.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        while let Ok(m) = self.messages.try_recv() {
            self.handle_message(&ctx, m);
        }
        while let Ok((generation, result)) = self.load_rx.try_recv() {
            self.handle_result(&ctx, generation, result);
        }
        for action in self.actions(&ctx) {
            self.apply(&ctx, action);
        }
        if self.quit {
            self.cancel.store(true, Ordering::Relaxed);
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        self.top_bar(ui);
        self.bottom_bar(ui);
        let is_text = matches!(&self.state, State::Ready(r)
            if matches!(r.loaded.content, Content::Text(_)) && !self.view.hex);
        if is_text {
            self.search_bar(ui);
        }
        let p = self.palette;
        if let State::Ready(r) = &self.state
            && let Content::Image(doc) = &r.loaded.content
            && !self.view.hex
            && !doc.exif.is_empty()
        {
            views::exif_panel(ui, doc, p);
        }
        egui::CentralPanel::default().show(ui, |ui| match &self.state {
            State::Empty => {}
            State::Loading { since } => {
                let elapsed = since.elapsed();
                if elapsed >= LOADING_DELAY {
                    ui.label("Loading…");
                } else {
                    ctx.request_repaint_after(LOADING_DELAY - elapsed);
                }
            }
            State::Failed(e) => {
                ui.label(RichText::new(e).color(p.crit));
            }
            State::Ready(r) => {
                views::show(
                    ui,
                    r,
                    &mut self.view,
                    &mut self.scroller,
                    p,
                    self.generation,
                );
            }
        });
    }
}
