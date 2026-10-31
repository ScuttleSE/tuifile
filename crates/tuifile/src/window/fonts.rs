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

/// Nerd Fonts for the icons. The first font found is used. Then the
/// program tries each other font with "Nerd Font" in its family name.
const ICONS: [&str; 2] = ["Symbols Nerd Font Mono", "Symbols Nerd Font"];

/// Find a Nerd Font for the icons.
fn icon_font(db: &fontdb::Database) -> Option<(String, FontData)> {
    let others = db
        .faces()
        .flat_map(|f| f.families.iter().map(|(n, _)| n.clone()));
    ICONS
        .iter()
        .map(|n| n.to_string())
        .chain(others.filter(|n| n.contains("Nerd Font")))
        .find_map(|n| load(db, &n).map(|f| (n, f)))
}

/// Make the font definitions. Fonts that are not installed are skipped.
/// The flag is true when a Nerd Font for the icons is found.
pub fn definitions() -> (FontDefinitions, bool) {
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
    let icons = icon_font(&db);
    let found = icons.is_some();
    if let Some((name, font)) = icons {
        defs.font_data.insert(name.clone(), font.into());
        // The icon font comes after the main font. Other fallback fonts
        // can use the same Private Use Area code points.
        for family in [FontFamily::Monospace, FontFamily::Proportional] {
            if let Some(list) = defs.families.get_mut(&family) {
                list.insert(1.min(list.len()), name.clone());
            }
        }
        tracing::info!("icon font: {name}");
    }
    (defs, found)
}
