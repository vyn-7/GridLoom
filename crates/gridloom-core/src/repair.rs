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

use calamine::{Reader, open_workbook_auto};
use zip::ZipArchive;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::limits::AnalysisLimits;
use crate::text::sanitize_reason;

/// Outcome of a successful repair copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairReport {
    /// Package entries written into the repaired copy.
    pub entries_copied: usize,
    /// Entries present in the source that could not be recovered.
    pub entries_skipped: usize,
    /// Whether a stale calcChain part (and its references) was removed.
    pub removed_calc_chain: bool,
    /// Sheets the validated copy opens with.
    pub sheets_recovered: usize,
    /// True when recovery scanned local file headers because the central
    /// directory was unusable.
    pub recovered_from_local_headers: bool,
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
                "the rebuilt copy did not open as a workbook, so nothing was saved"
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
    pub via_local_headers: bool,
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
            _ => skipped += 1,
        }
    }
    Some(SalvageOutcome {
        entries,
        skipped,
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
                }
                pos = end.max(start + 4);
            }
            None => {
                skipped += 1;
                pos = start + 4;
            }
        }
    }

    SalvageOutcome {
        entries,
        skipped,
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
            via_local_headers: true,
        }),
    }
}

fn has_workbook_part(entries: &[(String, Vec<u8>)]) -> bool {
    entries
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("xl/workbook.xml"))
}

/// Write recovered entries as a fresh ZIP package at `dest`.
pub(crate) fn write_package(entries: &[(String, Vec<u8>)], dest: &Path) -> Result<(), RepairError> {
    let file = File::create(dest).map_err(|e| RepairError::Io(sanitize_reason(&e.to_string())))?;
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
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "gridloom-salvage-{}-{nanos}.xlsx",
        std::process::id()
    ));
    write_package(&outcome.entries, &path).ok()?;
    Some((path, outcome))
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
    let removed_calc_chain = strip_calc_chain(&mut outcome.entries);
    let entries_copied = outcome.entries.len();
    let entries_skipped = outcome.skipped;
    let via_local = outcome.via_local_headers;

    let tmp = dest.with_extension("gridloom-tmp.xlsx");
    let build = (|| -> Result<usize, RepairError> {
        write_package(&outcome.entries, &tmp)?;
        let sheets = open_workbook_auto(&tmp)
            .map(|wb: calamine::Sheets<_>| wb.sheets_metadata().len())
            .map_err(|_| RepairError::ValidationFailed)?;
        if sheets == 0 {
            return Err(RepairError::ValidationFailed);
        }
        Ok(sheets)
    })();
    let sheets_recovered = match build {
        Ok(n) => n,
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    };
    if dest.exists() && overwrite {
        std::fs::remove_file(dest).map_err(|e| RepairError::Io(sanitize_reason(&e.to_string())))?;
    }
    std::fs::rename(&tmp, dest).map_err(|e| RepairError::Io(sanitize_reason(&e.to_string())))?;

    Ok(RepairReport {
        entries_copied,
        entries_skipped,
        removed_calc_chain,
        sheets_recovered,
        recovered_from_local_headers: via_local,
    })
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
            }],
            truncated: false,
        };
        let path = dir.join("sample.xlsx");
        write_workbook_copy(&grid, &path, false).expect("write sample");
        path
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
