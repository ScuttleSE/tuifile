//! Test data for milestone 11 (audit of CVEs).

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use flate2::{Compression, Crc, write::GzEncoder};

/// Make the directory `audit` in `root`. Return one line for each group.
pub fn make(root: &Path) -> std::io::Result<Vec<String>> {
    let dir = root.join("audit");
    fs::create_dir_all(&dir)?;
    names(&dir)?;
    bad_files(&dir)?;
    archives(&dir)?;
    fs::create_dir_all(dir.join("case"))?;
    fs::write(dir.join("case/readme.txt"), "Case-only rename test.\n")?;
    fs::create_dir_all(dir.join("hardlink"))?;
    fs::write(dir.join("hardlink/a.txt"), "Two names, one file.\n")?;
    fs::hard_link(dir.join("hardlink/a.txt"), dir.join("hardlink/b.txt"))?;
    Ok(vec![
        "audit: control characters in names, bad files, hostile archives, bomb.gz, case/, hardlink/"
            .to_string(),
    ])
}

fn names(dir: &Path) -> std::io::Result<()> {
    let list: [&[u8]; 8] = [
        b"esc-\x1b[31mred\x1b[0m.txt",
        b"bell-\x07.txt",
        b"newline-a\nb.txt",
        "bidi-\u{202E}txt.exe".as_bytes(),
        "c1-\u{9b}31m.txt".as_bytes(),
        b"bad-\xff\xfe.txt",
        b"-rf.txt",
        b"$(touch pwned).txt",
    ];
    for name in list {
        fs::write(dir.join(OsStr::from_bytes(name)), "Small test file.\n")?;
    }
    Ok(())
}

fn garbage(magic: &[u8]) -> Vec<u8> {
    let mut v = magic.to_vec();
    let mut x: u32 = 0x1234_5678;
    for _ in 0..4096 {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        v.push((x >> 24) as u8);
    }
    v
}

fn bad_files(dir: &Path) -> std::io::Result<()> {
    fs::write(
        dir.join("garbage.png"),
        garbage(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
    )?;
    fs::write(dir.join("garbage.pdf"), garbage(b"%PDF-1.7\n"))?;
    fs::write(dir.join("garbage.mp3"), garbage(b"ID3\x04\0\0\0\0\x7f\x7f"))?;
    fs::write(dir.join("garbage.ttf"), garbage(b"\0\x01\0\0\0\x10\0\x80"))?;
    let n = 100_000;
    let mut json = "[".repeat(n).into_bytes();
    json.extend(std::iter::repeat_n(b']', n));
    fs::write(dir.join("deep.json"), json)
}

fn tar_entry(out: &mut Vec<u8>, name: &[u8], kind: u8, link: &[u8], data: &[u8]) {
    let mut h = [0u8; 512];
    let n = name.len().min(100);
    h[..n].copy_from_slice(&name[..n]);
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    h[136..148].copy_from_slice(b"14000000000\0");
    h[148..156].copy_from_slice(b"        ");
    h[156] = kind;
    let l = link.len().min(100);
    h[157..157 + l].copy_from_slice(&link[..l]);
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(512), 0);
}

fn zip_entry(out: &mut Vec<u8>, central: &mut Vec<u8>, name: &[u8], data: &[u8]) {
    let mut crc = Crc::new();
    crc.update(data);
    let offset = out.len() as u32;
    let size = data.len() as u32;
    let mut common = Vec::new();
    common.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    common.extend_from_slice(&crc.sum().to_le_bytes());
    common.extend_from_slice(&size.to_le_bytes());
    common.extend_from_slice(&size.to_le_bytes());
    common.extend_from_slice(&(name.len() as u16).to_le_bytes());
    common.extend_from_slice(&[0, 0]);
    out.extend_from_slice(b"PK\x03\x04");
    out.extend_from_slice(&common);
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    central.extend_from_slice(b"PK\x01\x02\x14\0");
    central.extend_from_slice(&common);
    central.extend_from_slice(&[0; 10]);
    central.extend_from_slice(&offset.to_le_bytes());
    central.extend_from_slice(name);
}

fn zip(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        zip_entry(&mut out, &mut central, name, data);
    }
    let start = out.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

fn archives(dir: &Path) -> std::io::Result<()> {
    let body = b"evil\n";
    let mut t = Vec::new();
    tar_entry(&mut t, b"../evil.txt", b'0', b"", body);
    tar_entry(&mut t, b"/abs/evil.txt", b'0', b"", body);
    tar_entry(&mut t, b"ok.txt", b'0', b"", b"ok\n");
    t.resize(t.len() + 1024, 0);
    fs::write(dir.join("slip.tar"), t)?;

    let mut t = Vec::new();
    tar_entry(&mut t, b"link", b'2', b"/tmp", b"");
    tar_entry(&mut t, b"link/evil.txt", b'0', b"", body);
    t.resize(t.len() + 1024, 0);
    fs::write(dir.join("linkwrite.tar"), t)?;

    fs::write(
        dir.join("slip.zip"),
        zip(&[(b"..\\..\\evil.txt", body), (b"ok.txt", b"ok\n")]),
    )?;
    let full = zip(&[(b"a.txt", &b"0123456789\n".repeat(200)), (b"b.txt", b"b\n")]);
    fs::write(dir.join("truncated.zip"), &full[..full.len() / 2])?;

    let mut gz = GzEncoder::new(File::create(dir.join("bomb.gz"))?, Compression::best());
    let zeros = vec![0u8; 1 << 20];
    for _ in 0..64 {
        gz.write_all(&zeros)?;
    }
    gz.finish()?;
    Ok(())
}
