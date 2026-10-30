//! Audio files: tags, properties and cover art.
//!
//! `lofty` reads the tags and the properties from a byte buffer. Thus
//! the code works for files in archives.

use std::ffi::OsStr;
use std::io::Cursor;
use std::path::Path;

use lofty::file::{FileType, TaggedFile};
use lofty::picture::{Picture, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::Tag;

use super::Kind;
use super::images::{ImageDoc, decode_image};

/// The maximum size of an audio file that the viewer reads.
pub const MAX_AUDIO: usize = 256 * 1024 * 1024;

const EXTENSIONS: [&str; 17] = [
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "aac", "wav", "wave", "aif", "aiff", "aifc",
    "wv", "ape", "mpc", "spx",
];

/// The tags and the cover of an audio file.
pub struct AudioDoc {
    /// The tags and properties as name and value.
    pub info: Vec<(String, String)>,
    /// The cover art, when the file has a picture that can be decoded.
    pub cover: Option<ImageDoc>,
}

impl std::fmt::Debug for AudioDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AudioDoc({} fields)", self.info.len())
    }
}

/// Return true when the first bytes and the name are of an audio file.
///
/// The extension and the magic bytes must agree. Thus a video file with
/// the extension `ogg` or `m4a` and no audio magic stays binary data.
pub fn is_audio(head: &[u8], name: &OsStr) -> bool {
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !EXTENSIONS.contains(&ext.as_str()) {
        return false;
    }
    let riff = |kind: &[u8]| head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == kind;
    let form = |kind: &[&[u8]]| {
        head.len() >= 12 && head.starts_with(b"FORM") && kind.contains(&&head[8..12])
    };
    match ext.as_str() {
        "mp3" => {
            head.starts_with(b"ID3")
                || (head.len() >= 2 && head[0] == 0xff && head[1] & 0xe0 == 0xe0)
        }
        "aac" => {
            head.starts_with(b"ID3")
                || (head.len() >= 2 && head[0] == 0xff && head[1] & 0xf0 == 0xf0)
        }
        "flac" => head.starts_with(b"fLaC") || head.starts_with(b"ID3"),
        "ogg" | "oga" | "opus" | "spx" => head.starts_with(b"OggS"),
        "m4a" | "m4b" => head.len() >= 8 && &head[4..8] == b"ftyp",
        "wav" | "wave" => riff(b"WAVE"),
        "aif" | "aiff" | "aifc" => form(&[b"AIFF", b"AIFC"]),
        "wv" => head.starts_with(b"wvpk"),
        "ape" => head.starts_with(b"MAC "),
        "mpc" => head.starts_with(b"MPCK") || head.starts_with(b"MP+") || head.starts_with(b"ID3"),
        _ => false,
    }
}

/// Choose the cover. A front cover is better than other pictures.
pub fn pick_cover(pictures: &[Picture]) -> Option<&Picture> {
    pictures
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures.first())
}

fn codec(file_type: FileType) -> &'static str {
    match file_type {
        FileType::Aac => "AAC",
        FileType::Aiff => "AIFF",
        FileType::Ape => "Monkey's Audio",
        FileType::Flac => "FLAC",
        FileType::Mpeg => "MPEG audio",
        FileType::Mp4 => "MPEG-4 audio",
        FileType::Mpc => "Musepack",
        FileType::Opus => "Opus",
        FileType::Vorbis => "Vorbis",
        FileType::Speex => "Speex",
        FileType::Wav => "WAV",
        FileType::WavPack => "WavPack",
        _ => "audio",
    }
}

/// Make a duration as text, for example `3:07` or `1:02:03`.
pub fn format_duration(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn push(info: &mut Vec<(String, String)>, key: &str, value: Option<String>) {
    if let Some(v) = value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        info.push((key.to_string(), v));
    }
}

fn tag_fields(tag: &Tag, info: &mut Vec<(String, String)>) {
    push(info, "Title", tag.title().map(|v| v.into_owned()));
    push(info, "Artist", tag.artist().map(|v| v.into_owned()));
    push(info, "Album", tag.album().map(|v| v.into_owned()));
    push(
        info,
        "Album artist",
        tag.get_string(ItemKey::AlbumArtist).map(str::to_string),
    );
    push(info, "Year", tag.date().map(|d| d.year.to_string()));
    let track = tag.track().map(|n| match tag.track_total() {
        Some(t) => format!("{n} of {t}"),
        None => n.to_string(),
    });
    push(info, "Track", track);
    push(info, "Genre", tag.genre().map(|v| v.into_owned()));
}

/// Make the key and value list of a file.
pub fn fields(file: &TaggedFile) -> Vec<(String, String)> {
    let mut info = Vec::new();
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        tag_fields(tag, &mut info);
    }
    let p = file.properties();
    info.push(("Codec".into(), codec(file.file_type()).into()));
    info.push((
        "Duration".into(),
        format_duration(p.duration().as_secs_f64().round() as u64),
    ));
    if let Some(b) = p.audio_bitrate().or_else(|| p.overall_bitrate()) {
        info.push(("Bitrate".into(), format!("{b} kb/s")));
    }
    if let Some(r) = p.sample_rate() {
        info.push(("Sample rate".into(), format!("{r} Hz")));
    }
    if let Some(d) = p.bit_depth() {
        info.push(("Bit depth".into(), format!("{d} bits")));
    }
    if let Some(c) = p.channels() {
        info.push(("Channels".into(), c.to_string()));
    }
    info
}

fn cover_of(file: &TaggedFile) -> Option<ImageDoc> {
    let tag = file
        .primary_tag()
        .filter(|t| !t.pictures().is_empty())
        .or_else(|| file.tags().iter().find(|t| !t.pictures().is_empty()))?;
    let picture = pick_cover(tag.pictures())?;
    let format = image::guess_format(picture.data()).ok()?;
    decode_image(picture.data(), Kind::Raster(format)).ok()
}

/// Read the tags, the properties and the cover from the bytes.
pub fn read(bytes: &[u8]) -> Result<AudioDoc, String> {
    let file = Probe::new(Cursor::new(bytes))
        .guess_file_type()
        .map_err(|e| e.to_string())?
        .read()
        .map_err(|e| e.to_string())?;
    Ok(AudioDoc {
        info: fields(&file),
        cover: cover_of(&file),
    })
}

/// The type text of the file for the top bar.
pub fn kind_text(doc: &AudioDoc) -> String {
    let get = |k: &str| {
        doc.info
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    format!(
        "audio {}, {}",
        get("Codec").unwrap_or("audio"),
        get("Duration").unwrap_or("0:00")
    )
}

/// The width and the height of the cover and of the list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioLayout {
    /// The side of the square for the cover. Zero without a cover.
    pub cover_side: f32,
    /// True when the list is under the cover.
    pub stacked: bool,
}

/// Find the layout for the area. A wide area puts the cover left of the
/// list. A narrow area puts the cover above the list.
pub fn layout(avail_w: f32, avail_h: f32, has_cover: bool, margin: f32) -> AudioLayout {
    if !has_cover {
        return AudioLayout {
            cover_side: 0.0,
            stacked: false,
        };
    }
    let w = (avail_w - 2.0 * margin).max(1.0);
    let h = (avail_h - 2.0 * margin).max(1.0);
    if avail_w >= avail_h * 1.2 {
        AudioLayout {
            cover_side: h.min(w * 0.45),
            stacked: false,
        }
    } else {
        AudioLayout {
            cover_side: w.min(h * 0.5),
            stacked: true,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;
    use lofty::config::WriteOptions;
    use lofty::picture::Picture;

    /// Make a WAV file of one second with 8000 Hz, mono, 16 bits.
    pub(crate) fn tiny_wav() -> Vec<u8> {
        let data = vec![0u8; 16000];
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8000u32.to_le_bytes());
        out.extend_from_slice(&16000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([0, 255, 0, 255]));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// Make a tagged WAV file with the tag writer of `lofty`.
    pub(crate) fn tagged_wav(pictures: &[(PictureType, Vec<u8>)]) -> Vec<u8> {
        let mut cursor = Cursor::new(tiny_wav());
        let mut tag = Tag::new(lofty::tag::TagType::Id3v2);
        tag.set_title("Song".into());
        tag.set_artist("Band".into());
        tag.set_album("Record".into());
        tag.set_genre("Rock".into());
        tag.set_track(3);
        tag.set_track_total(10);
        tag.insert_text(ItemKey::AlbumArtist, "Various".into());
        tag.insert_text(ItemKey::RecordingDate, "1999".into());
        for (kind, data) in pictures {
            tag.push_picture(Picture::unchecked(data.clone()).pic_type(*kind).build());
        }
        tag.save_to(&mut cursor, WriteOptions::default()).unwrap();
        cursor.into_inner()
    }

    #[test]
    fn detect_by_extension_and_magic() {
        let wav = tiny_wav();
        assert!(is_audio(&wav, OsStr::new("a.WAV")));
        assert!(!is_audio(&wav, OsStr::new("a.txt")));
        assert!(!is_audio(b"hello world, no magic", OsStr::new("a.wav")));
        assert!(is_audio(b"fLaC\0\0\0\0", OsStr::new("a.flac")));
        assert!(is_audio(b"OggS\0\0\0\0", OsStr::new("a.opus")));
        assert!(is_audio(b"OggS\0\0\0\0", OsStr::new("a.ogg")));
        assert!(is_audio(b"\0\0\0\x20ftypM4A ", OsStr::new("a.m4a")));
        assert!(is_audio(b"ID3\x04\0\0\0\0\0\0", OsStr::new("a.mp3")));
        assert!(is_audio(&[0xff, 0xfb, 0x90, 0], OsStr::new("a.mp3")));
        assert!(is_audio(b"FORM\0\0\0\0AIFF", OsStr::new("a.aiff")));
        assert!(is_audio(b"wvpk\0\0\0\0", OsStr::new("a.wv")));
        assert!(is_audio(b"MAC \0\0\0\0", OsStr::new("a.ape")));
        assert!(!is_audio(b"OggS", OsStr::new("a.ogv")));
    }

    #[test]
    fn duration_text() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(187), "3:07");
        assert_eq!(format_duration(3723), "1:02:03");
    }

    #[test]
    fn read_properties_without_tags() {
        let doc = read(&tiny_wav()).unwrap();
        let get = |k: &str| {
            doc.info
                .iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(get("Codec").as_deref(), Some("WAV"));
        assert_eq!(get("Duration").as_deref(), Some("0:01"));
        assert_eq!(get("Sample rate").as_deref(), Some("8000 Hz"));
        assert_eq!(get("Channels").as_deref(), Some("1"));
        assert_eq!(get("Title"), None);
        assert!(doc.cover.is_none());
        assert_eq!(kind_text(&doc), "audio WAV, 0:01");
    }

    #[test]
    fn read_tags_and_cover() {
        let bytes = tagged_wav(&[(PictureType::CoverFront, png(6, 4))]);
        let doc = read(&bytes).unwrap();
        let get = |k: &str| {
            doc.info
                .iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(get("Title").as_deref(), Some("Song"));
        assert_eq!(get("Artist").as_deref(), Some("Band"));
        assert_eq!(get("Album").as_deref(), Some("Record"));
        assert_eq!(get("Album artist").as_deref(), Some("Various"));
        assert_eq!(get("Genre").as_deref(), Some("Rock"));
        assert_eq!(get("Track").as_deref(), Some("3 of 10"));
        assert_eq!(get("Year").as_deref(), Some("1999"));
        let cover = doc.cover.unwrap();
        assert_eq!((cover.width, cover.height), (6, 4));
    }

    #[test]
    fn front_cover_wins() {
        let pictures = [
            Picture::unchecked(vec![1])
                .pic_type(PictureType::Other)
                .build(),
            Picture::unchecked(vec![2])
                .pic_type(PictureType::CoverFront)
                .build(),
            Picture::unchecked(vec![3])
                .pic_type(PictureType::CoverBack)
                .build(),
        ];
        assert_eq!(pick_cover(&pictures).unwrap().data(), [2]);
        assert_eq!(pick_cover(&pictures[2..]).unwrap().data(), [3]);
        assert!(pick_cover(&[]).is_none());
    }

    #[test]
    fn cover_choice_in_a_file() {
        let bytes = tagged_wav(&[
            (PictureType::Other, png(2, 2)),
            (PictureType::CoverFront, png(5, 3)),
        ]);
        let cover = read(&bytes).unwrap().cover.unwrap();
        assert_eq!((cover.width, cover.height), (5, 3));
    }

    #[test]
    fn broken_picture_gives_no_cover() {
        let bytes = tagged_wav(&[(PictureType::CoverFront, vec![1, 2, 3, 4, 5, 6, 7, 8, 9])]);
        let doc = read(&bytes).unwrap();
        assert!(doc.cover.is_none());
        assert!(!doc.info.is_empty());
    }

    #[test]
    fn read_rejects_garbage() {
        assert!(read(b"not audio at all").is_err());
    }

    #[test]
    fn layout_rules() {
        let none = layout(1000.0, 500.0, false, 10.0);
        assert_eq!(none.cover_side, 0.0);
        let wide = layout(1000.0, 500.0, true, 10.0);
        assert!(!wide.stacked);
        assert_eq!(wide.cover_side, 441.0);
        let narrow = layout(400.0, 800.0, true, 10.0);
        assert!(narrow.stacked);
        assert_eq!(narrow.cover_side, 380.0);
        let tiny = layout(0.0, 0.0, true, 10.0);
        assert!(tiny.cover_side > 0.0);
    }
}
