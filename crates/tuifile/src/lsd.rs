//! The column layout of the lsd style.
//!
//! These functions are pure. [`layout`] gives the width of each column.
//! The drawing code in `ui` uses the layout for the header and the rows.

use tuifile_core::SortKey;
use tuifile_core::config::{
    Column, DateFormat, PanelConfig, PanelStyle, PermissionsFormat, SizeFormat,
};

/// The smallest width of the name column. The layout removes other
/// columns before the name column gets narrower.
pub const NAME_MIN: usize = 12;

/// The width of the column `user` and of the column `group`.
const OWNER_WIDTH: usize = 8;

/// A column and its width in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// The column.
    pub column: Column,
    /// The width in cells.
    pub width: usize,
}

/// The width of a column, or `None` for the column `name`.
fn fixed_width(column: Column, cfg: &PanelConfig) -> Option<usize> {
    Some(match column {
        Column::Permissions => match cfg.permissions {
            PermissionsFormat::Text => 10,
            PermissionsFormat::Octal => 4,
        },
        Column::User | Column::Group => OWNER_WIDTH,
        Column::Size => match cfg.size {
            SizeFormat::Short => 5,
            SizeFormat::Bytes => 14,
        },
        Column::Date => match cfg.date {
            DateFormat::Absolute => 16,
            DateFormat::Relative => 14,
        },
        Column::Git => 2,
        Column::Name => return None,
    })
}

/// The columns of a list of `width` cells, in the order of the config.
///
/// The column `name` gets the width that the other columns do not use.
/// When the name gets less than [`NAME_MIN`] cells, the function removes
/// the other columns from the left, one by one. Each column except the
/// first has one space in front of it.
pub fn layout(cfg: &PanelConfig, width: usize) -> Vec<Slot> {
    let mut slots: Vec<Slot> = cfg
        .columns
        .iter()
        .map(|&column| Slot {
            column,
            width: fixed_width(column, cfg).unwrap_or(0),
        })
        .collect();
    loop {
        let used: usize =
            slots.iter().map(|s| s.width).sum::<usize>() + slots.len().saturating_sub(1);
        let name = width.saturating_sub(used);
        let other = slots.iter().position(|s| s.column != Column::Name);
        match other {
            Some(i) if name < NAME_MIN => {
                slots.remove(i);
            }
            _ => {
                for s in &mut slots {
                    if s.column == Column::Name {
                        s.width = name.max(1);
                    }
                }
                return slots;
            }
        }
    }
}

/// The width of the column `name` of a list of `width` cells.
pub fn name_width(cfg: &PanelConfig, width: usize) -> usize {
    layout(cfg, width)
        .iter()
        .find(|s| s.column == Column::Name)
        .map_or(width, |s| s.width)
}

/// The sort key of the column at the cell `col` of a header of `width`
/// cells. Only `size`, `date` and `name` have a sort key.
pub fn column_at(cfg: &PanelConfig, col: usize, width: usize) -> Option<SortKey> {
    debug_assert!(cfg.style == PanelStyle::Lsd);
    let mut start = 0;
    for s in layout(cfg, width) {
        if col >= start && col < start + s.width {
            return match s.column {
                Column::Size => Some(SortKey::Size),
                Column::Date => Some(SortKey::Time),
                Column::Name => Some(SortKey::Name),
                _ => None,
            };
        }
        start += s.width + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(columns: &[Column]) -> PanelConfig {
        PanelConfig {
            style: PanelStyle::Lsd,
            columns: columns.to_vec(),
            ..PanelConfig::default()
        }
    }

    fn names(slots: &[Slot]) -> Vec<Column> {
        slots.iter().map(|s| s.column).collect()
    }

    #[test]
    fn wide_list_keeps_all_columns() {
        let c = PanelConfig {
            style: PanelStyle::Lsd,
            columns: Column::ALL.to_vec(),
            ..PanelConfig::default()
        };
        let slots = layout(&c, 100);
        assert_eq!(slots.len(), 7);
        let total: usize = slots.iter().map(|s| s.width).sum::<usize>() + 6;
        assert_eq!(total, 100);
    }

    #[test]
    fn narrow_list_removes_columns_from_the_left() {
        let c = cfg(&[
            Column::Permissions,
            Column::Size,
            Column::Date,
            Column::Name,
        ]);
        // 10 + 5 + 16 + 3 spaces = 34, the name gets 12 at width 46.
        let slots = layout(&c, 46);
        assert_eq!(slots.len(), 4);
        assert_eq!(slots[3].width, 12);
        let slots = layout(&c, 45);
        assert_eq!(
            names(&slots),
            vec![Column::Size, Column::Date, Column::Name]
        );
        assert!(slots[2].width >= NAME_MIN);
        let slots = layout(&c, 30);
        assert_eq!(names(&slots), vec![Column::Date, Column::Name]);
        let slots = layout(&c, 20);
        assert_eq!(names(&slots), vec![Column::Name]);
        assert_eq!(slots[0].width, 20);
        let slots = layout(&c, 8);
        assert_eq!(slots[0].width, 8);
    }

    #[test]
    fn the_name_column_can_be_in_the_middle() {
        let c = cfg(&[Column::Size, Column::Name, Column::Date]);
        let slots = layout(&c, 40);
        assert_eq!(slots[1].width, 40 - 5 - 16 - 2);
    }

    #[test]
    fn header_click_maps_to_sort_keys() {
        let c = cfg(&[
            Column::Permissions,
            Column::Size,
            Column::Date,
            Column::Name,
        ]);
        let width = 80;
        // permissions: 0..10, size: 11..16, date: 17..33, name: 34..
        assert_eq!(column_at(&c, 3, width), None);
        assert_eq!(column_at(&c, 10, width), None);
        assert_eq!(column_at(&c, 11, width), Some(SortKey::Size));
        assert_eq!(column_at(&c, 20, width), Some(SortKey::Time));
        assert_eq!(column_at(&c, 34, width), Some(SortKey::Name));
        assert_eq!(column_at(&c, 79, width), Some(SortKey::Name));
        assert_eq!(column_at(&c, 80, width), None);
    }

    #[test]
    fn header_click_uses_the_remaining_columns() {
        let c = cfg(&[Column::Permissions, Column::Size, Column::Name]);
        // At width 25 the permissions are removed: size 0..5, name 6..
        assert_eq!(column_at(&c, 2, 25), Some(SortKey::Size));
        assert_eq!(column_at(&c, 10, 25), Some(SortKey::Name));
    }
}
