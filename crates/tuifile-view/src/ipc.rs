//! The client side of the IPC socket.
//!
//! A reader thread reads one message in each line. It sends the messages
//! to the window. When the socket closes, it sends `Quit`.

use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::Sender;

use eframe::egui;
use tuifile_core::ipc::Message;

/// Connect to the socket of tuifile.
pub fn connect(path: &Path) -> std::io::Result<UnixStream> {
    UnixStream::connect(path)
}

/// Start the reader thread.
pub fn spawn_reader(
    stream: UnixStream,
    tx: Sender<Message>,
    ctx: egui::Context,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("ipc-reader".into())
        .spawn(move || {
            read_messages(BufReader::new(stream), &tx, &ctx);
            // The socket is closed. Stop the viewer.
            let _ = tx.send(Message::Quit);
            ctx.request_repaint();
        })
        .map(|_| ())
}

fn read_messages(reader: impl BufRead, tx: &Sender<Message>, ctx: &egui::Context) {
    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                tracing::info!("socket read error: {e}");
                return;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        match Message::decode(&line) {
            Ok(m) => {
                let quit = m == Message::Quit;
                if tx.send(m).is_err() || quit {
                    return;
                }
                ctx.request_repaint();
            }
            Err(e) => tracing::warn!("bad message: {e}"),
        }
    }
    tracing::info!("socket closed");
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn reads_lines_and_skips_bad_ones() {
        let data = format!(
            "{}not json\n\n{}",
            Message::Clear.encode(),
            Message::Quit.encode()
        );
        let (tx, rx) = channel();
        read_messages(data.as_bytes(), &tx, &egui::Context::default());
        assert_eq!(rx.try_recv().unwrap(), Message::Clear);
        assert_eq!(rx.try_recv().unwrap(), Message::Quit);
        assert!(rx.try_recv().is_err());
    }
}
