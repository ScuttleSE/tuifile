//! Text and classes for the columns of the lsd style.
//!
//! These functions are pure. The panel maps each class to a color of
//! the theme. See [`crate::theme::ColumnColor`].

use std::time::SystemTime;

use crate::theme::ColumnColor;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// The permissions as text, for example `drwxr-xr-x`.
///
/// The first character is the type of the entry. The characters `s`
/// and `t` show the bits setuid, setgid and sticky with the execute
/// bit. The characters `S` and `T` show them without the execute bit.
pub fn permissions_text(mode: u32) -> String {
    let kind = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        _ => '-',
    };
    let bit = |mask: u32, c: char| if mode & mask != 0 { c } else { '-' };
    let special = |exec: u32, special: u32, on: char, off: char| match (
        mode & exec != 0,
        mode & special != 0,
    ) {
        (true, true) => on,
        (false, true) => off,
        (true, false) => 'x',
        (false, false) => '-',
    };
    [
        kind,
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        special(0o100, 0o4000, 's', 'S'),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        special(0o010, 0o2000, 's', 'S'),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        special(0o001, 0o1000, 't', 'T'),
    ]
    .iter()
    .collect()
}

/// The permissions as octal text with four digits, for example `0755`.
pub fn permissions_octal(mode: u32) -> String {
    format!("{:04o}", mode & 0o7777)
}

/// The color of one character of [`permissions_text`].
///
/// A type letter and `-` use `PermNone`.
pub fn permission_color(c: char) -> ColumnColor {
    match c {
        'r' => ColumnColor::PermRead,
        'w' => ColumnColor::PermWrite,
        'x' | 's' | 't' | 'S' | 'T' => ColumnColor::PermExec,
        _ => ColumnColor::PermNone,
    }
}

/// A size as a number with a comma between each three digits, for
/// example `4,301`.
pub fn size_bytes(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The class of a size. It selects a color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeClass {
    /// 0 bytes, or a directory.
    None,
    /// Less than 1 MiB.
    Small,
    /// Less than 1 GiB.
    Medium,
    /// 1 GiB or more.
    Large,
}

impl SizeClass {
    /// The class of a size. A directory has the class `None`.
    pub fn of(bytes: u64, is_dir: bool) -> Self {
        if is_dir || bytes == 0 {
            Self::None
        } else if bytes < MIB {
            Self::Small
        } else if bytes < GIB {
            Self::Medium
        } else {
            Self::Large
        }
    }

    /// The color of the class.
    pub fn color(self) -> ColumnColor {
        match self {
            Self::None => ColumnColor::SizeNone,
            Self::Small => ColumnColor::SizeSmall,
            Self::Medium => ColumnColor::SizeMedium,
            Self::Large => ColumnColor::SizeLarge,
        }
    }
}

/// The age class of a time. It selects a color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateAge {
    /// Less than one hour. A time in the future also has this class.
    Hour,
    /// Less than one day.
    Day,
    /// One day or more.
    Old,
}

impl DateAge {
    /// The class of `time` at the time `now`.
    pub fn of(time: SystemTime, now: SystemTime) -> Self {
        let secs = now.duration_since(time).map_or(0, |d| d.as_secs());
        if secs < 3600 {
            Self::Hour
        } else if secs < 86_400 {
            Self::Day
        } else {
            Self::Old
        }
    }

    /// The color of the class.
    pub fn color(self) -> ColumnColor {
        match self {
            Self::Hour => ColumnColor::DateHour,
            Self::Day => ColumnColor::DateDay,
            Self::Old => ColumnColor::DateOld,
        }
    }
}

/// The relative text of a time: `now`, `N minutes ago`, `N hours ago`,
/// `N days ago`, `N months ago` or `N years ago`.
///
/// A month has 30 days. A year has 365 days. A time less than one
/// minute ago gives `now`. The text uses the singular for 1, for
/// example `1 hour ago`. A time in the future gives `None`. Then the
/// caller shows the absolute date.
pub fn relative_date(time: SystemTime, now: SystemTime) -> Option<String> {
    let secs = now.duration_since(time).ok()?.as_secs();
    let (n, unit) = if secs < 60 {
        return Some("now".into());
    } else if secs < 3600 {
        (secs / 60, "minute")
    } else if secs < 86_400 {
        (secs / 3600, "hour")
    } else if secs < 30 * 86_400 {
        (secs / 86_400, "day")
    } else if secs < 365 * 86_400 {
        (secs / (30 * 86_400), "month")
    } else {
        (secs / (365 * 86_400), "year")
    };
    let s = if n == 1 { "" } else { "s" };
    Some(format!("{n} {unit}{s} ago"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn permissions() {
        assert_eq!(permissions_text(0o040755), "drwxr-xr-x");
        assert_eq!(permissions_text(0o100644), "-rw-r--r--");
        assert_eq!(permissions_text(0o120777), "lrwxrwxrwx");
        assert_eq!(permissions_text(0o104755), "-rwsr-xr-x");
        assert_eq!(permissions_text(0o104644), "-rwSr--r--");
        assert_eq!(permissions_text(0o041777), "drwxrwxrwt");
        assert_eq!(permissions_text(0o041776), "drwxrwxrwT");
        assert_eq!(permissions_text(0o102755), "-rwxr-sr-x");
        assert_eq!(permissions_octal(0o100755), "0755");
        assert_eq!(permissions_octal(0o104755), "4755");
        assert_eq!(permissions_octal(0o100004), "0004");
        assert_eq!(permission_color('r'), ColumnColor::PermRead);
        assert_eq!(permission_color('s'), ColumnColor::PermExec);
        assert_eq!(permission_color('-'), ColumnColor::PermNone);
    }

    #[test]
    fn bytes_with_commas() {
        assert_eq!(size_bytes(0), "0");
        assert_eq!(size_bytes(999), "999");
        assert_eq!(size_bytes(1000), "1,000");
        assert_eq!(size_bytes(4301), "4,301");
        assert_eq!(size_bytes(1_234_567), "1,234,567");
    }

    #[test]
    fn size_classes() {
        let c = SizeClass::of;
        assert_eq!(c(0, false), SizeClass::None);
        assert_eq!(c(4096, true), SizeClass::None);
        assert_eq!(c(1, false), SizeClass::Small);
        assert_eq!(c(MIB - 1, false), SizeClass::Small);
        assert_eq!(c(MIB, false), SizeClass::Medium);
        assert_eq!(c(GIB - 1, false), SizeClass::Medium);
        assert_eq!(c(GIB, false), SizeClass::Large);
        assert_eq!(SizeClass::Large.color(), ColumnColor::SizeLarge);
    }

    fn ago(now: SystemTime, secs: u64) -> SystemTime {
        now - Duration::from_secs(secs)
    }

    #[test]
    fn age_classes_and_relative_text() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000_000_000);
        let age = |s| DateAge::of(ago(now, s), now);
        assert_eq!(age(0), DateAge::Hour);
        assert_eq!(age(3599), DateAge::Hour);
        assert_eq!(age(3600), DateAge::Day);
        assert_eq!(age(86_399), DateAge::Day);
        assert_eq!(age(86_400), DateAge::Old);
        assert_eq!(
            DateAge::of(now + Duration::from_secs(5), now),
            DateAge::Hour
        );
        let rel = |s| relative_date(ago(now, s), now);
        let d = 86_400;
        let cases = [
            (0, "now"),
            (59, "now"),
            (60, "1 minute ago"),
            (119, "1 minute ago"),
            (120, "2 minutes ago"),
            (3600, "1 hour ago"),
            (7200, "2 hours ago"),
            (d, "1 day ago"),
            (29 * d, "29 days ago"),
            (30 * d, "1 month ago"),
            (90 * d, "3 months ago"),
            (364 * d, "12 months ago"),
            (365 * d, "1 year ago"),
            (800 * d, "2 years ago"),
        ];
        for (s, text) in cases {
            assert_eq!(rel(s).as_deref(), Some(text), "{s}");
        }
        assert_eq!(relative_date(now + Duration::from_secs(1), now), None);
    }
}
