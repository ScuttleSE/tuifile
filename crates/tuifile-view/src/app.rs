//! The window of the viewer: messages, loads and keys.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Event, FontId, Key, RichText, TextureHandle, TextureOptions, ViewportCommand,
};
use tuifile_core::ipc::{Chain, Message};
use tuifile_core::location::Location;

use crate::chrome::{self, Cell, SearchView, TopBar};
use crate::colors::Palette;
use crate::encodings;
use crate::fonts;
use crate::load::pdf::{PageReply, PdfHandle, step_page};
use crate::load::{self, Content, LoadError, Loaded};
use crate::neighbor::{self, Found, Step};
use crate::search::{self, Match};
use crate::views::{self, ScrollCmd, Scroller, TextState};

/// Show "Loading" only after this time.
const LOADING_DELAY: Duration = Duration::from_millis(150);

type LoadResult = (u64, Result<Loaded, LoadError>);
type NavResult = (u64, Step, Result<Found, String>);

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
    Source,
    Search,
    Next,
    Prev,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    Scroll(ScrollCmd),
    /// Move the PDF page by this number of pages.
    Page(isize),
    /// Go to the first or the last page of the PDF.
    PageEdge(bool),
    /// Play the video with `mpv`.
    Play,
    /// Open the encoding menu.
    Encoding,
    /// Show or hide the line numbers.
    LineNumbers,
    /// Turn the image by a quarter turn. True is clockwise.
    Rotate(bool),
    /// Show the next file or the previous file of the directory.
    Neighbor(Step),
}

/// The state of the view of the current file.
pub struct ViewState {
    pub wrap: bool,
    pub hex: bool,
    /// True when a Markdown file shows its source text.
    pub source: bool,
    pub markdown: egui_commonmark::CommonMarkCache,
    pub search_open: bool,
    pub search_text: String,
    pub search_fresh: bool,
    pub search_button: usize,
    pub query: String,
    pub status: String,
    pub current: Option<Match>,
    /// The PDF page that the viewer shows or loads. It is zero based.
    pub page: usize,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub text: TextState,
    /// True when the text view shows the line numbers.
    pub line_numbers: bool,
    /// The number of clockwise quarter turns of the picture.
    pub turns: u8,
    /// The encoding that the user selected. `None` is automatic.
    pub encoding: Option<&'static encoding_rs::Encoding>,
    pub menu_open: bool,
    pub menu_selected: usize,
}

impl ViewState {
    fn new(wrap: bool, line_numbers: bool) -> Self {
        ViewState {
            wrap,
            line_numbers,
            turns: 0,
            encoding: None,
            menu_open: false,
            menu_selected: 0,
            hex: false,
            source: false,
            markdown: egui_commonmark::CommonMarkCache::default(),
            search_open: false,
            search_text: String::new(),
            search_fresh: false,
            search_button: 0,
            query: String::new(),
            status: String::new(),
            current: None,
            page: 0,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            text: TextState::default(),
        }
    }
}

impl ViewState {
    /// Close the encoding menu and use `encoding` for the next load.
    /// The offsets of the current match are not valid in the new text.
    /// Thus the function forgets the match. It keeps the query.
    fn select_encoding(&mut self, encoding: Option<&'static encoding_rs::Encoding>) {
        self.menu_open = false;
        self.encoding = encoding;
        self.current = None;
        self.text.reveal = None;
    }
}

/// The viewer application.
pub struct ViewerApp {
    messages: Receiver<Message>,
    load_tx: Sender<LoadResult>,
    load_rx: Receiver<LoadResult>,
    page_tx: Sender<PageReply>,
    page_rx: Receiver<PageReply>,
    nav_tx: Sender<NavResult>,
    nav_rx: Receiver<NavResult>,
    /// The number of the last request for another file. A new file
    /// makes older requests stale.
    nav_id: u64,
    generation: u64,
    cancel: Arc<AtomicBool>,
    location: Option<Location>,
    palette: Palette,
    state: State,
    view: ViewState,
    scroller: Scroller,
    search_job: Option<search::Job>,
    quit: bool,
    /// The font size of the style in points.
    font_size: f32,
}

/// Use a font size for all text styles.
fn apply_font_size(ctx: &egui::Context, size: f32) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |style| {
            for font in style.text_styles.values_mut() {
                *font = FontId::monospace(size);
            }
            style.spacing.scroll = egui::style::ScrollStyle::thin();
        });
    }
}

impl ViewerApp {
    /// Make the application. `messages` gives the messages of tuifile.
    pub fn new(ctx: &egui::Context, messages: Receiver<Message>) -> Self {
        let (load_tx, load_rx) = channel();
        let (page_tx, page_rx) = channel();
        let (nav_tx, nav_rx) = channel();
        let palette = Palette::default();
        ctx.set_fonts(fonts::definitions());
        ctx.set_visuals(palette.visuals());
        let font_size = views::font_size();
        apply_font_size(ctx, font_size);
        ViewerApp {
            font_size,
            messages,
            load_tx,
            load_rx,
            page_tx,
            page_rx,
            nav_tx,
            nav_rx,
            nav_id: 0,
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            location: None,
            palette,
            state: State::Empty,
            view: ViewState::new(false, true),
            scroller: Scroller::default(),
            search_job: None,
            quit: false,
        }
    }

    fn handle_message(&mut self, ctx: &egui::Context, message: Message) {
        match message {
            Message::Show { location, focus } => self.show(ctx, &location, focus),
            Message::Clear => {
                self.cancel_load();
                self.nav_id += 1;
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
        self.show_location(ctx, location, focus);
    }

    fn show_location(&mut self, ctx: &egui::Context, location: Location, focus: bool) {
        self.nav_id += 1;
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "tuifile-view — {}",
            location.display()
        )));
        if focus {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        let mut view = ViewState::new(self.view.wrap, self.view.line_numbers);
        view.query = std::mem::take(&mut self.view.query);
        self.view = view;
        self.start_load(ctx, location);
    }

    fn cancel_search(&mut self) {
        if let Some(job) = self.search_job.take() {
            job.cancel();
        }
    }

    fn cancel_load(&mut self) {
        self.cancel_search();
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
        let dark = self.palette.is_dark();
        let encoding = self.view.encoding;
        let spawned = std::thread::Builder::new()
            .name("loader".into())
            .spawn(move || {
                let config = load::preview::configured();
                views::set_font_size(config.font_size());
                tuifile_core::size::set_base(config.size_base);
                let options = load::Options {
                    dark,
                    previewers: config.preview,
                    encoding,
                };
                let result = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => {
                        load::guard_load(|| rt.block_on(load::load(&location, options, &cancel)))
                    }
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
                    Content::Audio(audio) => audio.cover.as_mut().map(|doc| {
                        let pixels = std::mem::take(&mut doc.pixels);
                        ctx.load_texture("cover", pixels, TextureOptions::LINEAR)
                    }),
                    Content::Video(video) => video.thumb.as_mut().map(|doc| {
                        let pixels = std::mem::take(&mut doc.pixels);
                        ctx.load_texture("thumbnail", pixels, TextureOptions::LINEAR)
                    }),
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
            if i.modifiers.command {
                return out;
            }
            if i.modifiers.alt {
                if !i.modifiers.shift && i.key_pressed(Key::ArrowRight) {
                    out.push(Action::Neighbor(Step::Next));
                }
                if !i.modifiers.shift && i.key_pressed(Key::ArrowLeft) {
                    out.push(Action::Neighbor(Step::Prev));
                }
                return out;
            }
            let k = |key| i.key_pressed(key);
            let shift = i.modifiers.shift;
            let pdf = self.is_pdf();
            if k(Key::Escape) || k(Key::Q) || k(Key::F3) || k(Key::F10) {
                out.push(Action::Close);
            }
            if self.is_video() && (k(Key::Enter) || k(Key::F5)) {
                out.push(Action::Play);
            }
            if k(Key::W) || k(Key::F2) {
                out.push(Action::Wrap);
            }
            if k(Key::H) || k(Key::F4) {
                out.push(Action::Hex);
            }
            if pdf {
                if k(Key::F5) || k(Key::ArrowRight) || k(Key::PageDown) || (k(Key::Space) && !shift)
                {
                    out.push(Action::Page(1));
                }
                if k(Key::F6) || k(Key::ArrowLeft) || k(Key::PageUp) || (k(Key::Space) && shift) {
                    out.push(Action::Page(-1));
                }
                if k(Key::Home) {
                    out.push(Action::PageEdge(false));
                }
                if k(Key::End) {
                    out.push(Action::PageEdge(true));
                }
            } else if k(Key::M) || (k(Key::F5) && !self.is_video()) {
                out.push(Action::Source);
            }
            if k(Key::E) || k(Key::F8) {
                out.push(Action::Encoding);
            }
            if k(Key::L) {
                out.push(Action::LineNumbers);
            }
            if k(Key::R) {
                out.push(Action::Rotate(!shift));
            }
            if !shift && k(Key::CloseBracket) {
                out.push(Action::Neighbor(Step::Next));
            }
            if !shift && k(Key::OpenBracket) {
                out.push(Action::Neighbor(Step::Prev));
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
            if !pdf && (k(Key::PageUp) || (k(Key::Space) && shift)) {
                out.push(Action::Scroll(ScrollCmd::Pages(-1.0)));
            }
            if !pdf && (k(Key::PageDown) || (k(Key::Space) && !shift)) {
                out.push(Action::Scroll(ScrollCmd::Pages(1.0)));
            }
            if !pdf && k(Key::Home) {
                out.push(Action::Scroll(ScrollCmd::Home));
            }
            if !pdf && k(Key::End) {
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
            Action::Source => self.view.source = !self.view.source,
            Action::Play => self.play(),
            Action::Encoding => {
                if self.is_text_file() {
                    self.view.menu_open = true;
                    self.view.menu_selected = encodings::index_of(self.view.encoding);
                } else {
                    self.view.status = "The encoding works for text files.".into();
                }
            }
            Action::LineNumbers => self.view.line_numbers = !self.view.line_numbers,
            Action::Rotate(clockwise) => {
                if self.has_picture() {
                    self.view.turns = views::turn(self.view.turns, clockwise);
                } else {
                    self.view.status = "Turning works for images.".into();
                }
            }
            Action::Neighbor(step) => self.find_neighbor(ctx, step),
            Action::Search => {
                if self.is_text_view() {
                    self.view.search_open = true;
                    self.view.search_text = self.view.query.clone();
                    self.view.search_fresh = true;
                    self.view.search_button = 0;
                } else {
                    self.view.status = "Search works in the text view.".into();
                }
            }
            Action::Next if self.is_pdf() => self.step_pdf(ctx, 1),
            Action::Prev if self.is_pdf() => self.step_pdf(ctx, -1),
            Action::Next => self.search(ctx, true),
            Action::Prev => self.search(ctx, false),
            Action::Page(delta) => self.step_pdf(ctx, delta),
            Action::PageEdge(last) => {
                self.step_pdf(ctx, if last { isize::MAX } else { isize::MIN })
            }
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

    /// Search in the text. `forward` selects the direction. The search
    /// runs in a worker thread. A new search stops the old search.
    pub fn search(&mut self, ctx: &egui::Context, forward: bool) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let (Content::Text(doc) | Content::Markdown(doc)) = &ready.loaded.content else {
            self.view.status = "Search works in the text view.".into();
            return;
        };
        if self.view.hex
            || (matches!(ready.loaded.content, Content::Markdown(_)) && !self.view.source)
        {
            self.view.status = "Search works in the text view.".into();
            return;
        }
        let needle = search::Needle::new(&self.view.query);
        if needle.is_empty() {
            return;
        }
        let top_line = self.view.text.top_line;
        let request = match (self.view.current, forward) {
            (Some(m), true) => search::Request::Forward(Some((m.line, m.start))),
            (Some(m), false) => search::Request::Backward((m.line, m.start)),
            (None, true) if top_line == 0 => search::Request::Forward(None),
            (None, true) => search::Request::Forward(Some((top_line - 1, usize::MAX))),
            (None, false) => search::Request::Backward((top_line, usize::MAX)),
        };
        let source = doc.source.clone();
        self.cancel_search();
        let wake = ctx.clone();
        self.search_job = Some(search::Job::spawn(source, needle, request, move || {
            wake.request_repaint();
        }));
        self.view.status.clear();
        ctx.request_repaint();
    }

    /// Take the result of the search, when it is complete.
    fn poll_search(&mut self) {
        let Some(outcome) = self.search_job.as_ref().and_then(search::Job::poll) else {
            return;
        };
        self.search_job = None;
        match outcome {
            Ok(Some(m)) => {
                self.view.current = Some(m);
                self.view.status.clear();
                self.view.text.reveal = Some(m);
            }
            Ok(None) => {
                self.view.current = None;
                self.view.status = "Not found.".into();
            }
            Err(search::Cancelled) => {}
        }
    }

    fn pdf(&self) -> Option<&PdfHandle> {
        match &self.state {
            State::Ready(r) => match &r.loaded.content {
                Content::Image(doc) => doc.pdf.as_ref(),
                _ => None,
            },
            _ => None,
        }
    }

    fn video(&self) -> Option<&load::VideoDoc> {
        match &self.state {
            State::Ready(r) => match &r.loaded.content {
                Content::Video(doc) => Some(doc),
                _ => None,
            },
            _ => None,
        }
    }

    fn is_video(&self) -> bool {
        self.video().is_some()
    }

    /// Start `mpv` for the video. A message tells when it is not possible.
    fn play(&mut self) {
        let Some(video) = self.video() else {
            return;
        };
        let Some(path) = video.play.clone() else {
            self.view.status = load::video::ARCHIVE_PLAY_MESSAGE.into();
            return;
        };
        match load::video::play(&path) {
            Ok(()) => self.view.status = "Playing in mpv.".into(),
            Err(e) => {
                tracing::warn!("cannot play {}: {e}", path.display());
                self.view.status = e;
            }
        }
    }

    fn is_pdf(&self) -> bool {
        self.pdf().is_some()
    }

    /// Ask the PDF worker for another page. The worker renders it in
    /// the background. The old page stays visible until the new page
    /// is ready.
    fn step_pdf(&mut self, ctx: &egui::Context, delta: isize) {
        let (Some(pdf), view) = (
            match &self.state {
                State::Ready(r) => match &r.loaded.content {
                    Content::Image(doc) => doc.pdf.as_ref(),
                    _ => None,
                },
                _ => None,
            },
            &mut self.view,
        ) else {
            return;
        };
        if let Some(page) = step_page(view.page, delta, pdf.pages) {
            pdf.request(page, self.generation, &self.page_tx, ctx);
            view.page = page;
            view.status.clear();
        }
    }

    fn handle_page(&mut self, ctx: &egui::Context, reply: PageReply) {
        if reply.tag != self.generation || reply.page != self.view.page {
            return;
        }
        let State::Ready(r) = &mut self.state else {
            return;
        };
        let Content::Image(doc) = &mut r.loaded.content else {
            return;
        };
        let Some(pdf) = doc.pdf.as_mut() else {
            return;
        };
        match reply.result {
            Ok(pixels) => {
                doc.width = pixels.size[0] as u32;
                doc.height = pixels.size[1] as u32;
                pdf.page = reply.page;
                r.texture = Some(ctx.load_texture("image", pixels, TextureOptions::LINEAR));
                self.view.zoom = 1.0;
                self.view.pan = egui::Vec2::ZERO;
            }
            Err(e) => {
                self.view.page = pdf.page;
                self.view.status = e;
            }
        }
    }

    /// True when the file is a text or a Markdown file.
    fn is_text_file(&self) -> bool {
        matches!(&self.state, State::Ready(r)
            if matches!(r.loaded.content, Content::Text(_) | Content::Markdown(_)))
    }

    /// True when the view shows a picture that the user can turn.
    fn has_picture(&self) -> bool {
        matches!(&self.state, State::Ready(r) if r.texture.is_some() && !self.view.hex)
    }

    /// Find the other file in the directory in a background thread.
    fn find_neighbor(&mut self, ctx: &egui::Context, step: Step) {
        let Some(location) = self.location.clone() else {
            return;
        };
        self.nav_id += 1;
        let id = self.nav_id;
        let tx = self.nav_tx.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("neighbor".into())
            .spawn(move || {
                let result = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt.block_on(neighbor::find(&location, step)),
                    Err(e) => Err(e.to_string()),
                };
                let _ = tx.send((id, step, result));
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            self.view.status = format!("cannot start the reader: {e}");
        }
    }

    fn handle_neighbor(
        &mut self,
        ctx: &egui::Context,
        id: u64,
        step: Step,
        found: Result<Found, String>,
    ) {
        if id != self.nav_id {
            return;
        }
        match found {
            Ok(Found::File(location)) => self.show_location(ctx, location, false),
            Ok(Found::Edge) => {
                self.view.status = match step {
                    Step::Next => "This is the last file.".into(),
                    Step::Prev => "This is the first file.".into(),
                };
            }
            Err(e) => self.view.status = e,
        }
    }

    fn is_text_view(&self) -> bool {
        matches!(&self.state, State::Ready(r)
        if !self.view.hex
            && match r.loaded.content {
                Content::Text(_) => true,
                Content::Markdown(_) => self.view.source,
                _ => false,
            })
    }

    /// The scroll position in percent for text and hex views.
    fn percent(&self) -> Option<usize> {
        let State::Ready(r) = &self.state else {
            return None;
        };
        let hex = self.view.hex && !r.loaded.bytes.is_empty();
        matches!(
            r.loaded.content,
            Content::Text(_) | Content::Markdown(_) | Content::Hex
        )
        .then(|| self.scroller.percent())
        .or_else(|| hex.then(|| self.scroller.percent()))
    }

    fn top_bar(&self, ui: &mut egui::Ui, cell: Cell) {
        let p = self.palette;
        egui::Panel::top("top")
            .frame(egui::Frame::new().fill(p.border))
            .show(ui, |ui| {
                let size = egui::vec2(ui.available_width(), cell.h);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let location = self
                    .location
                    .as_ref()
                    .map(Location::display)
                    .unwrap_or_default();
                let mut bar = TopBar {
                    location: &location,
                    message: if self.search_job.is_some() {
                        Some("Searching…")
                    } else {
                        (!self.view.status.is_empty()).then_some(self.view.status.as_str())
                    },
                    kind: None,
                    size: None,
                    note: None,
                    percent: self.percent(),
                };
                let size_text;
                let page_note;
                if let State::Ready(r) = &self.state {
                    bar.kind = Some(r.loaded.kind.as_str());
                    if let Some(size) = r.loaded.size {
                        size_text = load::format_size(size);
                        bar.size = Some(size_text.as_str());
                    }
                    bar.note = r.loaded.note.as_deref();
                    if let Content::Image(doc) = &r.loaded.content
                        && let Some(pdf) = &doc.pdf
                    {
                        page_note = format!("Page {} of {}", self.view.page + 1, pdf.pages);
                        bar.note = Some(page_note.as_str());
                    }
                }
                chrome::draw_top_bar(ui.painter(), rect, cell, p, &bar);
            });
    }

    /// The labels of the function key bar.
    fn key_labels(&self) -> [&'static str; 10] {
        [
            "",
            if self.view.wrap { "Unwrap" } else { "Wrap" },
            "Quit",
            if self.view.hex { "Text" } else { "Hex" },
            match &self.state {
                State::Ready(r) if matches!(r.loaded.content, Content::Markdown(_)) => {
                    if self.view.source { "Render" } else { "Source" }
                }
                _ if self.is_pdf() => "Next",
                _ if self.is_video() => "Play",
                _ => "",
            },
            if self.is_pdf() { "Prev" } else { "" },
            "Search",
            if self.is_text_file() { "Encoding" } else { "" },
            "",
            "Quit",
        ]
    }

    fn bottom_bar(&self, ui: &mut egui::Ui, cell: Cell) -> Option<Action> {
        let p = self.palette;
        let mut action = None;
        egui::Panel::bottom("keys")
            .frame(egui::Frame::new().fill(p.bg))
            .show(ui, |ui| {
                let size = egui::vec2(ui.available_width(), cell.h);
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                chrome::draw_key_bar(ui.painter(), rect, cell, p, &self.key_labels());
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let column = ((pos.x - rect.min.x) / cell.w).floor().max(0.0) as usize;
                    action = match chrome::key_cell_at(cell.cols(rect.width()), column) {
                        Some(1) => Some(Action::Wrap),
                        Some(2 | 9) => Some(Action::Close),
                        Some(3) => Some(Action::Hex),
                        Some(4) if self.is_pdf() => Some(Action::Page(1)),
                        Some(5) if self.is_pdf() => Some(Action::Page(-1)),
                        Some(4) if self.is_video() => Some(Action::Play),
                        Some(4) => Some(Action::Source),
                        Some(6) => Some(Action::Search),
                        Some(7) if self.is_text_file() => Some(Action::Encoding),
                        _ => None,
                    };
                }
            });
        action
    }

    /// Handle the keys and the clicks of the encoding menu and draw it.
    fn encoding_menu(&mut self, ctx: &egui::Context, area: egui::Rect, cell: Cell) {
        let events = ctx.input(|i| i.events.clone());
        let mut accept = false;
        let v = &mut self.view;
        let last = encodings::MENU.len() - 1;
        for event in events {
            if let Event::Key {
                key, pressed: true, ..
            } = event
            {
                match key {
                    Key::ArrowUp => v.menu_selected = encodings::step(v.menu_selected, -1),
                    Key::ArrowDown => v.menu_selected = encodings::step(v.menu_selected, 1),
                    Key::Home => v.menu_selected = 0,
                    Key::End => v.menu_selected = last,
                    Key::Enter => accept = true,
                    Key::Escape => v.menu_open = false,
                    _ => {}
                }
            }
        }
        let rect = chrome::menu_rect(area, cell, encodings::MENU.len());
        let click = ctx.input(|i| {
            i.pointer
                .primary_clicked()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        if let Some(pos) = click {
            let inner = rect.shrink2(egui::vec2(cell.w, cell.h));
            if inner.contains(pos) {
                let (_, first) = chrome::menu_window(rect, cell, self.view.menu_selected);
                let row = ((pos.y - inner.min.y) / cell.h).floor() as usize + first;
                if row < encodings::MENU.len() {
                    self.view.menu_selected = row;
                    accept = true;
                }
            } else if !rect.contains(pos) {
                self.view.menu_open = false;
            }
        }
        if accept {
            self.view
                .select_encoding(encodings::encoding_at(self.view.menu_selected));
            if let Some(location) = self.location.clone() {
                self.start_load(ctx, location);
            }
        }
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("encoding-menu"),
        ));
        chrome::draw_encoding_menu(
            &painter,
            area,
            cell,
            self.palette,
            &encodings::MENU,
            self.view.menu_selected,
        );
        ctx.request_repaint();
    }

    /// Run the search of the dialog and close it.
    fn finish_search(&mut self, ctx: &egui::Context, ok: bool) {
        self.view.search_open = false;
        if !ok {
            return;
        }
        if self.view.search_text != self.view.query {
            self.view.query = self.view.search_text.clone();
            self.view.current = None;
        }
        self.search(ctx, true);
    }

    /// Handle the keys and the clicks of the search dialog and draw it.
    fn search_dialog(&mut self, ctx: &egui::Context, area: egui::Rect, cell: Cell) {
        let events = ctx.input(|i| i.events.clone());
        let mut result = None;
        let v = &mut self.view;
        for event in events {
            match event {
                Event::Text(t) | Event::Paste(t) => {
                    let t: String = t.chars().filter(|c| !c.is_control()).collect();
                    if v.search_fresh {
                        v.search_text.clear();
                        v.search_fresh = false;
                    }
                    v.search_text.push_str(&t);
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => match key {
                    Key::Enter => result = Some(v.search_button == 0),
                    Key::Escape => result = Some(false),
                    Key::Backspace => {
                        if v.search_fresh {
                            v.search_text.clear();
                            v.search_fresh = false;
                        } else {
                            v.search_text.pop();
                        }
                    }
                    Key::Tab if modifiers.shift => v.search_button = (v.search_button + 1) % 2,
                    Key::Tab | Key::ArrowLeft | Key::ArrowRight => {
                        v.search_button = (v.search_button + 1) % 2;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        let rect = chrome::dialog_rect(area, cell);
        let click = ctx.input(|i| {
            i.pointer
                .primary_clicked()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        if let Some(pos) = click {
            let inner = rect.shrink2(egui::vec2(cell.w, cell.h));
            let row = ((pos.y - inner.min.y) / cell.h).floor();
            if row == 3.0 {
                let column = ((pos.x - inner.min.x) / cell.w).floor();
                for (i, (start, width)) in chrome::button_columns(cell.cols(inner.width()))
                    .into_iter()
                    .enumerate()
                {
                    if column >= start as f32 && column < (start + width) as f32 {
                        result = Some(i == 0);
                    }
                }
            }
        }
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("search-dialog"),
        ));
        let view = SearchView {
            text: &self.view.search_text,
            fresh: self.view.search_fresh,
            button: self.view.search_button,
        };
        chrome::draw_search_dialog(&painter, area, cell, self.palette, &view);
        if let Some(ok) = result {
            self.finish_search(ctx, ok);
        }
        ctx.request_repaint();
    }
}

impl eframe::App for ViewerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.palette.bg.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if views::font_size() != self.font_size {
            self.font_size = views::font_size();
            apply_font_size(&ctx, self.font_size);
        }
        while let Ok(m) = self.messages.try_recv() {
            self.handle_message(&ctx, m);
        }
        while let Ok(reply) = self.page_rx.try_recv() {
            self.handle_page(&ctx, reply);
        }
        while let Ok((generation, result)) = self.load_rx.try_recv() {
            self.handle_result(&ctx, generation, result);
        }
        while let Ok((id, step, found)) = self.nav_rx.try_recv() {
            self.handle_neighbor(&ctx, id, step, found);
        }
        self.poll_search();
        if ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, Event::Key { pressed: true, .. }))
        }) {
            self.view.status.clear();
        }
        let actions = if self.view.search_open || self.view.menu_open {
            Vec::new()
        } else {
            self.actions(&ctx)
        };
        for action in actions {
            self.apply(&ctx, action);
        }
        if self.quit {
            self.cancel.store(true, Ordering::Relaxed);
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        let cell = Cell::measure(&ctx);
        self.top_bar(ui, cell);
        if let Some(action) = self.bottom_bar(ui, cell) {
            self.apply(&ctx, action);
        }
        let p = self.palette;
        if let State::Ready(r) = &self.state
            && let Content::Image(doc) = &r.loaded.content
            && !self.view.hex
            && !doc.exif.is_empty()
        {
            views::exif_panel(ui, doc, p);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg))
            .show(ui, |ui| match &self.state {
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
        if self.view.menu_open && self.is_text_file() {
            let area = ctx.content_rect();
            self.encoding_menu(&ctx, area, cell);
        }
        if self.view.search_open && self.is_text_view() {
            let area = ctx.content_rect();
            self.search_dialog(&ctx, area, cell);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_change_forgets_the_match_and_keeps_the_query() {
        let mut view = ViewState::new(true, false);
        view.query = "ABCDEFGH".into();
        let m = Match {
            line: 0,
            start: 16,
            end: 24,
        };
        view.current = Some(m);
        view.text.reveal = Some(m);
        view.menu_open = true;
        view.select_encoding(Some(encoding_rs::WINDOWS_1252));
        assert!(!view.menu_open);
        assert_eq!(view.encoding, Some(encoding_rs::WINDOWS_1252));
        assert_eq!(view.query, "ABCDEFGH");
        // The offsets are not valid in the new text. The next search
        // starts again from the top line in the two directions.
        assert_eq!(view.current, None);
        assert_eq!(view.text.reveal, None);
    }
}
