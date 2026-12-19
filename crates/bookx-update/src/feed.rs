//! Which release is the newest, and where its files are.
//!
//! The question is asked of `https://github.com/adhadse/Bookx/releases/latest`, a plain web address that
//! redirects to the page of the newest release (`.../releases/tag/v0.14.0`). That needs no API (GitHub's
//! REST API answers `403` to anybody on a shared address: an office, a campus, a VPN, a CI runner) and
//! carries no data to trust except the tag. The tag is checked strictly, and the files are fetched from
//! their fixed addresses `.../releases/download/<tag>/<name>`; which of them exist is decided by the
//! *signed* `SHA256SUMS`, not by anything the feed says.

use crate::version::Version;

pub const REPO: &str = "adhadse/Bookx";
pub const LATEST_URL: &str = "https://github.com/adhadse/Bookx/releases/latest";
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    /// Unknown (0) until the download starts; the server's `Content-Length` then bounds it.
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// `v0.14.0`
    pub tag: String,
    pub version: Version,
    pub page_url: String,
    /// The files this version can have, at their fixed addresses. Whether a file exists is
    /// decided by the signed checksums.
    pub assets: Vec<Asset>,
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

/// The release files of version `v` (no leading `v`), as the release workflow names them.
pub fn file_names(v: &str) -> Vec<String> {
    vec![
        SUMS_NAME.to_string(),
        SUMS_BUNDLE_NAME.to_string(),
        format!("bookx_{v}_amd64.deb"),
        format!("bookx-{v}.x86_64.rpm"),
        format!("bookx-{v}-x86_64.flatpak"),
        format!("bookx-{v}-linux-x86_64.tar.gz"),
        format!("bookx-{v}-windows-x64.zip"),
        format!("bookx-{v}-macos-arm64.zip"),
    ]
}

/// The release a `Location` header names: `https://github.com/adhadse/Bookx/releases/tag/v0.14.0`
/// (or just its path). Only a final-release tag `vX.Y.Z` of this repository is accepted.
pub fn release_from_location(location: &str, origin: &Origin) -> Result<Release, String> {
    let path = match url::Url::parse(location) {
        Ok(u) => u.path().to_string(),
        Err(_) => location.split(['?', '#']).next().unwrap_or("").to_string(),
    };
    let tag = path
        .rsplit_once("/releases/tag/")
        .map(|(_, t)| t.trim_end_matches('/'))
        .ok_or_else(|| "the newest release could not be read".to_string())?;
    let version = Version::parse(tag).ok_or_else(|| format!("unknown release tag {tag:?}"))?;
    if !tag.starts_with('v') || !version.is_final() || tag != format!("v{version}") {
        return Err(format!("unexpected release tag {tag:?}"));
    }
    let prefix = origin.download_prefix(tag);
    let assets = file_names(&version.to_string())
        .into_iter()
        .map(|name| Asset {
            url: format!("{prefix}{name}"),
            name,
            size: 0,
        })
        .collect();
    Ok(Release {
        tag: tag.to_string(),
        version,
        page_url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
        assets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOC: &str = "https://github.com/adhadse/Bookx/releases/tag/v0.14.0";

    #[test]
    fn reads_the_redirect_to_the_newest_release() {
        let r = release_from_location(LOC, &Origin::Github).unwrap();
        assert_eq!(r.tag, "v0.14.0");
        assert_eq!(r.version.to_string(), "0.14.0");
        assert_eq!(r.page_url, LOC);
        let a = r.asset("bookx-0.14.0-linux-x86_64.tar.gz").unwrap();
        assert_eq!(
            a.url,
            "https://github.com/adhadse/Bookx/releases/download/v0.14.0/bookx-0.14.0-linux-x86_64.tar.gz"
        );
        assert!(r.asset("SHA256SUMS").is_some() && r.asset("SHA256SUMS.sigstore.json").is_some());
        assert_eq!(r.assets.len(), 8);
    }

    #[test]
    fn a_relative_location_and_a_trailing_slash_work() {
        let r =
            release_from_location("/adhadse/Bookx/releases/tag/v1.2.3", &Origin::Github).unwrap();
        assert_eq!(r.tag, "v1.2.3");
        let r =
            release_from_location("/adhadse/Bookx/releases/tag/v1.2.3/", &Origin::Github).unwrap();
        assert_eq!(r.tag, "v1.2.3");
    }

    #[test]
    fn odd_tags_and_other_pages_are_refused() {
        for l in [
            "https://github.com/adhadse/Bookx/releases/tag/0.14.0",
            "https://github.com/adhadse/Bookx/releases/tag/v0.14",
            "https://github.com/adhadse/Bookx/releases/tag/v0.14.0-beta.1",
            "https://github.com/adhadse/Bookx/releases/tag/vlatest",
            "https://github.com/adhadse/Bookx/releases/tag/v0.14.0%2F..",
            "https://github.com/adhadse/Bookx/releases/tag/v0.14.0/../../x",
            "https://github.com/adhadse/Bookx/releases",
            "https://github.com/login?return_to=x",
            "",
            "garbage",
        ] {
            assert!(release_from_location(l, &Origin::Github).is_err(), "{l:?}");
        }
    }

    #[test]
    fn the_tag_alone_decides_every_address() {
        // nothing but the tag comes from the network: a hostile Location cannot change where files are fetched from
        let r = release_from_location(
            "https://evil.example/adhadse/Bookx/releases/tag/v0.14.0?x=https://evil.example/",
            &Origin::Github,
        )
        .unwrap();
        for a in &r.assets {
            assert!(
                a.url
                    .starts_with("https://github.com/adhadse/Bookx/releases/download/v0.14.0/"),
                "{}",
                a.url
            );
        }
        assert_eq!(
            r.page_url,
            "https://github.com/adhadse/Bookx/releases/tag/v0.14.0"
        );
    }

    #[test]
    fn a_test_origin_points_the_files_at_its_own_server() {
        let o = Origin::Test("http://127.0.0.1:9000".into());
        let r = release_from_location("/releases/tag/v1.0.0", &o).unwrap();
        assert_eq!(
            r.asset("SHA256SUMS").unwrap().url,
            "http://127.0.0.1:9000/download/v1.0.0/SHA256SUMS"
        );
        let g = release_from_location("/releases/tag/v1.0.0", &Origin::Github).unwrap();
        assert!(
            g.asset("SHA256SUMS")
                .unwrap()
                .url
                .starts_with("https://github.com/")
        );
    }

    #[test]
    fn file_names_match_the_release_workflow() {
        let n = file_names("0.14.0");
        for want in [
            "bookx_0.14.0_amd64.deb",
            "bookx-0.14.0.x86_64.rpm",
            "bookx-0.14.0-x86_64.flatpak",
            "bookx-0.14.0-linux-x86_64.tar.gz",
            "bookx-0.14.0-windows-x64.zip",
            "bookx-0.14.0-macos-arm64.zip",
        ] {
            assert!(n.iter().any(|x| x == want), "{want}");
        }
        assert!(n.iter().all(|x| is_plain_file_name(x)));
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
