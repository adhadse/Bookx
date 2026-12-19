#![forbid(unsafe_code)]
//! Updating Bookx from its own release downloads.
//!
//! The pieces, each testable on its own and none needing a window:
//!
//! * [`version`], [`feed`]: is there a newer release, and which files belong to it;
//! * [`kind`]: how this copy was installed, and what "update" means for it (a package for the
//!   system's package service, a bundle for the system's installer, or a folder swap);
//! * [`net`], [`verify`], [`fetch`]: the verified download (SHA256SUMS signed with Sigstore);
//! * [`stage`], [`swap`]: unpacking and replacing the install folder after Bookx has closed.
//!
//! The security notes are in `docs/update-notes.md` and `docs/security.md`.

pub mod feed;
pub mod fetch;
pub mod kind;
pub mod net;
pub mod stage;
pub mod swap;
mod trust;
pub mod verify;
pub mod version;

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// The user stopped it.
    Cancelled,
    /// The network, or an answer that is not what a release looks like.
    Network(String),
    /// The download could not be proved to be the signed release.
    Verify(String),
    /// A file system problem.
    Io(String),
    /// An archive that is unsafe or not shaped like a Bookx release.
    Archive(String),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UpdateError::Cancelled => f.write_str("cancelled"),
            UpdateError::Network(m)
            | UpdateError::Verify(m)
            | UpdateError::Io(m)
            | UpdateError::Archive(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for UpdateError {}

impl From<std::io::Error> for UpdateError {
    fn from(e: std::io::Error) -> Self {
        UpdateError::Io(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_read_as_plain_sentences() {
        assert_eq!(UpdateError::Cancelled.to_string(), "cancelled");
        for e in [
            UpdateError::Network("n".into()),
            UpdateError::Verify("v".into()),
            UpdateError::Io("i".into()),
            UpdateError::Archive("a".into()),
        ] {
            assert_eq!(e.to_string().len(), 1);
        }
        let io: UpdateError = std::io::Error::other("disk full").into();
        assert_eq!(io, UpdateError::Io("disk full".into()));
        let _: &dyn std::error::Error = &io;
    }
}
