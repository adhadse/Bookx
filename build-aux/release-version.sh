#!/usr/bin/env bash
# The version rules of a release in one place, used by the release workflow and build-aux/release-check.sh and
# covered by build-aux/tests/test_release_version.py.
#
# Tags are vX.Y.Z (no pre-release suffix since 0.12.0). Tags of the past (v0.11.0-beta.1, -rc.1, -alpha.1) stay valid.
#
#   release-version.sh from-ref GITHUB_REF GITHUB_REF_NAME   # version of a tag push ("0.12.0"), empty for anything else
#   release-version.sh for-run GITHUB_REF GITHUB_REF_NAME CARGO_VERSION  # the version a workflow run names its files by: the
#                                                            # tag's on a tag push, else Cargo.toml's (a dry run, never published)
#   release-version.sh tag-matches TAG VERSION               # exit 0 when TAG belongs to the Cargo.toml VERSION
#   release-version.sh package-version VERSION               # the version inside .deb and .rpm ("0.11.0~beta.1", "0.12.0")
set -euo pipefail

case "${1:-}" in
    from-ref)
        ref="${2:?usage: release-version.sh from-ref GITHUB_REF GITHUB_REF_NAME}"
        name="${3:?usage: release-version.sh from-ref GITHUB_REF GITHUB_REF_NAME}"
        case "$ref" in refs/tags/v*) printf '%s\n' "${name#v}" ;; *) printf '\n' ;; esac
        ;;
    for-run)
        ref="${2:?usage: release-version.sh for-run GITHUB_REF GITHUB_REF_NAME CARGO_VERSION}"
        name="${3:?usage: release-version.sh for-run GITHUB_REF GITHUB_REF_NAME CARGO_VERSION}"
        cargo="${4:?usage: release-version.sh for-run GITHUB_REF GITHUB_REF_NAME CARGO_VERSION}"
        case "$ref" in refs/tags/v*) printf '%s\n' "${name#v}" ;; *) printf '%s\n' "$cargo" ;; esac
        ;;
    tag-matches)
        tag="${2:?usage: release-version.sh tag-matches TAG VERSION}"
        version="${3:?usage: release-version.sh tag-matches TAG VERSION}"
        # v0.12.0 for 0.12.0; v0.11.0-beta.1 / -rc.1 / -alpha.1 are the pre-release tags of 0.11.0
        case "${tag#v}" in
            "$version" | "$version"-alpha* | "$version"-beta* | "$version"-rc*) [[ "$tag" == v* ]] ;;
            *) false ;;
        esac
        ;;
    package-version)
        # a hyphen is not allowed in an RPM version; for dpkg `~` sorts before the plain release (0.11.0~beta.1 < 0.11.0)
        printf '%s\n' "${2:?usage: release-version.sh package-version VERSION}" | tr '-' '~'
        ;;
    *)
        echo "usage: release-version.sh from-ref|for-run|tag-matches|package-version ..." >&2
        exit 2
        ;;
esac
