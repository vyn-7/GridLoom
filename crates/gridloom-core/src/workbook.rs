//! Read-only workbook metadata extraction built on `calamine` 0.40.
//!
//! The adapter opens supported `.xlsx` and `.xlsm` files exclusively for
//! reading. It extracts sheet names/visibility, defined names, formula text,
//! and VBA module names. It does not evaluate formulas, run macros, activate
//! links, or write to the source file.
//!
//! Formula text is returned in memory for the current inspection only. Callers
//! must not persist it by default (see `SECURITY.md`).

use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use calamine::{Reader, SheetType, SheetVisible, Sheets, open_workbook_auto};
use serde::Serialize;
use zip::ZipArchive;

use crate::archive::{ArchiveError, VbaPreflight, preflight_archive};
use crate::limits::AnalysisLimits;
use crate::text::sanitize_reason;

/// Workbook container recognised by the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    Xlsx,
    Xlsm,
}

impl SourceFormat {
    /// Detect the supported format from a file extension.
    ///
    /// Extension matching is case-insensitive. A file with an unsupported
    /// extension is rejected rather than guessed at; a file with a supported
    /// extension whose bytes are not a valid package fails at parse time.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "xlsx" => Some(Self::Xlsx),
            "xlsm" => Some(Self::Xlsm),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Xlsx => "xlsx",
            Self::Xlsm => "xlsm",
        }
    }
}

/// Visibility of a sheet, mirroring the OOXML sheet state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetVisibility {
    Visible,
    Hidden,
    VeryHidden,
}

/// Kind of sheet entry reported by the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetKind {
    WorkSheet,
    ChartSheet,
    MacroSheet,
    DialogSheet,
    Vba,
}

/// One sheet entry with its worksheet-level facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetInfo {
    pub name: String,
    pub kind: SheetKind,
    pub visibility: SheetVisibility,
    /// Number of formula cells found on this sheet. Always zero for sheet
    /// kinds that do not carry worksheet formulas.
    pub formula_count: usize,
}

/// A name defined at workbook level.
///
/// `calamine` 0.40 exposes the name and its definition text but not the
/// `localSheetId`, so sheet-scoped names cannot be distinguished here. This is
/// recorded as a coverage limitation rather than guessed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinedName {
    pub name: String,
    pub definition: String,
}

/// A formula cell address. Rows and columns are 1-based and ready for display
/// (`row == 1`, `column == 1` is `A1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellAddress {
    pub row: u32,
    pub column: u32,
}

impl CellAddress {
    /// Convert a 1-based column number to its spreadsheet letters.
    pub fn column_letters(&self) -> String {
        let mut n = self.column;
        let mut out = String::new();
        while n > 0 {
            let rem = ((n - 1) % 26) as u8;
            out.insert(0, (b'A' + rem) as char);
            n = (n - 1) / 26;
        }
        out
    }

    /// A1-style label, for example `B12`.
    pub fn a1(&self) -> String {
        format!("{}{}", self.column_letters(), self.row)
    }
}

/// One formula cell. The text is untrusted workbook content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaCell {
    pub sheet: String,
    pub address: CellAddress,
    pub formula: String,
}

/// VBA project presence and module names. Module source is deliberately not
/// extracted or stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VbaProjectInfo {
    pub module_names: Vec<String>,
    pub module_count: usize,
}

/// Static feature inventory counted from package parts and worksheet XML.
///
/// Every count is a bounded, best-effort static count: elements are counted
/// by tag local name in worksheet parts, and package features are counted by
/// part path. Nothing is evaluated, validated, or interpreted — a nonzero
/// count only proves that matching parts or elements are present. When
/// `inventory_truncated` is true the counts may be lower bounds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkbookFeatures {
    /// `cfRule` elements counted across worksheet XML parts.
    pub conditional_formatting_rules: usize,
    /// `dataValidation` elements counted across worksheet XML parts. The
    /// `dataValidations` wrapper element is not counted.
    pub data_validations: usize,
    /// ListObject parts (`xl/tables/*.xml`) present in the package.
    pub tables: usize,
    /// Pivot cache definition parts
    /// (`xl/pivotCache/pivotCacheDefinition*.xml`) present in the package.
    pub pivot_cache_count: usize,
    /// `mergeCell` elements counted across worksheet XML parts. The
    /// `mergeCells` wrapper element is not counted.
    pub merged_cell_count: usize,
    /// True when a comment part (`xl/comments*.xml`, `xl/comments/*.xml`,
    /// or `xl/threadedComments/*.xml`) is present. Comment content is
    /// never read.
    pub comments_present: bool,
    /// Chart parts (`xl/charts/*.xml`) present in the package.
    pub charts_count: usize,
    /// Media parts (`xl/media/*`) present in the package.
    pub images_count: usize,
    /// Drawing parts (`xl/drawings/*.xml` and `*.vml`) present.
    pub drawings_count: usize,
    /// True when the inventory scan stopped early (per-part or total byte
    /// cap, entry cap, or an unreadable part), so counts may be incomplete.
    pub inventory_truncated: bool,
}

/// Non-fatal coverage problems encountered while reading a workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractionWarning {
    SheetsTruncated {
        limit: usize,
    },
    FormulasTruncated {
        limit: usize,
    },
    DefinedNamesTruncated {
        limit: usize,
    },
    VbaModulesTruncated {
        limit: usize,
    },
    /// A formula exceeded the configured length limit and its text was
    /// dropped. The location is still reported so the cell remains visible.
    FormulaTooLong {
        sheet: String,
        address: CellAddress,
        chars: usize,
    },
    /// Reading formulas for a sheet failed. The sheet remains in the result.
    SheetFormulaReadFailed {
        sheet: String,
        reason: String,
    },
    /// The reader reported a VBA error (for example a truncated project).
    VbaReadFailed {
        reason: String,
    },
    /// The VBA project entry exceeded the preflight size cap, so it was not
    /// handed to the reader. Module names are unavailable; presence is not
    /// inferred from a rejected entry.
    VbaProjectTooLarge {
        limit_bytes: u64,
    },
    /// The ZIP container was damaged and could not be opened directly.
    /// Readable entries were rebuilt into a temporary package and the
    /// workbook was inspected from there. Counts are package entries
    /// recovered and entries skipped during the rebuild.
    ArchiveRecovered {
        entries: usize,
        skipped: usize,
    },
    /// The static feature inventory scan stopped at a byte cap, so the
    /// feature counts in the result may be lower bounds.
    FeatureInventoryTruncated {
        limit_bytes: usize,
    },
}

/// Complete in-memory inspection result for one workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkbookInspection {
    pub format: SourceFormat,
    pub size_bytes: u64,
    pub sheets: Vec<SheetInfo>,
    pub defined_names: Vec<DefinedName>,
    pub formulas: Vec<FormulaCell>,
    pub vba: Option<VbaProjectInfo>,
    /// Static, bounded counts of workbook features. Presence only; the
    /// features themselves are never evaluated or validated.
    pub features: WorkbookFeatures,
    pub warnings: Vec<ExtractionWarning>,
}

impl WorkbookInspection {
    /// Total number of formula cells included in the result.
    pub fn formula_count(&self) -> usize {
        self.formulas.len()
    }

    /// Number of sheets with any non-visible state.
    pub fn hidden_sheet_count(&self) -> usize {
        self.sheets
            .iter()
            .filter(|s| s.visibility != SheetVisibility::Visible)
            .count()
    }
}

/// Fatal inspection errors. Messages are short and do not include raw workbook
/// content, formulas, or VBA source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkbookError {
    UnsupportedFormat {
        path: PathBuf,
    },
    FileTooLarge {
        size_bytes: u64,
        limit_bytes: u64,
    },
    NotAFile {
        path: PathBuf,
    },
    Io {
        path: PathBuf,
        message: String,
    },
    ReadFailed {
        path: PathBuf,
        message: String,
    },
    /// The archive crossed a configured preflight resource limit.
    ArchiveLimit {
        path: PathBuf,
        message: String,
    },
}

impl fmt::Display for WorkbookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat { path } => {
                write!(f, "unsupported file format: {}", path.display())
            }
            Self::FileTooLarge {
                size_bytes,
                limit_bytes,
            } => write!(
                f,
                "file is {size_bytes} bytes, above the {limit_bytes}-byte limit"
            ),
            Self::NotAFile { path } => write!(f, "not a regular file: {}", path.display()),
            Self::Io { path, message } => {
                write!(f, "could not read {}: {message}", path.display())
            }
            Self::ReadFailed { path, message } => {
                write!(f, "could not parse {}: {message}", path.display())
            }
            Self::ArchiveLimit { path, message } => {
                write!(f, "archive limit reached for {}: {message}", path.display())
            }
        }
    }
}

impl std::error::Error for WorkbookError {}

/// Inspect one supported workbook file without modifying it.
///
/// The file is opened read-only. Parsing never executes workbook content.
pub fn inspect_workbook(
    path: &Path,
    limits: &AnalysisLimits,
) -> Result<WorkbookInspection, WorkbookError> {
    inspect_inner(path, limits, true)
}

/// Inspection with an optional damaged-archive fallback. When the package
/// cannot be opened directly, readable ZIP entries are rebuilt into a
/// temporary package (see `repair`) and inspected from there exactly once;
/// the source file is never modified and the temp file is deleted.
fn inspect_inner(
    path: &Path,
    limits: &AnalysisLimits,
    allow_salvage: bool,
) -> Result<WorkbookInspection, WorkbookError> {
    let format = SourceFormat::from_path(path).ok_or_else(|| WorkbookError::UnsupportedFormat {
        path: path.to_path_buf(),
    })?;

    let metadata = fs::metadata(path).map_err(|err| WorkbookError::Io {
        path: path.to_path_buf(),
        message: sanitize_reason(&err.to_string()),
    })?;
    if !metadata.is_file() {
        return Err(WorkbookError::NotAFile {
            path: path.to_path_buf(),
        });
    }
    if metadata.len() > limits.max_file_bytes {
        return Err(WorkbookError::FileTooLarge {
            size_bytes: metadata.len(),
            limit_bytes: limits.max_file_bytes,
        });
    }

    // Archive preflight ------------------------------------------------------
    // Run before calamine opens the package so entry-count and declared-size
    // limits are checked first, and so the VBA entry is decompressed to a sink
    // under a hard cap before calamine's unbounded reader can see it.
    let preflight = match preflight_archive(path, limits) {
        Ok(preflight) => preflight,
        Err(ArchiveError::ReadFailed { reason }) => {
            let original = WorkbookError::ReadFailed {
                path: path.to_path_buf(),
                message: reason,
            };
            return salvage_fallback(path, limits, allow_salvage, original, metadata.len());
        }
        Err(other) => {
            return Err(WorkbookError::ArchiveLimit {
                path: path.to_path_buf(),
                message: other.to_string(),
            });
        }
    };

    let mut workbook: Sheets<_> = match open_workbook_auto(path) {
        Ok(workbook) => workbook,
        Err(err) => {
            let original = WorkbookError::ReadFailed {
                path: path.to_path_buf(),
                message: sanitize_reason(&err.to_string()),
            };
            return salvage_fallback(path, limits, allow_salvage, original, metadata.len());
        }
    };

    let mut warnings = Vec::new();

    // Sheets -----------------------------------------------------------------
    let metadata_sheets = workbook.sheets_metadata().to_vec();
    let sheets_truncated = metadata_sheets.len() > limits.max_sheets;
    if sheets_truncated {
        warnings.push(ExtractionWarning::SheetsTruncated {
            limit: limits.max_sheets,
        });
    }

    let mut sheets: Vec<SheetInfo> = Vec::new();
    for sheet in metadata_sheets.iter().take(limits.max_sheets) {
        sheets.push(SheetInfo {
            name: sheet.name.clone(),
            kind: map_sheet_kind(sheet.typ),
            visibility: map_visibility(sheet.visible),
            formula_count: 0,
        });
    }

    // Defined names ----------------------------------------------------------
    let defined_names = workbook.defined_names();
    let names_truncated = defined_names.len() > limits.max_defined_names;
    if names_truncated {
        warnings.push(ExtractionWarning::DefinedNamesTruncated {
            limit: limits.max_defined_names,
        });
    }
    let defined_names: Vec<DefinedName> = defined_names
        .iter()
        .take(limits.max_defined_names)
        .map(|(name, definition)| DefinedName {
            name: name.clone(),
            definition: definition.clone(),
        })
        .collect();

    // Formulas ---------------------------------------------------------------
    let mut formulas = Vec::new();
    let mut formula_limit_hit = false;

    for (index, sheet) in metadata_sheets.iter().take(limits.max_sheets).enumerate() {
        if sheet.typ != SheetType::WorkSheet {
            continue;
        }
        let formula_range = match workbook.worksheet_formula(&sheet.name) {
            Ok(range) => range,
            Err(err) => {
                warnings.push(ExtractionWarning::SheetFormulaReadFailed {
                    sheet: sheet.name.clone(),
                    reason: sanitize_reason(&err.to_string()),
                });
                continue;
            }
        };

        let (start_row, start_col) = formula_range.start().unwrap_or((0, 0));
        let mut sheet_formula_count = 0usize;

        'cells: for (row_offset, row) in formula_range.rows().enumerate() {
            for (col_offset, text) in row.iter().enumerate() {
                if text.is_empty() {
                    continue;
                }
                let address = CellAddress {
                    row: start_row + row_offset as u32 + 1,
                    column: start_col + col_offset as u32 + 1,
                };
                if text.chars().count() > limits.max_formula_chars {
                    warnings.push(ExtractionWarning::FormulaTooLong {
                        sheet: sheet.name.clone(),
                        address,
                        chars: text.chars().count(),
                    });
                    continue;
                }
                if formulas.len() >= limits.max_formulas {
                    formula_limit_hit = true;
                    break 'cells;
                }
                formulas.push(FormulaCell {
                    sheet: sheet.name.clone(),
                    address,
                    formula: text.clone(),
                });
                sheet_formula_count += 1;
            }
        }

        sheets[index].formula_count = sheet_formula_count;
        if formula_limit_hit {
            break;
        }
    }

    if formula_limit_hit {
        warnings.push(ExtractionWarning::FormulasTruncated {
            limit: limits.max_formulas,
        });
    }

    // VBA --------------------------------------------------------------------
    let vba = match preflight.vba {
        VbaPreflight::Absent => None,
        VbaPreflight::TooLarge { limit_bytes } => {
            warnings.push(ExtractionWarning::VbaProjectTooLarge { limit_bytes });
            None
        }
        VbaPreflight::ReadFailed { reason } => {
            warnings.push(ExtractionWarning::VbaReadFailed { reason });
            None
        }
        VbaPreflight::Present { .. } => match workbook.vba_project() {
            Ok(None) => None,
            Ok(Some(project)) => {
                let names = project.get_module_names();
                let truncated = names.len() > limits.max_vba_modules;
                if truncated {
                    warnings.push(ExtractionWarning::VbaModulesTruncated {
                        limit: limits.max_vba_modules,
                    });
                }
                let module_names: Vec<String> = names
                    .iter()
                    .take(limits.max_vba_modules)
                    .map(|name| (*name).to_string())
                    .collect();
                Some(VbaProjectInfo {
                    module_count: names.len(),
                    module_names,
                })
            }
            Err(err) => {
                warnings.push(ExtractionWarning::VbaReadFailed {
                    reason: sanitize_reason(&err.to_string()),
                });
                None
            }
        },
    };

    // Static feature inventory ---------------------------------------------
    // Best-effort and bounded (see `inventory_features`); the file is only
    // re-read, never modified, and worksheet XML is scanned for element
    // names only — rule bodies, ranges, and contents are not retained.
    let features = inventory_features(path, limits);
    if features.inventory_truncated {
        warnings.push(ExtractionWarning::FeatureInventoryTruncated {
            limit_bytes: MAX_FEATURE_SCAN_PART_BYTES,
        });
    }

    Ok(WorkbookInspection {
        format,
        size_bytes: metadata.len(),
        sheets,
        defined_names,
        formulas,
        vba,
        features,
        warnings,
    })
}

/// Try to inspect a damaged package from a rebuilt temporary copy.
/// On any failure the original error is returned unchanged.
fn salvage_fallback(
    path: &Path,
    limits: &AnalysisLimits,
    allow_salvage: bool,
    original: WorkbookError,
    size_bytes: u64,
) -> Result<WorkbookInspection, WorkbookError> {
    if !allow_salvage {
        return Err(original);
    }
    let Some((temp_path, outcome)) = crate::repair::salvage_to_tempfile(path, limits) else {
        return Err(original);
    };
    let result = inspect_inner(&temp_path, limits, false);
    let _ = fs::remove_file(&temp_path);
    match result {
        Ok(mut inspection) => {
            inspection.size_bytes = size_bytes;
            inspection
                .warnings
                .push(ExtractionWarning::ArchiveRecovered {
                    entries: outcome.entries.len(),
                    skipped: outcome.skipped,
                });
            Ok(inspection)
        }
        Err(_) => Err(original),
    }
}

fn map_sheet_kind(kind: SheetType) -> SheetKind {
    match kind {
        SheetType::WorkSheet => SheetKind::WorkSheet,
        SheetType::ChartSheet => SheetKind::ChartSheet,
        SheetType::MacroSheet => SheetKind::MacroSheet,
        SheetType::DialogSheet => SheetKind::DialogSheet,
        SheetType::Vba => SheetKind::Vba,
    }
}

fn map_visibility(visibility: SheetVisible) -> SheetVisibility {
    match visibility {
        SheetVisible::Visible => SheetVisibility::Visible,
        SheetVisible::Hidden => SheetVisibility::Hidden,
        SheetVisible::VeryHidden => SheetVisibility::VeryHidden,
    }
}

/// Per-part byte cap for the static feature inventory scan. Worksheet parts
/// larger than this are counted from their first bytes only and the
/// inventory is marked truncated. This mirrors the VBA preflight cap in
/// `archive.rs`; it is a constant here rather than an `AnalysisLimits`
/// field so existing limit handling is unchanged.
const MAX_FEATURE_SCAN_PART_BYTES: usize = 16 * 1024 * 1024;

/// Count static workbook features from package parts and worksheet XML.
///
/// Best-effort by design: any failure to open or read the container yields
/// an empty inventory marked truncated instead of failing the inspection.
/// The scan never extracts parts to disk and retains no part contents
/// beyond the current worksheet part being counted. Entry iteration is
/// bounded by `limits.max_archive_entries`, each part read by
/// `MAX_FEATURE_SCAN_PART_BYTES`, and the total scanned bytes by
/// `limits.max_archive_uncompressed_bytes`.
fn inventory_features(path: &Path, limits: &AnalysisLimits) -> WorkbookFeatures {
    inventory_features_with_cap(path, limits, MAX_FEATURE_SCAN_PART_BYTES)
}

fn inventory_features_with_cap(
    path: &Path,
    limits: &AnalysisLimits,
    per_part_cap: usize,
) -> WorkbookFeatures {
    let mut features = WorkbookFeatures::default();
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(_) => {
            features.inventory_truncated = true;
            return features;
        }
    };
    let mut archive = match ZipArchive::new(file) {
        Ok(archive) => archive,
        Err(_) => {
            features.inventory_truncated = true;
            return features;
        }
    };

    let entry_total = archive.len();
    if entry_total > limits.max_archive_entries {
        features.inventory_truncated = true;
    }
    let entries_to_scan = entry_total.min(limits.max_archive_entries);
    let mut total_scanned: u64 = 0;

    for index in 0..entries_to_scan {
        let raw_name = {
            let entry = match archive.by_index_raw(index) {
                Ok(entry) => entry,
                Err(_) => {
                    features.inventory_truncated = true;
                    continue;
                }
            };
            entry.name_raw().to_vec()
        };
        let name = String::from_utf8_lossy(&raw_name).replace('\\', "/");
        let normalized = name.trim_start_matches('/').to_lowercase();
        if normalized.is_empty() || normalized.ends_with('/') {
            continue;
        }

        if is_table_part(&normalized) {
            features.tables = features.tables.saturating_add(1);
        }
        if is_pivot_cache_definition_part(&normalized) {
            features.pivot_cache_count = features.pivot_cache_count.saturating_add(1);
        }
        if is_chart_part(&normalized) {
            features.charts_count = features.charts_count.saturating_add(1);
        }
        if is_drawing_part(&normalized) {
            features.drawings_count = features.drawings_count.saturating_add(1);
        }
        if is_image_part(&normalized) {
            features.images_count = features.images_count.saturating_add(1);
        }
        if is_comment_part(&normalized) {
            features.comments_present = true;
        }

        if !is_worksheet_part(&normalized) {
            continue;
        }
        if total_scanned >= limits.max_archive_uncompressed_bytes {
            features.inventory_truncated = true;
            continue;
        }
        let remaining = (limits.max_archive_uncompressed_bytes - total_scanned) as usize;
        let cap = per_part_cap.min(remaining);
        let mut data = Vec::new();
        let read = {
            match archive.by_index(index) {
                Ok(mut entry) => entry
                    .by_ref()
                    .take((cap as u64).saturating_add(1))
                    .read_to_end(&mut data),
                Err(err) => Err(err.into()),
            }
        };
        match read {
            Ok(_) if data.len() <= cap => {
                total_scanned = total_scanned.saturating_add(data.len() as u64);
                count_worksheet_elements(&data, &mut features);
            }
            Ok(_) => {
                // Count the capped prefix; the inventory is a lower bound.
                features.inventory_truncated = true;
                total_scanned = total_scanned.saturating_add(cap as u64);
                count_worksheet_elements(&data[..cap.min(data.len())], &mut features);
            }
            Err(_) => {
                features.inventory_truncated = true;
            }
        }
    }

    features
}

/// True when `name` (already lowercased, `/`-separated, no leading slash)
/// is `<prefix><rest>` with a non-empty `rest` containing no further `/`.
fn is_direct_child(name: &str, prefix: &str) -> bool {
    match name.strip_prefix(prefix) {
        Some(rest) => !rest.is_empty() && !rest.contains('/'),
        None => false,
    }
}

fn is_worksheet_part(name: &str) -> bool {
    is_direct_child(name, "xl/worksheets/") && name.ends_with(".xml")
}

fn is_table_part(name: &str) -> bool {
    is_direct_child(name, "xl/tables/") && name.ends_with(".xml")
}

fn is_pivot_cache_definition_part(name: &str) -> bool {
    match name.strip_prefix("xl/pivotcache/") {
        Some(rest) => {
            !rest.is_empty()
                && !rest.contains('/')
                && rest.starts_with("pivotcachedefinition")
                && rest.ends_with(".xml")
        }
        None => false,
    }
}

fn is_chart_part(name: &str) -> bool {
    is_direct_child(name, "xl/charts/") && name.ends_with(".xml")
}

fn is_drawing_part(name: &str) -> bool {
    is_direct_child(name, "xl/drawings/") && (name.ends_with(".xml") || name.ends_with(".vml"))
}

fn is_image_part(name: &str) -> bool {
    match name.strip_prefix("xl/media/") {
        Some(rest) => !rest.is_empty(),
        None => false,
    }
}

fn is_comment_part(name: &str) -> bool {
    // Legacy parts such as `xl/comments1.xml`, folder-style variants, and
    // threaded-comment parts. Only the path is inspected; contents are
    // never read.
    (is_direct_child(name, "xl/")
        && name
            .strip_prefix("xl/")
            .is_some_and(|rest| rest.starts_with("comments") && rest.ends_with(".xml")))
        || (name.starts_with("xl/comments/") && name.ends_with(".xml"))
        || (name.starts_with("xl/threadedcomments/") && name.ends_with(".xml"))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Count `cfRule`, `dataValidation`, and `mergeCell` start tags in one
/// worksheet XML part by local name. Wrapper elements (`conditionalFormatting`,
/// `dataValidations`, `mergeCells`), closing tags, comments, CDATA, and
/// processing instructions are not counted. Tag text and attribute values
/// are skipped, never retained.
fn count_worksheet_elements(xml: &[u8], features: &mut WorkbookFeatures) {
    let mut i = 0usize;
    while i < xml.len() {
        let Some(rel) = xml[i..].iter().position(|&b| b == b'<') else {
            break;
        };
        i += rel;
        let rest = &xml[i..];

        // Skip constructs whose `<` does not open a countable element.
        let skip_to = if rest.starts_with(b"<!--") {
            find_subslice(&xml[i + 4.min(rest.len())..], b"-->").map(|p| i + 4 + p + 3)
        } else if rest.starts_with(b"<![CDATA[") {
            find_subslice(&xml[i + 9.min(rest.len())..], b"]]>").map(|p| i + 9 + p + 3)
        } else if rest.starts_with(b"<?") {
            find_subslice(&xml[i + 2.min(rest.len())..], b"?>").map(|p| i + 2 + p + 2)
        } else if rest.starts_with(b"<!") || rest.starts_with(b"</") {
            xml[i..].iter().position(|&b| b == b'>').map(|p| i + p + 1)
        } else {
            None
        };
        if rest.starts_with(b"<!--")
            || rest.starts_with(b"<![CDATA[")
            || rest.starts_with(b"<?")
            || rest.starts_with(b"<!")
            || rest.starts_with(b"</")
        {
            match skip_to {
                Some(next) => {
                    i = next;
                    continue;
                }
                None => break,
            }
        }

        let name_start = i + 1;
        let mut j = name_start;
        while j < xml.len()
            && (xml[j].is_ascii_alphanumeric() || matches!(xml[j], b'_' | b'-' | b'.' | b':'))
        {
            j += 1;
        }
        if j == name_start {
            i += 1;
            continue;
        }
        let full_name = &xml[name_start..j];
        let local_name = match full_name.iter().rposition(|&b| b == b':') {
            Some(colon) => &full_name[colon + 1..],
            None => full_name,
        };
        if local_name.eq_ignore_ascii_case(b"cfRule") {
            features.conditional_formatting_rules =
                features.conditional_formatting_rules.saturating_add(1);
        } else if local_name.eq_ignore_ascii_case(b"dataValidation") {
            features.data_validations = features.data_validations.saturating_add(1);
        } else if local_name.eq_ignore_ascii_case(b"mergeCell") {
            features.merged_cell_count = features.merged_cell_count.saturating_add(1);
        }

        // Advance past this tag so `<` characters inside attribute values
        // of the current tag are not mistaken for new tags.
        match xml[j..].iter().position(|&b| b == b'>') {
            Some(p) => i = j + p + 1,
            None => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn worksheet_element_counting_uses_exact_local_names() {
        let xml = b"<worksheet><mergeCells count=\"2\"><mergeCell ref=\"A1:B1\"/><main:mergeCell ref=\"A2:B2\"/></mergeCells>\
            <conditionalFormatting><cfRule priority=\"1\"/><x14:cfRule priority=\"2\"></x14:cfRule></conditionalFormatting>\
            <dataValidations count=\"1\"><dataValidation sqref=\"A1\"/></dataValidations>\
            <!-- <cfRule/> <mergeCell/> --><![CDATA[<dataValidation/>]]></worksheet>";
        let mut features = WorkbookFeatures::default();
        count_worksheet_elements(xml, &mut features);
        assert_eq!(features.merged_cell_count, 2);
        assert_eq!(features.conditional_formatting_rules, 2);
        assert_eq!(features.data_validations, 1);
    }

    #[test]
    fn worksheet_element_counting_ignores_attribute_text() {
        let xml = b"<worksheet><c r=\"A1\" note=\"<cfRule/>\"><v>1</v></c></worksheet>";
        let mut features = WorkbookFeatures::default();
        count_worksheet_elements(xml, &mut features);
        assert_eq!(features.conditional_formatting_rules, 0);
    }

    #[test]
    fn part_classification_matches_package_layouts() {
        assert!(is_table_part("xl/tables/table1.xml"));
        assert!(!is_table_part("xl/tables/_rels/table1.xml.rels"));
        assert!(is_pivot_cache_definition_part(
            "xl/pivotcache/pivotcachedefinition1.xml"
        ));
        assert!(!is_pivot_cache_definition_part(
            "xl/pivotcache/pivotcacherecords1.xml"
        ));
        assert!(is_chart_part("xl/charts/chart1.xml"));
        assert!(!is_chart_part("xl/chartsheets/sheet1.xml"));
        assert!(is_drawing_part("xl/drawings/drawing1.xml"));
        assert!(is_drawing_part("xl/drawings/vmldrawing1.vml"));
        assert!(is_image_part("xl/media/image1.png"));
        assert!(is_comment_part("xl/comments1.xml"));
        assert!(is_comment_part("xl/comments/comment1.xml"));
        assert!(is_comment_part("xl/threadedcomments/threadedcomment1.xml"));
        assert!(!is_comment_part("xl/workbook.xml"));
        assert!(is_worksheet_part("xl/worksheets/sheet1.xml"));
        assert!(!is_worksheet_part("xl/worksheets/_rels/sheet1.xml.rels"));
    }

    #[test]
    fn inventory_marks_truncation_at_the_per_part_cap() {
        let dir = std::env::temp_dir().join(format!(
            "gridloom-features-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("features.xlsx");
        let file = std::fs::File::create(&path).expect("create zip");
        let mut writer = zip::ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer
            .start_file("xl/worksheets/sheet1.xml", options)
            .expect("sheet");
        writer
            .write_all(b"<worksheet><mergeCell ref=\"A1:B1\"/><mergeCell ref=\"A2:B2\"/>")
            .expect("sheet body");
        writer.finish().expect("finish zip");

        let limits = AnalysisLimits::default();
        let features = inventory_features_with_cap(&path, &limits, 16);
        assert!(features.inventory_truncated, "features: {features:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
