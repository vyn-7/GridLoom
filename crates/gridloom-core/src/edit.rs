//! Copy-only workbook grid reading and writing for the editor.
//!
//! The editor reads a workbook live from disk through this module; grid data
//! is never persisted to the report database. Saving always writes a brand
//! new `.xlsx` file at a destination the user chose. Source workbooks are
//! opened read-only here and are never modified anywhere in this module.
//!
//! The writer emits values and formulas only. Styles, charts, images, and
//! macros are not carried into a copy, and that limitation is disclosed to
//! the user before saving. Non-worksheet sheets become blank worksheets in
//! a copy so sheet order and names survive.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use calamine::{Data, Reader, Sheets, open_workbook_auto};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::archive::{ArchiveError, preflight_archive};
use crate::limits::AnalysisLimits;
use crate::text::sanitize_reason;
use crate::workbook::{CellAddress, SourceFormat, WorkbookError};

/// Most rows materialized per sheet in the editor grid.
pub const MAX_GRID_ROWS: usize = 500;
/// Most columns materialized per sheet in the editor grid.
pub const MAX_GRID_COLS: usize = 64;
/// Longest cell text kept in the grid; longer text is cut and flagged.
pub const MAX_GRID_TEXT_CHARS: usize = 32_768;

/// The cached result a workbook file stored for a formula cell. The app
/// never recalculates; this is exactly what the file says the value was.
#[derive(Debug, Clone, PartialEq)]
pub enum CachedValue {
    Number(f64),
    Text(String),
    Bool(bool),
}

/// One editable grid value. Formulas are stored without the leading `=`.
#[derive(Debug, Clone, PartialEq)]
pub enum GridValue {
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    Formula {
        src: String,
        cached: Option<CachedValue>,
    },
}

impl CachedValue {
    pub fn display_text(&self) -> String {
        match self {
            CachedValue::Number(n) => format_number(*n),
            CachedValue::Text(s) => s.clone(),
            CachedValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        }
    }
}

impl GridValue {
    /// Text shown in the grid cell: the formula form.
    pub fn display_text(&self) -> String {
        match self {
            GridValue::Empty => String::new(),
            GridValue::Number(n) => format_number(*n),
            GridValue::Text(s) => s.clone(),
            GridValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
            GridValue::Formula { src, .. } => format!("={src}"),
        }
    }

    /// What the cell shows in values view: the file's cached result when it
    /// has one, otherwise the formula itself.
    pub fn value_text(&self) -> String {
        match self {
            GridValue::Formula { src, cached } => match cached {
                Some(cached) => cached.display_text(),
                None => format!("={src}"),
            },
            other => other.display_text(),
        }
    }

    /// True when the cell holds a formula.
    pub fn is_formula(&self) -> bool {
        matches!(self, GridValue::Formula { .. })
    }

    /// Text placed in the formula bar when the cell is selected.
    pub fn edit_text(&self) -> String {
        self.display_text()
    }

    /// Parse formula-bar input back into a value. A leading `=` means a
    /// formula, `TRUE`/`FALSE` are booleans, plain numbers are numeric,
    /// and everything else is text.
    pub fn parse_edit_text(raw: &str) -> GridValue {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return GridValue::Empty;
        }
        if let Some(formula) = trimmed.strip_prefix('=') {
            let formula = formula.trim();
            if formula.is_empty() {
                return GridValue::Empty;
            }
            return GridValue::Formula {
                src: formula.to_string(),
                cached: None,
            };
        }
        if trimmed.eq_ignore_ascii_case("TRUE") {
            return GridValue::Bool(true);
        }
        if trimmed.eq_ignore_ascii_case("FALSE") {
            return GridValue::Bool(false);
        }
        if let Ok(n) = trimmed.parse::<f64>()
            && n.is_finite()
        {
            return GridValue::Number(n);
        }
        GridValue::Text(raw.to_string())
    }
}

/// Format a finite number the way Excel accepts in sheet XML.
pub fn format_number(n: f64) -> String {
    if !n.is_finite() {
        return "0".to_string();
    }
    if n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// One worksheet as a sparse-friendly row vector. Missing trailing cells
/// read as empty through [`SheetGrid::cell`].
#[derive(Debug, Clone, PartialEq)]
pub struct SheetGrid {
    pub name: String,
    pub rows: Vec<Vec<GridValue>>,
}

impl SheetGrid {
    pub fn cell(&self, row: usize, col: usize) -> &GridValue {
        static EMPTY: GridValue = GridValue::Empty;
        self.rows
            .get(row)
            .and_then(|r| r.get(col))
            .unwrap_or(&EMPTY)
    }

    pub fn ensure(&mut self, row: usize, col: usize) {
        if self.rows.len() <= row {
            self.rows.resize(row + 1, Vec::new());
        }
        if self.rows[row].len() <= col {
            self.rows[row].resize(col + 1, GridValue::Empty);
        }
    }
}

/// A whole workbook grid as opened by the editor.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkbookGrid {
    pub sheets: Vec<SheetGrid>,
    /// True when the source held more than the grid caps, so a saved copy
    /// would contain only the visible range.
    pub truncated: bool,
}

/// Failures from reading a grid or writing a copy. Messages are short and
/// contain no workbook content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    Read(WorkbookError),
    InvalidSheetName(String),
    DestinationExists(PathBuf),
    WriteFailed(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::Read(err) => write!(f, "{err}"),
            EditError::InvalidSheetName(name) => {
                write!(f, "sheet name is not valid for a new workbook: {name}")
            }
            EditError::DestinationExists(path) => {
                write!(f, "destination already exists: {}", path.display())
            }
            EditError::WriteFailed(reason) => write!(f, "could not write workbook copy: {reason}"),
        }
    }
}

impl std::error::Error for EditError {}

impl From<WorkbookError> for EditError {
    fn from(err: WorkbookError) -> Self {
        EditError::Read(err)
    }
}

/// Read a workbook into the editor grid, under the same archive preflight
/// and size caps as inspection. The source file is only read.
pub fn read_workbook_grid(path: &Path, limits: &AnalysisLimits) -> Result<WorkbookGrid, EditError> {
    let format = SourceFormat::from_path(path).ok_or_else(|| {
        EditError::Read(WorkbookError::UnsupportedFormat {
            path: path.to_path_buf(),
        })
    })?;
    let _ = format;
    let metadata = std::fs::metadata(path).map_err(|err| {
        EditError::Read(WorkbookError::Io {
            path: path.to_path_buf(),
            message: sanitize_reason(&err.to_string()),
        })
    })?;
    if !metadata.is_file() {
        return Err(EditError::Read(WorkbookError::NotAFile {
            path: path.to_path_buf(),
        }));
    }
    if metadata.len() > limits.max_file_bytes {
        return Err(EditError::Read(WorkbookError::FileTooLarge {
            size_bytes: metadata.len(),
            limit_bytes: limits.max_file_bytes,
        }));
    }
    preflight_archive(path, limits).map_err(|err| match err {
        ArchiveError::ReadFailed { reason } => EditError::Read(WorkbookError::ReadFailed {
            path: path.to_path_buf(),
            message: reason,
        }),
        other => EditError::Read(WorkbookError::ArchiveLimit {
            path: path.to_path_buf(),
            message: other.to_string(),
        }),
    })?;

    let mut workbook: Sheets<_> = open_workbook_auto(path).map_err(|err| {
        EditError::Read(WorkbookError::ReadFailed {
            path: path.to_path_buf(),
            message: sanitize_reason(&err.to_string()),
        })
    })?;

    let metadata_sheets = workbook.sheets_metadata().to_vec();
    let mut truncated = false;
    let mut sheets = Vec::new();

    for sheet in metadata_sheets.iter().take(limits.max_sheets) {
        let mut grid = SheetGrid {
            name: sheet.name.clone(),
            rows: Vec::new(),
        };
        if sheet.typ != calamine::SheetType::WorkSheet {
            sheets.push(grid);
            continue;
        }

        // Formula map for this sheet, keyed by absolute 0-based (row, col).
        let mut formulas: HashMap<(usize, usize), String> = HashMap::new();
        if let Ok(range) = workbook.worksheet_formula(&sheet.name) {
            let (sr, sc) = range.start().unwrap_or((0, 0));
            for (ro, row) in range.rows().enumerate() {
                for (co, text) in row.iter().enumerate() {
                    if !text.is_empty() {
                        formulas.insert((sr as usize + ro, sc as usize + co), text.clone());
                    }
                }
            }
        }

        if let Ok(range) = workbook.worksheet_range(&sheet.name) {
            let (sr, sc) = range.start().unwrap_or((0, 0));
            for (ro, row) in range.rows().enumerate() {
                let abs_row = sr as usize + ro;
                for (co, data) in row.iter().enumerate() {
                    let abs_col = sc as usize + co;
                    if abs_row >= MAX_GRID_ROWS || abs_col >= MAX_GRID_COLS {
                        if !matches!(data, Data::Empty)
                            || formulas.contains_key(&(abs_row, abs_col))
                        {
                            truncated = true;
                        }
                        continue;
                    }
                    let value = grid_value(data, formulas.get(&(abs_row, abs_col)), &mut truncated);
                    if value != GridValue::Empty || formulas.contains_key(&(abs_row, abs_col)) {
                        grid.ensure(abs_row, abs_col);
                        grid.rows[abs_row][abs_col] = value;
                    }
                }
            }
        } else {
            // Values unreadable but formulas may exist; place formulas alone.
            for (r, c) in formulas.keys() {
                if *r < MAX_GRID_ROWS && *c < MAX_GRID_COLS {
                    grid.ensure(*r, *c);
                }
            }
        }
        // Overlay any formula whose cached value cell was empty.
        for ((r, c), text) in &formulas {
            if *r < MAX_GRID_ROWS && *c < MAX_GRID_COLS && grid.cell(*r, *c) == &GridValue::Empty {
                grid.ensure(*r, *c);
                grid.rows[*r][*c] = GridValue::Formula {
                    src: text.clone(),
                    cached: None,
                };
            }
        }
        sheets.push(grid);
    }
    if metadata_sheets.len() > limits.max_sheets {
        truncated = true;
    }
    if sheets.is_empty() {
        sheets.push(SheetGrid {
            name: "Sheet1".to_string(),
            rows: Vec::new(),
        });
    }
    Ok(WorkbookGrid { sheets, truncated })
}

fn cached_value(data: &Data, truncated: &mut bool) -> Option<CachedValue> {
    match data {
        Data::Empty => None,
        Data::Int(n) => Some(CachedValue::Number(*n as f64)),
        Data::Float(n) => Some(CachedValue::Number(*n)),
        Data::Bool(b) => Some(CachedValue::Bool(*b)),
        Data::DateTime(dt) => Some(CachedValue::Number(dt.as_f64())),
        Data::DateTimeIso(s) | Data::DurationIso(s) => Some(CachedValue::Text(s.clone())),
        Data::String(s) => {
            if s.chars().count() > MAX_GRID_TEXT_CHARS {
                *truncated = true;
                Some(CachedValue::Text(
                    s.chars().take(MAX_GRID_TEXT_CHARS).collect(),
                ))
            } else {
                Some(CachedValue::Text(s.clone()))
            }
        }
        Data::Error(_) => None,
    }
}

fn grid_value(data: &Data, formula: Option<&String>, truncated: &mut bool) -> GridValue {
    if let Some(f) = formula {
        let text = f.strip_prefix('=').unwrap_or(f).to_string();
        return GridValue::Formula {
            src: text,
            cached: cached_value(data, truncated),
        };
    }
    match data {
        Data::Empty => GridValue::Empty,
        Data::Int(n) => GridValue::Number(*n as f64),
        Data::Float(n) => GridValue::Number(*n),
        Data::Bool(b) => GridValue::Bool(*b),
        Data::DateTime(dt) => GridValue::Number(dt.as_f64()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => GridValue::Text(s.clone()),
        Data::String(s) => {
            if s.chars().count() > MAX_GRID_TEXT_CHARS {
                *truncated = true;
                GridValue::Text(s.chars().take(MAX_GRID_TEXT_CHARS).collect())
            } else {
                GridValue::Text(s.clone())
            }
        }
        // Error results are not carried into editor copies.
        Data::Error(_) => GridValue::Empty,
    }
}

/// Validate a sheet name against the rules Excel applies on save.
pub fn validate_sheet_name(name: &str) -> Result<(), EditError> {
    let trimmed = name.trim();
    let invalid = trimmed.is_empty()
        || trimmed.chars().count() > 31
        || trimmed.starts_with('\'')
        || trimmed.ends_with('\'')
        || trimmed
            .chars()
            .any(|c| matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'));
    if invalid {
        return Err(EditError::InvalidSheetName(name.to_string()));
    }
    Ok(())
}

/// Write the grid as a new `.xlsx` package at `dest`.
///
/// The write goes to a sibling temporary file first and is renamed into
/// place only on success. When `overwrite` is false an existing destination
/// is refused. The caller must guarantee `dest` is not the source file;
/// the app layer enforces that by canonical path comparison.
pub fn write_workbook_copy(
    grid: &WorkbookGrid,
    dest: &Path,
    overwrite: bool,
) -> Result<(), EditError> {
    for sheet in &grid.sheets {
        validate_sheet_name(&sheet.name)?;
    }
    if dest.exists() && !overwrite {
        return Err(EditError::DestinationExists(dest.to_path_buf()));
    }
    let parent = dest
        .parent()
        .ok_or_else(|| EditError::WriteFailed("destination has no parent folder".to_string()))?;
    if !parent.is_dir() {
        return Err(EditError::WriteFailed(
            "destination folder does not exist".to_string(),
        ));
    }
    let mut tmp_name = dest.file_name().map(|n| n.to_owned()).unwrap_or_default();
    tmp_name.push(".gridloom-tmp.xlsx");
    let tmp = parent.join(tmp_name);

    let result = (|| -> Result<(), String> {
        let file = File::create(&tmp).map_err(|e| sanitize_reason(&e.to_string()))?;
        let mut zip = ZipWriter::new(file);
        let options: SimpleFileOptions =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let add = |zip: &mut ZipWriter<File>, name: &str, content: &str| -> Result<(), String> {
            zip.start_file(name, options)
                .map_err(|e| sanitize_reason(&e.to_string()))?;
            zip.write_all(content.as_bytes())
                .map_err(|e| sanitize_reason(&e.to_string()))
        };
        let mut sheets_xml = String::new();
        let mut rels_xml = String::new();
        let mut overrides = String::new();
        for (i, sheet) in grid.sheets.iter().enumerate() {
            let n = i + 1;
            sheets_xml.push_str(&format!(
                "<sheet name=\"{}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>",
                xml_escape(&sheet.name)
            ));
            rels_xml.push_str(&format!(
                "<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>"
            ));
            overrides.push_str(&format!(
                "<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
            ));
        }
        add(
            &mut zip,
            "[Content_Types].xml",
            &format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>{overrides}</Types>"
            ),
        )?;
        add(
            &mut zip,
            "_rels/.rels",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>",
        )?;
        add(
            &mut zip,
            "xl/workbook.xml",
            &format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{sheets_xml}</sheets><calcPr fullCalcOnLoad=\"1\"/></workbook>"
            ),
        )?;
        add(
            &mut zip,
            "xl/_rels/workbook.xml.rels",
            &format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels_xml}</Relationships>"
            ),
        )?;
        for (i, sheet) in grid.sheets.iter().enumerate() {
            add(
                &mut zip,
                &format!("xl/worksheets/sheet{}.xml", i + 1),
                &sheet_xml(sheet),
            )?;
        }
        zip.finish().map_err(|e| sanitize_reason(&e.to_string()))?;
        Ok(())
    })();

    match result {
        Ok(()) => {
            if dest.exists() && overwrite {
                std::fs::remove_file(dest).map_err(|e| {
                    let _ = std::fs::remove_file(&tmp);
                    EditError::WriteFailed(sanitize_reason(&e.to_string()))
                })?;
            }
            std::fs::rename(&tmp, dest).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                EditError::WriteFailed(sanitize_reason(&e.to_string()))
            })
        }
        Err(reason) => {
            let _ = std::fs::remove_file(&tmp);
            Err(EditError::WriteFailed(reason))
        }
    }
}

fn sheet_xml(sheet: &SheetGrid) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>",
    );
    for (r, row) in sheet.rows.iter().enumerate() {
        if row.iter().all(|v| *v == GridValue::Empty) {
            continue;
        }
        out.push_str(&format!("<row r=\"{}\">", r + 1));
        for (c, value) in row.iter().enumerate() {
            let addr = CellAddress {
                row: (r + 1) as u32,
                column: (c + 1) as u32,
            }
            .a1();
            match value {
                GridValue::Empty => {}
                GridValue::Number(n) => {
                    out.push_str(&format!("<c r=\"{addr}\"><v>{}</v></c>", format_number(*n)));
                }
                GridValue::Bool(b) => {
                    out.push_str(&format!(
                        "<c r=\"{addr}\" t=\"b\"><v>{}</v></c>",
                        if *b { 1 } else { 0 }
                    ));
                }
                GridValue::Text(s) => {
                    let preserve = if s.trim() != s.as_str() {
                        " xml:space=\"preserve\""
                    } else {
                        ""
                    };
                    out.push_str(&format!(
                        "<c r=\"{addr}\" t=\"inlineStr\"><is><t{preserve}>{}</t></is></c>",
                        xml_escape(s)
                    ));
                }
                GridValue::Formula { src, .. } => {
                    out.push_str(&format!("<c r=\"{addr}\"><f>{}</f></c>", xml_escape(src)));
                }
            }
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData></worksheet>");
    out
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gridloom-edit-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(name)
    }

    #[test]
    fn parse_edit_text_classifies_values() {
        assert_eq!(GridValue::parse_edit_text(""), GridValue::Empty);
        assert_eq!(GridValue::parse_edit_text("  "), GridValue::Empty);
        assert_eq!(
            GridValue::parse_edit_text("=SUM(A1:A2)"),
            GridValue::Formula {
                src: "SUM(A1:A2)".to_string(),
                cached: None,
            }
        );
        assert_eq!(GridValue::parse_edit_text("42"), GridValue::Number(42.0));
        assert_eq!(GridValue::parse_edit_text("-1.5"), GridValue::Number(-1.5));
        assert_eq!(GridValue::parse_edit_text("true"), GridValue::Bool(true));
        assert_eq!(
            GridValue::parse_edit_text("hello"),
            GridValue::Text("hello".to_string())
        );
        assert_eq!(
            GridValue::parse_edit_text("inf"),
            GridValue::Text("inf".to_string())
        );
    }

    #[test]
    fn sheet_name_validation_matches_excel_rules() {
        assert!(validate_sheet_name("Data 2026").is_ok());
        assert!(validate_sheet_name("").is_err());
        assert!(validate_sheet_name(&"x".repeat(32)).is_err());
        assert!(validate_sheet_name("a/b").is_err());
        assert!(validate_sheet_name("a[b]").is_err());
        assert!(validate_sheet_name("'quoted'").is_err());
    }

    #[test]
    fn grid_round_trips_through_writer_and_reader() {
        let limits = AnalysisLimits::default();
        let grid = read_workbook_grid(&fixture("simple.xlsx"), &limits).expect("read fixture");
        assert!(!grid.sheets.is_empty());
        let dir = temp_dir("roundtrip");
        let dest = dir.join("roundtrip.xlsx");
        write_workbook_copy(&grid, &dest, false).expect("write copy");
        let reread = read_workbook_grid(&dest, &limits).expect("re-read copy");
        assert_eq!(reread.sheets.len(), grid.sheets.len());
        assert_eq!(reread.sheets[0].name, grid.sheets[0].name);
        // Refusing to clobber without overwrite.
        assert!(matches!(
            write_workbook_copy(&grid, &dest, false),
            Err(EditError::DestinationExists(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edited_copy_carries_changes_and_formulas() {
        let limits = AnalysisLimits::default();
        let mut grid = read_workbook_grid(&fixture("no_formulas.xlsx"), &limits).expect("read");
        let sheet = &mut grid.sheets[0];
        sheet.ensure(0, 0);
        sheet.rows[0][0] = GridValue::parse_edit_text("=1+2");
        sheet.ensure(1, 1);
        sheet.rows[1][1] = GridValue::parse_edit_text("42");
        let dir = temp_dir("edited");
        let dest = dir.join("edited.xlsx");
        write_workbook_copy(&grid, &dest, false).expect("write edited");
        let reread = read_workbook_grid(&dest, &limits).expect("re-read edited");
        assert_eq!(
            reread.sheets[0].cell(0, 0),
            &GridValue::Formula {
                src: "1+2".to_string(),
                cached: None
            }
        );
        assert_eq!(reread.sheets[0].cell(1, 1), &GridValue::Number(42.0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
