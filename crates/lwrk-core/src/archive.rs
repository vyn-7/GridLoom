//! Bounded preflight for OOXML ZIP containers.
//!
//! Modern Excel files are ZIP packages. This module inspects the central
//! directory before calamine opens the workbook and, for a VBA project,
//! decompresses the entry to a sink under a hard byte cap. It never extracts
//! archive members to disk, never follows archive paths, and never executes
//! package content.
//!
//! The preflight is a guard, not a full archive validator. A malformed central
//! directory is reported as a read failure; a valid but hostile archive is
//! rejected when a configured limit is crossed.

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use zip::ZipArchive;

use crate::limits::AnalysisLimits;
use crate::text::sanitize_reason;

/// Result of inspecting a VBA project entry during preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VbaPreflight {
    /// No `vbaProject.bin` entry was found in the container.
    Absent,
    /// The entry was decompressed to a sink without crossing the cap.
    Present {
        declared_bytes: u64,
        verified_bytes: u64,
    },
    /// The entry crossed the configured cap and must not be handed to
    /// calamine's unbounded reader.
    TooLarge { limit_bytes: u64 },
    /// The entry exists but could not be read or decompressed safely.
    ReadFailed { reason: String },
}

/// Facts gathered before the workbook parser opens the container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivePreflight {
    pub entry_count: usize,
    pub declared_uncompressed_bytes: u64,
    pub vba: VbaPreflight,
}

/// Fatal archive guard failures. Messages are short and contain no archive
/// member names or workbook content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    /// The file could not be read as a ZIP container.
    ReadFailed { reason: String },
    /// The container has more entries than the configured limit.
    EntryLimit { count: usize, limit: usize },
    /// The declared uncompressed size exceeds the configured limit.
    UncompressedLimit { bytes: u64, limit: u64 },
    /// One entry's declared expansion ratio exceeds the configured limit.
    CompressionRatio { ratio: u64, limit: u64 },
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadFailed { reason } => write!(f, "could not read ZIP container: {reason}"),
            Self::EntryLimit { count, limit } => {
                write!(f, "archive has {count} entries, above the {limit} limit")
            }
            Self::UncompressedLimit { bytes, limit } => write!(
                f,
                "archive declares {bytes} uncompressed bytes, above the {limit} limit"
            ),
            Self::CompressionRatio { ratio, limit } => write!(
                f,
                "archive entry expands {ratio} times, above the {limit} ratio limit"
            ),
        }
    }
}

impl std::error::Error for ArchiveError {}

/// Inspect a supported workbook container under configured limits.
///
/// The file is opened read-only. The VBA entry, when present, is decompressed
/// once to `io::sink()` under `max_vba_project_bytes`; the bytes are not
/// retained. If the entry passes, calamine is allowed to parse it.
pub fn preflight_archive(
    path: &Path,
    limits: &AnalysisLimits,
) -> Result<ArchivePreflight, ArchiveError> {
    let file = File::open(path).map_err(|err| ArchiveError::ReadFailed {
        reason: sanitize_reason(&err.to_string()),
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| ArchiveError::ReadFailed {
        reason: sanitize_reason(&err.to_string()),
    })?;

    let entry_count = archive.len();
    if entry_count > limits.max_archive_entries {
        return Err(ArchiveError::EntryLimit {
            count: entry_count,
            limit: limits.max_archive_entries,
        });
    }

    let mut declared_uncompressed_bytes: u64 = 0;
    let mut vba_indices: Vec<usize> = Vec::new();

    for index in 0..entry_count {
        let entry = archive
            .by_index_raw(index)
            .map_err(|err| ArchiveError::ReadFailed {
                reason: sanitize_reason(&err.to_string()),
            })?;

        let size = entry.size();
        let compressed = entry.compressed_size();
        // Inspect the raw name bytes so a non-UTF-8 path prefix cannot hide a
        // VBA entry from preflight.
        let is_vba = is_vba_project_raw_name(entry.name_raw());
        declared_uncompressed_bytes = declared_uncompressed_bytes.checked_add(size).ok_or(
            ArchiveError::UncompressedLimit {
                bytes: u64::MAX,
                limit: limits.max_archive_uncompressed_bytes,
            },
        )?;
        if declared_uncompressed_bytes > limits.max_archive_uncompressed_bytes {
            return Err(ArchiveError::UncompressedLimit {
                bytes: declared_uncompressed_bytes,
                limit: limits.max_archive_uncompressed_bytes,
            });
        }

        if size > 0 {
            if compressed == 0 {
                return Err(ArchiveError::CompressionRatio {
                    ratio: u64::MAX,
                    limit: limits.max_compression_ratio,
                });
            }
            let ratio = size / compressed;
            if ratio > limits.max_compression_ratio {
                return Err(ArchiveError::CompressionRatio {
                    ratio,
                    limit: limits.max_compression_ratio,
                });
            }
        }

        if is_vba {
            vba_indices.push(index);
        }
    }

    let vba = inspect_vba_entries(&mut archive, &vba_indices, limits)?;

    Ok(ArchivePreflight {
        entry_count,
        declared_uncompressed_bytes,
        vba,
    })
}

fn inspect_vba_entries(
    archive: &mut ZipArchive<File>,
    indices: &[usize],
    limits: &AnalysisLimits,
) -> Result<VbaPreflight, ArchiveError> {
    if indices.is_empty() {
        return Ok(VbaPreflight::Absent);
    }

    let cap = limits.max_vba_project_bytes;
    let mut declared_total: u64 = 0;
    let mut verified_total: u64 = 0;

    for &index in indices {
        let entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(err) => {
                return Ok(VbaPreflight::ReadFailed {
                    reason: sanitize_reason(&err.to_string()),
                });
            }
        };
        if entry.is_dir() {
            continue;
        }

        declared_total = declared_total.saturating_add(entry.size());
        if declared_total > cap {
            return Ok(VbaPreflight::TooLarge { limit_bytes: cap });
        }

        // Read through a hard cap. If the central directory understates the
        // stream, this still stops after cap + 1 bytes and refuses the entry.
        let limit = cap.saturating_add(1);
        let mut limited = entry.take(limit);
        let copied = match io::copy(&mut limited, &mut io::sink()) {
            Ok(copied) => copied,
            Err(err) => {
                return Ok(VbaPreflight::ReadFailed {
                    reason: sanitize_reason(&err.to_string()),
                });
            }
        };
        if copied > cap {
            return Ok(VbaPreflight::TooLarge { limit_bytes: cap });
        }
        verified_total = verified_total.saturating_add(copied);
        if verified_total > cap {
            return Ok(VbaPreflight::TooLarge { limit_bytes: cap });
        }
    }

    Ok(VbaPreflight::Present {
        declared_bytes: declared_total,
        verified_bytes: verified_total,
    })
}

fn is_vba_project_raw_name(name: &[u8]) -> bool {
    let base = name
        .rsplit(|byte| *byte == b'/' || *byte == b'\\')
        .next()
        .unwrap_or(name);
    base.eq_ignore_ascii_case(b"vbaProject.bin")
}

#[cfg(test)]
mod tests {
    use super::is_vba_project_raw_name;

    #[test]
    fn vba_name_matching_is_case_insensitive_and_path_agnostic() {
        assert!(is_vba_project_raw_name(b"xl/vbaProject.bin"));
        assert!(is_vba_project_raw_name(b"custom/VBAPROJECT.BIN"));
        assert!(is_vba_project_raw_name(b"vbaProject.bin"));
        assert!(is_vba_project_raw_name(b"xl/\xff\xfe/vbaProject.bin"));
        assert!(!is_vba_project_raw_name(b"xl/vbaProject.bin.bak"));
        assert!(!is_vba_project_raw_name(b"xl/other.bin"));
        assert!(!is_vba_project_raw_name(b"xl/vbaProject.bin/extra"));
    }
}
