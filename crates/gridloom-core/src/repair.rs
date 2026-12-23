//! Repair-by-rebuild for damaged workbook packages.
//!
//! Repair never touches the source file. It recovers the readable package
//! entries (through the ZIP central directory when present, or by scanning
//! local file headers when the directory itself is damaged), drops the
//! stale `calcChain` part that Excel most often chokes on, rebuilds a clean
//! ZIP package at a user-chosen destination, and validates the result by
//! opening it before the destination file is put in place.
//!
//! Recovery is deliberately conservative: entries that fail to decompress
//! or whose CRC does not match are skipped and counted, never guessed at.

use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use calamine::{Reader, SheetType, Xlsx, open_workbook};
use zip::ZipArchive;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::limits::AnalysisLimits;
use crate::text::sanitize_reason;

/// Maximum number of skipped part names retained in a [`RepairReport`]
/// (and in [`RepairReport::content_type_override_part_names`]). The total
/// counts are always reported separately, so capping the names never hides
/// how many entries were affected.
pub const MAX_SKIPPED_PART_NAMES: usize = 20;

/// Outcome of a successful repair copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairReport {
    /// Package entries written into the repaired copy.
    pub entries_copied: usize,
    /// Entries present in the source that could not be recovered.
    pub entries_skipped: usize,
    /// Sanitized package part paths of skipped entries, capped at
    /// [`MAX_SKIPPED_PART_NAMES`]. Paths only — never entry contents.
    /// Entries skipped without a readable name are counted in
    /// `entries_skipped`/`skipped_parts_total` but cannot be named here.
    pub skipped_part_names: Vec<String>,
    /// Total number of skipped parts. Matches `entries_skipped`; kept as
    /// its own field so the capped name list is never read as the total.
    pub skipped_parts_total: usize,
    /// Number of `[Content_Types].xml` overrides added for recovered
    /// styles, shared-strings, and worksheet parts that had none.
    pub content_type_overrides_added: usize,
    /// Sanitized part paths that gained a content-type override, capped
    /// at [`MAX_SKIPPED_PART_NAMES`].
    pub content_type_override_part_names: Vec<String>,
    /// Whether a stale calcChain part (and its references) was removed.
    pub removed_calc_chain: bool,
    /// Worksheets whose cell data was successfully read from the copy.
    pub sheets_recovered: usize,
    /// True when recovery scanned local file headers because the central
    /// directory was unusable.
    pub recovered_from_local_headers: bool,
    /// Whether the source package carried a styles part into the copy, so
    /// formatting survives the rebuild.
    pub styles_preserved: bool,
    /// Whether the source package carried its shared-strings part into
    /// the copy.
    pub shared_strings_preserved: bool,
    /// Findings from re-scanning the repaired copy on its own. None when
    /// the re-check could not run; the copy still validated by opening.
    pub remaining_findings: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepairError {
    SourceUnreadable(String),
    DestinationExists(PathBuf),
    InvalidDestination(String),
    NoRecoverableEntries,
    ValidationFailed,
    Io(String),
}

impl std::fmt::Display for RepairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RepairError::SourceUnreadable(reason) => {
                write!(f, "source workbook could not be read: {reason}")
            }
            RepairError::DestinationExists(path) => {
                write!(f, "destination already exists: {}", path.display())
            }
            RepairError::InvalidDestination(reason) => write!(f, "invalid destination: {reason}"),
            RepairError::NoRecoverableEntries => write!(
                f,
                "no readable workbook parts could be recovered from this file"
            ),
            RepairError::ValidationFailed => write!(
                f,
                "the rebuilt workbook or its worksheets could not be read, so nothing was saved"
            ),
            RepairError::Io(reason) => write!(f, "repair failed: {reason}"),
        }
    }
}

impl std::error::Error for RepairError {}

#[derive(Debug, Clone)]
pub(crate) struct SalvageOutcome {
    pub entries: Vec<(String, Vec<u8>)>,
    pub skipped: usize,
    /// Sanitized names of skipped entries, capped at
    /// [`MAX_SKIPPED_PART_NAMES`]. `skipped` remains the authoritative total.
    pub skipped_names: Vec<String>,
    pub via_local_headers: bool,
}

/// Bound a raw package entry name for disclosure.
///
/// Entry names are untrusted workbook content, so the result is a package
/// path only: backslashes become `/`, absolute/drive prefixes and `.`/`..`
/// components are dropped, control characters are stripped, and the length
/// is capped. Returns `None` when nothing path-like remains.
fn sanitize_part_name(raw: &str) -> Option<String> {
    const MAX_PART_NAME_CHARS: usize = 200;
    let mut parts: Vec<String> = Vec::new();
    for (index, component) in raw.replace('\\', "/").split('/').enumerate() {
        if component.is_empty() || component == "." || component == ".." {
            continue;
        }
        // Drop a leading drive-like component such as `C:`.
        if index == 0
            && component.len() == 2
            && component.ends_with(':')
            && component[..1].chars().all(|c| c.is_ascii_alphabetic())
        {
            continue;
        }
        let cleaned: String = component
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_string();
        if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
            continue;
        }
        parts.push(cleaned);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/").chars().take(MAX_PART_NAME_CHARS).collect())
    }
}

/// Record a skipped entry's sanitized name, honouring the cap and keeping
/// first-seen order without duplicates.
fn push_skipped_name(names: &mut Vec<String>, raw_name: &str) {
    if names.len() >= MAX_SKIPPED_PART_NAMES {
        return;
    }
    if let Some(cleaned) = sanitize_part_name(raw_name)
        && !names.contains(&cleaned)
    {
        names.push(cleaned);
    }
}

fn read_source_bytes(source: &Path, limits: &AnalysisLimits) -> Result<Vec<u8>, RepairError> {
    let metadata = std::fs::metadata(source)
        .map_err(|e| RepairError::SourceUnreadable(sanitize_reason(&e.to_string())))?;
    if !metadata.is_file() {
        return Err(RepairError::SourceUnreadable(
            "not a regular file".to_string(),
        ));
    }
    if metadata.len() > limits.max_file_bytes {
        return Err(RepairError::SourceUnreadable(format!(
            "file is {} bytes, above the {}-byte limit",
            metadata.len(),
            limits.max_file_bytes
        )));
    }
    let mut file = File::open(source)
        .map_err(|e| RepairError::SourceUnreadable(sanitize_reason(&e.to_string())))?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.read_to_end(&mut bytes)
        .map_err(|e| RepairError::SourceUnreadable(sanitize_reason(&e.to_string())))?;
    Ok(bytes)
}

/// Recover readable entries through the ZIP central directory. Entries
/// whose decompression or CRC check fails are skipped and counted.
fn salvage_via_central_directory(bytes: &[u8], limits: &AnalysisLimits) -> Option<SalvageOutcome> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).ok()?;
    let count = archive.len();
    if count == 0 || count > limits.max_archive_entries {
        return None;
    }
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut skipped = 0usize;
    let mut skipped_names: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    for index in 0..count {
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        let name = match entry.name() {
            Ok(name) => name.into_owned(),
            Err(_) => {
                skipped += 1;
                let raw = String::from_utf8_lossy(entry.name_raw()).into_owned();
                push_skipped_name(&mut skipped_names, &raw);
                continue;
            }
        };
        let cap = limits.max_archive_uncompressed_bytes.saturating_sub(total) as usize;
        let mut data = Vec::new();
        let mut limited = entry.by_ref().take((cap as u64).saturating_add(1));
        match limited.read_to_end(&mut data) {
            Ok(_) if data.len() <= cap => {
                total += data.len() as u64;
                entries.push((name, data));
            }
            _ => {
                skipped += 1;
                push_skipped_name(&mut skipped_names, &name);
            }
        }
    }
    Some(SalvageOutcome {
        entries,
        skipped,
        skipped_names,
        via_local_headers: false,
    })
}

fn find_local_header(bytes: &[u8], from: usize) -> Option<usize> {
    if from + 4 > bytes.len() {
        return None;
    }
    bytes[from..]
        .windows(4)
        .position(|w| w == b"PK\x03\x04")
        .map(|i| i + from)
}

fn rd16(bytes: &[u8], at: usize) -> usize {
    u16::from_le_bytes([bytes[at], bytes[at + 1]]) as usize
}

fn rd32(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Inflate `data` with a hard output cap. Returns the bytes and how many
/// compressed bytes were consumed (for data-descriptor streams).
fn inflate_limited(data: &[u8], method: usize, cap: usize) -> Option<(Vec<u8>, usize)> {
    if method == 0 {
        if data.len() > cap {
            return None;
        }
        return Some((data.to_vec(), data.len()));
    }
    if method != 8 {
        return None;
    }
    let mut decoder = flate2::read::DeflateDecoder::new(data);
    let mut out = Vec::new();
    let mut limited = (&mut decoder).take((cap as u64).saturating_add(1));
    match limited.read_to_end(&mut out) {
        Ok(_) if out.len() <= cap => Some((out, decoder.total_in() as usize)),
        _ => None,
    }
}

/// Recover entries by scanning local file headers. Used when the central
/// directory is missing or unusable (truncated files, overwritten tails).
fn salvage_via_local_headers(bytes: &[u8], limits: &AnalysisLimits) -> SalvageOutcome {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut skipped = 0usize;
    let mut skipped_names: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    let mut pos = 0usize;
    let mut guard = 0usize;

    while pos + 30 <= bytes.len() && guard <= limits.max_archive_entries + 1024 {
        guard += 1;
        let Some(start) = find_local_header(bytes, pos) else {
            break;
        };
        if start + 30 > bytes.len() {
            break;
        }
        let flags = rd16(bytes, start + 6);
        let method = rd16(bytes, start + 8);
        let crc = rd32(bytes, start + 14) as u32;
        let csize = rd32(bytes, start + 18);
        let usize_declared = rd32(bytes, start + 22);
        let nlen = rd16(bytes, start + 26);
        let elen = rd16(bytes, start + 28);
        let data_start = start + 30 + nlen + elen;
        if data_start > bytes.len() || nlen == 0 || nlen > 1024 {
            pos = start + 4;
            continue;
        }
        let name = String::from_utf8_lossy(&bytes[start + 30..start + 30 + nlen]).into_owned();
        let has_descriptor = flags & 0x08 != 0;
        let remaining_cap = limits.max_archive_uncompressed_bytes.saturating_sub(total) as usize;
        let expected_cap = if usize_declared > 0 {
            usize_declared.min(remaining_cap)
        } else {
            remaining_cap
        };

        let recovered: Option<(Vec<u8>, usize)> = if !has_descriptor && csize > 0 {
            let end = data_start.checked_add(csize);
            match end {
                Some(end) if end <= bytes.len() => {
                    inflate_limited(&bytes[data_start..end], method, expected_cap)
                        .filter(|(out, _)| usize_declared == 0 || out.len() == usize_declared)
                        .map(|(out, _)| (out, end))
                }
                _ => None,
            }
        } else if method == 0 {
            // Stored with unknown length: cannot bound reliably, skip.
            None
        } else {
            inflate_limited(&bytes[data_start..], method, expected_cap)
                .filter(|(out, _)| usize_declared == 0 || out.len() == usize_declared)
                .map(|(out, consumed)| (out, data_start + consumed))
        };

        match recovered {
            Some((data, end)) => {
                let crc_ok = crc == 0 || crc32(&data) == crc;
                let usable_name = !name.ends_with('/')
                    && !name.is_empty()
                    && !name.contains('\0')
                    && !seen.iter().any(|n| n == &name);
                if crc_ok && usable_name {
                    seen.push(name.clone());
                    total += data.len() as u64;
                    entries.push((name, data));
                } else {
                    skipped += 1;
                    push_skipped_name(&mut skipped_names, &name);
                }
                pos = end.max(start + 4);
            }
            None => {
                skipped += 1;
                push_skipped_name(&mut skipped_names, &name);
                pos = start + 4;
            }
        }
    }

    SalvageOutcome {
        entries,
        skipped,
        skipped_names,
        via_local_headers: true,
    }
}

pub(crate) fn salvage_entries(
    source: &Path,
    limits: &AnalysisLimits,
) -> Result<SalvageOutcome, RepairError> {
    let bytes = read_source_bytes(source, limits)?;
    let central = salvage_via_central_directory(&bytes, limits);
    let central_ok = central
        .as_ref()
        .is_some_and(|o| has_workbook_part(&o.entries));
    if central_ok {
        return Ok(central.expect("central outcome checked"));
    }
    let local = salvage_via_local_headers(&bytes, limits);
    if has_workbook_part(&local.entries)
        || central
            .as_ref()
            .is_none_or(|c| local.entries.len() > c.entries.len())
    {
        return Ok(local);
    }
    match central {
        Some(outcome) => Ok(outcome),
        None => Ok(SalvageOutcome {
            entries: Vec::new(),
            skipped: 0,
            skipped_names: Vec::new(),
            via_local_headers: true,
        }),
    }
}

fn has_workbook_part(entries: &[(String, Vec<u8>)]) -> bool {
    entries
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("xl/workbook.xml"))
}

/// Create exclusively so a name collision can never truncate a source,
/// a concurrent repair, or a file reached through a symlink.
fn write_package(entries: &[(String, Vec<u8>)], dest: &Path) -> Result<(), RepairError> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(dest)
        .map_err(|e| RepairError::Io(sanitize_reason(&e.to_string())))?;
    let result = write_entries(entries, file);
    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

fn write_entries(entries: &[(String, Vec<u8>)], file: File) -> Result<(), RepairError> {
    let mut zip = ZipWriter::new(file);
    let options: SimpleFileOptions =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        zip.start_file(name.as_str(), options)
            .map_err(|e| RepairError::Io(sanitize_reason(&e.to_string())))?;
        zip.write_all(data)
            .map_err(|e| RepairError::Io(sanitize_reason(&e.to_string())))?;
    }
    zip.finish()
        .map_err(|e| RepairError::Io(sanitize_reason(&e.to_string())))?;
    Ok(())
}

/// Remove every self-closing XML element whose text mentions `needle`
/// (case-insensitive). Used only for the calcChain override/relationship.
fn remove_self_closing_mention(xml: &str, needle: &str) -> String {
    let needle_lower = needle.to_lowercase();
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    loop {
        let Some(lt) = rest.find('<') else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..lt]);
        let tail = &rest[lt..];
        let Some(end) = tail.find("/>") else {
            out.push_str(tail);
            break;
        };
        let element = &tail[..end + 2];
        if !element.to_lowercase().contains(&needle_lower) {
            out.push_str(element);
        }
        rest = &tail[end + 2..];
    }
    out
}

fn strip_calc_chain(entries: &mut Vec<(String, Vec<u8>)>) -> bool {
    let before = entries.len();
    entries.retain(|(name, _)| !name.eq_ignore_ascii_case("xl/calcChain.xml"));
    let removed = entries.len() != before;
    for (name, data) in entries.iter_mut() {
        if name.eq_ignore_ascii_case("[Content_Types].xml")
            || name.eq_ignore_ascii_case("xl/_rels/workbook.xml.rels")
        {
            let text = String::from_utf8_lossy(data).into_owned();
            let cleaned = remove_self_closing_mention(&text, "calcchain");
            if cleaned != text {
                *data = cleaned.into_bytes();
            }
        }
    }
    removed
}

/// Write recovered entries to a uniquely named temp `.xlsx` for the scan
/// fallback. Returns the path and what was recovered; caller must delete
/// the file. Returns None when nothing usable was recovered.
pub(crate) fn salvage_to_tempfile(
    source: &Path,
    limits: &AnalysisLimits,
) -> Option<(PathBuf, SalvageOutcome)> {
    let outcome = salvage_entries(source, limits).ok()?;
    if !has_workbook_part(&outcome.entries) {
        return None;
    }
    let path = temporary_package_path(&std::env::temp_dir());
    write_package(&outcome.entries, &path).ok()?;
    Some((path, outcome))
}

pub(crate) fn temporary_package_path(parent: &Path) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    parent.join(format!(
        ".gridloom-salvage-{}-{nanos}.xlsx",
        std::process::id()
    ))
}

/// Publish a finished sibling file. Callers own the temporary path and
/// must clean it up on failure. Never unlink an old copy before replacement.
pub(crate) fn publish_copy(tmp: &Path, dest: &Path, overwrite: bool) -> std::io::Result<()> {
    if overwrite {
        return std::fs::rename(tmp, dest);
    }

    // Linking creates the new name atomically, even if an unrelated writer
    // took it while we were building or validating the copy.
    match std::fs::hard_link(tmp, dest) {
        Ok(()) => std::fs::remove_file(tmp),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(err),
        // Some removable media and network volumes don't support hard
        // links. Reserve the name exclusively before renaming over it.
        Err(_) => publish_with_reservation(tmp, dest),
    }
}

fn publish_with_reservation(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    drop(File::create_new(dest)?);
    std::fs::rename(tmp, dest).inspect_err(|_| {
        let _ = std::fs::remove_file(dest);
    })
}

/// Add the `[Content_Types].xml` overrides Excel requires for the parts the
/// copy carries (worksheets, styles, shared strings). Salvaged packages
/// often lack them; calamine tolerates that, Excel does not. Idempotent.
/// Returns the addition count and the part names (capped, paths only).
fn ensure_content_type_overrides(entries: &mut [(String, Vec<u8>)]) -> (usize, Vec<String>) {
    const WORKSHEET: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
    const STYLES: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";
    const SHARED: &str =
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml";
    let Some(index) = entries
        .iter()
        .position(|(name, _)| name.eq_ignore_ascii_case("[Content_Types].xml"))
    else {
        return (0, Vec::new());
    };
    let Ok(text) = std::str::from_utf8(&entries[index].1) else {
        return (0, Vec::new());
    };
    let mut types = String::from(text);
    let mut added = 0usize;
    let mut names: Vec<String> = Vec::new();
    for (name, _) in entries.iter() {
        let lower = name.to_lowercase();
        let content_type = if lower == "xl/styles.xml" {
            STYLES
        } else if lower == "xl/sharedstrings.xml" {
            SHARED
        } else if lower.starts_with("xl/worksheets/sheet") && lower.ends_with(".xml") {
            WORKSHEET
        } else {
            continue;
        };
        let part = format!("PartName=\"/{lower}\"");
        if types.contains(&part) {
            continue;
        }
        let Some(cut) = types.rfind("</Types>") else {
            return (added, names);
        };
        types.insert_str(
            cut,
            &format!("<Override {part} ContentType=\"{content_type}\"/>"),
        );
        added += 1;
        if names.len() < MAX_SKIPPED_PART_NAMES {
            names.push(lower);
        }
    }
    if added > 0 {
        entries[index].1 = types.into_bytes();
    }
    (added, names)
}

/// Reading the sheet list alone misses absent parts and truncated cell data.
/// Stream cells to avoid materializing a large sparse worksheet.
fn validate_copy(path: &Path, limits: &AnalysisLimits) -> Result<usize, RepairError> {
    crate::archive::preflight_archive(path, limits).map_err(|_| RepairError::ValidationFailed)?;
    let mut workbook: Xlsx<_> = open_workbook(path).map_err(|_| RepairError::ValidationFailed)?;
    if workbook.sheets_metadata().len() > limits.max_sheets {
        return Err(RepairError::ValidationFailed);
    }
    let mut recovered = 0;
    for sheet in workbook.sheets_metadata().to_vec() {
        if sheet.typ != SheetType::WorkSheet {
            continue;
        }
        let mut reader = workbook
            .worksheet_cells_reader(&sheet.name)
            .map_err(|_| RepairError::ValidationFailed)?;
        while reader
            .next_cell()
            .map_err(|_| RepairError::ValidationFailed)?
            .is_some()
        {}
        recovered += 1;
    }
    if recovered == 0 {
        return Err(RepairError::ValidationFailed);
    }
    Ok(recovered)
}

/// Repair a damaged workbook into a NEW file at `dest`. The source is only
/// read. The copy is validated by opening it before it is put in place;
/// a failed validation leaves no destination file behind.
pub fn repair_workbook_copy(
    source: &Path,
    dest: &Path,
    limits: &AnalysisLimits,
    overwrite: bool,
) -> Result<RepairReport, RepairError> {
    if let (Ok(src_canon), Ok(dst_canon)) =
        (std::fs::canonicalize(source), std::fs::canonicalize(dest))
        && src_canon == dst_canon
    {
        return Err(RepairError::InvalidDestination(
            "destination is the source workbook; choose a different file".to_string(),
        ));
    }
    if dest.exists() && !overwrite {
        return Err(RepairError::DestinationExists(dest.to_path_buf()));
    }
    let parent = dest.parent().ok_or_else(|| {
        RepairError::InvalidDestination("destination has no parent folder".to_string())
    })?;
    if !parent.is_dir() {
        return Err(RepairError::InvalidDestination(
            "destination folder does not exist".to_string(),
        ));
    }

    let mut outcome = salvage_entries(source, limits)?;
    if outcome.entries.is_empty() || !has_workbook_part(&outcome.entries) {
        return Err(RepairError::NoRecoverableEntries);
    }
    let styles_preserved = outcome
        .entries
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("xl/styles.xml"));
    let shared_strings_preserved = outcome
        .entries
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("xl/sharedStrings.xml"));
    let removed_calc_chain = strip_calc_chain(&mut outcome.entries);
    let (content_type_overrides_added, override_names) =
        ensure_content_type_overrides(&mut outcome.entries);
    let entries_copied = outcome.entries.len();
    let entries_skipped = outcome.skipped;
    let via_local = outcome.via_local_headers;

    let tmp = temporary_package_path(parent);
    write_package(&outcome.entries, &tmp)?;
    let build = (|| -> Result<usize, RepairError> {
        let sheets = validate_copy(&tmp, limits)?;
        publish_copy(&tmp, dest, overwrite).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                RepairError::DestinationExists(dest.to_path_buf())
            } else {
                RepairError::Io(sanitize_reason(&e.to_string()))
            }
        })?;
        Ok(sheets)
    })();
    let sheets_recovered = match build {
        Ok(n) => n,
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    };

    Ok(RepairReport {
        entries_copied,
        entries_skipped,
        skipped_part_names: outcome.skipped_names,
        skipped_parts_total: entries_skipped,
        content_type_overrides_added,
        content_type_override_part_names: override_names,
        removed_calc_chain,
        sheets_recovered,
        recovered_from_local_headers: via_local,
        styles_preserved,
        shared_strings_preserved,
        remaining_findings: recheck_findings(dest),
    })
}

/// Re-scan the finished copy alone in a scratch folder and count its
/// findings, so the report can say how usable the copy is as a number.
/// Best-effort: any failure (including an unreadable scratch dir) yields
/// None and never fails the repair. The scratch copy is deleted.
fn recheck_findings(dest: &Path) -> Option<usize> {
    use crate::limits::ScanLimits;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("gridloom-recheck-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let result = (|| -> Option<usize> {
        let name = dest.file_name()?;
        std::fs::copy(dest, dir.join(name)).ok()?;
        let report = crate::scan::scan_directory(&dir, &ScanLimits::default()).ok()?;
        Some(report.totals.findings_total)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{GridValue, SheetGrid, WorkbookGrid, write_workbook_copy};
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gridloom-repair-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn sample_workbook(dir: &Path) -> PathBuf {
        let grid = WorkbookGrid {
            sheets: vec![SheetGrid {
                name: "Data".to_string(),
                rows: vec![
                    vec![GridValue::Text("hello".to_string()), GridValue::Number(3.0)],
                    vec![
                        GridValue::Formula {
                            src: "SUM(B1:B1)".to_string(),
                            cached: None,
                        },
                        GridValue::Bool(true),
                    ],
                ],
                ..SheetGrid::default()
            }],
            truncated: false,
        };
        let path = dir.join("sample.xlsx");
        write_workbook_copy(&grid, &path, false).expect("write sample");
        path
    }

    #[test]
    fn repair_never_uses_the_source_as_its_temporary_file() {
        let dir = temp_dir("source-collision");
        let src = dir.join("fixed.gridloom-tmp.xlsx");
        std::fs::rename(sample_workbook(&dir), &src).expect("name source");
        let original = std::fs::read(&src).expect("source bytes");
        let dest = dir.join("fixed.xlsx");
        repair_workbook_copy(&src, &dest, &AnalysisLimits::default(), false).expect("repair copy");
        assert_eq!(std::fs::read(&src).expect("source must remain"), original);
        assert!(dest.is_file());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_worksheet_cannot_replace_a_previous_copy() {
        let dir = temp_dir("invalid-sheet");
        let limits = AnalysisLimits::default();
        let dest = sample_workbook(&dir);
        let original = std::fs::read(&dest).expect("previous copy");
        let mut package = salvage_entries(&dest, &limits).expect("sample entries");
        let sheet = package
            .entries
            .iter_mut()
            .find(|(name, _)| name == "xl/worksheets/sheet1.xml")
            .expect("worksheet");
        sheet.1 = b"<worksheet><sheetData><row><c r=\"A1\"><v>1</v></c>".to_vec();
        let damaged = dir.join("damaged.xlsx");
        write_package(&package.entries, &damaged).expect("write partial worksheet");
        assert_eq!(
            repair_workbook_copy(&damaged, &dest, &limits, true),
            Err(RepairError::ValidationFailed)
        );
        assert_eq!(std::fs::read(&dest).unwrap(), original);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn repair_refuses_dangling_symlink_destination_without_overwrite() {
        let dir = temp_dir("dangling-destination");
        let src = sample_workbook(&dir);
        let dest = dir.join("copy.xlsx");
        let missing = dir.join("missing.xlsx");
        std::os::unix::fs::symlink(&missing, &dest).unwrap();
        assert_eq!(
            repair_workbook_copy(&src, &dest, &AnalysisLimits::default(), false),
            Err(RepairError::DestinationExists(dest.clone()))
        );
        assert_eq!(std::fs::read_link(&dest).unwrap(), missing);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reservation_fallback_preserves_existing_files_and_cleans_up_failed_writes() {
        let dir = temp_dir("reservation");
        let tmp = dir.join("ready.xlsx");
        let dest = dir.join("copy.xlsx");
        assert!(publish_with_reservation(&tmp, &dest).is_err());
        assert!(!dest.exists());

        std::fs::write(&tmp, b"first").unwrap();
        publish_with_reservation(&tmp, &dest).expect("publish without hard links");
        assert!(!tmp.exists());
        std::fs::write(&tmp, b"second").unwrap();
        assert_eq!(
            publish_with_reservation(&tmp, &dest).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&dest).unwrap(), b"first");
        publish_copy(&tmp, &dest, true).expect("confirmed replacement");
        assert_eq!(std::fs::read(&dest).unwrap(), b"second");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repair_recovers_truncated_package() {
        let dir = temp_dir("truncated");
        let src = sample_workbook(&dir);
        let bytes = std::fs::read(&src).expect("read sample");
        let cut = dir.join("cut.xlsx");
        std::fs::write(&cut, &bytes[..bytes.len() - 120]).expect("write cut");
        let dest = dir.join("fixed.xlsx");
        let report = repair_workbook_copy(&cut, &dest, &AnalysisLimits::default(), false)
            .expect("repair truncated");
        assert!(report.entries_copied >= 4, "report: {report:?}");
        assert!(report.sheets_recovered >= 1);
        assert!(report.styles_preserved, "report: {report:?}");
        assert!(report.remaining_findings.is_some(), "report: {report:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repair_strips_calc_chain_and_references() {
        let dir = temp_dir("calcchain");
        let src = sample_workbook(&dir);
        let limits = AnalysisLimits::default();
        let mut outcome = salvage_entries(&src, &limits).expect("salvage sample");
        outcome
            .entries
            .push(("xl/calcChain.xml".to_string(), b"<calcChain/>".to_vec()));
        for (name, data) in outcome.entries.iter_mut() {
            if name == "[Content_Types].xml" {
                let text = String::from_utf8_lossy(data).replace(
                    "</Types>",
                    "<Override PartName=\"/xl/calcChain.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml\"/></Types>",
                );
                *data = text.into_bytes();
            }
            if name == "xl/_rels/workbook.xml.rels" {
                let text = String::from_utf8_lossy(data).replace(
                    "</Relationships>",
                    "<Relationship Id=\"rId99\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain\" Target=\"calcChain.xml\"/></Relationships>",
                );
                *data = text.into_bytes();
            }
        }
        let with_chain = dir.join("with_chain.xlsx");
        write_package(&outcome.entries, &with_chain).expect("write with calcChain");
        let dest = dir.join("clean.xlsx");
        let report = repair_workbook_copy(&with_chain, &dest, &limits, false)
            .expect("repair calcChain package");
        assert!(report.removed_calc_chain);
        let cleaned = salvage_entries(&dest, &limits).expect("salvage cleaned");
        assert!(
            cleaned
                .entries
                .iter()
                .all(|(n, _)| !n.eq_ignore_ascii_case("xl/calcChain.xml"))
        );
        for (name, data) in &cleaned.entries {
            if name == "[Content_Types].xml" || name == "xl/_rels/workbook.xml.rels" {
                assert!(
                    !String::from_utf8_lossy(data)
                        .to_lowercase()
                        .contains("calcchain"),
                    "calcChain reference left in {name}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspection_recovers_truncated_package_as_partial() {
        use crate::workbook::{ExtractionWarning, inspect_workbook};
        let dir = temp_dir("inspect_recovery");
        let src = sample_workbook(&dir);
        let bytes = std::fs::read(&src).expect("read sample");
        let cut = dir.join("cut.xlsx");
        std::fs::write(&cut, &bytes[..bytes.len() - 120]).expect("write cut");
        let inspection =
            inspect_workbook(&cut, &AnalysisLimits::default()).expect("recovered inspection");
        assert!(
            inspection
                .warnings
                .iter()
                .any(|w| matches!(w, ExtractionWarning::ArchiveRecovered { .. })),
            "warnings: {:?}",
            inspection.warnings
        );
        assert_eq!(inspection.size_bytes as usize, bytes.len() - 120);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repair_rejects_garbage_and_existing_destination() {
        let dir = temp_dir("garbage");
        let src = dir.join("garbage.xlsx");
        std::fs::write(&src, b"PK\x03\x04this is not a valid workbook package")
            .expect("write garbage");
        let dest = dir.join("out.xlsx");
        assert_eq!(
            repair_workbook_copy(&src, &dest, &AnalysisLimits::default(), false),
            Err(RepairError::NoRecoverableEntries)
        );
        let good = sample_workbook(&dir);
        std::fs::write(&dest, b"occupied").expect("occupy dest");
        assert!(matches!(
            repair_workbook_copy(&good, &dest, &AnalysisLimits::default(), false),
            Err(RepairError::DestinationExists(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
