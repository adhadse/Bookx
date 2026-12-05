//! The version the app reports. Releases carry a plain `X.Y.Z` version (no `-beta.N` since 0.12.0).
//!
//! `build.rs` also embeds the channel (`config::CHANNEL`: `stable`, or `prerelease` for a version with a
//! pre-release part such as `0.12.1-dev`); a test keeps the rule in step. `BOOKX_TEST_VERSION` replaces the
//! version in the UI tests only.

/// The version the app shows: the real one, except under test (`BOOKX_TEST_VERSION`).
pub fn version() -> String {
    version_from(std::env::var("BOOKX_TEST_VERSION").ok())
}

fn version_from(test_version: Option<String>) -> String {
    match test_version {
        Some(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => crate::config::VERSION.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rule `build.rs` uses for `config::CHANNEL`: any pre-release part makes a `prerelease`.
    fn channel_of(version: &str) -> &'static str {
        let v = version.split('+').next().unwrap_or("");
        match v.split_once('-') {
            Some((_, pre)) if !pre.is_empty() => "prerelease",
            _ => "stable",
        }
    }

    #[test]
    fn only_a_prerelease_part_makes_a_prerelease() {
        assert_eq!(channel_of("0.12.0"), "stable");
        assert_eq!(channel_of("0.12.1-dev.4"), "prerelease");
        // old tags keep parsing
        assert_eq!(channel_of("0.11.0-beta.1"), "prerelease");
        assert_eq!(channel_of("1.0.0+build.5"), "stable");
        assert_eq!(channel_of("1.0.0-rc.1+build.5"), "prerelease");
        assert_eq!(channel_of("1.0.0-"), "stable");
    }

    #[test]
    fn the_build_rule_and_this_rule_agree() {
        assert_eq!(channel_of(crate::config::VERSION), crate::config::CHANNEL);
    }

    #[test]
    fn the_test_version_replaces_the_real_one_only_when_given() {
        assert_eq!(version_from(Some(" 9.9.9-dev.1 ".into())), "9.9.9-dev.1");
        assert_eq!(version_from(Some("  ".into())), crate::config::VERSION);
        assert_eq!(version_from(None), crate::config::VERSION);
    }
}
