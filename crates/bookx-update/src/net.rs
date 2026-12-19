//! The network, behind a trait so everything else is tested without one.
//!
//! [`HttpTransport`] talks only to the hosts GitHub serves releases from, only over HTTPS, and
//! follows redirects itself so every hop is checked against that list (a release file is served from
//! `objects.githubusercontent.com` after a redirect from `github.com`). The size of every answer is
//! capped. A test build can point it at a local server with [`HttpTransport::for_tests`].

use crate::UpdateError;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];
const MAX_HOPS: usize = 5;
const USER_AGENT: &str = concat!("Bookx/", env!("CARGO_PKG_VERSION"), " (updates)");

pub trait Transport {
    /// Where `url` redirects to (the `Location` header of a redirect), without following it.
    fn location(&self, url: &str) -> Result<String, UpdateError>;
    /// A small document (`SHA256SUMS`, a signature bundle).
    fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, UpdateError>;
    /// A big file, streamed. `progress(done, total)` returns `false` to stop.
    fn download(
        &self,
        url: &str,
        out: &mut dyn Write,
        max: u64,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> Result<(), UpdateError>;
}

/// Is this address one the updater may fetch from?
pub fn allowed(url: &str, extra_loopback: bool) -> bool {
    let Ok(u) = url::Url::parse(url) else {
        return false;
    };
    if !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    match u.scheme() {
        "https" => u.port().is_none_or(|p| p == 443) && HOSTS.contains(&host.as_str()),
        "http" => extra_loopback && (host == "127.0.0.1" || host == "localhost"),
        _ => false,
    }
}

pub struct HttpTransport {
    agent: ureq::Agent,
    loopback: bool,
}

impl HttpTransport {
    pub fn new() -> HttpTransport {
        Self::build(false)
    }

    /// Lets a test (or the dev hook `BOOKX_UPDATE_FEED`) use plain HTTP on the loopback address.
    pub fn for_tests() -> HttpTransport {
        Self::build(true)
    }

    fn build(loopback: bool) -> HttpTransport {
        let config = ureq::Agent::config_builder()
            .timeout_global(None)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent(USER_AGENT)
            .build();
        HttpTransport {
            agent: config.into(),
            loopback,
        }
    }

    /// Follows redirects by hand, each hop checked.
    fn open(&self, url: &str) -> Result<ureq::http::Response<ureq::Body>, UpdateError> {
        let mut url = url.to_string();
        for _ in 0..=MAX_HOPS {
            if !allowed(&url, self.loopback) {
                return Err(UpdateError::Network(format!("refused to fetch {url}")));
            }
            let resp = self
                .agent
                .get(&url)
                .header("Accept", "application/octet-stream, */*")
                .call()
                .map_err(|e| UpdateError::Network(e.to_string()))?;
            let status = resp.status().as_u16();
            if (301..=308).contains(&status) && status != 304 {
                url = redirect_target(&url, &resp)?;
                continue;
            }
            return Ok(resp);
        }
        Err(UpdateError::Network("too many redirects".into()))
    }
}

fn redirect_target(
    from: &str,
    resp: &ureq::http::Response<ureq::Body>,
) -> Result<String, UpdateError> {
    let next = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| UpdateError::Network("a redirect without a target".into()))?;
    let base = url::Url::parse(from).map_err(|e| UpdateError::Network(e.to_string()))?;
    base.join(next)
        .map(|u| u.to_string())
        .map_err(|e| UpdateError::Network(e.to_string()))
}

impl Default for HttpTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport for HttpTransport {
    fn location(&self, url: &str) -> Result<String, UpdateError> {
        if !allowed(url, self.loopback) {
            return Err(UpdateError::Network(format!("refused to fetch {url}")));
        }
        let resp = self
            .agent
            .get(url)
            .call()
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        if !(301..=308).contains(&status) || status == 304 {
            return Err(UpdateError::Network(format!(
                "the server answered {status}, not a redirect"
            )));
        }
        redirect_target(url, &resp)
    }

    fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, UpdateError> {
        let mut resp = self.open(url)?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(UpdateError::Network(format!(
                "the server answered {status}"
            )));
        }
        let mut body = Vec::new();
        resp.body_mut()
            .as_reader()
            .take(max as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        if body.len() > max {
            return Err(UpdateError::Network("the answer is too large".into()));
        }
        Ok(body)
    }

    fn download(
        &self,
        url: &str,
        out: &mut dyn Write,
        max: u64,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> Result<(), UpdateError> {
        let mut resp = self.open(url)?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(UpdateError::Network(format!(
                "the server answered {status}"
            )));
        }
        let total = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        if total.is_some_and(|t| t > max) {
            return Err(UpdateError::Network(
                "the file is larger than expected".into(),
            ));
        }
        let mut reader = resp.body_mut().as_reader();
        let mut buf = vec![0u8; 64 * 1024];
        let mut done = 0u64;
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| UpdateError::Network(e.to_string()))?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > max {
                return Err(UpdateError::Network(
                    "the file is larger than expected".into(),
                ));
            }
            out.write_all(&buf[..n])
                .map_err(|e| UpdateError::Io(e.to_string()))?;
            if !progress(done, total) {
                return Err(UpdateError::Cancelled);
            }
        }
        if total.is_some_and(|t| t != done) {
            return Err(UpdateError::Network("the download ended early".into()));
        }
        Ok(())
    }
}

/// A shared stop flag for a download or an unpack.
pub fn cancelled(flag: &AtomicBool) -> bool {
    flag.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_github_over_https_is_allowed() {
        for u in [
            "https://github.com/adhadse/Bookx/releases/latest",
            "https://github.com/adhadse/Bookx/releases/download/v1.0.0/x",
            "https://objects.githubusercontent.com/github-production-release-asset/1",
            "https://release-assets.githubusercontent.com/x",
        ] {
            assert!(allowed(u, false), "{u}");
        }
        for u in [
            "http://github.com/x",
            // the REST API is not used (it is rate limited per address): not an address the updater may fetch
            "https://api.github.com/repos/adhadse/Bookx/releases/latest",
            "https://evil.example/x",
            "https://github.com.evil.example/x",
            "https://evilgithub.com/x",
            "https://user:pw@github.com/x",
            "https://github.com:8443/x",
            "ftp://github.com/x",
            "file:///etc/passwd",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "https://169.254.169.254/latest/meta-data",
            "",
            "not a url",
        ] {
            assert!(!allowed(u, false), "{u}");
        }
    }

    #[test]
    fn plain_http_is_only_for_loopback_in_test_mode() {
        assert!(allowed("http://127.0.0.1:8123/feed", true));
        assert!(allowed("http://localhost:8123/feed", true));
        assert!(!allowed("http://127.0.0.1:8123/feed", false));
        assert!(!allowed("http://192.168.1.5/feed", true));
        assert!(!allowed("http://evil.example/feed", true));
    }
}
