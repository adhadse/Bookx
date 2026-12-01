//! A zip archive made while it is sent: every file stored (no compression), the length known before the first
//! byte so the response has a `Content-Length`, and the CRC-32 taken from the bytes as they pass (so no file is read
//! twice and nothing is kept in memory). Sizes and CRCs follow each file in a data descriptor; the central
//! directory comes at the end.
//!
//! Limits, on purpose: no zip64, so every file and the whole archive must be under 4 GiB ([`plan`] says no
//! otherwise), at most [`MAX_ENTRIES`] files, names without `..`, a leading `/` or a backslash.

use std::fs::File;
use std::io::{self, Read};

pub const MAX_ENTRIES: usize = 2000;
const LIMIT: u64 = 0xFFFF_FFFF;

/// One file of the archive: its name inside, the opened file and the size it had when it was checked.
pub struct Entry {
    pub name: String,
    pub file: File,
    pub size: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PlanError {
    TooBig,
    TooMany,
    BadName,
}

fn crc_table() -> &'static [u32; 256] {
    static T: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *e = c;
        }
        t
    })
}

/// CRC-32 (IEEE) continued over `data`; start from 0.
pub fn crc32(crc: u32, data: &[u8]) -> u32 {
    let t = crc_table();
    let mut c = !crc;
    for b in data {
        c = t[((c ^ u32::from(*b)) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

fn name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 512
        && !n.starts_with('/')
        && !n.contains('\\')
        && !n.contains('\0')
        && n.split('/').all(|p| p != ".." && p != ".")
}

/// The exact length of the archive of these files.
pub fn archive_len(entries: &[(String, u64)]) -> u64 {
    let n = entries.len() as u64;
    let names: u64 = entries.iter().map(|(n, _)| n.len() as u64).sum();
    let data: u64 = entries.iter().map(|(_, s)| *s).sum();
    // local header + data + descriptor, central entry, end record
    (30 * n + names) + data + 16 * n + (46 * n + names) + 22
}

/// Checks the files and returns the reader and its exact length.
pub fn plan(entries: Vec<Entry>) -> Result<(u64, Box<dyn Read + Send>), PlanError> {
    if entries.len() > MAX_ENTRIES {
        return Err(PlanError::TooMany);
    }
    if entries.iter().any(|e| !name_ok(&e.name)) {
        return Err(PlanError::BadName);
    }
    if entries.iter().any(|e| e.size >= LIMIT) {
        return Err(PlanError::TooBig);
    }
    let shape: Vec<(String, u64)> = entries.iter().map(|e| (e.name.clone(), e.size)).collect();
    let len = archive_len(&shape);
    if len >= LIMIT {
        return Err(PlanError::TooBig);
    }
    Ok((len, Box::new(ZipReader::new(entries))))
}

enum Stage {
    Header(usize),
    Data(usize),
    Descriptor(usize),
    Central,
    Done,
}

struct Done {
    name: String,
    crc: u32,
    size: u32,
    offset: u32,
}

pub struct ZipReader {
    entries: Vec<Entry>,
    stage: Stage,
    out: Vec<u8>,
    at: usize,
    written: u64,
    crc: u32,
    left: u64,
    done: Vec<Done>,
}

impl ZipReader {
    fn new(entries: Vec<Entry>) -> ZipReader {
        ZipReader {
            entries,
            stage: Stage::Header(0),
            out: Vec::new(),
            at: 0,
            written: 0,
            crc: 0,
            left: 0,
            done: Vec::new(),
        }
    }

    fn put(&mut self, b: Vec<u8>) {
        self.written += b.len() as u64;
        self.out = b;
        self.at = 0;
    }

    fn advance(&mut self, buf_len: usize) -> io::Result<()> {
        match self.stage {
            Stage::Header(i) => {
                if i >= self.entries.len() {
                    self.stage = Stage::Central;
                    return Ok(());
                }
                let name = self.entries[i].name.clone();
                let mut h = Vec::with_capacity(30 + name.len());
                h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
                h.extend_from_slice(&20u16.to_le_bytes());
                h.extend_from_slice(&0x0808u16.to_le_bytes());
                h.extend_from_slice(&[0, 0, 0, 0, 0x21, 0]); // stored, 00:00, 1980-01-01
                h.extend_from_slice(&[0u8; 12]); // crc and sizes follow the data
                h.extend_from_slice(&(name.len() as u16).to_le_bytes());
                h.extend_from_slice(&0u16.to_le_bytes());
                h.extend_from_slice(name.as_bytes());
                let offset = self.written as u32;
                self.done.push(Done {
                    name,
                    crc: 0,
                    size: 0,
                    offset,
                });
                self.put(h);
                self.crc = 0;
                self.left = self.entries[i].size;
                self.stage = Stage::Data(i);
            }
            Stage::Data(i) => {
                if self.left == 0 {
                    self.stage = Stage::Descriptor(i);
                    return Ok(());
                }
                let want = self.left.min(buf_len.max(1) as u64).min(64 * 1024) as usize;
                let mut b = vec![0u8; want];
                let n = self.entries[i].file.read(&mut b)?;
                if n == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "a file became shorter while it was being sent",
                    ));
                }
                b.truncate(n);
                self.crc = crc32(self.crc, &b);
                self.left -= n as u64;
                self.put(b);
            }
            Stage::Descriptor(i) => {
                let size = self.entries[i].size as u32;
                let mut d = Vec::with_capacity(16);
                d.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
                d.extend_from_slice(&self.crc.to_le_bytes());
                d.extend_from_slice(&size.to_le_bytes());
                d.extend_from_slice(&size.to_le_bytes());
                if let Some(x) = self.done.last_mut() {
                    x.crc = self.crc;
                    x.size = size;
                }
                self.put(d);
                self.stage = Stage::Header(i + 1);
            }
            Stage::Central => {
                let start = self.written;
                let mut c = Vec::new();
                for d in &self.done {
                    c.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
                    c.extend_from_slice(&20u16.to_le_bytes());
                    c.extend_from_slice(&20u16.to_le_bytes());
                    c.extend_from_slice(&0x0808u16.to_le_bytes());
                    c.extend_from_slice(&[0, 0, 0, 0, 0x21, 0]);
                    c.extend_from_slice(&d.crc.to_le_bytes());
                    c.extend_from_slice(&d.size.to_le_bytes());
                    c.extend_from_slice(&d.size.to_le_bytes());
                    c.extend_from_slice(&(d.name.len() as u16).to_le_bytes());
                    c.extend_from_slice(&[0u8; 12]); // extra, comment, disk, internal and external attributes
                    c.extend_from_slice(&d.offset.to_le_bytes());
                    c.extend_from_slice(d.name.as_bytes());
                }
                let size = c.len() as u32;
                let n = self.done.len() as u16;
                c.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
                c.extend_from_slice(&[0u8; 4]);
                c.extend_from_slice(&n.to_le_bytes());
                c.extend_from_slice(&n.to_le_bytes());
                c.extend_from_slice(&size.to_le_bytes());
                c.extend_from_slice(&(start as u32).to_le_bytes());
                c.extend_from_slice(&0u16.to_le_bytes());
                self.put(c);
                self.stage = Stage::Done;
            }
            Stage::Done => {}
        }
        Ok(())
    }
}

impl Read for ZipReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.at < self.out.len() {
                let n = (self.out.len() - self.at).min(buf.len());
                buf[..n].copy_from_slice(&self.out[self.at..self.at + n]);
                self.at += n;
                return Ok(n);
            }
            if matches!(self.stage, Stage::Done) {
                return Ok(0);
            }
            self.advance(buf.len())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn file_with(dir: &std::path::Path, name: &str, data: &[u8]) -> File {
        let p = dir.join(name);
        File::create(&p).unwrap().write_all(data).unwrap();
        File::open(p).unwrap()
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-zip-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn u16le(b: &[u8], i: usize) -> usize {
        u16::from_le_bytes([b[i], b[i + 1]]) as usize
    }
    fn u32le(b: &[u8], i: usize) -> usize {
        u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize
    }

    #[test]
    fn the_crc_is_the_standard_one() {
        assert_eq!(crc32(0, b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(crc32(0, b"1234"), b"56789"), 0xCBF4_3926);
        assert_eq!(crc32(0, b""), 0);
    }

    #[test]
    fn the_archive_has_the_announced_length_and_can_be_read_back_through_its_central_directory() {
        let d = tmp("rt");
        let a = vec![7u8; 100_000];
        let b = b"hello".to_vec();
        let entries = vec![
            Entry {
                name: "A/one.mp3".into(),
                file: file_with(&d, "a", &a),
                size: a.len() as u64,
            },
            Entry {
                name: "two.txt".into(),
                file: file_with(&d, "b", &b),
                size: 5,
            },
            Entry {
                name: "empty".into(),
                file: file_with(&d, "c", b""),
                size: 0,
            },
        ];
        let (len, mut r) = plan(entries).unwrap();
        let mut z = Vec::new();
        // read in odd sizes to cross every boundary
        let mut buf = [0u8; 7];
        loop {
            let n = r.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            z.extend_from_slice(&buf[..n]);
        }
        assert_eq!(z.len() as u64, len);
        let end = z.len() - 22;
        assert_eq!(u32le(&z, end), 0x0605_4b50);
        assert_eq!(u16le(&z, end + 10), 3);
        let mut at = u32le(&z, end + 16);
        let mut got = Vec::new();
        for _ in 0..3 {
            assert_eq!(u32le(&z, at), 0x0201_4b50);
            let (crc, size, nl, off) = (
                u32le(&z, at + 16),
                u32le(&z, at + 24),
                u16le(&z, at + 28),
                u32le(&z, at + 42),
            );
            let name = String::from_utf8(z[at + 46..at + 46 + nl].to_vec()).unwrap();
            assert_eq!(u32le(&z, off), 0x0403_4b50);
            let lnl = u16le(&z, off + 26);
            let data = &z[off + 30 + lnl..off + 30 + lnl + size];
            assert_eq!(crc32(0, data) as usize, crc, "{name}");
            // the descriptor follows the data
            assert_eq!(u32le(&z, off + 30 + lnl + size), 0x0807_4b50);
            got.push((name, data.to_vec()));
            at += 46 + nl;
        }
        assert_eq!(got[0], ("A/one.mp3".to_string(), a));
        assert_eq!(got[1], ("two.txt".to_string(), b));
        assert_eq!(got[2].1.len(), 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_file_that_shrinks_ends_the_archive_with_an_error() {
        let d = tmp("shrink");
        let f = file_with(&d, "a", b"abc");
        let entries = vec![Entry {
            name: "a".into(),
            file: f,
            size: 10,
        }];
        let (_, mut r) = plan(entries).unwrap();
        let mut out = Vec::new();
        assert!(r.read_to_end(&mut out).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn what_cannot_be_archived_is_refused() {
        let d = tmp("refuse");
        let mk = |n: &str, size: u64| Entry {
            name: n.into(),
            file: file_with(&d, "x", b""),
            size,
        };
        for bad in ["../x", "/x", "a\\b", "", "a/./b", "a\0b"] {
            assert_eq!(
                plan(vec![mk(bad, 0)]).err(),
                Some(PlanError::BadName),
                "{bad:?}"
            );
        }
        assert_eq!(
            plan(vec![mk("big", 1 << 32)]).err(),
            Some(PlanError::TooBig)
        );
        assert_eq!(
            plan(vec![mk("a", 0xFFFF_F000), mk("b", 0xFFFF_F000)]).err(),
            Some(PlanError::TooBig)
        );
        let many: Vec<Entry> = (0..MAX_ENTRIES + 1)
            .map(|i| mk(&format!("f{i}"), 0))
            .collect();
        assert_eq!(plan(many).err(), Some(PlanError::TooMany));
        let _ = std::fs::remove_dir_all(d);
    }
}
