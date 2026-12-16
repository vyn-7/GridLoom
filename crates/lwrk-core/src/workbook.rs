//! Read-only workbook metadata extraction built on `calamine` 0.40.
//!
//! The adapter opens supported `.xlsx` and `.xlsm` files exclusively for
//! reading. It extracts sheet names/visibility, defined names, formula text,
//! and VBA module names. It does not evaluate formulas, run macros, activate
//! links, or write to the source file.
//!
//! Formula text is returned in memory for the current inspection only. Callers
//! must not persist it by default (see `docs/04_SECURITY_AND_PRIVACY.md`).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use calamine::{Reader, SheetType, SheetVisible, Sheets, open_workbook_auto};

use crate::limits::AnalysisLimits;

/// Workbook container recognised by the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetVisibility {
    Visible,
    Hidden,
    VeryHidden,
}

/// Kind of sheet entry reported by the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    UnsupportedFormat { path: PathBuf },
    FileTooLarge { size_bytes: u64, limit_bytes: u64 },
    NotAFile { path: PathBuf },
    Io { path: PathBuf, message: String },
    ReadFailed { path: PathBuf, message: String },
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

    let mut workbook: Sheets<_> =
        open_workbook_auto(path).map_err(|err| WorkbookError::ReadFailed {
            path: path.to_path_buf(),
            message: sanitize_reason(&err.to_string()),
        })?;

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
    let vba = match workbook.vba_project() {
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
    };

    Ok(WorkbookInspection {
        format,
        size_bytes: metadata.len(),
        sheets,
        defined_names,
        formulas,
        vba,
        warnings,
    })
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

/// Bound and strip control characters from dependency error text before it is
/// shown or stored. Workbook-controlled strings never pass through here, but
/// parser errors can echo attribute values, so the output is kept short.
fn sanitize_reason(reason: &str) -> String {
    const MAX_CHARS: usize = 300;
    let cleaned: String = reason
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(MAX_CHARS)
        .collect();
    if reason.chars().count() > MAX_CHARS {
        format!("{cleaned}…")
    } else {
        cleaned
    }
}
