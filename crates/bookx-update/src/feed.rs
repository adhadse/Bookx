//! The release feed: GitHub's "latest release" JSON, reduced to what an update needs.
//!
//! Nothing here is trusted yet. The JSON comes from the network, so every URL is checked against
//! the one place releases come from, and the files are verified later (`verify`) against a
//! signature that does not depend on this JSON.

use crate::version::Version;
use serde::Deserialize;

/// Where a release's files live. A download URL outside of this prefix is refused.
pub const REPO: &str = "adhadse/Bookx";
pub const LATEST_URL: &str = "https://api.github.com/repos/adhadse/Bookx/releases/latest";
pub const SUMS_NAME: &str = "SHA256SUMS";
pub const SUMS_BUNDLE_NAME: &str = "SHA256SUMS.sigstore.json";

/// Where a release's files are expected to come from. Production is GitHub; a test (the dev hook
/// `BOOKX_UPDATE_FEED`) names a local server, whose files live under `<base>/download/<tag>/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Github,
    Test(String),
}

impl Origin {
    fn download_prefix(&self, tag: &str) -> String {
        match self {
            Origin::Github => format!("https://github.com/{REPO}/releases/download/{tag}/"),
            Origin::Test(base) => format!("{}/download/{tag}/", base.trim_end_matches('/')),
        }
    }
}

/// How much of the release notes is kept.
const MAX_NOTES: usize = 8 * 1024;
const MAX_ASSETS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// `v0.14.0`
    pub tag: String,
    pub version: Version,
    pub notes: String,
    pub page_url: String,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

impl Release {
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }
}

/// A file name that cannot climb out of a folder or hide a path.
pub fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
}

/// Parses the "latest release" document. Drafts, pre-releases, odd tags, assets with unusual
/// names and download addresses that are not this project's release files are dropped or refused.
pub fn parse_latest(json: &[u8]) -> Result<Release, String> {
    parse_latest_from(json, &Origin::Github)
}

/// [`parse_latest`] for a release whose files are expected at `origin`.
pub fn parse_latest_from(json: &[u8], origin: &Origin) -> Result<Release, String> {
    if json.len() > 2 * 1024 * 1024 {
        return Err("the release feed is too large".into());
    }
    let raw: RawRelease =
        serde_json::from_slice(json).map_err(|e| format!("the release feed is not valid: {e}"))?;
    if raw.draft || raw.prerelease {
        return Err("the newest release is a draft or a pre-release".into());
    }
    let tag = raw.tag_name.trim().to_string();
    let version = Version::parse(&tag).ok_or_else(|| format!("unknown release tag {tag:?}"))?;
    if !tag.starts_with('v') || !version.is_final() || tag != format!("v{version}") {
        return Err(format!("unexpected release tag {tag:?}"));
    }
    let prefix = origin.download_prefix(&tag);
    let mut assets = Vec::new();
    for a in raw.assets.into_iter().take(MAX_ASSETS) {
        if !is_plain_file_name(&a.name) {
            continue;
        }
        if a.browser_download_url != format!("{prefix}{}", a.name) {
            continue;
        }
        assets.push(Asset {
            name: a.name,
            url: a.browser_download_url,
            size: a.size,
        });
    }
    let mut notes = raw.body.unwrap_or_default();
    if notes.len() > MAX_NOTES {
        let mut cut = MAX_NOTES;
        while !notes.is_char_boundary(cut) {
            cut -= 1;
        }
        notes.truncate(cut);
    }
    let page_url = if raw.html_url == format!("https://github.com/{REPO}/releases/tag/{tag}") {
        raw.html_url
    } else {
        format!("https://github.com/{REPO}/releases/tag/{tag}")
    };
    Ok(Release {
        tag,
        version,
        notes,
        page_url,
        assets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(tag: &str, extra: &str, assets: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/adhadse/Bookx/releases/tag/{tag}","body":"notes","draft":false,"prerelease":false {extra},"assets":[{assets}]}}"#
        )
    }
    fn asset(tag: &str, name: &str) -> String {
        format!(
            r#"{{"name":"{name}","size":10,"browser_download_url":"https://github.com/adhadse/Bookx/releases/download/{tag}/{name}"}}"#
        )
    }

    #[test]
    fn reads_a_normal_release() {
        let j = doc(
            "v0.14.0",
            "",
            &[
                asset("v0.14.0", "bookx-0.14.0-linux-x86_64.tar.gz"),
                asset("v0.14.0", "SHA256SUMS"),
            ]
            .join(","),
        );
        let r = parse_latest(j.as_bytes()).unwrap();
        assert_eq!(r.version.to_string(), "0.14.0");
        assert_eq!(r.tag, "v0.14.0");
        assert_eq!(r.assets.len(), 2);
        assert!(r.asset("SHA256SUMS").is_some());
        assert_eq!(r.notes, "notes");
    }

    #[test]
    fn refuses_drafts_and_pre_releases() {
        let j = doc("v0.14.0", "", "").replace("\"draft\":false", "\"draft\":true");
        assert!(parse_latest(j.as_bytes()).is_err());
        let j = doc("v0.14.0", "", "").replace("\"prerelease\":false", "\"prerelease\":true");
        assert!(parse_latest(j.as_bytes()).is_err());
    }

    #[test]
    fn refuses_odd_tags() {
        for t in ["0.14.0", "v0.14", "v0.14.0-beta.1", "vlatest", "v0.14.0 "] {
            let j = doc(t, "", "");
            // " " is trimmed away, the others are refused
            if t == "v0.14.0 " {
                assert!(parse_latest(j.as_bytes()).is_ok());
            } else {
                assert!(parse_latest(j.as_bytes()).is_err(), "{t}");
            }
        }
    }

    #[test]
    fn drops_assets_from_another_place_or_with_odd_names() {
        let evil = [
            r#"{"name":"bookx.tar.gz","size":1,"browser_download_url":"https://evil.example/bookx.tar.gz"}"#.to_string(),
            r#"{"name":"bookx.tar.gz","size":1,"browser_download_url":"https://github.com/other/repo/releases/download/v0.14.0/bookx.tar.gz"}"#.to_string(),
            r#"{"name":"../x","size":1,"browser_download_url":"https://github.com/adhadse/Bookx/releases/download/v0.14.0/../x"}"#.to_string(),
            r#"{"name":"a b","size":1,"browser_download_url":"https://github.com/adhadse/Bookx/releases/download/v0.14.0/a b"}"#.to_string(),
            r#"{"name":"other.zip","size":1,"browser_download_url":"https://github.com/adhadse/Bookx/releases/download/v0.13.0/other.zip"}"#.to_string(),
            asset("v0.14.0", "ok.zip"),
        ]
        .join(",");
        let r = parse_latest(doc("v0.14.0", "", &evil).as_bytes()).unwrap();
        assert_eq!(r.assets.len(), 1);
        assert_eq!(r.assets[0].name, "ok.zip");
    }

    #[test]
    fn replaces_a_foreign_page_url_and_cuts_long_notes() {
        let j = doc("v0.14.0", "", "").replace(
            "https://github.com/adhadse/Bookx/releases/tag/v0.14.0",
            "https://evil.example/",
        );
        let r = parse_latest(j.as_bytes()).unwrap();
        assert_eq!(
            r.page_url,
            "https://github.com/adhadse/Bookx/releases/tag/v0.14.0"
        );
        let long = "é".repeat(10_000);
        let j = doc("v0.14.0", "", "").replace("\"notes\"", &format!("\"{long}\""));
        let r = parse_latest(j.as_bytes()).unwrap();
        assert!(r.notes.len() <= 8 * 1024 && r.notes.chars().all(|c| c == 'é'));
    }

    #[test]
    fn a_test_origin_accepts_its_own_files_and_not_github_ones() {
        let o = Origin::Test("http://127.0.0.1:9000".into());
        let mine = r#"{"name":"a.zip","size":1,"browser_download_url":"http://127.0.0.1:9000/download/v1.0.0/a.zip"}"#;
        let theirs = asset("v1.0.0", "b.zip");
        let j = doc("v1.0.0", "", &[mine.to_string(), theirs].join(","));
        let r = parse_latest_from(j.as_bytes(), &o).unwrap();
        assert_eq!(r.assets.len(), 1);
        assert_eq!(r.assets[0].name, "a.zip");
        // and production never accepts the local address
        let r = parse_latest(j.as_bytes()).unwrap();
        assert_eq!(r.assets.len(), 1);
        assert_eq!(r.assets[0].name, "b.zip");
    }

    #[test]
    fn garbage_and_huge_feeds_are_errors() {
        assert!(parse_latest(b"not json").is_err());
        assert!(parse_latest(b"{}").is_err());
        assert!(parse_latest(&vec![b' '; 3 * 1024 * 1024]).is_err());
    }

    #[test]
    fn plain_file_names() {
        assert!(is_plain_file_name("bookx-0.14.0-linux-x86_64.tar.gz"));
        assert!(is_plain_file_name("bookx_0.14.0_amd64.deb"));
        for n in ["", ".", "..", "a/b", "a\\b", "a b", "a;b", "é"] {
            assert!(!is_plain_file_name(n), "{n:?}");
        }
    }
}
