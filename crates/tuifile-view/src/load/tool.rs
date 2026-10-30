//! Run an external tool with a time limit.
//!
//! The helper starts a child process and reads its output in two
//! threads. It kills the child when the time limit ends or when the load
//! is cancelled. Thus a slow tool never blocks a load for long.

use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The maximum number of bytes that the helper keeps from each output.
pub const MAX_OUTPUT: u64 = 64 * 1024 * 1024;
/// The time between two checks of the child and of the cancel flag.
const POLL: Duration = Duration::from_millis(10);

/// The result of a tool that ended by itself.
#[derive(Debug)]
pub struct ToolOutput {
    /// The exit status.
    pub status: ExitStatus,
    /// The standard output.
    pub stdout: Vec<u8>,
    /// The standard error.
    pub stderr: Vec<u8>,
}

/// The reason why a tool did not give an output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    /// The program is not installed. The text is its name.
    Missing(String),
    /// The time limit ended. The helper killed the program.
    Timeout(String),
    /// A newer load replaced this load. The helper killed the program.
    Cancelled,
    /// The program did not start or did not end correctly.
    Failed(String),
}

/// Make the message for the user when a tool is not installed.
pub fn missing_message(tool: &str, package: &str, purpose: &str) -> String {
    format!("{tool} is not installed. Install {package} to {purpose}")
}

fn name_of(cmd: &Command) -> String {
    cmd.get_program().to_string_lossy().into_owned()
}

fn collect(stream: Option<impl Read + Send + 'static>) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut stream) = stream {
            let _ = (&mut stream).take(MAX_OUTPUT).read_to_end(&mut buf);
            // Read the rest. Then the child does not block on a full pipe.
            let _ = std::io::copy(&mut stream, &mut std::io::sink());
        }
        buf
    })
}

/// Run `cmd` and wait for the end. The standard input is closed.
///
/// The helper kills the child after `timeout` and when `cancel` is true.
pub fn run_with_timeout(
    mut cmd: Command,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<ToolOutput, ToolError> {
    let name = name_of(&cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ToolError::Missing(name.clone())
        } else {
            ToolError::Failed(format!("cannot start {name}: {e}"))
        }
    })?;
    let out = collect(child.stdout.take());
    let err = collect(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ToolError::Failed(format!("cannot wait for {name}: {e}")));
            }
        }
        let stop = if cancel.load(Ordering::Relaxed) {
            Some(ToolError::Cancelled)
        } else if Instant::now() >= deadline {
            Some(ToolError::Timeout(name.clone()))
        } else {
            None
        };
        if let Some(reason) = stop {
            // The reader threads end when the pipes close. A grandchild
            // can keep a pipe open. Thus the code does not join them.
            let _ = child.kill();
            let _ = child.wait();
            return Err(reason);
        }
        std::thread::sleep(POLL);
    };
    Ok(ToolOutput {
        status,
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn output_is_collected() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo out; echo err >&2"]);
        let r = run_with_timeout(cmd, Duration::from_secs(10), &AtomicBool::new(false)).unwrap();
        assert!(r.status.success());
        assert_eq!(r.stdout, b"out\n");
        assert_eq!(r.stderr, b"err\n");
    }

    #[test]
    fn slow_tool_is_killed() {
        let mut cmd = Command::new("sleep");
        cmd.arg("5");
        let start = Instant::now();
        let r = run_with_timeout(cmd, Duration::from_millis(200), &AtomicBool::new(false));
        assert_eq!(r.unwrap_err(), ToolError::Timeout("sleep".into()));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn cancel_kills_the_tool() {
        let mut cmd = Command::new("sleep");
        cmd.arg("5");
        let start = Instant::now();
        let r = run_with_timeout(cmd, Duration::from_secs(60), &AtomicBool::new(true));
        assert_eq!(r.unwrap_err(), ToolError::Cancelled);
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn missing_program_is_reported() {
        let cmd = Command::new("tuifile-no-such-tool");
        let r = run_with_timeout(cmd, Duration::from_secs(1), &AtomicBool::new(false));
        assert_eq!(
            r.unwrap_err(),
            ToolError::Missing("tuifile-no-such-tool".into())
        );
    }

    #[test]
    fn missing_message_text() {
        assert_eq!(
            missing_message("ffprobe", "ffmpeg", "show the video details"),
            "ffprobe is not installed. Install ffmpeg to show the video details"
        );
    }
}
