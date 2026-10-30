//! Test data for milestone 8 (the viewer, version 2).

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Make the directory `viewer2` in `root`. Return one line for each
/// file group that the function made or skipped.
pub fn make(root: &Path) -> std::io::Result<Vec<String>> {
    let dir = root.join("viewer2");
    fs::create_dir_all(&dir)?;
    let mut notes = Vec::new();
    let put = |name: &str, data: &[u8]| fs::write(dir.join(name), data);

    put("sample.md", MARKDOWN.as_bytes())?;
    put(
        "valid.json",
        br#"{"name":"demo","list":[1,2,3],"nested":{"a":true,"b":null}}"#,
    )?;
    put(
        "invalid.json",
        b"{\"name\": \"demo\", \"list\": [1, 2,, }\n",
    )?;
    put(
        "sample.toml",
        b"title = \"Demo\"\n[owner]\nname = \"Ann\"\n[[items]]\nid = 1\n[[items]]\nid = 2\n",
    )?;
    put(
        "sample.yaml",
        b"name: demo\nitems:\n  - id: 1\n  - id: 2\nnested: {a: true, b: [x, y]}\n",
    )?;
    put("sample.pdf", &pdf(5))?;
    put("tagged.wav", &wav())?;
    put(
        "table.csv",
        b"name,size,type\nalpha,10,file\nbeta,2000,dir\ngamma,7,file\n",
    )?;
    put("previewer-config.toml", PREVIEWER.as_bytes())?;
    notes.push(
        "viewer2: sample.md, valid.json, invalid.json, sample.toml, sample.yaml, sample.pdf, \
         tagged.wav, table.csv, previewer-config.toml"
            .to_string(),
    );

    let big = File::create(dir.join("large-40mb.txt"))?;
    let mut w = BufWriter::with_capacity(1 << 20, big);
    for i in 0..1_000_000u32 {
        writeln!(w, "{i:08} line of the large text file, 40 bytes")?;
    }
    w.flush()?;
    notes.push("viewer2: large-40mb.txt (47 MB, 1,000,000 lines)".to_string());

    match find_font() {
        Some(f) => match fs::copy(&f, dir.join("sample-font.ttf")) {
            Ok(_) => notes.push(format!("viewer2: sample-font.ttf (from {})", f.display())),
            Err(e) => notes.push(format!("viewer2: font skipped ({e})")),
        },
        None => notes.push("viewer2: font skipped (no font in /usr/share/fonts)".to_string()),
    }

    if have("ffmpeg") {
        let ok = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=320x240:rate=25:duration=3")
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=3"])
            .args(["-shortest", "-pix_fmt", "yuv420p"])
            .arg(dir.join("clip.mp4"))
            .stdin(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        notes.push(if ok {
            "viewer2: clip.mp4 (3 s)".to_string()
        } else {
            "viewer2: video skipped (ffmpeg failed)".to_string()
        });
        notes.push(match rotated_jpeg(&dir) {
            true => "viewer2: rotated.jpg (EXIF orientation 6)".to_string(),
            false => "viewer2: JPEG skipped (ffmpeg failed)".to_string(),
        });
    } else {
        notes.push("viewer2: video and JPEG skipped (ffmpeg is not installed)".to_string());
    }
    Ok(notes)
}

fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .status()
        .is_ok()
}

fn find_font() -> Option<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![PathBuf::from("/usr/share/fonts")];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "ttf") {
                found.push(p);
            }
        }
    }
    found.sort();
    let pick = |s: &str| {
        found
            .iter()
            .find(|p| p.to_string_lossy().contains(s))
            .cloned()
    };
    pick("LiberationSans-Regular")
        .or_else(|| pick("DejaVuSans.ttf"))
        .or_else(|| found.first().cloned())
}

/// Make a JPEG that has an EXIF orientation of 6 (turn 90 degrees).
fn rotated_jpeg(dir: &Path) -> bool {
    let path = dir.join("rotated.jpg");
    let ok = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc=size=320x200")
        .args(["-frames:v", "1"])
        .arg(&path)
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let Ok(data) = fs::read(&path) else {
        return false;
    };
    if !ok || data.len() < 4 || data[..2] != [0xff, 0xd8] {
        return false;
    }
    let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();
    exif.extend_from_slice(&[0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0]);
    let mut seg = vec![0xff, 0xe1];
    seg.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    seg.extend_from_slice(&exif);
    let at = if data[2..4] == [0xff, 0xe0] {
        4 + u16::from_be_bytes([data[4], data[5]]) as usize
    } else {
        2
    };
    if at > data.len() {
        return false;
    }
    let mut out = data[..at].to_vec();
    out.extend_from_slice(&seg);
    out.extend_from_slice(&data[at..]);
    fs::write(&path, out).is_ok()
}

/// Make a PDF with `pages` pages. Each page has a number and a frame.
fn pdf(pages: usize) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: String| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).as_bytes());
    };
    obj(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    obj(
        &mut out,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {pages} >>",
            kids.join(" ")
        ),
    );
    obj(
        &mut out,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    );
    for i in 0..pages {
        obj(
            &mut out,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] \
                 /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
                5 + 2 * i
            ),
        );
        let s = format!(
            "50 50 495 742 re S\nBT /F1 48 Tf 80 700 Td (Page {} of {pages}) Tj ET\n\
             BT /F1 18 Tf 80 640 Td (Test page for the PDF view of tuifile-view.) Tj ET\n",
            i + 1
        );
        obj(
            &mut out,
            format!("<< /Length {} >>\nstream\n{s}endstream", s.len()),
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

fn id3_frame(id: &str, body: &[u8]) -> Vec<u8> {
    let mut f = id.as_bytes().to_vec();
    f.extend_from_slice(&(body.len() as u32).to_be_bytes());
    f.extend_from_slice(&[0, 0]);
    f.extend_from_slice(body);
    f
}

fn id3_text(id: &str, text: &str) -> Vec<u8> {
    let mut b = vec![0];
    b.extend_from_slice(text.as_bytes());
    id3_frame(id, &b)
}

/// Make a WAV file with an ID3v2 tag and a front cover.
fn wav() -> Vec<u8> {
    let mut frames = Vec::new();
    for (id, t) in [
        ("TIT2", "Demo Tone"),
        ("TPE1", "tuifile"),
        ("TALB", "Test Album"),
        ("TYER", "2026"),
        ("TRCK", "3"),
        ("TCON", "Test"),
    ] {
        frames.extend(id3_text(id, t));
    }
    let mut apic = vec![0];
    apic.extend_from_slice(b"image/bmp\0");
    apic.push(3);
    apic.push(0);
    apic.extend_from_slice(&crate::demo::gradient_bmp(200, 200));
    frames.extend(id3_frame("APIC", &apic));
    let n = frames.len() as u32;
    let mut tag = b"ID3\x03\x00\x00".to_vec();
    tag.extend_from_slice(&[
        (n >> 21 & 0x7f) as u8,
        (n >> 14 & 0x7f) as u8,
        (n >> 7 & 0x7f) as u8,
        (n & 0x7f) as u8,
    ]);
    tag.extend(frames);
    if tag.len() % 2 == 1 {
        tag.push(0);
    }
    let rate = 44_100u32;
    let samples: Vec<u8> = (0..rate * 2)
        .flat_map(|i| {
            {
                let t = i as f32 / rate as f32;
                ((t * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16
            }
            .to_le_bytes()
        })
        .collect();
    let mut body = b"WAVEfmt ".to_vec();
    body.extend_from_slice(&16u32.to_le_bytes());
    body.extend_from_slice(&[1, 0, 1, 0]);
    body.extend_from_slice(&rate.to_le_bytes());
    body.extend_from_slice(&(rate * 2).to_le_bytes());
    body.extend_from_slice(&[2, 0, 16, 0]);
    body.extend_from_slice(b"data");
    body.extend_from_slice(&(samples.len() as u32).to_le_bytes());
    body.extend(samples);
    body.extend_from_slice(b"id3 ");
    body.extend_from_slice(&(tag.len() as u32).to_le_bytes());
    body.extend(tag);
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

const MARKDOWN: &str = "# Markdown demo\n\nA paragraph with **bold**, *italic*, `code` and a \
[link](https://example.com).\n\n## Lists\n\n- first item\n- second item\n  - nested item\n\n1. one\n2. two\n\n\
## Table\n\n| Name | Size | Type |\n|---|---|---|\n| alpha | 10 | file |\n| beta | 2000 | dir |\n\n\
## Code\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n```sh\nls -l | sort\n```\n\n\
> A quotation.\n\n### Last heading\n\nText after the heading. [Another link](https://www.rust-lang.org).\n";

const PREVIEWER: &str = "# Add these lines to ~/.config/tuifile/config.toml\n\
[[preview]]\npattern = \"*.csv\"\ncommand = \"column -t -s , %f\"\n";
