//! Names of owners and groups.
//!
//! The module reads `/etc/passwd` and `/etc/group` one time and keeps
//! the names in a cache. A lookup does not use the system name service,
//! thus it never waits for a network server. A user that only a network
//! service knows shows as a number. [`refresh`] reads the files again.

use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};

#[derive(Default)]
struct Tables {
    users: HashMap<u32, String>,
    groups: HashMap<u32, String>,
}

static TABLES: RwLock<Option<Tables>> = RwLock::new(None);

/// Read the names from the text of `/etc/passwd` or `/etc/group`.
///
/// Each line has the form `name:x:id:...`. A bad line is not used. The
/// first line for an id wins.
pub fn parse_ids(text: &str) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let mut f = line.split(':');
        let (Some(name), Some(_), Some(id)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        if let Ok(id) = id.parse::<u32>()
            && !name.is_empty()
        {
            map.entry(id).or_insert_with(|| name.to_string());
        }
    }
    map
}

fn load() -> Tables {
    let read = |p| std::fs::read_to_string(p).map(|t| parse_ids(&t));
    Tables {
        users: read("/etc/passwd").unwrap_or_default(),
        groups: read("/etc/group").unwrap_or_default(),
    }
}

/// Read the files again. A job in a background task can call it. The
/// function blocks for the time of two small file reads.
pub fn refresh() {
    let t = load();
    *TABLES.write().unwrap_or_else(PoisonError::into_inner) = Some(t);
}

fn lookup(group: bool, id: u32) -> Option<String> {
    {
        let guard = TABLES.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(t) = guard.as_ref() {
            let map = if group { &t.groups } else { &t.users };
            return map.get(&id).cloned();
        }
    }
    refresh();
    lookup(group, id)
}

/// The name of the user with the number `uid`.
pub fn user_name(uid: u32) -> Option<String> {
    lookup(false, uid)
}

/// The name of the group with the number `gid`.
pub fn group_name(gid: u32) -> Option<String> {
    lookup(true, gid)
}

/// The text of the column `user`: the name, else the number, else `-`.
pub fn user_label(uid: Option<u32>) -> String {
    uid.map_or_else(
        || "-".into(),
        |u| user_name(u).unwrap_or_else(|| u.to_string()),
    )
}

/// The text of the column `group`: the name, else the number, else `-`.
pub fn group_label(gid: Option<u32>) -> String {
    gid.map_or_else(
        || "-".into(),
        |g| group_name(g).unwrap_or_else(|| g.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lines() {
        let m =
            parse_ids("root:x:0:0:r:/root:/bin/sh\nbad\n:x:5:\nx:x:y\nbob:x:1000:\nbob2:x:1000:");
        assert_eq!(m.get(&0).map(String::as_str), Some("root"));
        assert_eq!(m.get(&1000).map(String::as_str), Some("bob"));
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn uid_zero_is_root() {
        if std::path::Path::new("/etc/passwd").exists() {
            assert_eq!(user_name(0).as_deref(), Some("root"));
            assert_eq!(user_label(Some(0)), "root");
        }
        assert_eq!(user_label(None), "-");
        assert_eq!(group_label(Some(4_000_000_000)), "4000000000");
    }
}
