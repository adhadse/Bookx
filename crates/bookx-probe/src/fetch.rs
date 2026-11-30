//! Downloading: the only network code of the crate, behind a trait so tests use canned bytes.

use std::io::{Read, Write};
use std::time::Duration;

use anyhow::{Result, bail};

use crate::cancel::Cancel;

/// Streams `url` into `sink`.
pub trait Fetcher: Send + Sync {
    /// Writes at most `max_bytes` (more is an error). `progress(done, total)` is called now and then.
    fn download(
        &self,
        url: &str,
        max_bytes: u64,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &Cancel,
    ) -> Result<()>;
}

/// Hosts a release download may come from (GitHub serves release assets through its CDN after a redirect).
pub const ALLOWED_HOSTS: [&str; 4] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

pub fn host_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    ALLOWED_HOSTS.contains(&host.as_str())
}

/// HTTPS through `ureq`; follows redirects only to the allowed hosts and refuses plain HTTP.
pub struct HttpFetcher {
    agent: ureq::Agent,
    /// Plain-HTTP hosts allowed in addition (tests talk to a server on loopback); empty in production.
    extra_hosts: Vec<String>,
}

impl HttpFetcher {
    fn build(https_only: bool, extra_hosts: Vec<String>) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_body(Some(Duration::from_secs(120)))
            .https_only(https_only)
            .max_redirects(5)
            .user_agent("Bookx Deep Check")
            .build();
        HttpFetcher {
            agent: ureq::Agent::new_with_config(config),
            extra_hosts,
        }
    }

    /// For tests only: also accepts `http://<host>` for the given hosts (`127.0.0.1:PORT`).
    #[doc(hidden)]
    pub fn for_tests(hosts: &[&str]) -> Self {
        Self::build(false, hosts.iter().map(|h| h.to_string()).collect())
    }

    fn allowed(&self, url: &str) -> bool {
        host_allowed(url)
            || self.extra_hosts.iter().any(|h| {
                url.strip_prefix("http://")
                    .is_some_and(|r| r.split('/').next() == Some(h.as_str()))
            })
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self::build(true, Vec::new())
    }
}

impl Fetcher for HttpFetcher {
    fn download(
        &self,
        url: &str,
        max_bytes: u64,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &Cancel,
    ) -> Result<()> {
        use ureq::ResponseExt;
        if !self.allowed(url) {
            bail!("refusing to download from {url}");
        }
        let resp = self
            .agent
            .get(url)
            .call()
            .map_err(|e| anyhow::anyhow!("cannot reach {url}: {e} (are you offline?)"))?;
        let final_url = resp.get_uri().to_string();
        if !self.allowed(&final_url) {
            bail!("the download was redirected to an unexpected host: {final_url}");
        }
        let total = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        if total.is_some_and(|t| t > max_bytes) {
            bail!(
                "the download is larger than expected ({} bytes)",
                total.unwrap_or(0)
            );
        }
        let mut body = resp.into_body();
        let mut r = body.as_reader();
        let mut buf = vec![0u8; 64 << 10];
        let mut done = 0u64;
        loop {
            if cancel.is_cancelled() {
                bail!("cancelled");
            }
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > max_bytes {
                bail!("the download is larger than expected");
            }
            sink.write_all(&buf[..n])?;
            progress(done, total);
        }
        Ok(())
    }
}

/// Canned bytes for tests.
#[derive(Debug, Default)]
pub struct CannedFetcher {
    pub bytes: Vec<u8>,
    /// Fail after this many bytes (a dropped connection).
    pub cut_at: Option<usize>,
    pub offline: bool,
}

impl Fetcher for CannedFetcher {
    fn download(
        &self,
        url: &str,
        max_bytes: u64,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &Cancel,
    ) -> Result<()> {
        if self.offline {
            bail!("cannot reach {url} (are you offline?)");
        }
        let end = self
            .cut_at
            .unwrap_or(self.bytes.len())
            .min(self.bytes.len());
        let mut done = 0u64;
        for chunk in self.bytes[..end].chunks(4096) {
            if cancel.is_cancelled() {
                bail!("cancelled");
            }
            done += chunk.len() as u64;
            if done > max_bytes {
                bail!("the download is larger than expected");
            }
            sink.write_all(chunk)?;
            progress(done, Some(self.bytes.len() as u64));
        }
        if self.cut_at.is_some() {
            bail!("the connection dropped");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_github_hosts_are_allowed() {
        assert!(host_allowed(
            "https://github.com/koreader/koreader/releases/download/v1/x.tar.xz"
        ));
        assert!(host_allowed(
            "https://objects.githubusercontent.com/abc?x=1"
        ));
        assert!(!host_allowed("http://github.com/x"));
        assert!(!host_allowed("https://github.com.evil.example/x"));
        assert!(!host_allowed("https://evil.example/github.com/x"));
        assert!(!host_allowed("https://github.com@evil.example/x"));
        assert!(!host_allowed("ftp://github.com/x"));
        assert!(!host_allowed(""));
    }

    /// A one-shot HTTP server on loopback: `handler` gets the request line and writes the whole response.
    fn serve(handler: impl Fn(&str) -> Vec<u8> + Send + 'static) -> String {
        use std::io::BufRead;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for stream in l.incoming().flatten() {
                let mut r = std::io::BufReader::new(&stream);
                let mut line = String::new();
                let _ = r.read_line(&mut line);
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) <= 2 {
                        break;
                    }
                }
                let _ = (&stream).write_all(&handler(&line));
            }
        });
        addr
    }

    fn ok_response(body: &[u8]) -> Vec<u8> {
        let mut v = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn http_fetcher_streams_and_enforces_its_rules() {
        let addr = serve(|line| {
            if line.contains("/redirect") {
                b"HTTP/1.1 302 Found\r\nLocation: http://evil.example/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
            } else {
                ok_response(&vec![9u8; 100_000])
            }
        });
        let f = HttpFetcher::for_tests(&[&addr]);
        let mut out = Vec::new();
        let mut seen = 0;
        f.download(
            &format!("http://{addr}/a"),
            1 << 20,
            &mut out,
            &mut |d, t| {
                seen = d;
                assert_eq!(t, Some(100_000));
            },
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!((out.len(), seen), (100_000, 100_000));
        // larger than allowed: refused up front from Content-Length
        assert!(
            f.download(
                &format!("http://{addr}/a"),
                1000,
                &mut Vec::new(),
                &mut |_, _| {},
                &Cancel::new()
            )
            .is_err()
        );
        // a redirect to a host that is not allowed
        let e = f
            .download(
                &format!("http://{addr}/redirect"),
                1 << 20,
                &mut Vec::new(),
                &mut |_, _| {},
                &Cancel::new(),
            )
            .unwrap_err();
        assert!(!e.to_string().is_empty());
        // cancelled
        let c = Cancel::new();
        c.cancel();
        assert!(
            f.download(
                &format!("http://{addr}/a"),
                1 << 20,
                &mut Vec::new(),
                &mut |_, _| {},
                &c
            )
            .is_err()
        );
        // the production fetcher refuses everything but the allowed https hosts
        let prod = HttpFetcher::default();
        let e = prod
            .download(
                &format!("http://{addr}/a"),
                1,
                &mut Vec::new(),
                &mut |_, _| {},
                &Cancel::new(),
            )
            .unwrap_err();
        assert!(e.to_string().contains("refusing"), "{e}");
        // nothing listening: the message mentions being offline
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dead_addr = dead.local_addr().unwrap().to_string();
        drop(dead);
        let f = HttpFetcher::for_tests(&[&dead_addr]);
        let e = f
            .download(
                &format!("http://{dead_addr}/a"),
                1,
                &mut Vec::new(),
                &mut |_, _| {},
                &Cancel::new(),
            )
            .unwrap_err();
        assert!(e.to_string().contains("offline"), "{e}");
    }

    #[test]
    fn canned_fetcher_behaves() {
        let f = CannedFetcher {
            bytes: vec![7; 10_000],
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut last = 0;
        f.download("u", 1 << 20, &mut out, &mut |d, _| last = d, &Cancel::new())
            .unwrap();
        assert_eq!((out.len(), last), (10_000, 10_000));
        let mut out = Vec::new();
        assert!(
            f.download("u", 100, &mut out, &mut |_, _| {}, &Cancel::new())
                .is_err()
        );
        let cut = CannedFetcher {
            bytes: vec![1; 10_000],
            cut_at: Some(5000),
            ..Default::default()
        };
        assert!(
            cut.download(
                "u",
                1 << 20,
                &mut Vec::new(),
                &mut |_, _| {},
                &Cancel::new()
            )
            .is_err()
        );
        let off = CannedFetcher {
            offline: true,
            ..Default::default()
        };
        let e = off
            .download("u", 1, &mut Vec::new(), &mut |_, _| {}, &Cancel::new())
            .unwrap_err();
        assert!(e.to_string().contains("offline"));
    }
}
