//! Setup and restore of the terminal.

use std::io::{self, Stdout, stdout};

use crossterm::{
    cursor::{Hide, Show},
    event::{
        DisableMouseCapture, EnableMouseCapture, KeyboardEnhancementFlags,
        PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
        supports_keyboard_enhancement,
    },
};
use ratatui::{Terminal, backend::CrosstermBackend};

/// The terminal type of the program.
pub type Tui = Terminal<CrosstermBackend<Stdout>>;

/// Puts the terminal in TUI mode. `Drop` restores the terminal.
pub struct TerminalGuard {
    enhanced: bool,
}

impl TerminalGuard {
    /// Enable raw mode, the alternate screen and the mouse. Hide the cursor.
    pub fn new() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut out = stdout();
        execute!(out, EnterAlternateScreen, EnableMouseCapture, Hide)?;
        let enhanced = supports_keyboard_enhancement().unwrap_or(false);
        if enhanced {
            execute!(
                out,
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )?;
        }
        Ok(Self { enhanced })
    }

    /// Make the ratatui terminal.
    pub fn terminal(&self) -> io::Result<Tui> {
        Terminal::new(CrosstermBackend::new(stdout()))
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore(self.enhanced);
    }
}

fn restore(enhanced: bool) {
    let mut out = stdout();
    if enhanced {
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(out, DisableMouseCapture, Show, LeaveAlternateScreen);
    let _ = disable_raw_mode();
}

/// Give the terminal to another program: leave TUI mode.
pub fn suspend() {
    // Pop is harmless when the flags were not pushed.
    restore(supports_keyboard_enhancement().unwrap_or(false));
}

/// Take the terminal back after [`suspend`]: enter TUI mode again.
pub fn resume() -> io::Result<()> {
    enable_raw_mode()?;
    let mut out = stdout();
    execute!(out, EnterAlternateScreen, EnableMouseCapture, Hide)?;
    if supports_keyboard_enhancement().unwrap_or(false) {
        execute!(
            out,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
    }
    Ok(())
}

/// Install a panic hook. It restores the terminal, logs the panic and
/// calls the previous hook.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Pop is harmless when the flags were not pushed.
        restore(supports_keyboard_enhancement().unwrap_or(false));
        tracing::error!("panic: {info}");
        previous(info);
    }));
}
