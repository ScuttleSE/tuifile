//! Fonts of the window. The program uses installed fonts when it finds them.

use eframe::egui::{FontData, FontDefinitions, FontFamily};

/// Monospace fonts. The first font found is the main font.
const MONO: [&str; 3] = ["JetBrains Mono", "DejaVu Sans Mono", "Noto Sans Mono"];
/// Fonts for characters that the main font does not have.
const FALLBACK: [&str; 2] = ["Noto Sans CJK JP", "Noto Emoji"];

fn load(db: &fontdb::Database, name: &str) -> Option<FontData> {
    let query = fontdb::Query {
        families: &[fontdb::Family::Name(name)],
        ..fontdb::Query::default()
    };
    let id = db.query(&query)?;
    let (data, index) = db.with_face_data(id, |data, index| (data.to_vec(), index))?;
    let mut font = FontData::from_owned(data);
    font.index = index;
    Some(font)
}

/// The Nerd Font for the icons: Symbols Nerd Font Mono. It has the MIT
/// license. The file `fonts/SymbolsNerdFont-LICENSE` has the text.
const ICON_FONT: &[u8] = include_bytes!("../../fonts/SymbolsNerdFontMono-Regular.ttf");
const ICON_FONT_NAME: &str = "Symbols Nerd Font Mono";

/// Make the font definitions. Fonts that are not installed are skipped.
/// The built-in Nerd Font comes after the main font.
pub fn definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    if let Some((name, font)) = MONO.iter().find_map(|n| load(&db, n).map(|f| (*n, f))) {
        defs.font_data.insert(name.to_string(), font.into());
        if let Some(list) = defs.families.get_mut(&FontFamily::Monospace) {
            list.insert(0, name.to_string());
        }
        tracing::info!("main font: {name}");
    }
    for name in FALLBACK {
        if let Some(font) = load(&db, name) {
            defs.font_data.insert(name.to_string(), font.into());
            for family in [FontFamily::Monospace, FontFamily::Proportional] {
                if let Some(list) = defs.families.get_mut(&family) {
                    list.push(name.to_string());
                }
            }
            tracing::info!("fallback font: {name}");
        }
    }
    defs.font_data.insert(
        ICON_FONT_NAME.to_string(),
        FontData::from_static(ICON_FONT).into(),
    );
    // Other fallback fonts can use the same Private Use Area code points.
    for family in [FontFamily::Monospace, FontFamily::Proportional] {
        if let Some(list) = defs.families.get_mut(&family) {
            list.insert(1.min(list.len()), ICON_FONT_NAME.to_string());
        }
    }
    defs
}
