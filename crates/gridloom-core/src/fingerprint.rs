//! Streaming SHA-256 fingerprints for scan inventory.
//!
//! Files are opened read-only and hashed in fixed-size chunks. Reading stops
//! and fails if the file exceeds the configured size cap, so hashing cannot be
//! used to read an unbounded file into time or memory.

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

/// SHA-256 fingerprint of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFingerprint {
    /// Lowercase hexadecimal SHA-256 digest.
    pub sha256: String,
    /// Bytes actually hashed, counted by this reader rather than metadata.
    pub bytes_read: u64,
}

/// Fingerprint failure. Messages contain no file contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FingerprintError {
    Io {
        message: String,
    },
    /// The stream exceeded the caller's byte cap.
    TooLarge {
        read_bytes: u64,
        limit_bytes: u64,
    },
}

impl fmt::Display for FingerprintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { message } => write!(f, "could not read file: {message}"),
            Self::TooLarge {
                read_bytes,
                limit_bytes,
            } => write!(
                f,
                "file read reached {read_bytes} bytes, above the {limit_bytes}-byte limit"
            ),
        }
    }
}

impl std::error::Error for FingerprintError {}

/// Hash a file with SHA-256 under a hard byte cap.
///
/// The file is opened read-only. At most `max_bytes + 1` bytes are read before
/// returning `TooLarge`.
pub fn fingerprint_file(path: &Path, max_bytes: u64) -> Result<FileFingerprint, FingerprintError> {
    let mut file = File::open(path).map_err(|err| FingerprintError::Io {
        message: err.to_string(),
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total: u64 = 0;

    loop {
        let read = file.read(&mut buffer).map_err(|err| FingerprintError::Io {
            message: err.to_string(),
        })?;
        if read == 0 {
            break;
        }
        total = total
            .checked_add(read as u64)
            .ok_or(FingerprintError::TooLarge {
                read_bytes: u64::MAX,
                limit_bytes: max_bytes,
            })?;
        if total > max_bytes {
            return Err(FingerprintError::TooLarge {
                read_bytes: total,
                limit_bytes: max_bytes,
            });
        }
        hasher.update(&buffer[..read]);
    }

    let digest = hasher.finalize();
    Ok(FileFingerprint {
        sha256: hex_encode(&digest),
        bytes_read: total,
    })
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_file(bytes: &[u8]) -> std::path::PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "gridloom-fingerprint-{}-{id}.bin",
            std::process::id()
        ));
        fs::write(&path, bytes).expect("write temp file");
        path
    }

    #[test]
    fn hashes_known_vector() {
        let path = temp_file(b"hello world");
        let fp = fingerprint_file(&path, 1024).expect("hash");
        assert_eq!(
            fp.sha256,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        assert_eq!(fp.bytes_read, 11);
        fs::remove_file(path).ok();
    }

    #[test]
    fn rejects_stream_above_cap() {
        let path = temp_file(b"hello world");
        let err = fingerprint_file(&path, 5).expect_err("cap must reject");
        match err {
            FingerprintError::TooLarge {
                read_bytes,
                limit_bytes,
            } => {
                assert!(read_bytes > 5);
                assert_eq!(limit_bytes, 5);
            }
            other => panic!("expected TooLarge, got {other:?}"),
        }
        fs::remove_file(path).ok();
    }

    #[test]
    fn empty_file_hashes_without_error() {
        let path = temp_file(b"");
        let fp = fingerprint_file(&path, 0).expect("empty file fits");
        assert_eq!(fp.bytes_read, 0);
        assert_eq!(fp.sha256.len(), 64);
        fs::remove_file(path).ok();
    }
}
