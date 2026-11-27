//! Size formatting. The config key `size_base` selects the base of the
//! units: 1000 or 1024. Both programs use this code.

use std::sync::atomic::{AtomicU16, Ordering};

/// The default base of the size units.
pub const DEFAULT_SIZE_BASE: u16 = 1024;

static BASE: AtomicU16 = AtomicU16::new(DEFAULT_SIZE_BASE);

/// Check the value of the config key `size_base`.
pub fn check_base(base: u16) -> Result<u16, String> {
    match base {
        1000 | 1024 => Ok(base),
        _ => Err(format!(
            "config.toml: size_base is {base}. The value must be 1000 or 1024"
        )),
    }
}

/// Set the base of the size units for the program. A value that is not
/// 1000 or 1024 selects [`DEFAULT_SIZE_BASE`].
pub fn set_base(base: Option<u16>) {
    let base = base
        .and_then(|b| check_base(b).ok())
        .unwrap_or(DEFAULT_SIZE_BASE);
    BASE.store(base, Ordering::Relaxed);
}

/// The base of the size units now.
pub fn base() -> u16 {
    BASE.load(Ordering::Relaxed)
}

/// Format a size in bytes with at most four characters, for example
/// `1.2K`. Use the base of the program.
pub fn human_size(bytes: u64) -> String {
    human_size_in(bytes, base())
}

/// Format a size in bytes with at most four characters. `base` is 1000
/// or 1024. The units are K, M, G, T, P and E for both bases.
pub fn human_size_in(bytes: u64, base: u16) -> String {
    const UNITS: [&str; 6] = ["K", "M", "G", "T", "P", "E"];
    if bytes < 1000 {
        return bytes.to_string();
    }
    let div = f64::from(base);
    let mut value = bytes as f64 / div;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= div;
        unit += 1;
    }
    if value < 9.95 {
        format!("{value:.1}{}", UNITS[unit])
    } else {
        format!("{value:.0}{}", UNITS[unit])
    }
}

/// Format a size in bytes with a unit name, for example `1.5 KiB`. Use
/// the base of the program.
pub fn format_size(bytes: u64) -> String {
    format_size_in(bytes, base())
}

/// Format a size in bytes with a unit name. The units are `KiB`, `MiB`
/// and so on for base 1024, and `KB`, `MB` and so on for base 1000.
pub fn format_size_in(bytes: u64, base: u16) -> String {
    let units: [&str; 5] = if base == 1000 {
        ["B", "KB", "MB", "GB", "TB"]
    } else {
        ["B", "KiB", "MiB", "GiB", "TiB"]
    };
    let div = f64::from(base);
    if bytes < u64::from(base) {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= div && unit < units.len() - 1 {
        v /= div;
        unit += 1;
    }
    format!("{v:.1} {}", units[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_base_1024() {
        assert_eq!(human_size_in(0, 1024), "0");
        assert_eq!(human_size_in(999, 1024), "999");
        assert_eq!(human_size_in(1024, 1024), "1.0K");
        assert_eq!(human_size_in(1229, 1024), "1.2K");
        assert_eq!(human_size_in(34 * 1024 * 1024, 1024), "34M");
        assert_eq!(human_size_in(1000 * 1024, 1024), "1.0M");
        assert!(human_size_in(u64::MAX, 1024).len() <= 4);
    }

    #[test]
    fn human_base_1000() {
        assert_eq!(human_size_in(999, 1000), "999");
        assert_eq!(human_size_in(1000, 1000), "1.0K");
        assert_eq!(human_size_in(1500, 1000), "1.5K");
        assert_eq!(human_size_in(34_000_000, 1000), "34M");
        assert_eq!(human_size_in(2_000_000_000, 1000), "2.0G");
        assert_eq!(human_size_in(1024, 1000), "1.0K");
        assert!(human_size_in(u64::MAX, 1000).len() <= 4);
    }

    #[test]
    fn long_format_both_bases() {
        assert_eq!(format_size_in(10, 1024), "10 B");
        assert_eq!(format_size_in(1536, 1024), "1.5 KiB");
        assert_eq!(format_size_in(1000, 1024), "1000 B");
        assert_eq!(format_size_in(999, 1000), "999 B");
        assert_eq!(format_size_in(1500, 1000), "1.5 KB");
        assert_eq!(format_size_in(3_000_000, 1000), "3.0 MB");
    }

    #[test]
    fn base_check() {
        assert_eq!(check_base(1000), Ok(1000));
        assert_eq!(check_base(1024), Ok(1024));
        assert!(check_base(1000 + 1).is_err());
    }
}
