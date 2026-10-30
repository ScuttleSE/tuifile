//! The state of the application and the event loop.

use std::path::PathBuf;

use crossterm::event::{Event, EventStream};
use futures::StreamExt;
use tokio::sync::mpsc;

use crate::{action::Action, keymap::Keymap, terminal::Tui, theme::Theme, ui};

/// A message from a background task to the event loop.
#[derive(Debug)]
#[allow(dead_code)] // Constructed from the next step.
pub enum AppEvent {
    /// A placeholder. Later steps add directory batches.
    Wake,
}

/// The state of the application.
pub struct App {
    /// The directory that the program shows.
    pub start_dir: PathBuf,
    /// The last action that the user started.
    pub last_action: Option<Action>,
    /// The colors.
    pub theme: Theme,
    /// True when the program must leave the loop.
    pub quit: bool,
    /// True when the screen must be drawn again.
    pub dirty: bool,
    keymap: Keymap,
    #[allow(dead_code)] // Background tasks use it from the next step.
    tx: mpsc::UnboundedSender<AppEvent>,
}

impl App {
    /// Make the state and the channel for background tasks.
    ///
    /// Clone the sender with [`App::sender`] to give it to a task.
    pub fn new(start_dir: PathBuf) -> (Self, mpsc::UnboundedReceiver<AppEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let app = Self {
            start_dir,
            last_action: None,
            theme: Theme::phosphor(),
            quit: false,
            dirty: true,
            keymap: Keymap::double_commander(),
            tx,
        };
        (app, rx)
    }

    /// Get a sender for background tasks.
    #[allow(dead_code)] // Used from the next step.
    pub fn sender(&self) -> mpsc::UnboundedSender<AppEvent> {
        self.tx.clone()
    }

    /// Change the state for an action.
    pub fn handle_action(&mut self, action: Action) {
        if action == Action::Quit {
            self.quit = true;
        }
        self.last_action = Some(action);
        self.dirty = true;
    }

    /// Change the state for a message from a background task.
    pub fn handle_app_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Wake => self.dirty = true,
        }
    }

    /// Change the state for a terminal event.
    pub fn handle_terminal_event(&mut self, event: Event) {
        match event {
            Event::Key(key) => {
                if let Some(action) = self.keymap.action(&key) {
                    self.handle_action(action);
                }
            }
            Event::Resize(..) => self.dirty = true,
            _ => {}
        }
    }

    /// Run the event loop until the user quits.
    pub async fn run(
        &mut self,
        terminal: &mut Tui,
        mut rx: mpsc::UnboundedReceiver<AppEvent>,
    ) -> anyhow::Result<()> {
        let mut events = EventStream::new();
        while !self.quit {
            if self.dirty {
                terminal.draw(|f| ui::draw(f, self))?;
                self.dirty = false;
            }
            tokio::select! {
                ev = events.next() => match ev {
                    Some(Ok(ev)) => self.handle_terminal_event(ev),
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                },
                Some(msg) = rx.recv() => self.handle_app_event(msg),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_sets_flag() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        app.dirty = false;
        app.handle_action(Action::Quit);
        assert!(app.quit);
        assert!(app.dirty);
        assert_eq!(app.last_action, Some(Action::Quit));
    }

    #[test]
    fn app_event_marks_dirty() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        app.dirty = false;
        app.handle_app_event(AppEvent::Wake);
        assert!(app.dirty);
    }
}
