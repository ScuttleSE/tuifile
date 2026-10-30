//! PDF files.
//!
//! A worker thread owns the parsed document. The thread renders the
//! pages that the viewer asks for. `hayro` renders a page. When `hayro`
//! fails, the worker calls `pdftoppm`.

use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, ColorImage};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

use super::LoadError;
use super::images::{ImageDoc, MAX_SIDE};

/// The resolution of a rendered page in dots per inch.
const DPI: f32 = 150.0;
/// The maximum size of a PDF file that the viewer reads.
pub const MAX_PDF: usize = 256 * 1024 * 1024;
/// The time between two checks of the cancel flag.
const POLL: Duration = Duration::from_millis(25);

/// The result of the render of one page.
pub type PageResult = Result<ColorImage, String>;

/// A reply of the worker for one request.
#[derive(Debug)]
pub struct PageReply {
    /// The value of `tag` in the request.
    pub tag: u64,
    /// The index of the page.
    pub page: usize,
    /// The image or the text of the error.
    pub result: PageResult,
}

struct Request {
    page: usize,
    tag: u64,
    reply: Sender<PageReply>,
    ctx: egui::Context,
}

/// The link to the worker thread. The worker stops when the handle ends.
pub struct PdfHandle {
    /// The number of pages.
    pub pages: usize,
    /// The index of the page that the viewer shows.
    pub page: usize,
    tx: Sender<Request>,
}

impl PdfHandle {
    /// Ask the worker to render a page. The worker sends the reply to
    /// `reply`. The worker renders only the newest of the waiting
    /// requests.
    pub fn request(&self, page: usize, tag: u64, reply: &Sender<PageReply>, ctx: &egui::Context) {
        let _ = self.tx.send(Request {
            page,
            tag,
            reply: reply.clone(),
            ctx: ctx.clone(),
        });
    }
}

/// Find the new page index after a move of `delta` pages. Return `None`
/// when the page does not change.
pub fn step_page(current: usize, delta: isize, pages: usize) -> Option<usize> {
    let last = pages.checked_sub(1)?;
    let target = current.saturating_add_signed(delta).min(last);
    (target != current).then_some(target)
}

/// Return true when the bytes start a PDF file.
pub fn has_magic(head: &[u8]) -> bool {
    head.starts_with(b"%PDF-")
}

/// The page count and the first page of a document.
struct Opened {
    pages: usize,
    first: PageResult,
}

/// Parse the PDF and render the first page. A worker thread keeps the
/// document.
pub fn open(bytes: Arc<Vec<u8>>, cancel: &AtomicBool) -> Result<ImageDoc, LoadError> {
    let (tx, rx) = channel::<Request>();
    let (init_tx, init_rx) = channel::<Opened>();
    std::thread::Builder::new()
        .name("pdf".into())
        .spawn(move || worker(bytes, init_tx, rx))
        .map_err(|e| LoadError::Failed(format!("cannot start the PDF worker: {e}")))?;
    let opened = loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(LoadError::Cancelled);
        }
        match init_rx.recv_timeout(POLL) {
            Ok(o) => break o,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(LoadError::Failed("the PDF worker stopped".into()));
            }
        }
    };
    let pixels = opened.first.map_err(LoadError::Failed)?;
    let (width, height) = (pixels.size[0] as u32, pixels.size[1] as u32);
    Ok(ImageDoc {
        pixels,
        width,
        height,
        exif: Vec::new(),
        pdf: Some(PdfHandle {
            pages: opened.pages,
            page: 0,
            tx,
        }),
        mask: false,
    })
}

/// The source of the pages.
enum Source {
    Hayro(Pdf),
    Tool,
}

struct Pages {
    bytes: Arc<Vec<u8>>,
    source: Source,
    file: Mutex<Option<tempfile::NamedTempFile>>,
}

fn worker(bytes: Arc<Vec<u8>>, init: Sender<Opened>, requests: Receiver<Request>) {
    let parsed = catch_unwind(AssertUnwindSafe(|| Pdf::new(bytes.as_ref().clone()))).ok();
    let mut pages = Pages {
        bytes,
        source: Source::Tool,
        file: Mutex::new(None),
    };
    let count = match parsed {
        Some(Ok(pdf)) => {
            let n = pdf.pages().len();
            pages.source = Source::Hayro(pdf);
            Some(n)
        }
        Some(Err(e)) => {
            tracing::info!("hayro cannot open the PDF: {e:?}");
            None
        }
        None => {
            tracing::warn!("hayro panicked while it opened the PDF");
            None
        }
    };
    let count = match count {
        Some(n) if n > 0 => n,
        _ => {
            pages.source = Source::Tool;
            match tool_page_count(&pages) {
                Ok(n) => n,
                Err(e) => {
                    let _ = init.send(Opened {
                        pages: 0,
                        first: Err(e),
                    });
                    return;
                }
            }
        }
    };
    let first = pages.render(0);
    if init
        .send(Opened {
            pages: count,
            first,
        })
        .is_err()
    {
        return;
    }
    while let Ok(mut request) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            request = newer;
        }
        let result = pages.render(request.page);
        let _ = request.reply.send(PageReply {
            tag: request.tag,
            page: request.page,
            result,
        });
        request.ctx.request_repaint();
    }
}

impl Pages {
    fn render(&self, index: usize) -> PageResult {
        if let Source::Hayro(pdf) = &self.source {
            match render_hayro(pdf, index) {
                Ok(image) => return Ok(image),
                Err(e) => tracing::info!("hayro cannot render page {}: {e}", index + 1),
            }
        }
        self.render_tool(index)
    }

    fn render_tool(&self, index: usize) -> PageResult {
        let path = self.temp_path()?;
        let dir = tempfile::tempdir().map_err(|e| format!("cannot write a temporary file: {e}"))?;
        let root = dir.path().join("page");
        let output = Command::new("pdftoppm")
            .args(["-f", &(index + 1).to_string()])
            .args(["-l", &(index + 1).to_string()])
            .args(["-png", "-singlefile", "-r", &DPI.to_string()])
            .arg(&path)
            .arg(&root)
            .output()
            .map_err(tool_error)?;
        let png = std::fs::read(root.with_extension("png"));
        let Some(png) = png.ok().filter(|_| output.status.success()) else {
            let text = String::from_utf8_lossy(&output.stderr);
            return Err(format!("pdftoppm failed: {}", text.trim()));
        };
        let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        let img = if img.width().max(img.height()) > MAX_SIDE {
            img.thumbnail(MAX_SIDE, MAX_SIDE)
        } else {
            img
        };
        let rgba = img.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
    }

    /// Write the bytes to a temporary file one time. A tool reads it.
    fn temp_path(&self) -> Result<std::path::PathBuf, String> {
        let mut guard = self.file.lock().map_err(|_| "internal error".to_string())?;
        if guard.is_none() {
            let mut file = tempfile::Builder::new()
                .suffix(".pdf")
                .tempfile()
                .map_err(|e| format!("cannot write a temporary file: {e}"))?;
            file.write_all(&self.bytes)
                .and_then(|()| file.flush())
                .map_err(|e| format!("cannot write a temporary file: {e}"))?;
            *guard = Some(file);
        }
        guard
            .as_ref()
            .map(|f| f.path().to_path_buf())
            .ok_or_else(|| "internal error".to_string())
    }
}

fn tool_error(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        missing_tool_message()
    } else {
        format!("cannot start pdftoppm: {e}")
    }
}

/// The message for the user when `pdftoppm` is not available.
pub fn missing_tool_message() -> String {
    "pdftoppm is not installed. Install poppler-utils to show this PDF".to_string()
}

fn tool_page_count(pages: &Pages) -> Result<usize, String> {
    let path = pages.temp_path()?;
    // The tool `pdftoppm` is the required tool. `pdfinfo` only gives the
    // number of pages. One page is the default.
    if let Err(e) = Command::new("pdftoppm").arg("-v").output() {
        return Err(tool_error(e));
    }
    let count = Command::new("pdfinfo")
        .arg(&path)
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .find_map(|l| l.strip_prefix("Pages:")?.trim().parse::<usize>().ok())
        })
        .unwrap_or(1);
    Ok(count.max(1))
}

fn render_hayro(pdf: &Pdf, index: usize) -> Result<ColorImage, String> {
    catch_unwind(AssertUnwindSafe(|| {
        let pages = pdf.pages();
        let page = pages.get(index).ok_or("the page does not exist")?;
        let (w, h) = page.render_dimensions();
        if !(w >= 1.0 && h >= 1.0) {
            return Err("the page has no size".to_string());
        }
        let scale = (DPI / 72.0).min(MAX_SIDE as f32 / w.max(h)).max(0.01);
        let pixmap = render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let size = [pixmap.width() as usize, pixmap.height() as usize];
        if size[0] == 0 || size[1] == 0 {
            return Err("the page has no size".to_string());
        }
        Ok(ColorImage::from_rgba_premultiplied(
            size,
            pixmap.data_as_u8_slice(),
        ))
    }))
    .unwrap_or_else(|_| Err("hayro panicked".to_string()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;

    /// Make a PDF with `n` empty pages of 100 by 50 points.
    pub(crate) fn tiny_pdf(n: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let mut obj = |out: &mut Vec<u8>, body: String| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).as_bytes());
        };
        obj(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i)).collect();
        obj(
            &mut out,
            format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
        );
        for _ in 0..n {
            obj(
                &mut out,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] >>".into(),
            );
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
        );
        for o in &offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                offsets.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn page_steps_clamp() {
        assert_eq!(step_page(0, 1, 3), Some(1));
        assert_eq!(step_page(2, 1, 3), None);
        assert_eq!(step_page(0, -1, 3), None);
        assert_eq!(step_page(1, -1, 3), Some(0));
        assert_eq!(step_page(1, 10, 3), Some(2));
        assert_eq!(step_page(1, -10, 3), Some(0));
        assert_eq!(step_page(0, isize::MAX, 3), Some(2));
        assert_eq!(step_page(0, 1, 0), None);
        assert_eq!(step_page(0, 1, 1), None);
    }

    #[test]
    fn magic() {
        assert!(has_magic(b"%PDF-1.7\n"));
        assert!(!has_magic(b"hello"));
    }

    #[test]
    fn render_tiny_pdf() {
        let cancel = AtomicBool::new(false);
        let doc = open(Arc::new(tiny_pdf(3)), &cancel).unwrap();
        let handle = doc.pdf.as_ref().unwrap();
        assert_eq!((handle.pages, handle.page), (3, 0));
        // 100 by 50 points at 150 dpi.
        assert_eq!(doc.pixels.size, [208, 104]);
        let (tx, rx) = channel();
        let ctx = egui::Context::default();
        handle.request(2, 7, &tx, &ctx);
        let reply = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((reply.tag, reply.page), (7, 2));
        assert_eq!(reply.result.unwrap().size, [208, 104]);
    }

    #[test]
    fn tool_fallback_renders_a_page() {
        if Command::new("pdftoppm").arg("-v").output().is_err() {
            eprintln!("skipped: pdftoppm is not installed");
            return;
        }
        let pages = Pages {
            bytes: Arc::new(tiny_pdf(2)),
            source: Source::Tool,
            file: Mutex::new(None),
        };
        assert_eq!(tool_page_count(&pages), Ok(2));
        let image = pages.render(1).unwrap();
        assert!(image.size[0] > 100 && image.size[1] > 50);
    }

    #[test]
    fn open_can_be_cancelled() {
        let cancel = AtomicBool::new(true);
        let r = open(Arc::new(tiny_pdf(1)), &cancel);
        assert!(matches!(r, Err(LoadError::Cancelled)));
    }
}
