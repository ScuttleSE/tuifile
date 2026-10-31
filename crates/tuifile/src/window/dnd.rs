//! Drag and drop on Wayland.
//!
//! winit 0.30 has no drag and drop on Wayland. This module uses the
//! Wayland connection of the window. It makes a second event queue on
//! that connection and binds `wl_data_device` for the first seat. A
//! thread reads the events of the queue.
//!
//! A drop on the window gives [`DndEvent::Drop`] with the paths of the
//! `text/uri-list` data. [`Dnd::start_drag`] starts a drag of paths
//! from the window. The drag offers only the action copy.

// The window gives its Wayland display and surface as raw pointers.
// Only this module uses them. Each `unsafe` block tells why it is safe.
#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use anyhow::{Context as _, anyhow};
use rustix::event::{PollFd, PollFlags, poll};
use tuifile_core::clipfiles::{URI_LIST, encode_plain, encode_uri_list, parse_uri_list};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child,
};

/// The MIME type of plain text. A drag offers it after `text/uri-list`.
const PLAIN: &str = "text/plain;charset=utf-8";

/// An event of drag and drop for the window.
#[derive(Debug, Clone, PartialEq)]
pub enum DndEvent {
    /// The user dropped files on the window. `x` and `y` are in logical
    /// pixels from the top left corner of the surface.
    Drop {
        /// The horizontal position.
        x: f64,
        /// The vertical position.
        y: f64,
        /// The paths of the files.
        paths: Vec<PathBuf>,
    },
    /// A drag from the window stopped. The window does not get the
    /// release of the button. Thus it must forget the pushed button.
    DragEnded,
}

enum Command {
    StartDrag(Vec<PathBuf>),
    Stop,
}

/// The drag and drop thread of the window.
pub struct Dnd {
    handle: DragHandle,
    thread: Option<JoinHandle<()>>,
}

/// Sends commands to the drag and drop thread from a different thread.
#[derive(Clone)]
pub struct DragHandle {
    commands: mpsc::Sender<Command>,
    wake: Arc<OwnedFd>,
}

impl DragHandle {
    /// Start a drag of `paths`. The user must push the left button on
    /// the window. Otherwise the compositor ignores the drag.
    pub fn start_drag(&self, paths: Vec<PathBuf>) {
        self.send(Command::StartDrag(paths));
    }

    fn send(&self, command: Command) {
        if self.commands.send(command).is_ok() {
            let _ = rustix::io::write(&*self.wake, &[1]);
        }
    }
}

impl Dnd {
    /// Start drag and drop for a Wayland window.
    ///
    /// `display` is the `wl_display` and `surface` is the `wl_surface` of
    /// the window. They must stay valid until [`Dnd`] drops. `notify`
    /// gets each event.
    pub fn start(
        display: NonNull<c_void>,
        surface: NonNull<c_void>,
        notify: impl Fn(DndEvent) + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        // SAFETY: the caller gives the live `wl_display` of the window.
        // The display stays open while the window exists, and the window
        // exists longer than this object.
        let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let manager: WlDataDeviceManager = globals
            .bind(&qh, 1..=3, ())
            .context("the compositor has no wl_data_device_manager")?;
        let seat: WlSeat = globals
            .bind(&qh, 1..=5, ())
            .context("the compositor has no wl_seat")?;
        // SAFETY: the caller gives the live `wl_surface` of the window,
        // a `wl_proxy` of the same display.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) }
            .map_err(|_| anyhow!("the surface of the window is not valid"))?;
        let surface = WlSurface::from_id(&conn, id)
            .map_err(|_| anyhow!("the surface of the window is not valid"))?;
        let device = manager.get_data_device(&seat, &qh, ());
        let (wake_read, wake) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
        let (commands, rx) = mpsc::channel();
        let state = State {
            manager,
            device,
            surface,
            pointer: None,
            press: None,
            offers: HashMap::new(),
            action: None,
            current: None,
            source: None,
            notify: Arc::new(notify),
        };
        let thread = std::thread::Builder::new()
            .name("tuifile-dnd".into())
            .spawn(move || {
                if let Err(e) = run(conn, queue, state, &rx, &wake_read) {
                    tracing::error!("drag and drop stopped: {e:#}");
                }
            })?;
        tracing::info!("drag and drop is available");
        Ok(Self {
            handle: DragHandle {
                commands,
                wake: Arc::new(wake),
            },
            thread: Some(thread),
        })
    }

    /// A handle for a different thread.
    pub fn handle(&self) -> DragHandle {
        self.handle.clone()
    }
}

impl Drop for Dnd {
    fn drop(&mut self) {
        self.handle.send(Command::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Read the events of the queue and the commands until the stop command.
fn run(
    conn: Connection,
    mut queue: EventQueue<State>,
    mut state: State,
    commands: &mpsc::Receiver<Command>,
    wake: &OwnedFd,
) -> anyhow::Result<()> {
    let qh = queue.handle();
    loop {
        queue.dispatch_pending(&mut state)?;
        conn.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let fd = guard.connection_fd();
        let mut fds = [
            PollFd::new(&fd, PollFlags::IN),
            PollFd::new(wake, PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
        let (wayland, woken) = (!fds[0].revents().is_empty(), !fds[1].revents().is_empty());
        if wayland {
            if let Err(e) = guard.read() {
                tracing::debug!("read of Wayland events: {e}");
            }
        } else {
            drop(guard);
        }
        if woken {
            let mut buf = [0u8; 64];
            let _ = rustix::io::read(wake, &mut buf);
        }
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::StartDrag(paths) => state.start_drag(&qh, paths),
                Command::Stop => {
                    state.release();
                    let _ = conn.flush();
                    return Ok(());
                }
            }
        }
    }
}

/// The state of the thread.
struct State {
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    surface: WlSurface,
    pointer: Option<WlPointer>,
    /// The serial of the last push of a button on the window, while the
    /// button is down. The compositor sends the buttons only to the
    /// client under the pointer. The window is the only surface.
    press: Option<u32>,
    /// The MIME types of each data offer.
    offers: HashMap<ObjectId, Vec<String>>,
    /// The action of the current offer that the compositor selected.
    action: Option<DndAction>,
    /// The offer of a drag on the window, and the last position.
    current: Option<(WlDataOffer, f64, f64)>,
    source: Option<WlDataSource>,
    notify: Arc<dyn Fn(DndEvent) + Send + Sync>,
}

impl State {
    fn start_drag(&mut self, qh: &QueueHandle<Self>, paths: Vec<PathBuf>) {
        let Some(serial) = self.press else {
            // The window gets the release of the button. It needs no event.
            tracing::debug!("no drag: the button is not down");
            return;
        };
        if paths.is_empty() {
            return;
        }
        if let Some(old) = self.source.take() {
            old.destroy();
        }
        let source = self.manager.create_data_source(qh, paths);
        source.offer(URI_LIST.into());
        source.offer(PLAIN.into());
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy);
        }
        self.device
            .start_drag(Some(&source), &self.surface, None, serial);
        self.source = Some(source);
        tracing::info!("drag started");
    }

    /// Destroy the Wayland objects of the thread.
    fn release(&mut self) {
        if let Some((offer, _, _)) = self.current.take() {
            offer.destroy();
        }
        if let Some(s) = self.source.take() {
            s.destroy();
        }
        if let Some(p) = self.pointer.take()
            && p.version() >= 3
        {
            p.release();
        }
        if self.device.version() >= 2 {
            self.device.release();
        }
    }

    fn end_drag(&mut self) {
        if let Some(s) = self.source.take() {
            s.destroy();
        }
        (self.notify)(DndEvent::DragEnded);
    }

    fn forget_offer(&mut self, offer: &WlDataOffer) {
        self.offers.remove(&offer.id());
        offer.destroy();
    }

    /// Read the data of a dropped offer on a new thread. A drag from this
    /// window writes the data on this thread. Thus a read here can block.
    fn receive(&mut self, offer: WlDataOffer, x: f64, y: f64, conn: Connection) {
        let notify = Arc::clone(&self.notify);
        self.offers.remove(&offer.id());
        let (read, write) = match rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC) {
            Ok(p) => p,
            Err(e) => {
                tracing::error!("cannot make a pipe for a drop: {e}");
                offer.destroy();
                return;
            }
        };
        offer.receive(URI_LIST.into(), write.as_fd());
        drop(write);
        let spawned = std::thread::Builder::new()
            .name("tuifile-drop".into())
            .spawn(move || {
                let mut text = String::new();
                let result = File::from(read).take(16 << 20).read_to_string(&mut text);
                if offer.version() >= 3 {
                    offer.finish();
                }
                offer.destroy();
                // The thread of the queue can wait in `poll`. Send the
                // requests now, so that the source knows the result.
                let _ = conn.flush();
                match result {
                    Ok(_) => {
                        let paths = parse_uri_list(&text);
                        tracing::info!("drop of {} paths", paths.len());
                        if !paths.is_empty() {
                            notify(DndEvent::Drop { x, y, paths });
                        }
                    }
                    Err(e) => tracing::error!("cannot read the dropped data: {e}"),
                }
            });
        if let Err(e) = spawned {
            tracing::error!("cannot read the dropped data: {e}");
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlDataDeviceManager, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlDataDeviceManager,
        _: <WlDataDeviceManager as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(c),
        } = event
        {
            let has = c.contains(Capability::Pointer);
            match (&state.pointer, has) {
                (None, true) => state.pointer = Some(seat.get_pointer(qh, ())),
                (Some(p), false) => {
                    if p.version() >= 3 {
                        p.release();
                    }
                    state.pointer = None;
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button {
            serial,
            state: WEnum::Value(b),
            ..
        } = event
        {
            state.press = (b == ButtonState::Pressed).then_some(serial);
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        conn: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.offers.insert(id.id(), Vec::new());
            }
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                let Some(offer) = id else { return };
                let uris = state
                    .offers
                    .get(&offer.id())
                    .is_some_and(|m| m.iter().any(|t| t == URI_LIST));
                if surface != state.surface || !uris {
                    offer.accept(serial, None);
                    state.forget_offer(&offer);
                    return;
                }
                offer.accept(serial, Some(URI_LIST.into()));
                if offer.version() >= 3 {
                    // Only copy. A move lets the source delete its files
                    // before the copy job is complete.
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                }
                state.action = None;
                if let Some((old, _, _)) = state.current.replace((offer, x, y)) {
                    state.forget_offer(&old);
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(c) = &mut state.current {
                    c.1 = x;
                    c.2 = y;
                }
            }
            wl_data_device::Event::Leave => {
                if let Some((offer, _, _)) = state.current.take() {
                    state.forget_offer(&offer);
                }
            }
            wl_data_device::Event::Drop => {
                let Some((offer, x, y)) = state.current.take() else {
                    return;
                };
                // Version 3 needs the action copy for `finish`. Another
                // action is a protocol error that closes the connection.
                let copy = offer.version() < 3 || state.action == Some(DndAction::Copy);
                if copy {
                    state.receive(offer, x, y, conn.clone());
                } else {
                    tracing::info!("drop ignored: the action is not copy");
                    state.forget_offer(&offer);
                }
            }
            wl_data_device::Event::Selection { id: Some(offer) } => {
                state.forget_offer(&offer);
            }
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => {
                if let Some(types) = state.offers.get_mut(&offer.id()) {
                    types.push(mime_type);
                }
            }
            wl_data_offer::Event::Action {
                dnd_action: WEnum::Value(a),
            } if state.current.as_ref().is_some_and(|c| c.0 == *offer) => {
                state.action = Some(a);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, Vec<PathBuf>> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        paths: &Vec<PathBuf>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let current = state.source.as_ref() == Some(source);
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let text = if mime_type == URI_LIST {
                    encode_uri_list(paths)
                } else {
                    encode_plain(paths)
                };
                // The reader can be this program. Write on a new thread.
                let _ = std::thread::Builder::new()
                    .name("tuifile-drag".into())
                    .spawn(move || {
                        if let Err(e) = File::from(fd).write_all(text.as_bytes()) {
                            tracing::debug!("cannot send the dragged paths: {e}");
                        }
                    });
            }
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                if current {
                    state.end_drag();
                } else {
                    source.destroy();
                }
            }
            wl_data_source::Event::DndDropPerformed => {
                tracing::info!("drag dropped");
            }
            _ => {}
        }
    }
}
