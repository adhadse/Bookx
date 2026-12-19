//! Version numbers: `0.13.1`, `v0.14.0`, `0.14.0-beta.2`.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// Pre-release identifiers (`beta`, `2`); empty for a final release.
    pub pre: Vec<Ident>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ident {
    Num(u64),
    Text(String),
}

impl Version {
    /// Parses an optional `v`, three numbers and an optional `-pre.release`. Build metadata
    /// (`+abc`) is ignored. Anything else is `None`.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim();
        let s = s.strip_prefix('v').unwrap_or(s);
        let s = s.split('+').next()?;
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (s, None),
        };
        let mut it = core.split('.');
        let num = |p: Option<&str>| -> Option<u64> {
            let p = p?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.len() > 9 {
                return None;
            }
            p.parse().ok()
        };
        let (major, minor, patch) = (num(it.next())?, num(it.next())?, num(it.next())?);
        if it.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some(p) => {
                let mut out = Vec::new();
                for id in p.split('.') {
                    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        return None;
                    }
                    out.push(match id.parse::<u64>() {
                        Ok(n) if id.len() < 10 => Ident::Num(n),
                        _ => Ident::Text(id.to_string()),
                    });
                }
                out
            }
        };
        Some(Version {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn is_final(&self) -> bool {
        self.pre.is_empty()
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for (i, id) in self.pre.iter().enumerate() {
            f.write_str(if i == 0 { "-" } else { "." })?;
            match id {
                Ident::Num(n) => write!(f, "{n}")?,
                Ident::Text(t) => f.write_str(t)?,
            }
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(o.major, o.minor, o.patch))
            .then_with(|| match (self.pre.is_empty(), o.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => cmp_pre(&self.pre, &o.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

fn cmp_pre(a: &[Ident], b: &[Ident]) -> Ordering {
    for (x, y) in a.iter().zip(b) {
        let o = match (x, y) {
            (Ident::Num(p), Ident::Num(q)) => p.cmp(q),
            (Ident::Num(_), Ident::Text(_)) => Ordering::Less,
            (Ident::Text(_), Ident::Num(_)) => Ordering::Greater,
            (Ident::Text(p), Ident::Text(q)) => p.cmp(q),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

/// Is `latest` newer than `current`? An unparsable string on either side says no, so a bad feed
/// never nags.
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (Version::parse(current), Version::parse(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_prefixed_and_pre_release() {
        assert_eq!(Version::parse("0.13.1").unwrap().to_string(), "0.13.1");
        assert_eq!(Version::parse("v0.14.0").unwrap().to_string(), "0.14.0");
        assert_eq!(
            Version::parse("0.14.0-beta.2").unwrap().to_string(),
            "0.14.0-beta.2"
        );
        assert_eq!(Version::parse("1.2.3+build5").unwrap().to_string(), "1.2.3");
    }

    #[test]
    fn rejects_garbage() {
        for s in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "a.b.c",
            "v",
            "1.2.x",
            "1.2.3-",
            "-1.2.3",
            "1..3",
            "1.2.3-a..b",
            "99999999999.0.0",
            "1.2.3-a b",
        ] {
            assert!(Version::parse(s).is_none(), "{s:?} should not parse");
        }
    }

    #[test]
    fn orders_numerically_not_as_text() {
        assert!(is_newer("0.9.0", "0.10.0"));
        assert!(is_newer("0.13.1", "0.13.2"));
        assert!(is_newer("0.13.9", "0.14.0"));
        assert!(!is_newer("0.14.0", "0.13.9"));
        assert!(!is_newer("0.13.1", "0.13.1"));
    }

    #[test]
    fn a_pre_release_is_older_than_its_release() {
        assert!(is_newer("0.14.0-beta.1", "0.14.0"));
        assert!(is_newer("0.14.0-beta.1", "0.14.0-beta.2"));
        assert!(is_newer("0.14.0-beta.2", "0.14.0-beta.10"));
        assert!(is_newer("0.14.0-alpha", "0.14.0-beta"));
        assert!(!is_newer("0.14.0", "0.14.0-beta.9"));
    }

    #[test]
    fn a_bad_string_never_means_an_update() {
        assert!(!is_newer("0.13.1", "latest"));
        assert!(!is_newer("dev", "0.14.0"));
        assert!(!is_newer("", ""));
    }
}
