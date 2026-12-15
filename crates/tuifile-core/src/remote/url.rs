//! The URL of a remote connection, for example `sftp://user@host/path`.

use std::fmt;

/// The protocol of a remote connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Sftp,
    Ftp,
    Ftps,
}

impl Scheme {
    /// The default port of the protocol.
    pub fn default_port(self) -> u16 {
        match self {
            Scheme::Sftp => 22,
            Scheme::Ftp | Scheme::Ftps => 21,
        }
    }

    /// The name of the protocol in a URL.
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Sftp => "sftp",
            Scheme::Ftp => "ftp",
            Scheme::Ftps => "ftps",
        }
    }
}

/// An error in the text of a URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UrlError {
    /// The scheme is not `sftp`, `ftp` or `ftps`.
    Scheme,
    /// The URL has no host name.
    EmptyHost,
    /// The port is not a number from 1 to 65535.
    Port,
    /// The URL has a password.
    Password,
    /// The URL has a bad percent code or an unclosed bracket.
    Syntax,
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UrlError::Scheme => "the scheme must be sftp, ftp or ftps",
            UrlError::EmptyHost => "the URL has no host name",
            UrlError::Port => "the port must be a number from 1 to 65535",
            UrlError::Password => {
                "the URL must not have a password. The config does not keep passwords"
            }
            UrlError::Syntax => "the URL has a syntax error",
        })
    }
}

impl std::error::Error for UrlError {}

/// The parts of a remote URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteUrl {
    pub scheme: Scheme,
    pub user: Option<String>,
    pub host: String,
    /// The port. It is the default port of the scheme when the URL has
    /// no port.
    pub port: u16,
    /// The absolute path. `None` means the URL has no path.
    pub path: Option<String>,
}

impl RemoteUrl {
    /// Read a URL. The form is `scheme://[user@]host[:port][/path]`.
    pub fn parse(text: &str) -> Result<RemoteUrl, UrlError> {
        let (scheme, rest) = text.split_once("://").ok_or(UrlError::Scheme)?;
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "sftp" => Scheme::Sftp,
            "ftp" => Scheme::Ftp,
            "ftps" => Scheme::Ftps,
            _ => return Err(UrlError::Scheme),
        };
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], Some(&rest[i..])),
            None => (rest, None),
        };
        let (user, hostport) = match authority.rfind('@') {
            Some(i) => (Some(&authority[..i]), &authority[i + 1..]),
            None => (None, authority),
        };
        if user.is_some_and(|u| u.contains(':')) {
            return Err(UrlError::Password);
        }
        let (host, port) = if let Some(r) = hostport.strip_prefix('[') {
            let (h, after) = r.split_once(']').ok_or(UrlError::Syntax)?;
            match after {
                "" => (h, None),
                _ => (h, Some(after.strip_prefix(':').ok_or(UrlError::Syntax)?)),
            }
        } else {
            match hostport.split_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (hostport, None),
            }
        };
        if host.is_empty() {
            return Err(UrlError::EmptyHost);
        }
        let port = match port {
            None => scheme.default_port(),
            Some(p) => match p.parse::<u16>() {
                Ok(n) if n > 0 && p.bytes().all(|b| b.is_ascii_digit()) => n,
                _ => return Err(UrlError::Port),
            },
        };
        let user = match user {
            None | Some("") => None,
            Some(u) => Some(decode(u)?),
        };
        let path = path.map(decode).transpose()?;
        Ok(RemoteUrl {
            scheme,
            user,
            host: host.to_ascii_lowercase(),
            port,
            path,
        })
    }

    /// Read the URL of a saved connection. Old versions saved the path
    /// without percent codes. When the path has a character that is not
    /// valid in a URL, or a bad percent code, the path is raw text. A raw path that looks like a valid percent code, for
    /// example `%41`, is decoded. Such an entry must be saved again.
    pub fn parse_saved(text: &str) -> Result<RemoteUrl, UrlError> {
        let encoded = RemoteUrl::parse(text);
        let raw_path = text
            .split_once("://")
            .and_then(|(_, rest)| rest.find('/').map(|i| text.len() - rest.len() + i));
        let Some(start) = raw_path else {
            return encoded;
        };
        let path = &text[start..];
        // A valid URL never has a space, a control character or a byte
        // that is not ASCII. Other characters, for example `@`, are valid.
        let legacy = path
            .bytes()
            .any(|b| !b.is_ascii_graphic() || b"\"<>\\^`{|}".contains(&b));
        match encoded {
            Ok(url) if !legacy => Ok(url),
            Ok(_) | Err(UrlError::Syntax) => {
                let mut url = RemoteUrl::parse(&text[..start])?;
                url.path = Some(path.to_string());
                Ok(url)
            }
            Err(e) => Err(e),
        }
    }

    fn base(&self, with_port: bool) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let user = self
            .user
            .as_deref()
            .map(|u| format!("{}@", encode(u, false)))
            .unwrap_or_default();
        let port = if with_port {
            format!(":{}", self.port)
        } else {
            String::new()
        };
        format!("{}://{user}{host}{port}", self.scheme.as_str())
    }

    /// The server in the form `host:port`. The host is in lower case.
    pub fn server(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// The key of the connection: `scheme://user@host:port`. It always
    /// has the port.
    pub fn key(&self) -> String {
        self.base(true)
    }

    /// The URL without the path. It has the port only when the port is
    /// not the default port.
    pub fn prefix(&self) -> String {
        self.base(self.port != self.scheme.default_port())
    }
}

impl fmt::Display for RemoteUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.prefix())?;
        if let Some(p) = &self.path {
            f.write_str(&encode(p, true))?;
        }
        Ok(())
    }
}

fn decode(s: &str) -> Result<String, UrlError> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3).ok_or(UrlError::Syntax)?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| UrlError::Syntax)?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| UrlError::Syntax)
}

/// Encode a path for the path part of a URL. The slashes stay. Each
/// other byte that is not a plain URL character becomes a percent code.
pub fn encode_path(path: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    encode_bytes(path.as_os_str().as_bytes(), true)
}

fn encode(s: &str, keep_slash: bool) -> String {
    encode_bytes(s.as_bytes(), keep_slash)
}

fn is_plain(b: u8, keep_slash: bool) -> bool {
    b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:".contains(&b) || (keep_slash && b == b'/')
}

fn encode_bytes(bytes: &[u8], keep_slash: bool) -> String {
    let mut out = String::new();
    for &b in bytes {
        if is_plain(b, keep_slash) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    type Case<'a> = (
        &'a str,
        Scheme,
        Option<&'a str>,
        &'a str,
        u16,
        Option<&'a str>,
    );

    fn p(s: &str) -> RemoteUrl {
        RemoteUrl::parse(s).unwrap()
    }

    #[test]
    fn parse_table() {
        let cases: &[Case] = &[
            ("sftp://h", Scheme::Sftp, None, "h", 22, None),
            ("sftp://h/", Scheme::Sftp, None, "h", 22, Some("/")),
            (
                "sftp://u@h:2222/a/b",
                Scheme::Sftp,
                Some("u"),
                "h",
                2222,
                Some("/a/b"),
            ),
            ("ftp://h:2121", Scheme::Ftp, None, "h", 2121, None),
            ("FTPS://u@h/x", Scheme::Ftps, Some("u"), "h", 21, Some("/x")),
            (
                "sftp://[::1]:22/p",
                Scheme::Sftp,
                None,
                "::1",
                22,
                Some("/p"),
            ),
            (
                "sftp://u@[fe80::1]",
                Scheme::Sftp,
                Some("u"),
                "fe80::1",
                22,
                None,
            ),
            (
                "sftp://a%40b@h/x%20y",
                Scheme::Sftp,
                Some("a@b"),
                "h",
                22,
                Some("/x y"),
            ),
            ("sftp://@h", Scheme::Sftp, None, "h", 22, None),
        ];
        for (s, sc, u, h, port, path) in cases {
            let r = p(s);
            assert_eq!(r.scheme, *sc, "{s}");
            assert_eq!(r.user.as_deref(), *u, "{s}");
            assert_eq!(r.host, *h, "{s}");
            assert_eq!(r.port, *port, "{s}");
            assert_eq!(r.path.as_deref(), *path, "{s}");
        }
    }

    #[test]
    fn reject_table() {
        let cases = [
            ("http://h", UrlError::Scheme),
            ("h/x", UrlError::Scheme),
            ("sftp://", UrlError::EmptyHost),
            ("sftp://u@/x", UrlError::EmptyHost),
            ("sftp://h:0", UrlError::Port),
            ("sftp://h:99999", UrlError::Port),
            ("sftp://h:ab", UrlError::Port),
            ("sftp://h:+22", UrlError::Port),
            ("sftp://h:", UrlError::Port),
            ("sftp://u:pw@h", UrlError::Password),
            ("sftp://[::1", UrlError::Syntax),
            ("sftp://[::1]x", UrlError::Syntax),
            ("sftp://h/%zz", UrlError::Syntax),
            ("sftp://h/%2", UrlError::Syntax),
        ];
        for (s, e) in cases {
            assert_eq!(RemoteUrl::parse(s), Err(e), "{s}");
        }
        let m = UrlError::Password.to_string();
        assert!(m.contains("password") && m.contains("config"));
    }

    #[test]
    fn key_prefix_display() {
        let r = p("sftp://u@h/a b");
        assert_eq!(r.key(), "sftp://u@h:22");
        assert_eq!(r.prefix(), "sftp://u@h");
        assert_eq!(r.to_string(), "sftp://u@h/a%20b");
        let r = p("ftp://h:2121");
        assert_eq!(r.key(), "ftp://h:2121");
        assert_eq!(r.prefix(), "ftp://h:2121");
        assert_eq!(r.to_string(), "ftp://h:2121");
        assert_eq!(p("sftp://[::1]").prefix(), "sftp://[::1]");
        assert_eq!(p("sftp://[::1]:23/x").key(), "sftp://[::1]:23");
    }

    #[test]
    fn host_is_lower_case() {
        let r = p("ftp://U@Example.ORG:2121/A");
        assert_eq!(r.host, "example.org");
        assert_eq!(r.server(), "example.org:2121");
        assert_eq!(r.path.as_deref(), Some("/A"));
    }

    #[test]
    fn display_round_trip() {
        for s in [
            "sftp://a%40b@h:2222/x%20y",
            "ftps://h/",
            "sftp://[::1]/a",
            "ftp://h",
        ] {
            assert_eq!(p(s).to_string(), s);
            assert_eq!(p(&p(s).to_string()), p(s));
        }
    }

    #[test]
    fn parse_saved_accepts_old_raw_paths() {
        let cases = [
            ("sftp://u@h/srv/report%20final", "/srv/report final"),
            ("sftp://u@h/srv/report final", "/srv/report final"),
            ("sftp://u@h/srv/100%", "/srv/100%"),
            ("sftp://u@h/srv/100%25", "/srv/100%"),
            ("sftp://u@h/a b/50%off", "/a b/50%off"),
            ("sftp://u@h/x%20y z", "/x%20y z"),
            // A valid URL keeps its meaning (#66).
            (
                "sftp://u@h/team@work/report%20final",
                "/team@work/report final",
            ),
            ("sftp://u@h/a?b#c[d]/e%20f", "/a?b#c[d]/e f"),
        ];
        for (text, path) in cases {
            let url = RemoteUrl::parse_saved(text).unwrap();
            assert_eq!(url.path.as_deref(), Some(path), "{text}");
            assert_eq!(url.host, "h");
        }
        assert_eq!(RemoteUrl::parse_saved("sftp://u@h").unwrap().path, None);
        assert_eq!(
            RemoteUrl::parse_saved("http://h/a b"),
            Err(UrlError::Scheme)
        );
        assert_eq!(
            RemoteUrl::parse_saved("sftp://u@h:0/100%"),
            Err(UrlError::Port)
        );
    }
}
