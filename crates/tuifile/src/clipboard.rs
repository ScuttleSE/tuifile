//! The Wayland clipboard. The functions block. Call them in a blocking
//! task.
//!
//! The compositor must support the protocol `ext-data-control` or
//! `wlr-data-control`, for example Sway.

use std::io::Read;
use std::path::PathBuf;

use tuifile_core::clipfiles::{
    self, ClipFiles, GNOME_FILES, URI_LIST, encode_gnome, encode_plain, encode_uri_list,
};
use wl_clipboard_rs::{
    copy::{self, MimeSource, Source},
    paste::{self, ClipboardType, Seat},
};

/// Put files in the clipboard. Other programs can paste them.
pub fn copy_files(files: &ClipFiles) -> Result<(), String> {
    let source = |text: String, mime: &str| MimeSource {
        source: Source::Bytes(text.into_bytes().into_boxed_slice()),
        mime_type: copy::MimeType::Specific(mime.to_string()),
    };
    let sources = vec![
        source(encode_gnome(files), GNOME_FILES),
        source(encode_uri_list(&files.paths), URI_LIST),
        MimeSource {
            source: Source::Bytes(encode_plain(&files.paths).into_bytes().into_boxed_slice()),
            mime_type: copy::MimeType::Text,
        },
    ];
    copy::Options::new()
        .copy_multi(sources)
        .map_err(|e| format!("Cannot use the clipboard: {e}"))
}

/// Put text in the clipboard.
pub fn copy_text(text: String) -> Result<(), String> {
    copy::Options::new()
        .copy(
            Source::Bytes(text.into_bytes().into_boxed_slice()),
            copy::MimeType::Text,
        )
        .map_err(|e| format!("Cannot use the clipboard: {e}"))
}

fn read(mime: paste::MimeType<'_>) -> Result<Option<String>, String> {
    match paste::get_contents(ClipboardType::Regular, Seat::Unspecified, mime) {
        Ok((mut pipe, _)) => {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes)
                .map_err(|e| format!("Cannot read the clipboard: {e}"))?;
            Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
        }
        Err(paste::Error::NoSeats | paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => {
            Ok(None)
        }
        Err(e) => Err(format!("Cannot use the clipboard: {e}")),
    }
}

/// Read text from the clipboard. An empty clipboard gives `None`.
pub fn paste_text() -> Result<Option<String>, String> {
    read(paste::MimeType::Text)
}

/// Read files from the clipboard. The function tries the formats of
/// file managers first, then plain text with one path on each line.
pub fn paste_files() -> Result<ClipFiles, String> {
    if let Some(files) = read(paste::MimeType::Specific(GNOME_FILES))?
        .as_deref()
        .and_then(clipfiles::parse_gnome)
        .filter(|f| !f.paths.is_empty())
    {
        return Ok(files);
    }
    let from_list = read(paste::MimeType::Specific(URI_LIST))?
        .map(|t| clipfiles::parse_uri_list(&t))
        .filter(|p| !p.is_empty());
    let paths: Option<Vec<PathBuf>> = match from_list {
        Some(p) => Some(p),
        None => read(paste::MimeType::Text)?
            .as_deref()
            .and_then(clipfiles::parse_plain_paths),
    };
    match paths {
        Some(paths) => Ok(ClipFiles { cut: false, paths }),
        None => Err("The clipboard has no files".to_string()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const CHILD: &str = "TUIFILE_TEST_NO_WAYLAND";

    /// Run in a child process without a Wayland compositor. A test
    /// must not change the variables of its own process.
    #[test]
    fn no_wayland_gives_errors_not_a_panic() {
        if std::env::var_os(CHILD).is_some() {
            let err = copy_text("x".into()).unwrap_err();
            assert!(err.starts_with("Cannot use the clipboard"), "{err}");
            let err = copy_files(&ClipFiles {
                cut: false,
                paths: vec![PathBuf::from("/tmp/a")],
            })
            .unwrap_err();
            assert!(err.starts_with("Cannot use the clipboard"), "{err}");
            assert!(paste_files().is_err());
            assert!(paste_text().is_err());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "clipboard::tests::no_wayland_gives_errors_not_a_panic",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env("XDG_RUNTIME_DIR", dir.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
