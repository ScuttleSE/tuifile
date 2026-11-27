//! tuifile: a terminal file manager with two panels.
//!
//! The binary uses these modules. The benchmarks use them too.

pub mod action;
pub mod app;
pub mod cli;
pub mod clipboard;
pub mod compare;
pub mod config_watch;
pub mod dialog;
pub mod external;
pub mod help;
pub mod joblist;
pub mod keymap;
pub mod lsd;
pub mod menu;
pub mod menubar;
pub mod mouse;
pub mod multi_rename;
pub mod ops;
pub mod panel;
pub mod preview;
pub mod state;
pub mod syncview;
pub mod terminal;
pub mod theme;
pub mod ui;
pub mod view_link;
pub mod viewer;
pub mod watch;
pub mod window;

use std::{sync::OnceLock, time::Instant};

static START: OnceLock<Instant> = OnceLock::new();

/// The time when the process called this function for the first time.
///
/// Call it at the start of `main` to measure the time to the first frame.
pub fn process_start() -> Instant {
    *START.get_or_init(Instant::now)
}
