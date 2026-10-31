//! A small client for the Gitea API. It makes releases and uploads files.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

/// The place of a repository on a Gitea server.
#[derive(Debug, PartialEq, Eq)]
pub struct Remote {
    /// The base URL of the server, for example `https://git.example.org`.
    pub base: String,
    pub owner: String,
    pub repo: String,
}

/// Parse the URL of a Git remote. The API base uses HTTPS. An SSH port
/// does not go into the API base.
pub fn parse_remote(url: &str) -> Result<Remote, String> {
    let url = url.trim();
    let bad = || format!("Cannot read the remote URL \"{url}\". Use an ssh or https URL.");
    let (scheme, host, path) = if let Some(rest) = url.strip_prefix("ssh://") {
        let (auth, path) = rest.split_once('/').ok_or_else(bad)?;
        let host = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
        let host = host.split(':').next().unwrap_or(host);
        ("https", host.to_string(), path)
    } else if let Some((scheme, rest)) = url
        .strip_prefix("https://")
        .map(|r| ("https", r))
        .or_else(|| url.strip_prefix("http://").map(|r| ("http", r)))
    {
        let (auth, path) = rest.split_once('/').ok_or_else(bad)?;
        let host = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
        (scheme, host.to_string(), path)
    } else if let Some((auth, path)) = url.split_once(':') {
        if auth.contains('/') {
            return Err(bad());
        }
        let host = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
        ("https", host.to_string(), path)
    } else {
        return Err(bad());
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/').ok_or_else(bad)?;
    if host.is_empty() || owner.is_empty() || repo.is_empty() || repo.contains('/') {
        return Err(bad());
    }
    Ok(Remote {
        base: format!("{scheme}://{host}"),
        owner: owner.to_string(),
        repo: repo.to_string(),
    })
}

/// Build the body of a multipart form with one file in the field
/// `attachment`.
pub fn multipart_body(boundary: &str, file_name: &str, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(data.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"attachment\"; \
             filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// Find the token in the text of the environment variable or in the
/// token file. Refuse a token file that other users can access.
pub fn read_token() -> Result<String, String> {
    if let Ok(t) = std::env::var("GITEA_TOKEN") {
        let t = t.trim();
        if !t.is_empty() {
            return Ok(t.to_string());
        }
    }
    let home = std::env::var("HOME").map_err(|_| {
        "No token found. Set GITEA_TOKEN or write the token to ~/.config/tuifile/release-token."
            .to_string()
    })?;
    let path = Path::new(&home).join(".config/tuifile/release-token");
    read_token_file(&path)
}

fn read_token_file(path: &Path) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).map_err(|_| {
        format!(
            "No token found. Set GITEA_TOKEN or write the token to {}.",
            path.display()
        )
    })?;
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "The token file {} is open to group or other users. Run: chmod 600 {}",
            path.display(),
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Cannot read the token file {}: {e}.", path.display()))?;
    let token = text.trim();
    if token.is_empty() {
        return Err(format!("The token file {} is empty.", path.display()));
    }
    Ok(token.to_string())
}

/// A release on the server.
pub struct Release {
    pub id: u64,
    pub html_url: String,
    pub assets: Vec<String>,
}

fn parse_release(text: &str) -> Result<Release, String> {
    let v: Value = serde_json::from_str(text)
        .map_err(|e| format!("The server sent a release that is not valid: {e}."))?;
    let id = v["id"]
        .as_u64()
        .ok_or("The release from the server has no id.")?;
    let html_url = v["html_url"].as_str().unwrap_or_default().to_string();
    let assets = v["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Ok(Release {
        id,
        html_url,
        assets,
    })
}

pub struct Client {
    agent: ureq::Agent,
    base: String,
    owner: String,
    repo: String,
    token: String,
}

impl Client {
    pub fn new(remote: &Remote, base_override: Option<String>, token: String) -> Client {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(900)))
            .build()
            .into();
        let base = base_override
            .map(|b| b.trim_end_matches('/').to_string())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| remote.base.clone());
        Client {
            agent,
            base,
            owner: remote.owner.clone(),
            repo: remote.repo.clone(),
            token,
        }
    }

    fn url(&self, tail: &str) -> String {
        format!(
            "{}/api/v1/repos/{}/{}/{tail}",
            self.base, self.owner, self.repo
        )
    }

    fn finish(
        what: &str,
        result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<(u16, String), String> {
        let mut resp = result.map_err(|e| format!("Cannot reach the server to {what}: {e}."))?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        Ok((status, text))
    }

    fn fail(what: &str, status: u16, text: &str) -> String {
        let short: String = text.chars().take(200).collect();
        format!("The server refused to {what}. Status {status}. {short}")
    }

    /// Get the release of a tag. Return `None` when it does not exist.
    pub fn get_release(&self, tag: &str) -> Result<Option<Release>, String> {
        let what = "read the release";
        let r = self
            .agent
            .get(&self.url(&format!("releases/tags/{tag}")))
            .header("Authorization", format!("token {}", self.token))
            .call();
        let (status, text) = Self::finish(what, r)?;
        match status {
            200 => parse_release(&text).map(Some),
            404 => Ok(None),
            _ => Err(Self::fail(what, status, &text)),
        }
    }

    pub fn create_release(&self, tag: &str, name: &str, notes: &str) -> Result<Release, String> {
        let what = "create the release";
        let body = serde_json::json!({
            "tag_name": tag,
            "name": name,
            "body": notes,
            "draft": false,
            "prerelease": false,
        })
        .to_string();
        let r = self
            .agent
            .post(&self.url("releases"))
            .header("Authorization", format!("token {}", self.token))
            .content_type("application/json")
            .send(body.as_bytes());
        let (status, text) = Self::finish(what, r)?;
        if status == 200 || status == 201 {
            parse_release(&text)
        } else {
            Err(Self::fail(what, status, &text))
        }
    }

    pub fn upload_asset(&self, release_id: u64, path: &Path) -> Result<(), String> {
        let what = "upload the file";
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("The file name is not valid.")?;
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            return Err(format!(
                "The file name {name} has characters that are not allowed."
            ));
        }
        let data =
            std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}.", path.display()))?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let boundary = format!("tuifile-{nanos:x}");
        let body = multipart_body(&boundary, name, &data);
        let r = self
            .agent
            .post(&self.url(&format!("releases/{release_id}/assets?name={name}")))
            .header("Authorization", format!("token {}", self.token))
            .content_type(format!("multipart/form-data; boundary={boundary}"))
            .send(&body[..]);
        let (status, text) = Self::finish(what, r)?;
        if status == 200 || status == 201 {
            Ok(())
        } else {
            Err(Self::fail(what, status, &text))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn remote(base: &str, owner: &str, repo: &str) -> Remote {
        Remote {
            base: base.into(),
            owner: owner.into(),
            repo: repo.into(),
        }
    }

    #[test]
    fn parses_ssh_url_with_port() {
        let r = parse_remote("ssh://git@git.hemmalab.se:2222/scuttle/tuifile.git\n").unwrap();
        assert_eq!(r, remote("https://git.hemmalab.se", "scuttle", "tuifile"));
    }

    #[test]
    fn parses_scp_url() {
        let r = parse_remote("git@git.example.org:me/proj.git").unwrap();
        assert_eq!(r, remote("https://git.example.org", "me", "proj"));
    }

    #[test]
    fn parses_https_urls() {
        let r = parse_remote("https://host.org/me/proj").unwrap();
        assert_eq!(r, remote("https://host.org", "me", "proj"));
        let r = parse_remote("https://user@host.org:3000/me/proj.git").unwrap();
        assert_eq!(r, remote("https://host.org:3000", "me", "proj"));
    }

    #[test]
    fn refuses_bad_urls() {
        assert!(parse_remote("/local/path").is_err());
        assert!(parse_remote("https://host.org/only").is_err());
        assert!(parse_remote("https://host.org/a/b/c").is_err());
        assert!(parse_remote("").is_err());
    }

    #[test]
    fn multipart_has_field_and_data() {
        let body = multipart_body("B", "a.tar.gz", b"DATA");
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with("--B\r\n"));
        assert!(text.contains("name=\"attachment\"; filename=\"a.tar.gz\""));
        assert!(text.contains("\r\n\r\nDATA\r\n--B--\r\n"));
    }

    #[test]
    fn token_file_mode_is_checked() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t");
        std::fs::write(&p, " secret \n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_token_file(&p).is_err());
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_token_file(&p).unwrap(), "secret");
    }

    #[test]
    fn parses_release_json() {
        let r = parse_release(r#"{"id":7,"html_url":"u","assets":[{"name":"a"},{"name":"b"}]}"#)
            .unwrap();
        assert_eq!(r.id, 7);
        assert_eq!(r.assets, ["a", "b"]);
    }
}
