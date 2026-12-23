//! Bounded, read-only directory traversal for a workbook scan.
//!
//! Traversal never follows symlinks, never follows paths outside the
//! canonicalized root, and stops at configured entry, file-count, and depth
//! limits. Entries are sorted by file name before visiting so the resulting
//! candidate order is deterministic.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::limits::ScanLimits;
use crate::text::relative_path_string;
use crate::workbook::SourceFormat;

/// A supported workbook file selected for analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateFile {
    /// Canonical path under the scan root. Never serialized into reports.
    pub absolute_path: PathBuf,
    /// Path relative to the scan root, using `/` separators.
    pub relative_path: String,
    /// True when the relative path was not valid UTF-8 and had to be lossily
    /// rendered. The scan surfaces this as a coverage gap.
    pub path_was_lossy: bool,
    pub format: SourceFormat,
    pub size_bytes: u64,
    pub modified_at_unix: Option<u64>,
}

/// A known spreadsheet file whose format is outside the MVP scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedFile {
    pub relative_path: String,
    pub extension: String,
    pub size_bytes: Option<u64>,
}

/// An encountered traversal limit. Kept as a list of unique triggers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryLimit {
    MaxEntries { limit: usize },
    MaxFiles { limit: usize },
    MaxDepth { limit: usize },
    SkipRecordsTruncated { limit: usize },
}

/// Counters gathered while traversing the selected root.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DiscoveryStats {
    pub entries_seen: usize,
    pub directories_seen: usize,
    pub supported_files_encountered: usize,
    pub candidate_files_skipped_after_limit: usize,
    pub unsupported_spreadsheet_files: usize,
    pub unsupported_records_omitted: usize,
    pub other_files_ignored: usize,
    pub symlinks_skipped: usize,
    pub special_entries_skipped: usize,
    pub unreadable_directories: usize,
    pub unreadable_files: usize,
    pub path_escape_skipped: usize,
    pub depth_skipped_directories: usize,
    pub non_utf8_paths: usize,
}

/// Deterministic discovery result for one root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    pub canonical_root: PathBuf,
    pub candidates: Vec<CandidateFile>,
    pub unsupported: Vec<UnsupportedFile>,
    pub stats: DiscoveryStats,
    pub limit_hits: Vec<DiscoveryLimit>,
}

impl Discovery {
    /// True when traversal hit any configured limit or skipped an entry that
    /// may have contained workbook data.
    pub fn is_partial(&self) -> bool {
        self.has_incomplete_inventory() || self.stats.unsupported_spreadsheet_files > 0
    }

    /// Unsupported spreadsheets still have known filenames unless the
    /// skip-record limit was hit. Their presence alone leaves names complete.
    pub(crate) fn has_incomplete_inventory(&self) -> bool {
        !self.limit_hits.is_empty()
            || self.stats.symlinks_skipped > 0
            || self.stats.unreadable_directories > 0
            || self.stats.unreadable_files > 0
            || self.stats.path_escape_skipped > 0
            || self.stats.non_utf8_paths > 0
            || self.stats.candidate_files_skipped_after_limit > 0
            || self.stats.depth_skipped_directories > 0
    }
}

/// Fatal root-level discovery errors. A scan cannot start without a readable
/// directory root; per-entry problems are recorded on `Discovery` instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryError {
    RootNotFound { path: PathBuf },
    RootNotDirectory { path: PathBuf },
    Canonicalize { path: PathBuf, message: String },
    ReadRoot { path: PathBuf, message: String },
}

impl fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RootNotFound { path } => {
                write!(f, "selected root does not exist: {}", path.display())
            }
            Self::RootNotDirectory { path } => {
                write!(f, "selected root is not a directory: {}", path.display())
            }
            Self::Canonicalize { path, message } => {
                write!(f, "could not resolve {}: {message}", path.display())
            }
            Self::ReadRoot { path, message } => {
                write!(f, "could not read {}: {message}", path.display())
            }
        }
    }
}

impl std::error::Error for DiscoveryError {}

/// Discover supported workbooks under `root` without escaping the root.
pub fn discover(root: &Path, limits: &ScanLimits) -> Result<Discovery, DiscoveryError> {
    match discover_with_cancel(root, limits, &|| false)? {
        Some(discovery) => Ok(discovery),
        // The cancellation probe always returns false in this wrapper.
        None => unreachable!("non-cancellable discovery reported cancellation"),
    }
}

/// Discover supported workbooks under `root`, checking `is_cancelled` at
/// bounded traversal points. Returns `Ok(None)` when cancellation is observed;
/// per-entry statistics for an incomplete discovery are discarded.
pub fn discover_with_cancel(
    root: &Path,
    limits: &ScanLimits,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<Option<Discovery>, DiscoveryError> {
    if is_cancelled() {
        return Ok(None);
    }

    let canonical_root = fs::canonicalize(root).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            DiscoveryError::RootNotFound {
                path: root.to_path_buf(),
            }
        } else {
            DiscoveryError::Canonicalize {
                path: root.to_path_buf(),
                message: sanitize_io(&err),
            }
        }
    })?;

    let metadata = fs::metadata(&canonical_root).map_err(|err| DiscoveryError::Canonicalize {
        path: canonical_root.clone(),
        message: sanitize_io(&err),
    })?;
    if !metadata.is_dir() {
        return Err(DiscoveryError::RootNotDirectory {
            path: canonical_root,
        });
    }

    let root_entries = fs::read_dir(&canonical_root).map_err(|err| DiscoveryError::ReadRoot {
        path: canonical_root.clone(),
        message: sanitize_io(&err),
    })?;

    let mut discovery = Discovery {
        canonical_root: canonical_root.clone(),
        candidates: Vec::new(),
        unsupported: Vec::new(),
        stats: DiscoveryStats::default(),
        limit_hits: Vec::new(),
    };

    let outcome = visit_dir(
        &canonical_root,
        0,
        root_entries,
        limits,
        &mut discovery,
        is_cancelled,
    );
    if outcome == VisitOutcome::Cancelled {
        return Ok(None);
    }

    discovery
        .candidates
        .sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    discovery
        .unsupported
        .sort_by(|a, b| a.relative_path.cmp(&b.relative_path));

    Ok(Some(discovery))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisitOutcome {
    Continue,
    LimitReached,
    Cancelled,
}

fn visit_dir(
    root: &Path,
    depth: usize,
    entries: fs::ReadDir,
    limits: &ScanLimits,
    discovery: &mut Discovery,
    is_cancelled: &dyn Fn() -> bool,
) -> VisitOutcome {
    let mut children: Vec<(OsString, PathBuf, fs::FileType)> = Vec::new();
    let mut outcome = VisitOutcome::Continue;

    for entry_result in entries {
        if is_cancelled() {
            return VisitOutcome::Cancelled;
        }
        if discovery.stats.entries_seen >= limits.max_entries {
            push_limit(
                discovery,
                DiscoveryLimit::MaxEntries {
                    limit: limits.max_entries,
                },
            );
            // Stop collecting entries, but still classify every file that
            // already counted toward the budget in this directory.
            outcome = VisitOutcome::LimitReached;
            break;
        }
        discovery.stats.entries_seen += 1;
        let entry = match entry_result {
            Ok(entry) => entry,
            Err(_) => {
                discovery.stats.unreadable_files += 1;
                continue;
            }
        };
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => {
                discovery.stats.unreadable_files += 1;
                continue;
            }
        };
        children.push((entry.file_name(), entry.path(), file_type));
    }

    children.sort_by(|a, b| a.0.cmp(&b.0));

    for (_, path, file_type) in children {
        if is_cancelled() {
            return VisitOutcome::Cancelled;
        }
        if file_type.is_symlink() {
            discovery.stats.symlinks_skipped += 1;
            continue;
        }
        if file_type.is_dir() {
            discovery.stats.directories_seen += 1;
            if outcome == VisitOutcome::LimitReached {
                continue;
            }
            if depth >= limits.max_depth {
                discovery.stats.depth_skipped_directories += 1;
                push_limit(
                    discovery,
                    DiscoveryLimit::MaxDepth {
                        limit: limits.max_depth,
                    },
                );
                continue;
            }
            match fs::read_dir(&path) {
                Ok(sub_entries) => {
                    match visit_dir(
                        root,
                        depth + 1,
                        sub_entries,
                        limits,
                        discovery,
                        is_cancelled,
                    ) {
                        VisitOutcome::Cancelled => return VisitOutcome::Cancelled,
                        VisitOutcome::LimitReached => outcome = VisitOutcome::LimitReached,
                        VisitOutcome::Continue => {}
                    }
                }
                Err(_) => {
                    discovery.stats.unreadable_directories += 1;
                }
            }
        } else if file_type.is_file() {
            handle_file(root, &path, limits, discovery);
        } else {
            discovery.stats.special_entries_skipped += 1;
        }
    }

    outcome
}

fn handle_file(root: &Path, path: &Path, limits: &ScanLimits, discovery: &mut Discovery) {
    let Some(extension) = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
    else {
        discovery.stats.other_files_ignored += 1;
        return;
    };

    let supported = matches!(extension.as_str(), "xlsx" | "xlsm");
    let unsupported_spreadsheet = matches!(
        extension.as_str(),
        "xls" | "xlsb" | "ods" | "csv" | "xltx" | "xltm"
    );

    if supported {
        let canonical = match fs::canonicalize(path) {
            Ok(canonical) if canonical.starts_with(root) => canonical,
            Ok(_) => {
                discovery.stats.path_escape_skipped += 1;
                return;
            }
            Err(_) => {
                discovery.stats.unreadable_files += 1;
                return;
            }
        };

        let metadata = match fs::metadata(&canonical) {
            Ok(metadata) if metadata.is_file() => metadata,
            _ => {
                discovery.stats.unreadable_files += 1;
                return;
            }
        };

        discovery.stats.supported_files_encountered += 1;

        if discovery.candidates.len() >= limits.max_files {
            discovery.stats.candidate_files_skipped_after_limit += 1;
            push_limit(
                discovery,
                DiscoveryLimit::MaxFiles {
                    limit: limits.max_files,
                },
            );
            return;
        }

        let Some(format) = SourceFormat::from_path(&canonical) else {
            return;
        };
        let relative = canonical.strip_prefix(root).unwrap_or(&canonical);
        let (relative_path, lossy) = relative_path_string(relative);
        if lossy {
            discovery.stats.non_utf8_paths += 1;
        }
        let modified_at_unix = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs());

        discovery.candidates.push(CandidateFile {
            absolute_path: canonical,
            relative_path,
            path_was_lossy: lossy,
            format,
            size_bytes: metadata.len(),
            modified_at_unix,
        });
    } else if unsupported_spreadsheet {
        discovery.stats.unsupported_spreadsheet_files += 1;
        let relative = path.strip_prefix(root).unwrap_or(path);
        let (relative_path, lossy) = relative_path_string(relative);
        if lossy {
            discovery.stats.non_utf8_paths += 1;
        }
        let size_bytes = fs::metadata(path)
            .ok()
            .filter(|metadata| metadata.is_file())
            .map(|metadata| metadata.len());

        if discovery.unsupported.len() < limits.max_recorded_skips {
            discovery.unsupported.push(UnsupportedFile {
                relative_path,
                extension,
                size_bytes,
            });
        } else {
            discovery.stats.unsupported_records_omitted += 1;
            push_limit(
                discovery,
                DiscoveryLimit::SkipRecordsTruncated {
                    limit: limits.max_recorded_skips,
                },
            );
        }
    } else {
        discovery.stats.other_files_ignored += 1;
    }
}

fn push_limit(discovery: &mut Discovery, limit: DiscoveryLimit) {
    if !discovery.limit_hits.contains(&limit) {
        discovery.limit_hits.push(limit);
    }
}

fn sanitize_io(err: &io::Error) -> String {
    crate::text::sanitize_reason(&err.to_string())
}
