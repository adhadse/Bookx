//! Opaque, stable ids for the Audiobookshelf-compatible API.
//!
//! Clients treat ids as strings (Voice only needs them non-empty and without `/`). Bookx derives
//! them from a catalogue id (or a name) and a per-library secret with SHA-256, shaped like a UUID: they
//! are stable across restarts, never reveal the catalogue id, a path or an order, and an id of one
//! library cannot be guessed from another.

use sha2::{Digest, Sha256};

/// A UUID-shaped id from the secret, a kind (`"user"`, `"item"`, ...) and a key.
pub fn derive(secret: &[u8], kind: &str, key: &str) -> String {
    let mut h = Sha256::new();
    for part in [secret, kind.as_bytes(), key.as_bytes()] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part);
    }
    let d = h.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&d[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(b).to_string()
}

pub fn user_id(secret: &[u8], name: &str) -> String {
    derive(secret, "user", name)
}

pub fn library_id(secret: &[u8]) -> String {
    derive(secret, "library", "")
}

/// A new random secret (32 bytes).
pub fn new_secret() -> Vec<u8> {
    let mut s = vec![0u8; 32];
    let _ = getrandom::getrandom(&mut s);
    s
}

/// The secret kept in `path`: read when it is there and long enough, else created (owner only on
/// Unix) and written. The ids of a library stay the same as long as the file does.
pub fn load_or_create_secret(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    if let Ok(text) = std::fs::read_to_string(path) {
        let t = text.trim();
        if t.len() == 64 && t.bytes().all(|c| c.is_ascii_hexdigit()) {
            let bytes: Vec<u8> = (0..32)
                .filter_map(|i| u8::from_str_radix(&t[2 * i..2 * i + 2], 16).ok())
                .collect();
            if bytes.len() == 32 {
                return Ok(bytes);
            }
        }
    }
    let secret = new_secret();
    let hex: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_private(path, hex.as_bytes())?;
    Ok(secret)
}

#[cfg(unix)]
fn write_private(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(data)
}

#[cfg(not(unix))]
fn write_private(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_stable_distinct_and_uuid_shaped() {
        let s = b"secret-one";
        let a = derive(s, "item", "1");
        assert_eq!(a, derive(s, "item", "1"));
        assert_ne!(a, derive(s, "item", "2"));
        assert_ne!(a, derive(s, "user", "1"));
        assert_ne!(a, derive(b"secret-two", "item", "1"));
        assert_eq!(a.len(), 36);
        assert!(!a.contains('/'));
        assert!(uuid::Uuid::parse_str(&a).is_ok());
        assert_ne!(user_id(s, "ann"), user_id(s, "bob"));
        assert_ne!(library_id(s), library_id(b"other"));
    }

    #[test]
    fn the_fields_cannot_run_together() {
        // ("ab","c") and ("a","bc") must not collide
        assert_ne!(derive(b"s", "ab", "c"), derive(b"s", "a", "bc"));
    }

    #[test]
    fn a_secret_is_created_once_and_read_back() {
        let dir = std::env::temp_dir().join(format!("bookx-abs-secret-{}", uuid::Uuid::new_v4()));
        let path = dir.join("abs-secret");
        let a = load_or_create_secret(&path).unwrap();
        assert_eq!(a.len(), 32);
        assert_eq!(a, load_or_create_secret(&path).unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // a damaged file is replaced, not trusted
        std::fs::write(&path, "short").unwrap();
        let b = load_or_create_secret(&path).unwrap();
        assert_eq!(b.len(), 32);
        assert_ne!(a, b);
        std::fs::remove_dir_all(dir).ok();
    }
}
