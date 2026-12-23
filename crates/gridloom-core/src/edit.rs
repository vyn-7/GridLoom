//! Copy-only workbook grid reading and writing for the editor.
//!
//! The editor reads a workbook live from disk through this module; grid data
//! is never persisted to the report database. Saving always writes a brand
//! new `.xlsx` file at a destination the user chose. Source workbooks are
//! opened read-only here and are never modified anywhere in this module.
//!
//! The writer emits values, formulas, and basic formatting (fonts, fills,
//! borders, number formats, column widths, hidden rows/columns, merges,
//! freeze panes, sheet state, tab colors, basic conditional formatting
//! (`cellIs`/`colorScale`), basic data validation, and AutoFilter
//! selections), read lossily from the source package's style tables.
//! Charts, images, and macros are not carried into a copy, and that
//! limitation is disclosed to the user before saving. Formulas are never
//! evaluated here: conditional-formatting and data-validation checks run
//! on stored/cached values only, for display and validation messages.
//! Copies carry `fullCalcOnLoad` so the user's own
//! spreadsheet app recalculates on open. Non-worksheet sheets become
//! blank worksheets in a copy so sheet order and names survive.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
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
/// Upper bound for worksheet row heights, in points.
pub const MAX_ROW_HEIGHT_POINTS: f32 = 409.0;
/// Longest cell text kept in the grid; longer text is cut and flagged.
pub const MAX_GRID_TEXT_CHARS: usize = 32_768;

fn valid_row_height(height: &f32) -> bool {
    *height > 0.0 && *height <= MAX_ROW_HEIGHT_POINTS
}

/// The cached result a workbook file stored for a formula cell: exactly
/// what the file says the value was. The editor may preview a bounded
/// local recalculation for display (`crate::calculate`); neither this
/// cache nor the saved copy is rewritten by that preview.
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
        // Excel's text marker: a leading apostrophe keeps the rest as text.
        if let Some(rest) = trimmed.strip_prefix('\'') {
            return GridValue::Text(rest.to_string());
        }
        if let Ok(n) = trimmed.parse::<f64>()
            && n.is_finite()
        {
            return GridValue::Number(n);
        }
        // Percent entry: 12.5% stores 0.125, the way Excel accepts it.
        if let Some(pct) = trimmed.strip_suffix('%')
            && let Ok(n) = pct.trim().parse::<f64>()
            && n.is_finite()
        {
            return GridValue::Number(n / 100.0);
        }
        // Currency entry: $1,234.50 stores 1234.5.
        let currency = trimmed.strip_prefix('$').or_else(|| {
            trimmed
                .strip_prefix("-$")
                .map(|_| trimmed.trim_start_matches('-').trim_start_matches('$'))
        });
        if currency.is_some() {
            let cleaned: String = trimmed.chars().filter(|c| *c != '$' && *c != ',').collect();
            if let Ok(n) = cleaned.trim().parse::<f64>()
                && n.is_finite()
            {
                return GridValue::Number(n);
            }
        }
        GridValue::Text(raw.to_string())
    }
}

/// An RGB color carried by cell or sheet-tab formatting.
pub type Rgb = (u8, u8, u8);

/// Horizontal alignment like Excel's Alignment group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlignH {
    #[default]
    General,
    Left,
    Center,
    Right,
}

/// Cell border preset. Excel draws per-edge borders; the editor offers
/// none or a thin box on every edge, which covers the common case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderStyle {
    #[default]
    None,
    ThinAll,
}

/// Number formats like Excel's Number Format dropdown. Custom codes read
/// from a file are kept verbatim so a copy round-trips them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NumFmt {
    #[default]
    General,
    Number0,
    Number2,
    Thousands0,
    Thousands2,
    Percent0,
    Percent2,
    Currency,
    Date,
    Time,
    Text,
    Custom(String),
}

impl NumFmt {
    /// The Excel format code for this format.
    pub fn code(&self) -> &str {
        match self {
            NumFmt::General => "General",
            NumFmt::Number0 => "0",
            NumFmt::Number2 => "0.00",
            NumFmt::Thousands0 => "#,##0",
            NumFmt::Thousands2 => "#,##0.00",
            NumFmt::Percent0 => "0%",
            NumFmt::Percent2 => "0.00%",
            NumFmt::Currency => "$#,##0.00",
            NumFmt::Date => "yyyy-mm-dd",
            NumFmt::Time => "hh:mm",
            NumFmt::Text => "@",
            NumFmt::Custom(code) => code,
        }
    }

    /// Built-in Excel id when one exists; custom codes get ids from 164 up
    /// at write time instead.
    pub fn builtin_id(&self) -> Option<u32> {
        match self {
            NumFmt::General => Some(0),
            NumFmt::Number0 => Some(1),
            NumFmt::Number2 => Some(2),
            NumFmt::Thousands0 => Some(3),
            NumFmt::Thousands2 => Some(4),
            NumFmt::Percent0 => Some(9),
            NumFmt::Percent2 => Some(10),
            NumFmt::Date => Some(14),
            NumFmt::Text => Some(49),
            NumFmt::Currency | NumFmt::Time | NumFmt::Custom(_) => None,
        }
    }

    /// Map a stored (id, code) pair back to a named format. Unknown custom
    /// codes stay custom; unknown built-ins fall back to their code text.
    pub fn from_stored(id: u32, code: Option<&str>) -> NumFmt {
        let code = code.unwrap_or("");
        match (id, code) {
            (0, _) | (_, "General") => NumFmt::General,
            (1, _) => NumFmt::Number0,
            (2, _) => NumFmt::Number2,
            (3, _) => NumFmt::Thousands0,
            (4, _) => NumFmt::Thousands2,
            (9, _) => NumFmt::Percent0,
            (10, _) => NumFmt::Percent2,
            (49, _) | (_, "@") => NumFmt::Text,
            (_, "$#,##0.00") => NumFmt::Currency,
            (_, "yyyy-mm-dd") => NumFmt::Date,
            (_, "hh:mm") => NumFmt::Time,
            (_, c) if !c.is_empty() => NumFmt::Custom(c.to_string()),
            _ => NumFmt::General,
        }
    }

    /// Short label for dropdowns.
    pub fn label(&self) -> String {
        match self {
            NumFmt::Custom(code) => code.clone(),
            other => other.code().to_string(),
        }
    }
}

/// One cell's display formatting, as the editor applies it and the writer
/// emits it. Text is limited to the font palette the shell offers; names
/// read from a file are kept so Excel still shows the intended font.
#[derive(Debug, Clone, PartialEq)]
pub struct CellFormat {
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<Rgb>,
    pub fill: Option<Rgb>,
    pub num_fmt: NumFmt,
    pub align: AlignH,
    pub wrap: bool,
    pub border: BorderStyle,
}

impl Default for CellFormat {
    fn default() -> Self {
        Self {
            font: "Calibri".to_string(),
            size: 11.0,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            color: None,
            fill: None,
            num_fmt: NumFmt::General,
            align: AlignH::General,
            wrap: false,
            border: BorderStyle::None,
        }
    }
}

/// What a clear-range operation removes, mirroring Excel's Clear menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearMode {
    Contents,
    Formats,
    All,
}

/// An in-memory clipboard slice: values plus their formats, copied from a
/// rectangular range so paste can restore both.
#[derive(Debug, Clone, PartialEq)]
pub struct Clipboard {
    pub values: Vec<Vec<GridValue>>,
    pub formats: Vec<Vec<CellFormat>>,
}

impl Clipboard {
    /// This clipboard with rows and columns swapped (values and formats
    /// alike). Ragged rows are padded with empty/default cells to the
    /// widest row; an empty clipboard transposes to an empty clipboard.
    pub fn transposed(&self) -> Clipboard {
        Clipboard {
            values: transpose_rows(&self.values, &GridValue::Empty),
            formats: transpose_rows(&self.formats, &CellFormat::default()),
        }
    }
}

fn transpose_rows<T: Clone>(rows: &[Vec<T>], pad: &T) -> Vec<Vec<T>> {
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    (0..width)
        .map(|c| {
            rows.iter()
                .map(|r| r.get(c).cloned().unwrap_or_else(|| pad.clone()))
                .collect()
        })
        .collect()
}

/// What a paste carries from the clipboard into the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PasteMode {
    /// Values and formats, as [`SheetGrid::paste_at`] has always done.
    #[default]
    All,
    /// Values only; formats already on the sheet stay.
    Values,
    /// Formats only; values already on the sheet stay.
    Formats,
}

/// Comparison operators shared by `cellIs` conditional formatting and by
/// whole/decimal/date data validation. Their Excel spellings are the
/// same in both features, so one enum serves both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfOp {
    GreaterThan,
    GreaterOrEqual,
    LessThan,
    LessOrEqual,
    Equal,
    NotEqual,
    Between,
    NotBetween,
}

/// Alias matching the validation feature's name for the same operator set.
pub type DvOp = CfOp;
/// Alias matching the `cellIs` feature's name for the same operator set.
pub type CellIsOp = CfOp;

impl CfOp {
    /// The `operator` attribute spelling Excel uses in sheet XML.
    pub fn as_excel(&self) -> &'static str {
        match self {
            CfOp::GreaterThan => "greaterThan",
            CfOp::GreaterOrEqual => "greaterThanOrEqual",
            CfOp::LessThan => "lessThan",
            CfOp::LessOrEqual => "lessThanOrEqual",
            CfOp::Equal => "equal",
            CfOp::NotEqual => "notEqual",
            CfOp::Between => "between",
            CfOp::NotBetween => "notBetween",
        }
    }

    /// Parse an Excel `operator` attribute spelling.
    pub fn from_excel(text: &str) -> Option<CfOp> {
        Some(match text {
            "greaterThan" => CfOp::GreaterThan,
            "greaterThanOrEqual" => CfOp::GreaterOrEqual,
            "lessThan" => CfOp::LessThan,
            "lessThanOrEqual" => CfOp::LessOrEqual,
            "equal" => CfOp::Equal,
            "notEqual" => CfOp::NotEqual,
            "between" => CfOp::Between,
            "notBetween" => CfOp::NotBetween,
            _ => return None,
        })
    }
}

/// One conditional-formatting rule kind.
#[derive(Debug, Clone, PartialEq)]
pub enum CfKind {
    /// Shade cells whose stored numeric value satisfies the comparison.
    /// `values` holds one threshold, or two (low, high) for the between
    /// operators.
    CellIs {
        op: CfOp,
        values: Vec<f64>,
        fill: Option<Rgb>,
        font_color: Option<Rgb>,
        bold: bool,
    },
    /// Blend between two colors by where the stored value falls between
    /// the range extremes. A `None` bound means auto: use the smallest
    /// (or largest) stored numeric value in the range.
    ColorScale {
        min_color: Rgb,
        max_color: Rgb,
        min_value: Option<f64>,
        max_value: Option<f64>,
    },
}

/// Alias for [`CfKind`].
pub type CfRuleKind = CfKind;

/// One conditional-formatting rule over an inclusive
/// (r0, c0, r1, c1) range.
#[derive(Debug, Clone, PartialEq)]
pub struct CfRule {
    pub range: (usize, usize, usize, usize),
    pub kind: CfKind,
}

impl CfRule {
    /// A `cellIs` rule over `range`.
    pub fn cell_is(
        range: (usize, usize, usize, usize),
        op: CfOp,
        values: Vec<f64>,
        fill: Option<Rgb>,
        font_color: Option<Rgb>,
        bold: bool,
    ) -> CfRule {
        CfRule {
            range,
            kind: CfKind::CellIs {
                op,
                values,
                fill,
                font_color,
                bold,
            },
        }
    }

    /// A color-scale rule over `range`; `None` bounds are auto extremes.
    pub fn color_scale(
        range: (usize, usize, usize, usize),
        min_color: Rgb,
        max_color: Rgb,
        min_value: Option<f64>,
        max_value: Option<f64>,
    ) -> CfRule {
        CfRule {
            range,
            kind: CfKind::ColorScale {
                min_color,
                max_color,
                min_value,
                max_value,
            },
        }
    }

    /// True when (row, col) is inside this rule's range, either corner
    /// order accepted.
    pub fn contains(&self, row: usize, col: usize) -> bool {
        range_contains(self.range, row, col)
    }
}

/// One data-validation rule kind. Whole/decimal bounds store the primary
/// threshold in `min` for single-threshold operators, and (low, high) in
/// (`min`, `max`) for the between operators.
#[derive(Debug, Clone, PartialEq)]
pub enum DvKind {
    /// The value's text must be one of `options`.
    List { options: Vec<String> },
    /// Integer values only (a stored 2.5 fails), within the bounds.
    WholeNumber {
        op: CfOp,
        min: Option<f64>,
        max: Option<f64>,
    },
    /// Numeric values within the bounds.
    Decimal {
        op: CfOp,
        min: Option<f64>,
        max: Option<f64>,
    },
    /// Excel date serials within the bounds.
    Date {
        op: CfOp,
        min_serial: Option<f64>,
        max_serial: Option<f64>,
    },
}

/// Alias for [`DvKind`].
pub type DvRuleKind = DvKind;

/// Grouped conditional-formatting rules by their range.
type CfGroups<'a> = Vec<((usize, usize, usize, usize), Vec<&'a CfRule>)>;
/// Data-validation rules paired with the range each one governs.
type DvValid<'a> = Vec<(&'a DvRule, (usize, usize, usize, usize))>;

/// One data-validation rule over an inclusive (r0, c0, r1, c1) range,
/// with the optional error alert and input prompt texts.
#[derive(Debug, Clone, PartialEq)]
pub struct DvRule {
    pub range: (usize, usize, usize, usize),
    pub kind: DvKind,
    pub error_title: Option<String>,
    pub error_msg: Option<String>,
    pub prompt_title: Option<String>,
    pub prompt_msg: Option<String>,
}

impl DvRule {
    /// A rule with no error or prompt texts.
    pub fn new(range: (usize, usize, usize, usize), kind: DvKind) -> DvRule {
        DvRule {
            range,
            kind,
            error_title: None,
            error_msg: None,
            prompt_title: None,
            prompt_msg: None,
        }
    }

    /// True when (row, col) is inside this rule's range.
    pub fn contains(&self, row: usize, col: usize) -> bool {
        range_contains(self.range, row, col)
    }

    /// The validation error for `value`, or `None` when it passes.
    /// See [`validate_against`].
    pub fn validate(&self, value: &GridValue) -> Option<String> {
        validate_against(self, value)
    }
}

/// Highest distinct-value count [`distinct_values`] returns by default.
pub const MAX_DISTINCT_VALUES: usize = 200;

/// AutoFilter state for one sheet: the filtered range (header row first)
/// and, per filtered column, the `value_text` keys kept visible. A column
/// absent from `shown` is unconstrained; a column present with an empty
/// set keeps nothing visible.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AutoFilterState {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
    pub shown: HashMap<usize, HashSet<String>>,
}

impl AutoFilterState {
    /// A filter over the inclusive range with nothing filtered yet.
    pub fn new(r0: usize, c0: usize, r1: usize, c1: usize) -> AutoFilterState {
        AutoFilterState {
            r0,
            c0,
            r1,
            c1,
            shown: HashMap::new(),
        }
    }

    /// The range as a normalized (r0, c0, r1, c1) tuple.
    pub fn range(&self) -> (usize, usize, usize, usize) {
        normalize_range((self.r0, self.c0, self.r1, self.c1))
    }
}

/// (r0, c0, r1, c1) with corners ordered low-to-high.
fn normalize_range(range: (usize, usize, usize, usize)) -> (usize, usize, usize, usize) {
    let (r0, c0, r1, c1) = range;
    (r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1))
}

fn range_contains(range: (usize, usize, usize, usize), row: usize, col: usize) -> bool {
    let (r0, c0, r1, c1) = normalize_range(range);
    row >= r0 && row <= r1 && col >= c0 && col <= c1
}

/// The stored numeric value of a cell: a number, or a formula's cached
/// number. Formulas are never evaluated; an uncached formula (and any
/// text, bool, or empty cell) has no stored number.
fn stored_number(value: &GridValue) -> Option<f64> {
    match value {
        GridValue::Number(n) if n.is_finite() => Some(*n),
        GridValue::Formula {
            cached: Some(CachedValue::Number(n)),
            ..
        } if n.is_finite() => Some(*n),
        _ => None,
    }
}

/// Cut text to at most `max` chars.
fn take_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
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

/// Insert thousands separators into an integer digit string.
fn with_thousands(digits: &str) -> String {
    let bytes = digits.as_bytes();
    let mut out = String::new();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

/// Format a number with a fixed decimal count and optional thousands.
fn format_fixed(n: f64, decimals: usize, thousands: bool) -> String {
    if !n.is_finite() {
        return "0".to_string();
    }
    // Excel rounds half away from zero when displaying; Rust's formatter
    // rounds half to even, so round first at the kept precision.
    let factor = 10f64.powi(decimals as i32);
    let rounded = ((n * factor) + if n >= 0.0 { 0.5 } else { -0.5 }).trunc() / factor;
    let raw = format!("{rounded:.decimals$}", decimals = decimals);
    if !thousands {
        return raw;
    }
    let (sign, rest) = if let Some(r) = raw.strip_prefix('-') {
        ("-", r)
    } else {
        ("", raw.as_str())
    };
    match rest.split_once('.') {
        Some((int, frac)) => format!("{sign}{}.{}", with_thousands(int), frac),
        None => format!("{sign}{}", with_thousands(rest)),
    }
}

/// Convert an Excel date serial (days since 1899-12-30) to (y, m, d) with
/// the civil-from-days algorithm. Serials before 1900-03-01 differ from
/// Excel by its deliberate leap-year bug; dates at or after that match.
fn serial_to_ymd(serial: f64) -> Option<(i32, u32, u32)> {
    if !serial.is_finite() || serial < 0.0 {
        return None;
    }
    // Days since 1970-01-01 for the Excel epoch 1899-12-30.
    let days = serial.floor() as i64 - 25569;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    Some(((y + i64::from(m <= 2)) as i32, m, d))
}

/// Format a serial time fraction as HH:MM.
fn serial_to_hm(serial: f64) -> (u32, u32) {
    let frac = serial.fract();
    let mins = (frac * 1440.0).round() as u32 % 1440;
    (mins / 60, mins % 60)
}

/// The text a cell shows in the grid: its value rendered through its
/// number format. Formula cells show their cached result (values view);
/// the shell picks [`GridValue::display_text`] for formulas view instead.
pub fn format_value_text(value: &GridValue, fmt: &CellFormat) -> String {
    let number: Option<f64> = match value {
        GridValue::Number(n) => Some(*n),
        GridValue::Formula {
            cached: Some(CachedValue::Number(n)),
            ..
        } => Some(*n),
        _ => None,
    };
    let Some(n) = number else {
        return value.value_text();
    };
    match &fmt.num_fmt {
        NumFmt::General => value.value_text(),
        NumFmt::Custom(code) => match render_num_code(code.as_str(), n) {
            Some(text) => text,
            None => value.value_text(),
        },
        NumFmt::Number0 => format_fixed(n, 0, false),
        NumFmt::Number2 => format_fixed(n, 2, false),
        NumFmt::Thousands0 => format_fixed(n, 0, true),
        NumFmt::Thousands2 => format_fixed(n, 2, true),
        NumFmt::Percent0 => format_fixed(n * 100.0, 0, false) + "%",
        NumFmt::Percent2 => format_fixed(n * 100.0, 2, false) + "%",
        NumFmt::Currency => render_num_code("$#,##0.00", n).unwrap_or_else(|| value.value_text()),
        NumFmt::Date => match serial_to_ymd(n) {
            Some((y, m, d)) => format!("{y:04}-{m:02}-{d:02}"),
            None => value.value_text(),
        },
        NumFmt::Time => {
            let (h, mi) = serial_to_hm(n);
            format!("{h:02}:{mi:02}")
        }
        NumFmt::Text => value.value_text(),
    }
}

/// Render `n` with an Excel-style number format code. Returns `None`
/// when the code is not a supported numeric pattern (the caller then
/// falls back to raw text). Supported: quoted literal runs (currency
/// symbols), `0`/`#` digit sections with a decimal part, thousands
/// grouping `#,##0`, percent scaling, and Indian grouping (`#,##,##0`).
pub fn render_num_code(code: &str, n: f64) -> Option<String> {
    let mut prefix = String::new();
    let mut suffix = String::new();
    let mut body = String::new();
    let mut rest = code;
    let mut percent = false;
    loop {
        if let Some(tail) = rest.strip_prefix('"') {
            let end = tail.find('"')?;
            let literal = &tail[..end];
            if body.is_empty() {
                prefix.push_str(literal);
            } else {
                suffix.push_str(literal);
            }
            rest = &tail[end + 1..];
        } else if let Some(tail) = rest.strip_prefix('%') {
            percent = true;
            rest = tail;
        } else if rest.is_empty() {
            break;
        } else {
            // Digit-pattern section; any other character (spaces, letters,
            // symbols) is a literal outside quotes.
            let take = rest
                .bytes()
                .take_while(|b| matches!(b, b'0' | b'#' | b',' | b'.'))
                .count();
            if take == 0 {
                let c = rest.chars().next().unwrap();
                if body.is_empty() {
                    prefix.push(c);
                } else {
                    suffix.push(c);
                }
                rest = &rest[c.len_utf8()..];
            } else {
                body.push_str(&rest[..take]);
                rest = &rest[take..];
            }
        }
    }
    if body.is_empty() {
        return None;
    }
    let (int_part, decimals) = if let Some((i, d)) = body.split_once('.') {
        (i, d.chars().filter(|c| *c == '0').count())
    } else {
        (body.as_str(), 0)
    };
    let grouping = int_part.contains(',');
    let indian = int_part.contains("#,##,");
    let value = if percent { n * 100.0 } else { n };
    let sign = if value < 0.0 { "-" } else { "" };
    let digits = format_fixed(value.abs(), decimals, grouping && !indian);
    let digits = if indian {
        indian_group(&digits.replace(',', ""))
    } else {
        digits
    };
    let mut out = format!("{sign}{prefix}{digits}");
    if percent {
        out.push('%');
    }
    out.push_str(&suffix);
    Some(out)
}

/// Shift a formula's relative cell references by `(dr, dc)` rows and
/// columns — what Excel does when a formula is filled into another cell.
/// `$`-anchored parts stay fixed, quoted text is untouched, and tokens
/// that merely look like references (function names such as `LOG10`)
/// are left alone.
pub fn adjust_formula_refs(src: &str, dr: i64, dc: i64) -> String {
    if dr == 0 && dc == 0 {
        return src.to_string();
    }
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                // Quoted literal: copy through the closing quote.
                let end = src[i + 1..]
                    .find('"')
                    .map_or(bytes.len(), |e| i + 1 + e + 1);
                out.push_str(&src[i..end]);
                i = end;
            }
            b'$' | b'A'..=b'Z' | b'a'..=b'z' => {
                // A reference? `$`? letters(1..=3) `$`? digits(1+), not a
                // function call (no `(` right after the digits).
                let start = i;
                let mut j = i;
                let col_dollar = bytes[j] == b'$';
                if col_dollar {
                    j += 1;
                }
                let letters_start = j;
                while j < bytes.len() && bytes[j].is_ascii_alphabetic() && j - letters_start < 3 {
                    j += 1;
                }
                let letters = &src[letters_start..j];
                let row_dollar = bytes.get(j) == Some(&b'$');
                if row_dollar {
                    j += 1;
                }
                let digits_start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                let digits = &src[digits_start..j];
                let looks_like_ref = !letters.is_empty()
                    && !digits.is_empty()
                    && letters.len() <= 3
                    && bytes.get(j) != Some(&b'(')
                    && (start == 0
                        || !(bytes[start - 1].is_ascii_alphanumeric()
                            || bytes[start - 1] == b'$'
                            || bytes[start - 1] == b'_'));
                if looks_like_ref {
                    let mut col = column_index(letters);
                    let mut row: i64 = digits.parse().unwrap_or(1);
                    if !col_dollar {
                        col = ((col as i64 - 1 + dc).max(0)) as usize + 1;
                    }
                    if !row_dollar {
                        row = (row + dr).max(1);
                    }
                    out.push_str(&format!(
                        "{}{}{}{}",
                        if col_dollar { "$" } else { "" },
                        column_letter_ref(col),
                        if row_dollar { "$" } else { "" },
                        row
                    ));
                    i = j;
                } else {
                    out.push_str(&src[start..start + 1]);
                    i += 1;
                }
            }
            _ => {
                out.push(bytes[i] as char);
                i += 1;
            }
        }
    }
    out
}

/// 1-based column index to letters (1 -> A, 27 -> AA).
fn column_letter_ref(mut col: usize) -> String {
    let mut out = Vec::new();
    while col > 0 {
        col -= 1;
        out.push((b'A' + (col % 26) as u8) as char);
        col /= 26;
    }
    out.into_iter().rev().collect()
}

/// Letters to 1-based column index (A -> 1, AA -> 27).
fn column_index(letters: &str) -> usize {
    letters
        .to_ascii_uppercase()
        .chars()
        .fold(0usize, |acc, c| acc * 26 + (c as usize - 'A' as usize + 1))
}

/// Indian numbering: last three digits, then groups of two (1,23,45,678).
fn indian_group(digits: &str) -> String {
    let (int, frac) = match digits.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (digits, None),
    };
    let n = int.len();
    let mut out = String::new();
    if n > 3 {
        let head_len = (n - 3) % 2;
        if head_len > 0 {
            out.push_str(&int[..head_len]);
            out.push(',');
        }
        let mut i = head_len;
        while i < n - 3 {
            out.push_str(&int[i..i + 2]);
            out.push(',');
            i += 2;
        }
        out.push_str(&int[n - 3..]);
    } else {
        out.push_str(int);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// Currency presets for the format menu: (label, Excel-style code).
pub fn currency_presets() -> &'static [(&'static str, &'static str)] {
    &[
        ("USD $", "\"$\"#,##0.00"),
        ("EUR €", "\"€\"#,##0.00"),
        ("EUR € (suffix)", "#,##0.00 \"€\""),
        ("GBP £", "\"£\"#,##0.00"),
        ("JPY ¥", "\"¥\"#,##0"),
        ("CNY 元", "\"CN¥\"#,##0.00"),
        ("INR ₹", "\"₹\"#,##,##0.00"),
        ("KRW ₩", "\"₩\"#,##0"),
        ("RUB ₽", "\"₽\"#,##0.00"),
        ("BRL R$", "\"R$\"#,##0.00"),
        ("CAD C$", "\"C$\"#,##0.00"),
        ("AUD A$", "\"A$\"#,##0.00"),
        ("CHF", "\"CHF\"#,##0.00"),
    ]
}

/// One worksheet as a sparse-friendly row vector. Missing trailing cells
/// read as empty through [`SheetGrid::cell`]. Formatting, dimensions,
/// merges, and freeze state travel beside the values so a saved copy
/// keeps what the editor applied.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SheetGrid {
    pub name: String,
    pub rows: Vec<Vec<GridValue>>,
    /// Per-cell formatting keyed by (row, col); cells without an entry use
    /// the default format.
    pub formats: HashMap<(usize, usize), CellFormat>,
    /// Column widths in Excel units (characters of the standard font).
    pub col_widths: HashMap<usize, f32>,
    /// Custom heights in points, keyed by zero-based row.
    pub row_heights: HashMap<usize, f32>,
    pub hidden_rows: HashSet<usize>,
    pub hidden_cols: HashSet<usize>,
    /// Merged ranges as (r0, c0, r1, c1) with r0 <= r1 and c0 <= c1.
    pub merges: Vec<(usize, usize, usize, usize)>,
    /// Frozen pane split: rows and columns pinned at the top and left.
    pub freeze_rows: usize,
    pub freeze_cols: usize,
    /// Sheet state written to the copy (`state="hidden"` when true).
    pub hidden: bool,
    pub tab_color: Option<Rgb>,
    /// Conditional-formatting rules, in priority order (first match wins
    /// in [`cf_style_at`]; the writer numbers them from 1 in this order).
    pub cf_rules: Vec<CfRule>,
    /// Data-validation rules over this sheet's cells.
    pub dv_rules: Vec<DvRule>,
    /// Active AutoFilter, when one is set. Clearing it is explicit (see
    /// [`clear_auto_filter`]); `apply_auto_filter` on `None` does nothing
    /// and never touches manually hidden rows.
    pub auto_filter: Option<AutoFilterState>,
}

impl SheetGrid {
    pub fn new(name: String) -> Self {
        Self {
            name,
            ..Self::default()
        }
    }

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

    /// The format at a cell, or the default when none was applied.
    pub fn format_at(&self, row: usize, col: usize) -> CellFormat {
        self.formats.get(&(row, col)).cloned().unwrap_or_default()
    }

    /// Apply one format to every cell in the inclusive range.
    pub fn apply_format(&mut self, r0: usize, c0: usize, r1: usize, c1: usize, fmt: CellFormat) {
        let is_default = fmt == CellFormat::default();
        for r in r0..=r1 {
            for c in c0..=c1 {
                if is_default {
                    self.formats.remove(&(r, c));
                } else {
                    self.formats.insert((r, c), fmt.clone());
                }
            }
        }
    }

    /// The smallest bounds covering every non-empty value, formatted
    /// cell, and merge. None for a blank sheet.
    pub fn used_range(&self) -> Option<(usize, usize, usize, usize)> {
        let mut bounds: Option<(usize, usize, usize, usize)> = None;
        let grow = |r: usize, c: usize, bounds: &mut Option<(usize, usize, usize, usize)>| {
            *bounds = Some(match *bounds {
                None => (r, c, r, c),
                Some((r0, c0, r1, c1)) => (r0.min(r), c0.min(c), r1.max(r), c1.max(c)),
            });
        };
        for (r, row) in self.rows.iter().enumerate() {
            for (c, value) in row.iter().enumerate() {
                if *value != GridValue::Empty {
                    grow(r, c, &mut bounds);
                }
            }
        }
        for &(r, c) in self.formats.keys() {
            grow(r, c, &mut bounds);
        }
        for &(r0, c0, r1, c1) in &self.merges {
            grow(r0, c0, &mut bounds);
            grow(r1, c1, &mut bounds);
        }
        bounds
    }

    /// The merge covering a cell, as (r0, c0, r1, c1), when it is inside one.
    pub fn merge_at(&self, row: usize, col: usize) -> Option<(usize, usize, usize, usize)> {
        self.merges
            .iter()
            .copied()
            .find(|&(r0, c0, r1, c1)| row >= r0 && row <= r1 && col >= c0 && col <= c1)
    }

    /// Keep a lone value in its original type. Multiple displayed values
    /// become space-separated literal text in row order.
    pub fn merge_range(
        &mut self,
        r0: usize,
        c0: usize,
        r1: usize,
        c1: usize,
    ) -> Result<(), String> {
        self.merge_range_displayed(r0, c0, r1, c1, &HashMap::new())
    }

    /// Merge like [`SheetGrid::merge_range`], but formula cells take
    /// their text from `preview` (the editor's displayed results) when
    /// present. A lone formula keeps its formula; preview values are
    /// only read, never stored.
    pub fn merge_range_displayed(
        &mut self,
        r0: usize,
        c0: usize,
        r1: usize,
        c1: usize,
        preview: &HashMap<(usize, usize), CachedValue>,
    ) -> Result<(), String> {
        let (r0, r1) = (r0.min(r1), r0.max(r1));
        let (c0, c1) = (c0.min(c1), c1.max(c1));
        if r0 == r1 && c0 == c1 {
            return Err("Select more than one cell to merge.".to_string());
        }
        let overlaps = self
            .merges
            .iter()
            .any(|&(m0, n0, m1, n1)| r0 <= m1 && r1 >= m0 && c0 <= n1 && c1 >= n0);
        if overlaps {
            return Err("That range overlaps an existing merge.".to_string());
        }
        if r1 >= MAX_GRID_ROWS || c1 >= MAX_GRID_COLS {
            return Err("The range exceeds the worksheet limits.".into());
        }
        // Check the complete result before clearing any source cells.
        let mut joined = String::new();
        let mut first = None;
        let mut count = 0;
        let mut chars = 0;
        for r in r0..=r1 {
            for c in c0..=c1 {
                let value = self.cell(r, c);
                if matches!(value, GridValue::Empty) {
                    continue;
                }
                let text = if value.is_formula() {
                    preview
                        .get(&(r, c))
                        .map_or_else(|| value.value_text(), CachedValue::display_text)
                } else {
                    value.value_text()
                };
                chars += text.chars().count() + usize::from(count > 0);
                if chars > MAX_GRID_TEXT_CHARS {
                    return Err("The combined text is too long for one cell.".into());
                }
                if count == 0 {
                    first = Some(value.clone());
                } else {
                    joined.push(' ');
                }
                joined.push_str(&text);
                count += 1;
            }
        }
        if let Some(value) = first {
            for row in self.rows.iter_mut().take(r1 + 1).skip(r0) {
                for cell in row.iter_mut().take(c1 + 1).skip(c0) {
                    *cell = GridValue::Empty;
                }
            }
            self.ensure(r0, c0);
            self.rows[r0][c0] = if count == 1 {
                value
            } else {
                GridValue::Text(joined)
            };
        }
        self.merges.push((r0, c0, r1, c1));
        Ok(())
    }

    /// Remove the merge covering a cell, keeping the top-left value.
    pub fn unmerge_at(&mut self, row: usize, col: usize) -> bool {
        let Some(target) = self.merge_at(row, col) else {
            return false;
        };
        self.merges.retain(|m| *m != target);
        true
    }

    /// Clear contents, formats, or both over a range.
    pub fn clear_range(&mut self, r0: usize, c0: usize, r1: usize, c1: usize, mode: ClearMode) {
        for r in r0..=r1 {
            for c in c0..=c1 {
                if matches!(mode, ClearMode::Contents | ClearMode::All) {
                    self.ensure(r, c);
                    self.rows[r][c] = GridValue::Empty;
                }
                if matches!(mode, ClearMode::Formats | ClearMode::All) {
                    self.formats.remove(&(r, c));
                }
            }
        }
        if matches!(mode, ClearMode::All) {
            self.merges
                .retain(|&(m0, n0, m1, n1)| m1 < r0 || m0 > r1 || n1 < c0 || n0 > c1);
        }
    }

    /// Copy a rectangular slice (values and formats) for a later paste.
    pub fn copy_range(&self, r0: usize, c0: usize, r1: usize, c1: usize) -> Clipboard {
        let mut values = Vec::new();
        let mut formats = Vec::new();
        for r in r0..=r1 {
            let mut vrow = Vec::new();
            let mut frow = Vec::new();
            for c in c0..=c1 {
                vrow.push(self.cell(r, c).clone());
                frow.push(self.format_at(r, c));
            }
            values.push(vrow);
            formats.push(frow);
        }
        Clipboard { values, formats }
    }

    /// Paste a clipboard slice with its top-left cell at (`row`, `col`).
    /// Returns the pasted bounds.
    pub fn paste_at(
        &mut self,
        row: usize,
        col: usize,
        clip: &Clipboard,
    ) -> (usize, usize, usize, usize) {
        self.paste_at_mode(row, col, clip, PasteMode::All)
    }

    /// Paste a clipboard slice in one [`PasteMode`]: `All` carries
    /// values and formats, `Values` leaves destination formats alone,
    /// and `Formats` leaves destination values alone. Cells past the
    /// grid caps are not written. Returns the nominal pasted bounds.
    pub fn paste_at_mode(
        &mut self,
        row: usize,
        col: usize,
        clip: &Clipboard,
        mode: PasteMode,
    ) -> (usize, usize, usize, usize) {
        let r1 = row + clip.values.len().saturating_sub(1);
        let c1 = col + clip.values.first().map_or(0, |r| r.len()).saturating_sub(1);
        if mode == PasteMode::Formats {
            for (dr, frow) in clip.formats.iter().enumerate() {
                for (dc, fmt) in frow.iter().enumerate() {
                    let (r, c) = (row + dr, col + dc);
                    if r >= MAX_GRID_ROWS || c >= MAX_GRID_COLS {
                        continue;
                    }
                    if *fmt == CellFormat::default() {
                        self.formats.remove(&(r, c));
                    } else {
                        self.formats.insert((r, c), fmt.clone());
                    }
                }
            }
            return (row, col, r1, c1);
        }
        for (dr, vrow) in clip.values.iter().enumerate() {
            for (dc, value) in vrow.iter().enumerate() {
                let (r, c) = (row + dr, col + dc);
                if r >= MAX_GRID_ROWS || c >= MAX_GRID_COLS {
                    continue;
                }
                self.ensure(r, c);
                self.rows[r][c] = value.clone();
                if mode == PasteMode::All {
                    let fmt = clip
                        .formats
                        .get(dr)
                        .and_then(|r| r.get(dc))
                        .cloned()
                        .unwrap_or_default();
                    if fmt == CellFormat::default() {
                        self.formats.remove(&(r, c));
                    } else {
                        self.formats.insert((r, c), fmt);
                    }
                }
            }
        }
        (row, col, r1, c1)
    }

    /// Split the text cells of a range on `delimiter` into the columns
    /// beside them (Text-to-Columns). Only [`GridValue::Text`] cells are
    /// read and split, verbatim (no trimming, no number conversion);
    /// empty fields become empty cells and non-text cells are left
    /// alone. Source texts are snapshotted first, so spill into a
    /// neighbouring source column does not cascade. Spill past the last
    /// grid column is dropped.
    pub fn text_to_columns(&mut self, r0: usize, c0: usize, r1: usize, c1: usize, delimiter: char) {
        let (r0, r1) = (r0.min(r1), r0.max(r1));
        let (c0, c1) = (c0.min(c1), c1.max(c1));
        let r1 = r1.min(MAX_GRID_ROWS - 1);
        let c1 = c1.min(MAX_GRID_COLS - 1);
        if r0 > r1 || c0 > c1 || r0 >= MAX_GRID_ROWS || c0 >= MAX_GRID_COLS {
            return;
        }
        let mut source: Vec<Vec<Option<String>>> = Vec::new();
        for r in r0..=r1 {
            let mut row = Vec::new();
            for c in c0..=c1 {
                row.push(match self.cell(r, c) {
                    GridValue::Text(s) => Some(s.clone()),
                    _ => None,
                });
            }
            source.push(row);
        }
        for (dr, srow) in source.iter().enumerate() {
            for (dc, text) in srow.iter().enumerate() {
                let Some(text) = text else { continue };
                let dest_col = c0 + dc;
                for (i, part) in text.split(delimiter).enumerate() {
                    let c = dest_col + i;
                    if c >= MAX_GRID_COLS {
                        break;
                    }
                    self.ensure(r0 + dr, c);
                    self.rows[r0 + dr][c] = if part.is_empty() {
                        GridValue::Empty
                    } else {
                        GridValue::Text(part.to_string())
                    };
                }
            }
        }
    }

    /// Distinct `value_text` keys in `col`, sorted numbers before text.
    /// See [`distinct_values`].
    pub fn distinct_values(&self, col: usize, cap: usize, skip_rows: usize) -> Vec<String> {
        distinct_values(self, col, cap, skip_rows)
    }

    /// Hide the rows the active AutoFilter excludes. See
    /// [`apply_auto_filter`]; a no-op when `auto_filter` is `None`.
    pub fn apply_auto_filter(&mut self) {
        apply_auto_filter(self);
    }

    /// Remove the active AutoFilter and unhide its range rows. See
    /// [`clear_auto_filter`].
    pub fn clear_auto_filter(&mut self) {
        clear_auto_filter(self);
    }

    /// Fill the top row of a range down over the rows below it.
    pub fn fill_down(&mut self, r0: usize, c0: usize, r1: usize, c1: usize) {
        let clip = self.copy_range(r0, c0, r0, c1);
        for r in (r0 + 1)..=r1 {
            self.paste_at(r, c0, &clip);
        }
    }

    /// Fill the left column of a range right over the columns beside it.
    pub fn fill_right(&mut self, r0: usize, c0: usize, r1: usize, c1: usize) {
        let clip = self.copy_range(r0, c0, r1, c0);
        for c in (c0 + 1)..=c1 {
            self.paste_at(r0, c, &clip);
        }
    }

    /// Stable-sort the rows of a range by one column. Numbers sort before
    /// text ascending (Excel's rule); empty cells go last either way.
    pub fn sort_range(
        &mut self,
        r0: usize,
        c0: usize,
        r1: usize,
        c1: usize,
        key_col: usize,
        descending: bool,
    ) {
        let mut block: Vec<Vec<GridValue>> = (r0..=r1)
            .map(|r| (c0..=c1).map(|c| self.cell(r, c).clone()).collect())
            .collect();
        let offset = key_col.saturating_sub(c0);
        let key = |v: &GridValue| -> (u8, f64, String) {
            match v {
                GridValue::Empty => (3, 0.0, String::new()),
                GridValue::Number(n) => (0, *n, String::new()),
                GridValue::Bool(b) => (1, if *b { 1.0 } else { 0.0 }, String::new()),
                GridValue::Formula {
                    cached: Some(CachedValue::Number(n)),
                    ..
                } => (0, *n, String::new()),
                other => (2, 0.0, other.value_text().to_lowercase()),
            }
        };
        block.sort_by(|a, b| {
            let ka = a.get(offset).map_or((3, 0.0, String::new()), key);
            let kb = b.get(offset).map_or((3, 0.0, String::new()), key);
            let ord =
                ka.0.cmp(&kb.0)
                    .then_with(|| ka.1.partial_cmp(&kb.1).unwrap_or(std::cmp::Ordering::Equal))
                    .then_with(|| ka.2.cmp(&kb.2));
            if descending && ka.0 != 3 && kb.0 != 3 {
                ord.reverse()
            } else {
                ord
            }
        });
        for (i, row) in block.iter().enumerate() {
            for (j, value) in row.iter().enumerate() {
                self.ensure(r0 + i, c0 + j);
                self.rows[r0 + i][c0 + j] = value.clone();
            }
        }
    }

    /// Insert blank rows at `at`. Dimensions and formatting may extend
    /// beyond the last row with values.
    pub fn insert_rows(&mut self, at: usize, count: usize) {
        if count == 0 {
            return;
        }
        let len = self.rows.len();
        if len <= at {
            self.rows.resize(at + count, Vec::new());
        } else {
            for _ in 0..count {
                self.rows.insert(at, Vec::new());
            }
        }
        self.formats = shift_keys(self.formats.clone(), Shift::Row(at, count));
        self.row_heights =
            shift_sizes(std::mem::take(&mut self.row_heights), Shift::Row(at, count));
        self.hidden_rows = shift_set(self.hidden_rows.clone(), Shift::Row(at, count));
        self.merges = shift_merges(self.merges.clone(), Shift::Row(at, count));
        if self.freeze_rows > at {
            self.freeze_rows += count;
        }
    }

    /// Delete rows starting at `at`, pulling everything below up. Merges
    /// touching the deleted band shrink or go away.
    pub fn delete_rows(&mut self, at: usize, count: usize) {
        if count == 0 {
            return;
        }
        if at < self.rows.len() {
            let end = (at + count).min(self.rows.len());
            self.rows.drain(at..end);
        }
        self.formats = shift_keys(self.formats.clone(), Shift::DelRow(at, count));
        self.row_heights = shift_sizes(
            std::mem::take(&mut self.row_heights),
            Shift::DelRow(at, count),
        );
        self.hidden_rows = shift_set(self.hidden_rows.clone(), Shift::DelRow(at, count));
        self.merges = shift_merges(self.merges.clone(), Shift::DelRow(at, count));
        if self.freeze_rows > at + count {
            self.freeze_rows -= count;
        } else if self.freeze_rows > at {
            self.freeze_rows = at;
        }
    }

    /// Insert blank columns at `at` across every row.
    pub fn insert_cols(&mut self, at: usize, count: usize) {
        if count == 0 {
            return;
        }
        for row in self.rows.iter_mut() {
            if at <= row.len() {
                for _ in 0..count {
                    row.insert(at, GridValue::Empty);
                }
            }
        }
        self.formats = shift_keys(self.formats.clone(), Shift::Col(at, count));
        self.hidden_cols = shift_set(self.hidden_cols.clone(), Shift::Col(at, count));
        self.col_widths = shift_sizes(std::mem::take(&mut self.col_widths), Shift::Col(at, count));
        self.merges = shift_merges(self.merges.clone(), Shift::Col(at, count));
        if self.freeze_cols > at {
            self.freeze_cols += count;
        }
    }

    /// Delete columns starting at `at` across every row.
    pub fn delete_cols(&mut self, at: usize, count: usize) {
        if count == 0 {
            return;
        }
        for row in self.rows.iter_mut() {
            if at < row.len() {
                let end = (at + count).min(row.len());
                row.drain(at..end);
            }
        }
        self.formats = shift_keys(self.formats.clone(), Shift::DelCol(at, count));
        self.hidden_cols = shift_set(self.hidden_cols.clone(), Shift::DelCol(at, count));
        self.col_widths = shift_sizes(
            std::mem::take(&mut self.col_widths),
            Shift::DelCol(at, count),
        );
        self.merges = shift_merges(self.merges.clone(), Shift::DelCol(at, count));
    }
}

/// Evaluate a stored number against a `cellIs` comparison. Between
/// operators need both threshold values; anything else needs one.
fn cell_is_matches(op: CfOp, value: f64, values: &[f64]) -> bool {
    match op {
        CfOp::Between | CfOp::NotBetween => {
            let (Some(&lo), Some(&hi)) = (values.first(), values.get(1)) else {
                return false;
            };
            if op == CfOp::Between {
                value >= lo && value <= hi
            } else {
                value < lo || value > hi
            }
        }
        _ => {
            let Some(&threshold) = values.first() else {
                return false;
            };
            match op {
                CfOp::GreaterThan => value > threshold,
                CfOp::GreaterOrEqual => value >= threshold,
                CfOp::LessThan => value < threshold,
                CfOp::LessOrEqual => value <= threshold,
                CfOp::Equal => value == threshold,
                CfOp::NotEqual => value != threshold,
                CfOp::Between | CfOp::NotBetween => unreachable!(),
            }
        }
    }
}

/// Evaluate a stored number against validation bounds: (low, high) for
/// the between operators, the primary threshold (`min`, falling back to
/// `max`) for the rest. A missing bound imposes no limit on its side.
fn bounds_match(op: CfOp, value: f64, min: Option<f64>, max: Option<f64>) -> bool {
    match op {
        CfOp::Between => {
            value >= min.unwrap_or(f64::NEG_INFINITY) && value <= max.unwrap_or(f64::INFINITY)
        }
        CfOp::NotBetween => {
            value < min.unwrap_or(f64::NEG_INFINITY) || value > max.unwrap_or(f64::INFINITY)
        }
        CfOp::GreaterThan
        | CfOp::GreaterOrEqual
        | CfOp::LessThan
        | CfOp::LessOrEqual
        | CfOp::Equal
        | CfOp::NotEqual => {
            let Some(threshold) = min.or(max) else {
                return true;
            };
            cell_is_matches(op, value, &[threshold])
        }
    }
}

fn lerp_rgb(from: Rgb, to: Rgb, t: f64) -> Rgb {
    let mix = |a: u8, b: u8| -> u8 {
        let v = (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round();
        v.clamp(0.0, 255.0) as u8
    };
    (mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2))
}

/// The effective (min, max) a color-scale rule blends over: the rule's
/// own bounds where set, otherwise the smallest/largest stored numeric
/// values in its range. `None` when the rule is not a color scale and
/// no bound can be determined.
pub fn cf_color_scale_extremes(sheet: &SheetGrid, rule: &CfRule) -> Option<(f64, f64)> {
    let CfKind::ColorScale {
        min_value,
        max_value,
        ..
    } = &rule.kind
    else {
        return None;
    };
    let (r0, c0, r1, c1) = normalize_range(rule.range);
    let r1 = r1
        .min(MAX_GRID_ROWS - 1)
        .min(sheet.rows.len().saturating_sub(1));
    let c1 = c1.min(MAX_GRID_COLS - 1);
    let mut lo: Option<f64> = None;
    let mut hi: Option<f64> = None;
    if r0 <= r1 && c0 <= c1 && !sheet.rows.is_empty() {
        for r in r0..=r1 {
            for c in c0..=c1 {
                if let Some(n) = stored_number(sheet.cell(r, c)) {
                    lo = Some(lo.map_or(n, |v| v.min(n)));
                    hi = Some(hi.map_or(n, |v| v.max(n)));
                }
            }
        }
    }
    let min = (*min_value).or(lo).or(hi)?;
    let max = (*max_value).or(hi).or(lo).unwrap_or(min).max(min);
    Some((min, max))
}

/// The display patch a conditional-formatting rule demands at one cell:
/// a default [`CellFormat`] carrying only the rule's fill, font color,
/// and bold flag, so callers merge it over the cell's own format.
///
/// Comparisons run on the cell's stored/cached value only (see
/// [`stored_number`]): text, bools, blanks, and uncached formulas never
/// match, and formulas are never evaluated. Color scales blend by the
/// value's position between the range extremes (see
/// [`cf_color_scale_extremes`]). The first matching rule in sheet order
/// wins; `None` when no rule matches.
pub fn cf_style_at(
    sheet: &SheetGrid,
    row: usize,
    col: usize,
    value: &GridValue,
) -> Option<CellFormat> {
    let number = stored_number(value)?;
    for rule in &sheet.cf_rules {
        if !rule.contains(row, col) {
            continue;
        }
        match &rule.kind {
            CfKind::CellIs {
                op,
                values,
                fill,
                font_color,
                bold,
            } => {
                if cell_is_matches(*op, number, values) {
                    return Some(CellFormat {
                        fill: *fill,
                        color: *font_color,
                        bold: *bold,
                        ..CellFormat::default()
                    });
                }
            }
            CfKind::ColorScale {
                min_color,
                max_color,
                ..
            } => {
                let (lo, hi) = cf_color_scale_extremes(sheet, rule)?;
                let t = if hi > lo {
                    ((number - lo) / (hi - lo)).clamp(0.0, 1.0)
                } else {
                    0.5
                };
                return Some(CellFormat {
                    fill: Some(lerp_rgb(*min_color, *max_color, t)),
                    ..CellFormat::default()
                });
            }
        }
    }
    None
}

/// Bounds phrase for default validation messages ("between 2 and 5",
/// "greater than 3"); shared by whole/decimal/date wording.
fn bounds_phrase(
    op: CfOp,
    min: Option<f64>,
    max: Option<f64>,
    fmt: &dyn Fn(f64) -> String,
) -> String {
    match op {
        CfOp::Between => match (min, max) {
            (Some(lo), Some(hi)) => format!("between {} and {}", fmt(lo), fmt(hi)),
            (Some(lo), None) => format!("at least {}", fmt(lo)),
            (None, Some(hi)) => format!("at most {}", fmt(hi)),
            (None, None) => "within range".to_string(),
        },
        CfOp::NotBetween => match (min, max) {
            (Some(lo), Some(hi)) => format!("outside {} and {}", fmt(lo), fmt(hi)),
            _ => "outside range".to_string(),
        },
        CfOp::GreaterThan => format!("greater than {}", fmt(min.or(max).unwrap_or(0.0))),
        CfOp::GreaterOrEqual => format!("at least {}", fmt(min.or(max).unwrap_or(0.0))),
        CfOp::LessThan => format!("less than {}", fmt(min.or(max).unwrap_or(0.0))),
        CfOp::LessOrEqual => format!("at most {}", fmt(min.or(max).unwrap_or(0.0))),
        CfOp::Equal => format!("equal to {}", fmt(min.or(max).unwrap_or(0.0))),
        CfOp::NotEqual => format!("not equal to {}", fmt(min.or(max).unwrap_or(0.0))),
    }
}

fn dv_default_error(kind: &DvKind) -> String {
    match kind {
        DvKind::List { options } => {
            if options.is_empty() {
                "This value is not allowed.".to_string()
            } else {
                format!("Choose one of: {}.", options.join(", "))
            }
        }
        DvKind::WholeNumber { op, min, max } => format!(
            "Enter a whole number {}.",
            bounds_phrase(*op, *min, *max, &format_number)
        ),
        DvKind::Decimal { op, min, max } => format!(
            "Enter a number {}.",
            bounds_phrase(*op, *min, *max, &format_number)
        ),
        DvKind::Date {
            op,
            min_serial,
            max_serial,
        } => {
            let fmt = |s: f64| match serial_to_ymd(s) {
                Some((y, m, d)) => format!("{y:04}-{m:02}-{d:02}"),
                None => format_number(s),
            };
            format!(
                "Enter a date {}.",
                bounds_phrase(*op, *min_serial, *max_serial, &fmt)
            )
        }
    }
}

/// Check one value against a data-validation rule. Returns `None` when
/// the value passes — including blanks, which stay valid — and the
/// rule's custom error message (or a plain default) when it does not.
///
/// Only stored/cached values are judged: a formula without a cached
/// result always passes here, because judging it would mean evaluating
/// it. List rules compare the value's `value_text`; whole-number rules
/// also require an integral value; date rules compare serials.
pub fn validate_against(rule: &DvRule, value: &GridValue) -> Option<String> {
    if matches!(value, GridValue::Empty) {
        return None;
    }
    if matches!(value, GridValue::Formula { cached: None, .. }) {
        return None;
    }
    let failed = match &rule.kind {
        DvKind::List { options } => {
            let text = value.value_text();
            !options.iter().any(|o| o == &text)
        }
        DvKind::WholeNumber { op, min, max } => match stored_number(value) {
            Some(n) => n.fract() != 0.0 || !bounds_match(*op, n, *min, *max),
            None => true,
        },
        DvKind::Decimal { op, min, max } => match stored_number(value) {
            Some(n) => !bounds_match(*op, n, *min, *max),
            None => true,
        },
        DvKind::Date {
            op,
            min_serial,
            max_serial,
        } => match stored_number(value) {
            Some(n) => !bounds_match(*op, n, *min_serial, *max_serial),
            None => true,
        },
    };
    if !failed {
        return None;
    }
    match &rule.error_msg {
        Some(msg) if !msg.is_empty() => Some(msg.clone()),
        _ => Some(dv_default_error(&rule.kind)),
    }
}

/// Distinct `value_text` keys present in `col`, for building an
/// AutoFilter's `shown` set. Numbers (including cached formula results)
/// sort first, ascending; then bools, then text alphabetically
/// (case-insensitive); blanks are skipped. At most `cap` entries are
/// returned (pass [`MAX_DISTINCT_VALUES`] for the usual cap).
pub fn distinct_values(sheet: &SheetGrid, col: usize, cap: usize, skip_rows: usize) -> Vec<String> {
    if cap == 0 || col >= MAX_GRID_COLS {
        return Vec::new();
    }
    // value_text -> (class, numeric key, lowercase key)
    let mut seen: HashMap<String, (u8, f64, String)> = HashMap::new();
    for row in sheet.rows.iter().skip(skip_rows) {
        let Some(value) = row.get(col) else { continue };
        if matches!(value, GridValue::Empty) {
            continue;
        }
        let text = value.value_text();
        if text.is_empty() {
            continue;
        }
        let key = match value {
            GridValue::Number(n) if n.is_finite() => (0u8, *n, String::new()),
            GridValue::Formula {
                cached: Some(CachedValue::Number(n)),
                ..
            } if n.is_finite() => (0u8, *n, String::new()),
            GridValue::Bool(b) => (1u8, if *b { 1.0 } else { 0.0 }, String::new()),
            _ => (2u8, 0.0, text.to_lowercase()),
        };
        seen.entry(text).or_insert(key);
    }
    let mut entries: Vec<(String, (u8, f64, String))> = seen.into_iter().collect();
    entries.sort_by(|a, b| {
        a.1.0
            .cmp(&b.1.0)
            .then_with(|| {
                a.1.1
                    .partial_cmp(&b.1.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.1.2.cmp(&b.1.2))
            .then_with(|| a.0.cmp(&b.0))
    });
    entries.truncate(cap);
    entries.into_iter().map(|(text, _)| text).collect()
}

/// Apply the sheet's AutoFilter: within its range, every row below the
/// header whose `value_text` is not in a filtered column's `shown` set
/// becomes hidden, and rows that pass become visible. The header row
/// is never hidden by the filter, and rows outside the range keep
/// their hidden state.
///
/// When `auto_filter` is `None` this does nothing at all — manually
/// hidden rows are never touched by applying a filter that is not
/// there. Callers who hid rows by hand inside an active filter's range
/// should expect those rows to be recomputed here.
pub fn apply_auto_filter(sheet: &mut SheetGrid) {
    let Some(state) = sheet.auto_filter.clone() else {
        return;
    };
    let (r0, c0, r1, c1) = state.range();
    let filtered: Vec<(usize, &HashSet<String>)> = state
        .shown
        .iter()
        .filter(|&(&col, _)| col >= c0 && col <= c1)
        .map(|(&col, set)| (col, set))
        .collect();
    for r in (r0 + 1)..=r1 {
        let hidden = filtered
            .iter()
            .any(|&(col, set)| !set.contains(&sheet.cell(r, col).value_text()));
        if hidden {
            sheet.hidden_rows.insert(r);
        } else {
            sheet.hidden_rows.remove(&r);
        }
    }
}

/// Remove the sheet's AutoFilter and unhide every row in its range.
/// Rows outside the range keep their hidden state, and rows hidden by
/// hand inside the range are unhidden too — the filter does not track
/// which hidden rows it hid (the documented simplification). When
/// `auto_filter` is `None` this is a no-op and manually hidden rows
/// are preserved.
pub fn clear_auto_filter(sheet: &mut SheetGrid) {
    let Some(state) = sheet.auto_filter.take() else {
        return;
    };
    let (r0, _, r1, _) = state.range();
    for r in r0..=r1 {
        sheet.hidden_rows.remove(&r);
    }
}

#[derive(Clone, Copy)]
enum Shift {
    Row(usize, usize),
    Col(usize, usize),
    DelRow(usize, usize),
    DelCol(usize, usize),
}

fn shift_keys(
    map: HashMap<(usize, usize), CellFormat>,
    shift: Shift,
) -> HashMap<(usize, usize), CellFormat> {
    map.into_iter()
        .filter_map(|((r, c), v)| {
            let moved = match shift {
                Shift::Row(at, n) if r >= at => Some((r + n, c)),
                Shift::Col(at, n) if c >= at => Some((r, c + n)),
                Shift::DelRow(at, n) if r >= at + n => Some((r - n, c)),
                Shift::DelRow(at, _) if r < at => Some((r, c)),
                Shift::DelCol(at, n) if c >= at + n => Some((r, c - n)),
                Shift::DelCol(at, _) if c < at => Some((r, c)),
                _ => None,
            };
            // Rows/cols at or after the insertion point move; other
            // inserts keep everything. Deletes below the band drop the
            // cells inside it via the None arms above.
            let moved = moved.or(match shift {
                Shift::Row(at, _) if r < at => Some((r, c)),
                Shift::Col(at, _) if c < at => Some((r, c)),
                _ => None,
            });
            moved.map(|k| (k, v))
        })
        .collect()
}

fn shifted_index(i: usize, shift: Shift) -> Option<usize> {
    match shift {
        Shift::Row(at, n) | Shift::Col(at, n) if i >= at => i.checked_add(n),
        Shift::DelRow(at, n) | Shift::DelCol(at, n) if i >= at => {
            i.checked_sub(n).filter(|&new| new >= at)
        }
        _ => Some(i),
    }
}

fn shift_set(set: HashSet<usize>, shift: Shift) -> HashSet<usize> {
    set.into_iter()
        .filter_map(|i| shifted_index(i, shift))
        .collect()
}

fn shift_sizes(map: HashMap<usize, f32>, shift: Shift) -> HashMap<usize, f32> {
    map.into_iter()
        .filter_map(|(i, v)| shifted_index(i, shift).map(|new| (new, v)))
        .collect()
}

fn shift_merges(
    merges: Vec<(usize, usize, usize, usize)>,
    shift: Shift,
) -> Vec<(usize, usize, usize, usize)> {
    merges
        .into_iter()
        .filter_map(|(r0, c0, r1, c1)| {
            let (r0, c0, r1, c1) = match shift {
                Shift::Row(at, n) => {
                    let grow = |x: usize| if x >= at { x + n } else { x };
                    let r1n = if r1 >= at && r0 < at {
                        r1 + n
                    } else {
                        grow(r1)
                    };
                    (grow(r0), c0, r1n, c1)
                }
                Shift::Col(at, n) => {
                    let grow = |x: usize| if x >= at { x + n } else { x };
                    let c1n = if c1 >= at && c0 < at {
                        c1 + n
                    } else {
                        grow(c1)
                    };
                    (r0, grow(c0), r1, c1n)
                }
                Shift::DelRow(at, n) => {
                    let map = |x: usize| {
                        if x >= at + n {
                            Some(x - n)
                        } else if x >= at {
                            None
                        } else {
                            Some(x)
                        }
                    };
                    match (map(r0), map(r1)) {
                        (Some(a), Some(b)) if a <= b => (a, c0, b, c1),
                        (None, Some(b)) => (at, c0, b, c1),
                        (Some(a), None) => (a, c0, at.saturating_sub(1), c1),
                        _ => return None,
                    }
                }
                Shift::DelCol(at, n) => {
                    let map = |x: usize| {
                        if x >= at + n {
                            Some(x - n)
                        } else if x >= at {
                            None
                        } else {
                            Some(x)
                        }
                    };
                    match (map(c0), map(c1)) {
                        (Some(a), Some(b)) if a <= b => (r0, a, r1, b),
                        (None, Some(b)) => (r0, at, r1, b),
                        (Some(a), None) => (r0, a, r1, at.saturating_sub(1)),
                        _ => return None,
                    }
                }
            };
            // A merge collapsed to one cell by a delete stops being a merge.
            if r0 == r1 && c0 == c1 {
                None
            } else {
                Some((r0, c0, r1, c1))
            }
        })
        .collect()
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

/// Bound on one package part read for style metadata. Larger parts are
/// skipped whole rather than truncated mid-document.
const MAX_STYLE_PART_BYTES: u64 = 16 * 1024 * 1024;

/// Read one ZIP part as text under a hard cap. None when missing, over
/// the cap, or not valid UTF-8.
fn read_zip_part(path: &Path, part: &str) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut entry = archive.by_name(part).ok()?;
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(MAX_STYLE_PART_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_STYLE_PART_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Undo the five predefined XML entities plus numeric character refs.
fn xml_unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        match tail.find(';') {
            Some(semi) if semi <= 10 => {
                let ent = &tail[1..semi];
                let decoded: Option<String> = match ent {
                    "amp" => Some("&".to_string()),
                    "lt" => Some("<".to_string()),
                    "gt" => Some(">".to_string()),
                    "quot" => Some("\"".to_string()),
                    "apos" => Some("'".to_string()),
                    _ => ent
                        .strip_prefix("#x")
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()))
                        .and_then(char::from_u32)
                        .map(|c| c.to_string()),
                };
                match decoded {
                    Some(s) => out.push_str(&s),
                    None => out.push_str(&tail[..=semi]),
                }
                rest = &tail[semi + 1..];
            }
            _ => {
                out.push_str(tail);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Attributes of one tag's inner text ("name=\"x\" sheetId=\"1\"").
fn tag_attrs(inner: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && bytes[i] != b'=' && !(bytes[i] as char).is_whitespace() {
            i += 1;
        }
        let key = &inner[start..i];
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
            let quote = bytes[i];
            i += 1;
            let vstart = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            if !key.is_empty() {
                attrs.push((key.to_string(), xml_unescape(&inner[vstart..i])));
            }
            i += 1;
        }
    }
    attrs
}

fn attr_value<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// Every element named `name` as (attributes, inner xml). Self-closing
/// elements get empty inner xml. Namespaced spellings (`x:name`) match by
/// local name so real-world writers (which use default namespaces here)
/// parse the same way.
fn find_elements(xml: &str, name: &str) -> Vec<(Vec<(String, String)>, String)> {
    let mut out = Vec::new();
    let bytes = xml.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        // Tag name runs to whitespace, '/' or '>'.
        let start = i + 1;
        let mut end = start;
        while end < bytes.len()
            && !(bytes[end] as char).is_whitespace()
            && bytes[end] != b'/'
            && bytes[end] != b'>'
        {
            end += 1;
        }
        let raw = &xml[start..end];
        let local = raw.rsplit(':').next().unwrap_or(raw);
        if local != name {
            i = end.max(i + 1);
            continue;
        }
        let Some(gt_rel) = xml[end..].find('>') else {
            break;
        };
        let gt = end + gt_rel;
        let inner_tag = &xml[start..gt];
        let self_closing = inner_tag.trim_end().ends_with('/');
        let attrs = tag_attrs(&xml[end..gt]);
        if self_closing {
            out.push((attrs, String::new()));
            i = gt + 1;
            continue;
        }
        // Find the matching close tag (same local name), counting nesting.
        let close_pat = format!("</{raw}");
        let mut depth = 1usize;
        let mut scan = gt + 1;
        let mut close_at = None;
        while scan < xml.len() {
            if xml[scan..].starts_with(&close_pat) {
                depth -= 1;
                if depth == 0 {
                    close_at = Some(scan);
                    break;
                }
                scan += close_pat.len();
                continue;
            }
            if xml[scan..].starts_with('<') {
                // Possible nested open of the same name.
                let nstart = scan + 1;
                let mut nend = nstart;
                while nend < xml.len()
                    && !(bytes[nend] as char).is_whitespace()
                    && bytes[nend] != b'/'
                    && bytes[nend] != b'>'
                {
                    nend += 1;
                }
                if &xml[nstart..nend] == raw
                    && let Some(rel) = xml[nend..].find('>')
                {
                    if !xml[nstart..nend + rel].trim_end().ends_with('/') {
                        depth += 1;
                    }
                    scan = nend + rel + 1;
                    continue;
                }
            }
            scan += 1;
        }
        match close_at {
            Some(at) => {
                out.push((attrs, xml[gt + 1..at].to_string()));
                i = at + close_pat.len();
            }
            None => {
                out.push((attrs, xml[gt + 1..].to_string()));
                break;
            }
        }
    }
    out
}

/// ARGB hex ("FF2E7D4F") to Rgb; theme colors have no fixed RGB and read
/// as None.
fn parse_rgb_attr(value: &str) -> Option<Rgb> {
    let hex: String = value.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() < 6 {
        return None;
    }
    let tail = &hex[hex.len() - 6..];
    let r = u8::from_str_radix(&tail[0..2], 16).ok()?;
    let g = u8::from_str_radix(&tail[2..4], 16).ok()?;
    let b = u8::from_str_radix(&tail[4..6], 16).ok()?;
    Some((r, g, b))
}

/// Parse an A1 reference ("$B$12") into 0-based (row, col).
fn parse_a1_ref(text: &str) -> Option<(usize, usize)> {
    let cleaned: String = text.chars().filter(|c| *c != '$').collect();
    let split = cleaned.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = cleaned.split_at(split);
    if letters.is_empty() || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut col = 0usize;
    for ch in letters.chars() {
        if !ch.is_ascii_alphabetic() {
            return None;
        }
        col = col * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
        if col > MAX_GRID_COLS * 4 {
            return None;
        }
    }
    let row: usize = digits.parse().ok()?;
    if row == 0 {
        return None;
    }
    Some((row - 1, col - 1))
}

/// An A1 range ("$B$2:$D$9" or a single "$B$2") as a normalized
/// 0-based range clamped to the grid caps. None when the start cell is
/// unparsable or already past the caps.
fn parse_ref_range(text: &str) -> Option<(usize, usize, usize, usize)> {
    let mut parts = text.trim().split(':');
    let a = parse_a1_ref(parts.next()?)?;
    let b = match parts.next() {
        Some(second) => parse_a1_ref(second)?,
        None => a,
    };
    if parts.next().is_some() {
        return None;
    }
    if a.0 >= MAX_GRID_ROWS || a.1 >= MAX_GRID_COLS {
        return None;
    }
    Some((
        a.0.min(b.0),
        a.1.min(b.1),
        a.0.max(b.0).min(MAX_GRID_ROWS - 1),
        a.1.max(b.1).min(MAX_GRID_COLS - 1),
    ))
}

/// A normalized range clamped to the grid caps for writing; None when
/// its start is past the caps.
fn clamped_writer_range(
    range: (usize, usize, usize, usize),
) -> Option<(usize, usize, usize, usize)> {
    let (r0, c0, r1, c1) = normalize_range(range);
    if r0 >= MAX_GRID_ROWS || c0 >= MAX_GRID_COLS {
        return None;
    }
    Some((r0, c0, r1.min(MAX_GRID_ROWS - 1), c1.min(MAX_GRID_COLS - 1)))
}

/// "A1" for a single cell, "A1:B2" otherwise, from a normalized range.
fn range_ref_string(range: (usize, usize, usize, usize)) -> String {
    let (r0, c0, r1, c1) = range;
    if (r0, c0) == (r1, c1) {
        a1_ref(r0, c0)
    } else {
        format!("{}:{}", a1_ref(r0, c0), a1_ref(r1, c1))
    }
}

/// True when `text` opens with an Excel `_xHHHH_` escape.
fn has_x_escape(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 7
        && bytes[0] == b'_'
        && (bytes[1] == b'x' || bytes[1] == b'X')
        && bytes[2].is_ascii_hexdigit()
        && bytes[3].is_ascii_hexdigit()
        && bytes[4].is_ascii_hexdigit()
        && bytes[5].is_ascii_hexdigit()
        && bytes[6] == b'_'
}

/// Encode one AutoFilter value for a `filter` attribute: whitespace is
/// written as `_xHHHH_` escapes (the way Excel writes it, where a bare
/// space would also survive, but escapes keep values unambiguous), and
/// the underscore of a literal `_xHHHH_`-looking substring is escaped
/// so it round-trips. Callers still XML-escape the result.
fn encode_filter_value(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let ch = rest.chars().next().unwrap_or(' ');
        let step = ch.len_utf8();
        match ch {
            ' ' => out.push_str("_x0020_"),
            '\t' => out.push_str("_x0009_"),
            '\n' => out.push_str("_x000A_"),
            '\r' => out.push_str("_x000D_"),
            '_' if has_x_escape(rest) => out.push_str("_x005f_"),
            _ => out.push(ch),
        }
        rest = &rest[step..];
    }
    out
}

/// Undo [`encode_filter_value`] (and Excel's own `_xHHHH_` escapes).
fn decode_filter_value(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let ch = rest.chars().next().unwrap_or(' ');
        let step = ch.len_utf8();
        if ch == '_' && has_x_escape(rest) {
            let hex = &rest[2..6];
            match u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                Some(decoded) => {
                    out.push(decoded);
                    rest = &rest[7..];
                    continue;
                }
                None => out.push(ch),
            }
        } else {
            out.push(ch);
        }
        rest = &rest[step..];
    }
    out
}

/// The dxf tables from xl/styles.xml as (fill, font color, bold) per
/// entry, for `cellIs` conditional formatting. A dxf fill may spell its
/// color as fgColor (ours) or bgColor (Excel's); both are accepted.
fn parse_dxfs(xml: &str) -> Vec<(Option<Rgb>, Option<Rgb>, bool)> {
    let mut dxfs = Vec::new();
    for (_, inner) in find_elements(xml, "dxf") {
        let mut fill: Option<Rgb> = None;
        let mut font_color: Option<Rgb> = None;
        let mut bold = false;
        for (_, font_inner) in find_elements(&inner, "font") {
            bold = find_elements(&font_inner, "b")
                .iter()
                .any(|(a, _)| !matches!(attr_value(a, "val"), Some("0" | "false")));
            for (attrs, _) in find_elements(&font_inner, "color") {
                if let Some(rgb) = attr_value(&attrs, "rgb").and_then(parse_rgb_attr) {
                    font_color = Some(rgb);
                }
            }
        }
        for (_, fill_inner) in find_elements(&inner, "fill") {
            for tag in ["fgColor", "bgColor"] {
                if fill.is_some() {
                    break;
                }
                for (attrs, _) in find_elements(&fill_inner, tag) {
                    if let Some(rgb) = attr_value(&attrs, "rgb").and_then(parse_rgb_attr) {
                        fill = Some(rgb);
                        break;
                    }
                }
            }
        }
        dxfs.push((fill, font_color, bold));
    }
    dxfs
}

/// Conditional-formatting rules from one worksheet part, basics only:
/// `cellIs` (comparison, threshold formulas, dxf style) and
/// `colorScale` (cfvo bounds, endpoint colors). Other rule types are
/// skipped rather than misread. Ranges are clamped to the grid caps and
/// the rule count is bounded.
fn parse_cf_rules(xml: &str, dxfs: &[(Option<Rgb>, Option<Rgb>, bool)]) -> Vec<CfRule> {
    const MAX_CF_RULES: usize = 1000;
    let mut rules = Vec::new();
    for (cf_attrs, cf_inner) in find_elements(xml, "conditionalFormatting") {
        let Some(sqref) = attr_value(&cf_attrs, "sqref") else {
            continue;
        };
        let ranges: Vec<(usize, usize, usize, usize)> = sqref
            .split_whitespace()
            .filter_map(parse_ref_range)
            .collect();
        if ranges.is_empty() {
            continue;
        }
        for (rule_attrs, rule_inner) in find_elements(&cf_inner, "cfRule") {
            if rules.len() >= MAX_CF_RULES {
                return rules;
            }
            match attr_value(&rule_attrs, "type") {
                Some("cellIs") => {
                    let Some(op) = attr_value(&rule_attrs, "operator").and_then(CfOp::from_excel)
                    else {
                        continue;
                    };
                    let values: Vec<f64> = find_elements(&rule_inner, "formula")
                        .iter()
                        .filter_map(|(_, text)| xml_unescape(text).trim().parse::<f64>().ok())
                        .filter(|n| n.is_finite())
                        .take(2)
                        .collect();
                    if values.is_empty() {
                        continue;
                    }
                    let dxf_id =
                        attr_value(&rule_attrs, "dxfId").and_then(|v| v.parse::<usize>().ok());
                    let (fill, font_color, bold) = dxf_id
                        .and_then(|i| dxfs.get(i).copied())
                        .unwrap_or((None, None, false));
                    for range in &ranges {
                        rules.push(CfRule {
                            range: *range,
                            kind: CfKind::CellIs {
                                op,
                                values: values.clone(),
                                fill,
                                font_color,
                                bold,
                            },
                        });
                    }
                }
                Some("colorScale") => {
                    let Some((_, scale_inner)) =
                        find_elements(&rule_inner, "colorScale").into_iter().next()
                    else {
                        continue;
                    };
                    let colors: Vec<Rgb> = find_elements(&scale_inner, "color")
                        .iter()
                        .filter_map(|(a, _)| attr_value(a, "rgb").and_then(parse_rgb_attr))
                        .collect();
                    if colors.is_empty() {
                        continue;
                    }
                    let cfvos = find_elements(&scale_inner, "cfvo");
                    let bound = |i: usize| -> Option<f64> {
                        let (attrs, _) = cfvos.get(i)?;
                        if attr_value(attrs, "type") != Some("num") {
                            return None;
                        }
                        attr_value(attrs, "val")?
                            .parse::<f64>()
                            .ok()
                            .filter(|n| n.is_finite())
                    };
                    for range in &ranges {
                        rules.push(CfRule {
                            range: *range,
                            kind: CfKind::ColorScale {
                                min_color: colors[0],
                                max_color: *colors.get(1).unwrap_or(&colors[0]),
                                min_value: bound(0),
                                max_value: bound(1),
                            },
                        });
                    }
                }
                _ => continue,
            }
        }
    }
    rules
}

/// Parse a list-validation formula1: our (and Excel's) quoted
/// comma-joined literal, with doubled quotes for an embedded quote.
/// A bare comma list from other writers splits plainly; a range
/// reference (another sheet's list) yields no options here, since
/// resolving it is reading other cells, not parsing.
fn parse_list_formula(formula: &str) -> Vec<String> {
    const MAX_LIST_OPTIONS: usize = 1000;
    let text = formula.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let body = match text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        Some(inner) => inner.to_string(),
        None => {
            if text.contains('!') {
                return Vec::new();
            }
            text.to_string()
        }
    };
    let mut options = Vec::new();
    let mut current = String::new();
    let mut chars = body.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' && chars.peek() == Some(&'"') {
            chars.next();
            current.push('"');
        } else if ch == ',' {
            options.push(take_chars(&current, MAX_GRID_TEXT_CHARS));
            current.clear();
            if options.len() >= MAX_LIST_OPTIONS {
                return options;
            }
        } else {
            current.push(ch);
        }
    }
    options.push(take_chars(&current, MAX_GRID_TEXT_CHARS));
    options
}

/// Min/max bounds from validation formulas for one operator: both
/// formulas for the between operators, formula1 alone (as `min`, our
/// primary-threshold slot) otherwise.
fn formula_bounds(
    op: CfOp,
    formula1: Option<f64>,
    formula2: Option<f64>,
) -> (Option<f64>, Option<f64>) {
    match op {
        CfOp::Between | CfOp::NotBetween => (formula1, formula2),
        _ => (formula1, None),
    }
}

/// Data-validation rules from one worksheet part, basics only: list
/// literals, whole/decimal/date bounds, and the error/prompt texts.
/// Texts are capped at the grid text limit.
fn parse_dv_rules(xml: &str) -> Vec<DvRule> {
    const MAX_DV_RULES: usize = 1000;
    let mut rules = Vec::new();
    for (attrs, inner) in find_elements(xml, "dataValidation") {
        if rules.len() >= MAX_DV_RULES {
            break;
        }
        let Some(sqref) = attr_value(&attrs, "sqref") else {
            continue;
        };
        let ranges: Vec<(usize, usize, usize, usize)> = sqref
            .split_whitespace()
            .filter_map(parse_ref_range)
            .collect();
        if ranges.is_empty() {
            continue;
        }
        let formula = |name: &str| -> Option<String> {
            find_elements(&inner, name)
                .into_iter()
                .next()
                .map(|(_, text)| xml_unescape(&text))
        };
        let number = |name: &str| -> Option<f64> {
            formula(name)?
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
        };
        let op = attr_value(&attrs, "operator")
            .and_then(CfOp::from_excel)
            .unwrap_or(CfOp::Between);
        let (min, max) = formula_bounds(op, number("formula1"), number("formula2"));
        let kind = match attr_value(&attrs, "type") {
            Some("list") => DvKind::List {
                options: formula("formula1")
                    .map(|f| parse_list_formula(&f))
                    .unwrap_or_default(),
            },
            Some("whole") => DvKind::WholeNumber { op, min, max },
            Some("decimal") => DvKind::Decimal { op, min, max },
            Some("date") => DvKind::Date {
                op,
                min_serial: min,
                max_serial: max,
            },
            _ => continue,
        };
        let text = |key: &str| -> Option<String> {
            attr_value(&attrs, key).map(|v| take_chars(v, MAX_GRID_TEXT_CHARS))
        };
        for range in &ranges {
            rules.push(DvRule {
                range: *range,
                kind: kind.clone(),
                error_title: text("errorTitle"),
                error_msg: text("error"),
                prompt_title: text("promptTitle"),
                prompt_msg: text("prompt"),
            });
        }
    }
    rules
}

/// The AutoFilter from one worksheet part: its ref range and, per
/// filtered column, the selected values. Custom/top-10 filters are not
/// read; a filterColumn without a `filters` element is unconstrained.
fn parse_auto_filter(xml: &str) -> Option<AutoFilterState> {
    for (attrs, inner) in find_elements(xml, "autoFilter") {
        let Some(reference) = attr_value(&attrs, "ref") else {
            continue;
        };
        let Some((r0, c0, r1, c1)) = parse_ref_range(reference) else {
            continue;
        };
        let mut shown: HashMap<usize, HashSet<String>> = HashMap::new();
        for (fc_attrs, fc_inner) in find_elements(&inner, "filterColumn") {
            let col_id: usize = attr_value(&fc_attrs, "colId")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let col = c0 + col_id;
            if col >= MAX_GRID_COLS {
                continue;
            }
            if find_elements(&fc_inner, "filters").is_empty() {
                continue;
            }
            let mut values = HashSet::new();
            for (f_attrs, _) in find_elements(&fc_inner, "filter") {
                if let Some(v) = attr_value(&f_attrs, "val") {
                    values.insert(take_chars(&decode_filter_value(v), MAX_GRID_TEXT_CHARS));
                }
            }
            shown.insert(col, values);
        }
        return Some(AutoFilterState {
            r0,
            c0,
            r1,
            c1,
            shown,
        });
    }
    None
}

/// The style tables from xl/styles.xml as one CellFormat per cellXfs
/// entry. Anything unparsable yields a single default format, so callers
/// degrade to plain values instead of failing the read.
fn parse_style_xfs(xml: &str) -> Vec<CellFormat> {
    let fonts: Vec<CellFormat> = find_elements(xml, "font")
        .iter()
        .map(|(_, inner)| {
            let mut fmt = CellFormat::default();
            for (name_attrs, _) in find_elements(inner, "name") {
                if let Some(v) = attr_value(&name_attrs, "val") {
                    fmt.font = v.to_string();
                }
            }
            for (sz_attrs, _) in find_elements(inner, "sz") {
                if let Some(v) = attr_value(&sz_attrs, "val")
                    && let Ok(s) = v.parse::<f32>()
                    && s > 0.0
                    && s <= 200.0
                {
                    fmt.size = s;
                }
            }
            fmt.bold = find_elements(inner, "b")
                .iter()
                .any(|(a, _)| !matches!(attr_value(a, "val"), Some("0" | "false")));
            fmt.italic = find_elements(inner, "i")
                .iter()
                .any(|(a, _)| !matches!(attr_value(a, "val"), Some("0" | "false")));
            fmt.underline = !find_elements(inner, "u").is_empty();
            fmt.strike = !find_elements(inner, "strike").is_empty();
            for (attrs, _) in find_elements(inner, "color") {
                if let Some(rgb) = attr_value(&attrs, "rgb").and_then(parse_rgb_attr) {
                    fmt.color = Some(rgb);
                }
            }
            fmt
        })
        .collect();

    let fills: Vec<Option<Rgb>> = find_elements(xml, "fill")
        .iter()
        .map(|(_, inner)| {
            let solid = find_elements(inner, "patternFill")
                .iter()
                .any(|(a, _)| attr_value(a, "patternType") == Some("solid"));
            if !solid {
                return None;
            }
            find_elements(inner, "fgColor")
                .iter()
                .find_map(|(a, _)| attr_value(a, "rgb").and_then(parse_rgb_attr))
        })
        .collect();

    let borders: Vec<BorderStyle> = find_elements(xml, "border")
        .iter()
        .map(|(_, inner)| {
            let any_styled = ["left", "right", "top", "bottom"]
                .iter()
                .flat_map(|edge| find_elements(inner, edge))
                .any(|(attrs, _)| {
                    matches!(
                        attr_value(&attrs, "style"),
                        Some("thin" | "medium" | "thick" | "double" | "dashed" | "dotted" | "hair")
                    )
                });
            if any_styled {
                BorderStyle::ThinAll
            } else {
                BorderStyle::None
            }
        })
        .collect();

    let mut custom_codes: HashMap<u32, String> = HashMap::new();
    for (attrs, _) in find_elements(xml, "numFmt") {
        if let (Some(id), Some(code)) = (
            attr_value(&attrs, "numFmtId").and_then(|v| v.parse::<u32>().ok()),
            attr_value(&attrs, "formatCode"),
        ) {
            custom_codes.insert(id, code.to_string());
        }
    }

    let Some((_, xfs_inner)) = find_elements(xml, "cellXfs").into_iter().next() else {
        return vec![CellFormat::default()];
    };
    let mut xfs: Vec<CellFormat> = Vec::new();
    for (attrs, inner) in find_elements(&xfs_inner, "xf") {
        let mut fmt = CellFormat::default();
        if let Some(id) = attr_value(&attrs, "fontId").and_then(|v| v.parse::<usize>().ok())
            && let Some(base) = fonts.get(id)
        {
            fmt.font = base.font.clone();
            fmt.size = base.size;
            fmt.bold = base.bold;
            fmt.italic = base.italic;
            fmt.underline = base.underline;
            fmt.strike = base.strike;
            fmt.color = base.color;
        }
        if let Some(id) = attr_value(&attrs, "fillId").and_then(|v| v.parse::<usize>().ok())
            && let Some(fill) = fills.get(id)
        {
            fmt.fill = *fill;
        }
        if let Some(id) = attr_value(&attrs, "borderId").and_then(|v| v.parse::<usize>().ok())
            && let Some(border) = borders.get(id)
        {
            fmt.border = *border;
        }
        let num_id: u32 = attr_value(&attrs, "numFmtId")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        fmt.num_fmt = NumFmt::from_stored(num_id, custom_codes.get(&num_id).map(|s| s.as_str()));
        for (al_attrs, _) in find_elements(&inner, "alignment") {
            fmt.align = match attr_value(&al_attrs, "horizontal") {
                Some("left") => AlignH::Left,
                Some("center") => AlignH::Center,
                Some("right") => AlignH::Right,
                _ => AlignH::General,
            };
            fmt.wrap = matches!(attr_value(&al_attrs, "wrapText"), Some("1" | "true"));
        }
        xfs.push(fmt);
    }
    if xfs.is_empty() {
        vec![CellFormat::default()]
    } else {
        xfs
    }
}

/// Sheet name -> worksheet part, plus hidden-state by sheet name, resolved
/// through workbook.xml and its rels (the only reliable mapping).
struct BookMeta {
    part_by_sheet: HashMap<String, String>,
    hidden_by_sheet: HashMap<String, bool>,
}

fn parse_book_meta(path: &Path) -> BookMeta {
    let mut meta = BookMeta {
        part_by_sheet: HashMap::new(),
        hidden_by_sheet: HashMap::new(),
    };
    let Some(workbook_xml) = read_zip_part(path, "xl/workbook.xml") else {
        return meta;
    };
    let mut target_by_id: HashMap<String, String> = HashMap::new();
    if let Some(rels_xml) = read_zip_part(path, "xl/_rels/workbook.xml.rels") {
        for (attrs, _) in find_elements(&rels_xml, "Relationship") {
            if let (Some(id), Some(target)) =
                (attr_value(&attrs, "Id"), attr_value(&attrs, "Target"))
            {
                let normalized = if let Some(stripped) = target.strip_prefix('/') {
                    stripped.to_string()
                } else if target.starts_with("xl/") {
                    target.to_string()
                } else {
                    format!("xl/{target}")
                };
                target_by_id.insert(id.to_string(), normalized);
            }
        }
    }
    for (attrs, _) in find_elements(&workbook_xml, "sheet") {
        let Some(name) = attr_value(&attrs, "name") else {
            continue;
        };
        let hidden = matches!(attr_value(&attrs, "state"), Some("hidden" | "veryHidden"));
        meta.hidden_by_sheet.insert(name.to_string(), hidden);
        if let Some(rid) = attr_value(&attrs, "r:id").or_else(|| attr_value(&attrs, "id"))
            && let Some(part) = target_by_id.get(rid)
        {
            meta.part_by_sheet.insert(name.to_string(), part.clone());
        }
    }
    meta
}

/// Formatting extras read from one worksheet part.
#[derive(Default)]
struct SheetExtras {
    formats: HashMap<(usize, usize), CellFormat>,
    col_widths: HashMap<usize, f32>,
    row_heights: HashMap<usize, f32>,
    hidden_rows: HashSet<usize>,
    hidden_cols: HashSet<usize>,
    merges: Vec<(usize, usize, usize, usize)>,
    freeze_rows: usize,
    freeze_cols: usize,
    tab_color: Option<Rgb>,
    cf_rules: Vec<CfRule>,
    dv_rules: Vec<DvRule>,
    auto_filter: Option<AutoFilterState>,
}

fn parse_sheet_extras(
    xml: &str,
    xfs: &[CellFormat],
    dxfs: &[(Option<Rgb>, Option<Rgb>, bool)],
) -> SheetExtras {
    let mut extras = SheetExtras::default();
    for (attrs, _) in find_elements(xml, "tabColor") {
        if let Some(rgb) = attr_value(&attrs, "rgb").and_then(parse_rgb_attr) {
            extras.tab_color = Some(rgb);
        }
    }
    for (attrs, _) in find_elements(xml, "pane") {
        let split = |key: &str| {
            attr_value(&attrs, key)
                .and_then(|v| v.parse::<f32>().ok())
                .map(|f| f.round().max(0.0) as usize)
                .unwrap_or(0)
        };
        extras.freeze_cols = split("xSplit");
        extras.freeze_rows = split("ySplit");
    }
    for (attrs, _) in find_elements(xml, "col") {
        let Some(min) = attr_value(&attrs, "min").and_then(|v| v.parse::<usize>().ok()) else {
            continue;
        };
        let max = attr_value(&attrs, "max")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(min);
        let hidden = matches!(attr_value(&attrs, "hidden"), Some("1" | "true"));
        let width = attr_value(&attrs, "width").and_then(|v| v.parse::<f32>().ok());
        for col1 in min..=max.max(min) {
            if col1 == 0 || col1 > MAX_GRID_COLS {
                continue;
            }
            let col = col1 - 1;
            if hidden {
                extras.hidden_cols.insert(col);
            }
            if let Some(w) = width
                && w > 0.0
                && w < 1000.0
            {
                extras.col_widths.insert(col, w);
            }
            if col1 >= MAX_GRID_COLS {
                break;
            }
        }
    }
    for (attrs, _) in find_elements(xml, "row") {
        let Some(r) = attr_value(&attrs, "r")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|r| (1..=MAX_GRID_ROWS).contains(r))
        else {
            continue;
        };
        if let Some(height) = attr_value(&attrs, "ht")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(valid_row_height)
        {
            extras.row_heights.insert(r - 1, height);
        }
        if matches!(attr_value(&attrs, "hidden"), Some("1" | "true")) {
            extras.hidden_rows.insert(r - 1);
        }
    }
    for (attrs, _) in find_elements(xml, "c") {
        let Some(reference) = attr_value(&attrs, "r") else {
            continue;
        };
        let Some((row, col)) = parse_a1_ref(reference) else {
            continue;
        };
        if row >= MAX_GRID_ROWS || col >= MAX_GRID_COLS {
            continue;
        }
        let Some(style_id) = attr_value(&attrs, "s").and_then(|v| v.parse::<usize>().ok()) else {
            continue;
        };
        if let Some(fmt) = xfs.get(style_id)
            && *fmt != CellFormat::default()
        {
            extras.formats.insert((row, col), fmt.clone());
        }
    }
    for (attrs, _) in find_elements(xml, "mergeCell") {
        let Some(reference) = attr_value(&attrs, "ref") else {
            continue;
        };
        let mut parts = reference.split(':');
        let (Some(a), Some(b)) = (
            parts.next().and_then(parse_a1_ref),
            parts.next().and_then(parse_a1_ref),
        ) else {
            continue;
        };
        let r0 = a.0.min(b.0).min(MAX_GRID_ROWS - 1);
        let r1 = a.0.max(b.0).min(MAX_GRID_ROWS - 1);
        let c0 = a.1.min(b.1).min(MAX_GRID_COLS - 1);
        let c1 = a.1.max(b.1).min(MAX_GRID_COLS - 1);
        if (r0, c0) != (r1, c1) {
            extras.merges.push((r0, c0, r1, c1));
        }
    }
    extras.cf_rules = parse_cf_rules(xml, dxfs);
    extras.dv_rules = parse_dv_rules(xml);
    extras.auto_filter = parse_auto_filter(xml);
    extras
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

    // Style metadata rides beside the calamine values: fonts, fills,
    // borders, number formats, widths, merges, and freeze state. Every
    // part is read under a cap and degrades to plain values on failure.
    let styles_xml = read_zip_part(path, "xl/styles.xml");
    let style_xfs: Vec<CellFormat> = styles_xml
        .as_deref()
        .map(parse_style_xfs)
        .unwrap_or_else(|| vec![CellFormat::default()]);
    let style_dxfs: Vec<(Option<Rgb>, Option<Rgb>, bool)> =
        styles_xml.as_deref().map(parse_dxfs).unwrap_or_default();
    let book_meta = parse_book_meta(path);

    for sheet in metadata_sheets.iter().take(limits.max_sheets) {
        let mut grid = SheetGrid::new(sheet.name.clone());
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
        if let Some(part) = book_meta.part_by_sheet.get(&sheet.name)
            && let Some(xml) = read_zip_part(path, part)
        {
            let extras = parse_sheet_extras(&xml, &style_xfs, &style_dxfs);
            grid.formats = extras.formats;
            grid.col_widths = extras.col_widths;
            grid.row_heights = extras.row_heights;
            grid.hidden_rows = extras.hidden_rows;
            grid.hidden_cols = extras.hidden_cols;
            grid.merges = extras.merges;
            grid.freeze_rows = extras.freeze_rows;
            grid.freeze_cols = extras.freeze_cols;
            grid.tab_color = extras.tab_color;
            grid.cf_rules = extras.cf_rules;
            grid.dv_rules = extras.dv_rules;
            grid.auto_filter = extras.auto_filter;
        }
        if let Some(hidden) = book_meta.hidden_by_sheet.get(&sheet.name) {
            grid.hidden = *hidden;
        }
        sheets.push(grid);
    }
    if metadata_sheets.len() > limits.max_sheets {
        truncated = true;
    }
    if sheets.is_empty() {
        sheets.push(SheetGrid::new("Sheet1".to_string()));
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

/// Deduped style tables for one write: fonts, fills, borders, custom
/// number formats, and cellXfs records built from every format the grid
/// uses. Index 0 of each table is the Excel default so untouched cells
/// can omit the style attribute.
struct StyleTables {
    fonts_xml: String,
    fills_xml: String,
    borders_xml: String,
    num_fmts_xml: String,
    xfs_xml: String,
    /// `<dxfs>` for conditional formatting; empty when no `cellIs` rule
    /// exists, so plain workbooks keep their previous styles part.
    dxfs_xml: String,
    /// (fill, font color, bold) -> dxf index, for `cellIs` cfRules.
    dxf_ids: HashMap<(Option<Rgb>, Option<Rgb>, bool), usize>,
    /// (format, xf index) pairs for cells that carry a style.
    xf_for_format: Vec<(CellFormat, usize)>,
}

fn rgb_argb(rgb: Rgb) -> String {
    format!("FF{:02X}{:02X}{:02X}", rgb.0, rgb.1, rgb.2)
}

fn build_style_tables(grid: &WorkbookGrid) -> StyleTables {
    // Collect every distinct format in use, default first.
    let mut formats: Vec<CellFormat> = vec![CellFormat::default()];
    for sheet in &grid.sheets {
        for fmt in sheet.formats.values() {
            if !formats.contains(fmt) {
                formats.push(fmt.clone());
            }
        }
    }
    // Fonts.
    #[derive(PartialEq, Clone)]
    struct FontKey {
        name: String,
        size: f32,
        bold: bool,
        italic: bool,
        underline: bool,
        strike: bool,
        color: Option<Rgb>,
    }
    let mut font_keys: Vec<FontKey> = Vec::new();
    let mut font_index = |fmt: &CellFormat| -> usize {
        let key = FontKey {
            name: fmt.font.clone(),
            size: fmt.size,
            bold: fmt.bold,
            italic: fmt.italic,
            underline: fmt.underline,
            strike: fmt.strike,
            color: fmt.color,
        };
        if let Some(pos) = font_keys.iter().position(|k| *k == key) {
            pos
        } else {
            font_keys.push(key);
            font_keys.len() - 1
        }
    };
    // Fills: 0 none, 1 gray125 (required by the schema), then solids.
    // The second slot is a placeholder so solid indices line up with the
    // emitted table.
    let mut fill_keys: Vec<Option<Rgb>> = vec![None, None];
    let mut fill_index = |fill: Option<Rgb>| -> usize {
        if fill.is_none() {
            return 0;
        }
        if let Some(pos) = fill_keys.iter().position(|f| *f == fill) {
            pos
        } else {
            fill_keys.push(fill);
            fill_keys.len() - 1
        }
    };
    // Borders.
    let mut border_keys: Vec<BorderStyle> = vec![BorderStyle::None];
    let mut border_index = |style: BorderStyle| -> usize {
        if let Some(pos) = border_keys.iter().position(|b| *b == style) {
            pos
        } else {
            border_keys.push(style);
            border_keys.len() - 1
        }
    };
    // Custom number formats get ids from 164 up, deduped by code.
    let mut custom_num_fmts: Vec<(u32, String)> = Vec::new();
    let mut num_fmt_id = |fmt: &NumFmt| -> u32 {
        match fmt {
            NumFmt::Date | NumFmt::Time | NumFmt::Currency => {
                let code = fmt.code();
                if let Some(&(id, _)) = custom_num_fmts.iter().find(|(_, c)| c == code) {
                    id
                } else {
                    let id = 164 + custom_num_fmts.len() as u32;
                    custom_num_fmts.push((id, code.to_string()));
                    id
                }
            }
            NumFmt::Custom(code) => {
                if let Some(&(id, _)) = custom_num_fmts.iter().find(|(_, c)| c == code) {
                    id
                } else {
                    let id = 164 + custom_num_fmts.len() as u32;
                    custom_num_fmts.push((id, code.clone()));
                    id
                }
            }
            other => other.builtin_id().unwrap_or(0),
        }
    };

    struct XfKey {
        font: usize,
        fill: usize,
        border: usize,
        num_fmt: u32,
        h_align: u8,
        wrap: bool,
    }
    let mut xf_keys: Vec<XfKey> = Vec::new();
    let mut xf_for_format: Vec<(CellFormat, usize)> = Vec::new();
    for fmt in &formats {
        let h_align = match fmt.align {
            AlignH::General => 0,
            AlignH::Left => 1,
            AlignH::Center => 2,
            AlignH::Right => 3,
        };
        let key = XfKey {
            font: font_index(fmt),
            fill: fill_index(fmt.fill),
            border: border_index(fmt.border),
            num_fmt: num_fmt_id(&fmt.num_fmt),
            h_align,
            wrap: fmt.wrap,
        };
        let pos = if let Some(p) = xf_keys.iter().position(|k| {
            k.font == key.font
                && k.fill == key.fill
                && k.border == key.border
                && k.num_fmt == key.num_fmt
                && k.h_align == key.h_align
                && k.wrap == key.wrap
        }) {
            p
        } else {
            xf_keys.push(XfKey {
                font: key.font,
                fill: key.fill,
                border: key.border,
                num_fmt: key.num_fmt,
                h_align: key.h_align,
                wrap: key.wrap,
            });
            xf_keys.len() - 1
        };
        xf_for_format.push((fmt.clone(), pos));
    }

    let mut fonts_xml = format!("<fonts count=\"{}\">", font_keys.len());
    for font in &font_keys {
        fonts_xml.push_str("<font>");
        if font.bold {
            fonts_xml.push_str("<b/>");
        }
        if font.italic {
            fonts_xml.push_str("<i/>");
        }
        if font.strike {
            fonts_xml.push_str("<strike/>");
        }
        if font.underline {
            fonts_xml.push_str("<u/>");
        }
        let color_xml = match font.color {
            Some(rgb) => format!("<color rgb=\"{}\"/>", rgb_argb(rgb)),
            None => String::new(),
        };
        fonts_xml.push_str(&format!(
            "<sz val=\"{}\"/>{color_xml}<name val=\"{}\"/>",
            format_number(font.size as f64),
            xml_escape(&font.name)
        ));
        fonts_xml.push_str("</font>");
    }
    fonts_xml.push_str("</fonts>");

    let mut fills_xml = format!("<fills count=\"{}\">", fill_keys.len());
    fills_xml.push_str("<fill><patternFill patternType=\"none\"/></fill>");
    fills_xml.push_str("<fill><patternFill patternType=\"gray125\"/></fill>");
    for rgb in fill_keys.iter().skip(2).flatten() {
        fills_xml.push_str(&format!(
            "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"{}\"/><bgColor indexed=\"64\"/></patternFill></fill>",
            rgb_argb(*rgb)
        ));
    }
    fills_xml.push_str("</fills>");

    let mut borders_xml = format!("<borders count=\"{}\">", border_keys.len());
    for border in &border_keys {
        if *border == BorderStyle::ThinAll {
            borders_xml.push_str(
                "<border><left style=\"thin\"><color auto=\"1\"/></left><right style=\"thin\"><color auto=\"1\"/></right><top style=\"thin\"><color auto=\"1\"/></top><bottom style=\"thin\"><color auto=\"1\"/></bottom><diagonal/></border>",
            );
        } else {
            borders_xml.push_str("<border><left/><right/><top/><bottom/><diagonal/></border>");
        }
    }
    borders_xml.push_str("</borders>");

    let num_fmts_xml = if custom_num_fmts.is_empty() {
        String::new()
    } else {
        let mut xml = format!("<numFmts count=\"{}\">", custom_num_fmts.len());
        for (id, code) in &custom_num_fmts {
            xml.push_str(&format!(
                "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                xml_escape(code)
            ));
        }
        xml.push_str("</numFmts>");
        xml
    };

    let mut xfs_xml = format!("<cellXfs count=\"{}\">", xf_keys.len());
    for xf in &xf_keys {
        let apply_num = if xf.num_fmt != 0 {
            " applyNumberFormat=\"1\""
        } else {
            ""
        };
        let apply_font = if xf.font != 0 { " applyFont=\"1\"" } else { "" };
        let apply_fill = if xf.fill != 0 { " applyFill=\"1\"" } else { "" };
        let apply_border = if xf.border != 0 {
            " applyBorder=\"1\""
        } else {
            ""
        };
        let align = if xf.h_align != 0 || xf.wrap {
            let h = match xf.h_align {
                1 => " horizontal=\"left\"",
                2 => " horizontal=\"center\"",
                3 => " horizontal=\"right\"",
                _ => "",
            };
            let w = if xf.wrap { " wrapText=\"1\"" } else { "" };
            format!("<alignment{h}{w}/>")
        } else {
            String::new()
        };
        xfs_xml.push_str(&format!(
            "<xf numFmtId=\"{}\" fontId=\"{}\" fillId=\"{}\" borderId=\"{}\" xfId=\"0\"{apply_num}{apply_font}{apply_fill}{apply_border}>{align}</xf>",
            xf.num_fmt, xf.font, xf.fill, xf.border
        ));
    }
    xfs_xml.push_str("</cellXfs>");

    // Differential styles for cellIs conditional formatting, deduped in
    // first-appearance order across every sheet.
    let mut dxf_keys: Vec<(Option<Rgb>, Option<Rgb>, bool)> = Vec::new();
    for sheet in &grid.sheets {
        for rule in &sheet.cf_rules {
            if let CfKind::CellIs {
                fill,
                font_color,
                bold,
                ..
            } = &rule.kind
            {
                let key = (*fill, *font_color, *bold);
                if !dxf_keys.contains(&key) {
                    dxf_keys.push(key);
                }
            }
        }
    }
    let dxf_ids: HashMap<(Option<Rgb>, Option<Rgb>, bool), usize> = dxf_keys
        .iter()
        .enumerate()
        .map(|(i, key)| (*key, i))
        .collect();
    let dxfs_xml = if dxf_keys.is_empty() {
        String::new()
    } else {
        let mut xml = format!("<dxfs count=\"{}\">", dxf_keys.len());
        for (fill, font_color, bold) in &dxf_keys {
            xml.push_str("<dxf>");
            if *bold || font_color.is_some() {
                xml.push_str("<font>");
                if *bold {
                    xml.push_str("<b/>");
                }
                if let Some(rgb) = font_color {
                    xml.push_str(&format!("<color rgb=\"{}\"/>", rgb_argb(*rgb)));
                }
                xml.push_str("</font>");
            }
            if let Some(rgb) = fill {
                xml.push_str(&format!(
                    "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"{}\"/><bgColor rgb=\"{}\"/></patternFill></fill>",
                    rgb_argb(*rgb),
                    rgb_argb(*rgb)
                ));
            }
            if !*bold && font_color.is_none() && fill.is_none() {
                xml.push_str("<font/>");
            }
            xml.push_str("</dxf>");
        }
        xml.push_str("</dxfs>");
        xml
    };

    StyleTables {
        fonts_xml,
        fills_xml,
        borders_xml,
        num_fmts_xml,
        xfs_xml,
        dxfs_xml,
        dxf_ids,
        xf_for_format,
    }
}

/// A1 reference for 0-based (row, col), for dimension/merge output.
fn a1_ref(row: usize, col: usize) -> String {
    let mut n = col + 1;
    let mut letters = Vec::new();
    while n > 0 {
        let rem = (n - 1) % 26;
        letters.push((b'A' + rem as u8) as char);
        n = (n - 1) / 26;
    }
    let col_letters: String = letters.iter().rev().collect();
    format!("{col_letters}{}", row + 1)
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
    let tmp = crate::repair::temporary_package_path(parent);
    let file = File::create_new(&tmp)
        .map_err(|err| EditError::WriteFailed(sanitize_reason(&err.to_string())))?;

    let result = (|| -> Result<(), String> {
        let mut zip = ZipWriter::new(file);
        let options: SimpleFileOptions =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let add = |zip: &mut ZipWriter<File>, name: &str, content: &str| -> Result<(), String> {
            zip.start_file(name, options)
                .map_err(|e| sanitize_reason(&e.to_string()))?;
            zip.write_all(content.as_bytes())
                .map_err(|e| sanitize_reason(&e.to_string()))
        };
        let tables = build_style_tables(grid);
        let styles_rid = grid.sheets.len() + 1;
        let mut sheets_xml = String::new();
        let mut rels_xml = String::new();
        let mut overrides = String::new();
        for (i, sheet) in grid.sheets.iter().enumerate() {
            let n = i + 1;
            let state = if sheet.hidden {
                " state=\"hidden\""
            } else {
                ""
            };
            sheets_xml.push_str(&format!(
                "<sheet name=\"{}\" sheetId=\"{n}\"{state} r:id=\"rId{n}\"/>",
                xml_escape(&sheet.name)
            ));
            rels_xml.push_str(&format!(
                "<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>"
            ));
            overrides.push_str(&format!(
                "<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
            ));
        }
        rels_xml.push_str(&format!(
            "<Relationship Id=\"rId{styles_rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>"
        ));
        overrides.push_str(
            "<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>",
        );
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
        add(
            &mut zip,
            "xl/styles.xml",
            &format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">{num_fmts}{fonts}{fills}{borders}{xfs}<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>{dxfs}</styleSheet>",
                num_fmts = tables.num_fmts_xml,
                fonts = tables.fonts_xml,
                fills = tables.fills_xml,
                borders = tables.borders_xml,
                xfs = tables.xfs_xml,
                dxfs = tables.dxfs_xml,
            ),
        )?;
        for (i, sheet) in grid.sheets.iter().enumerate() {
            add(
                &mut zip,
                &format!("xl/worksheets/sheet{}.xml", i + 1),
                &sheet_xml(sheet, &tables),
            )?;
        }
        zip.finish()
            .and_then(|file| Ok(file.sync_all()?))
            .map_err(|e| sanitize_reason(&e.to_string()))?;
        Ok(())
    })();

    match result {
        Ok(()) => crate::repair::publish_copy(&tmp, dest, overwrite).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                EditError::DestinationExists(dest.to_owned())
            } else {
                EditError::WriteFailed(sanitize_reason(&e.to_string()))
            }
        }),
        Err(reason) => {
            let _ = std::fs::remove_file(&tmp);
            Err(EditError::WriteFailed(reason))
        }
    }
}

fn sheet_xml(sheet: &SheetGrid, tables: &StyleTables) -> String {
    let xf_of = |fmt: &CellFormat| -> usize {
        tables
            .xf_for_format
            .iter()
            .find(|(f, _)| f == fmt)
            .map_or(0, |(_, i)| *i)
    };
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    );
    if let Some(rgb) = sheet.tab_color {
        out.push_str(&format!(
            "<sheetPr><tabColor rgb=\"{}\"/></sheetPr>",
            rgb_argb(rgb)
        ));
    }
    if let Some((r0, c0, r1, c1)) = sheet.used_range() {
        out.push_str(&format!(
            "<dimension ref=\"{}:{}\"/>",
            a1_ref(r0, c0),
            a1_ref(r1, c1)
        ));
    }
    if sheet.freeze_rows > 0 || sheet.freeze_cols > 0 {
        let x = sheet.freeze_cols;
        let y = sheet.freeze_rows;
        let top_left = a1_ref(y, x);
        let pane = match (x > 0, y > 0) {
            (true, true) => format!(
                "<pane xSplit=\"{x}\" ySplit=\"{y}\" topLeftCell=\"{top_left}\" activePane=\"bottomRight\" state=\"frozen\"/><selection pane=\"topRight\" activeCell=\"A1\" sqref=\"A1\"/><selection pane=\"bottomLeft\" activeCell=\"A1\" sqref=\"A1\"/><selection pane=\"bottomRight\" activeCell=\"{top_left}\" sqref=\"{top_left}\"/>"
            ),
            (true, false) => format!(
                "<pane xSplit=\"{x}\" topLeftCell=\"{top_left}\" activePane=\"topRight\" state=\"frozen\"/><selection pane=\"topRight\" activeCell=\"{top_left}\" sqref=\"{top_left}\"/>"
            ),
            _ => format!(
                "<pane ySplit=\"{y}\" topLeftCell=\"{top_left}\" activePane=\"bottomLeft\" state=\"frozen\"/><selection pane=\"bottomLeft\" activeCell=\"{top_left}\" sqref=\"{top_left}\"/>"
            ),
        };
        out.push_str(&format!(
            "<sheetViews><sheetView workbookViewId=\"0\">{pane}</sheetView></sheetViews>"
        ));
    }
    // Column widths and hidden state, grouped into runs of equal settings.
    let max_col = sheet
        .col_widths
        .keys()
        .chain(sheet.hidden_cols.iter())
        .max()
        .copied();
    if let Some(max_c) = max_col {
        out.push_str("<cols>");
        let mut c = 0usize;
        while c <= max_c {
            let width = sheet.col_widths.get(&c).copied();
            let hidden = sheet.hidden_cols.contains(&c);
            let mut last = c;
            while last < max_c
                && sheet.col_widths.get(&(last + 1)).copied() == width
                && sheet.hidden_cols.contains(&(last + 1)) == hidden
            {
                last += 1;
            }
            out.push_str(&format!(
                "<col min=\"{}\" max=\"{}\" width=\"{}\" customWidth=\"1\"{}/>",
                c + 1,
                last + 1,
                width.map_or(8.43, |w| w.clamp(0.5, 255.0)),
                if hidden { " hidden=\"1\"" } else { "" }
            ));
            c = last + 1;
        }
        out.push_str("</cols>");
    }
    out.push_str("<sheetData>");
    let row_count = sheet
        .rows
        .len()
        .max(sheet.hidden_rows.iter().max().map_or(0, |r| r + 1))
        .max(
            sheet
                .row_heights
                .keys()
                .filter(|&&r| r < MAX_GRID_ROWS)
                .max()
                .map_or(0, |r| r + 1),
        )
        .max(sheet.formats.keys().map(|&(r, _)| r + 1).max().unwrap_or(0));
    for r in 0..row_count {
        let hidden = sheet.hidden_rows.contains(&r);
        let height = sheet.row_heights.get(&r).copied().filter(valid_row_height);
        let row_values = sheet.rows.get(r);
        let has_value = row_values.is_some_and(|row| row.iter().any(|v| *v != GridValue::Empty));
        let has_format = sheet.formats.keys().any(|&(fr, _)| fr == r);
        if !has_value && !has_format && !hidden && height.is_none() {
            continue;
        }
        let hidden_attr = if hidden { " hidden=\"1\"" } else { "" };
        out.push_str(&format!("<row r=\"{}\"{hidden_attr}", r + 1));
        if let Some(height) = height {
            out.push_str(&format!(" ht=\"{height}\" customHeight=\"1\""));
        }
        if !has_value && !has_format {
            out.push_str("/>");
            continue;
        }
        {
            out.push('>');
            let row_len = row_values.map_or(0, |row| row.len());
            let fmt_max_col = sheet
                .formats
                .keys()
                .filter(|&&(fr, _)| fr == r)
                .map(|&(_, fc)| fc + 1)
                .max()
                .unwrap_or(0);
            for c in 0..row_len.max(fmt_max_col) {
                let value = sheet.cell(r, c);
                let fmt = sheet.format_at(r, c);
                let xf = xf_of(&fmt);
                let style = if xf > 0 {
                    format!(" s=\"{xf}\"")
                } else {
                    String::new()
                };
                let addr = CellAddress {
                    row: (r + 1) as u32,
                    column: (c + 1) as u32,
                }
                .a1();
                match value {
                    GridValue::Empty => {
                        if xf > 0 {
                            out.push_str(&format!("<c r=\"{addr}\"{style}/>"));
                        }
                    }
                    GridValue::Number(n) => {
                        out.push_str(&format!(
                            "<c r=\"{addr}\"{style}><v>{}</v></c>",
                            format_number(*n)
                        ));
                    }
                    GridValue::Bool(b) => {
                        out.push_str(&format!(
                            "<c r=\"{addr}\"{style} t=\"b\"><v>{}</v></c>",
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
                            "<c r=\"{addr}\"{style} t=\"inlineStr\"><is><t{preserve}>{}</t></is></c>",
                            xml_escape(s)
                        ));
                    }
                    GridValue::Formula { src, .. } => {
                        out.push_str(&format!(
                            "<c r=\"{addr}\"{style}><f>{}</f></c>",
                            xml_escape(src)
                        ));
                    }
                }
            }
            out.push_str("</row>");
        }
    }
    out.push_str("</sheetData>");
    // Schema order: autoFilter before mergeCells, then conditional
    // formatting and data validations after it.
    if let Some(state) = &sheet.auto_filter
        && let Some(range) = clamped_writer_range((state.r0, state.c0, state.r1, state.c1))
    {
        let (_, c0, _, c1) = range;
        let mut columns: Vec<(usize, &HashSet<String>)> = state
            .shown
            .iter()
            .filter(|&(&col, _)| col >= c0 && col <= c1)
            .map(|(&col, set)| (col, set))
            .collect();
        columns.sort_by_key(|&(col, _)| col);
        let reference = range_ref_string(range);
        if columns.is_empty() {
            out.push_str(&format!("<autoFilter ref=\"{reference}\"/>"));
        } else {
            out.push_str(&format!("<autoFilter ref=\"{reference}\">"));
            for (col, values) in columns {
                let mut sorted: Vec<&String> = values.iter().collect();
                sorted.sort();
                out.push_str(&format!("<filterColumn colId=\"{}\">", col - c0));
                if sorted.is_empty() {
                    out.push_str("<filters/>");
                } else {
                    out.push_str("<filters>");
                    for value in sorted {
                        let encoded = encode_filter_value(&take_chars(value, MAX_GRID_TEXT_CHARS));
                        out.push_str(&format!("<filter val=\"{}\"/>", xml_escape(&encoded)));
                    }
                    out.push_str("</filters>");
                }
                out.push_str("</filterColumn>");
            }
            out.push_str("</autoFilter>");
        }
    }
    if !sheet.merges.is_empty() {
        out.push_str(&format!("<mergeCells count=\"{}\">", sheet.merges.len()));
        for &(r0, c0, r1, c1) in &sheet.merges {
            out.push_str(&format!(
                "<mergeCell ref=\"{}:{}\"/>",
                a1_ref(r0, c0),
                a1_ref(r1, c1)
            ));
        }
        out.push_str("</mergeCells>");
    }
    // Conditional formatting, grouped by range in first-appearance
    // order, with priorities numbered in emission order.
    {
        let mut groups: CfGroups<'_> = Vec::new();
        for rule in &sheet.cf_rules {
            let emittable = match &rule.kind {
                CfKind::CellIs { values, .. } => values.iter().any(|v| v.is_finite()),
                CfKind::ColorScale { .. } => true,
            };
            if !emittable {
                continue;
            }
            let Some(range) = clamped_writer_range(rule.range) else {
                continue;
            };
            match groups.iter_mut().find(|(g, _)| *g == range) {
                Some((_, rules)) => rules.push(rule),
                None => groups.push((range, vec![rule])),
            }
        }
        let mut priority = 0u32;
        for (range, rules) in &groups {
            out.push_str(&format!(
                "<conditionalFormatting sqref=\"{}\">",
                range_ref_string(*range)
            ));
            for rule in rules {
                priority += 1;
                match &rule.kind {
                    CfKind::CellIs {
                        op,
                        values,
                        fill,
                        font_color,
                        bold,
                    } => {
                        let dxf_id = tables
                            .dxf_ids
                            .get(&(*fill, *font_color, *bold))
                            .copied()
                            .unwrap_or(0);
                        out.push_str(&format!(
                            "<cfRule type=\"cellIs\" operator=\"{}\" priority=\"{priority}\" dxfId=\"{dxf_id}\">",
                            op.as_excel()
                        ));
                        for value in values.iter().filter(|v| v.is_finite()).take(2) {
                            out.push_str(&format!("<formula>{}</formula>", format_number(*value)));
                        }
                        out.push_str("</cfRule>");
                    }
                    CfKind::ColorScale {
                        min_color,
                        max_color,
                        min_value,
                        max_value,
                    } => {
                        out.push_str(&format!(
                            "<cfRule type=\"colorScale\" priority=\"{priority}\"><colorScale>"
                        ));
                        match min_value.filter(|v| v.is_finite()) {
                            Some(v) => out.push_str(&format!(
                                "<cfvo type=\"num\" val=\"{}\"/>",
                                format_number(v)
                            )),
                            None => out.push_str("<cfvo type=\"min\"/>"),
                        }
                        match max_value.filter(|v| v.is_finite()) {
                            Some(v) => out.push_str(&format!(
                                "<cfvo type=\"num\" val=\"{}\"/>",
                                format_number(v)
                            )),
                            None => out.push_str("<cfvo type=\"max\"/>"),
                        }
                        out.push_str(&format!(
                            "<color rgb=\"{}\"/><color rgb=\"{}\"/></colorScale></cfRule>",
                            rgb_argb(*min_color),
                            rgb_argb(*max_color)
                        ));
                    }
                }
            }
            out.push_str("</conditionalFormatting>");
        }
    }
    // Data validations.
    {
        let valid: DvValid<'_> = sheet
            .dv_rules
            .iter()
            .filter_map(|rule| clamped_writer_range(rule.range).map(|range| (rule, range)))
            .collect();
        if !valid.is_empty() {
            out.push_str(&format!("<dataValidations count=\"{}\">", valid.len()));
            for (rule, range) in &valid {
                let text_attr = |key: &str, value: &Option<String>| -> String {
                    match value {
                        Some(v) => format!(
                            " {key}=\"{}\"",
                            xml_escape(&take_chars(v, MAX_GRID_TEXT_CHARS))
                        ),
                        None => String::new(),
                    }
                };
                let numeric_formulas = |op: CfOp, min: Option<f64>, max: Option<f64>| -> String {
                    let mut formulas = String::new();
                    match op {
                        CfOp::Between | CfOp::NotBetween => {
                            if let Some(v) = min.filter(|v| v.is_finite()) {
                                formulas.push_str(&format!(
                                    "<formula1>{}</formula1>",
                                    format_number(v)
                                ));
                            }
                            if let Some(v) = max.filter(|v| v.is_finite()) {
                                formulas.push_str(&format!(
                                    "<formula2>{}</formula2>",
                                    format_number(v)
                                ));
                            }
                        }
                        _ => {
                            if let Some(v) = min.or(max).filter(|v| v.is_finite()) {
                                formulas.push_str(&format!(
                                    "<formula1>{}</formula1>",
                                    format_number(v)
                                ));
                            }
                        }
                    }
                    formulas
                };
                let (type_name, operator, formulas) = match &rule.kind {
                    DvKind::List { options } => {
                        let joined = options
                            .iter()
                            .map(|o| {
                                xml_escape(&take_chars(o, MAX_GRID_TEXT_CHARS).replace('"', "\"\""))
                            })
                            .collect::<Vec<String>>()
                            .join(",");
                        ("list", None, format!("<formula1>\"{joined}\"</formula1>"))
                    }
                    DvKind::WholeNumber { op, min, max } => {
                        ("whole", Some(*op), numeric_formulas(*op, *min, *max))
                    }
                    DvKind::Decimal { op, min, max } => {
                        ("decimal", Some(*op), numeric_formulas(*op, *min, *max))
                    }
                    DvKind::Date {
                        op,
                        min_serial,
                        max_serial,
                    } => (
                        "date",
                        Some(*op),
                        numeric_formulas(*op, *min_serial, *max_serial),
                    ),
                };
                let operator_xml = match operator {
                    Some(op) => format!(" operator=\"{}\"", op.as_excel()),
                    None => String::new(),
                };
                let has_error = rule.error_title.is_some() || rule.error_msg.is_some();
                let error_xml = if has_error {
                    " showErrorMessage=\"1\" errorStyle=\"stop\""
                } else {
                    ""
                };
                let prompt_xml = if rule.prompt_title.is_some() || rule.prompt_msg.is_some() {
                    " showInputMessage=\"1\""
                } else {
                    ""
                };
                let dropdown_xml = if type_name == "list" {
                    " showDropDown=\"0\""
                } else {
                    ""
                };
                out.push_str(&format!(
                    "<dataValidation type=\"{type_name}\"{operator_xml} allowBlank=\"1\"{dropdown_xml}{error_xml}{prompt_xml}{error_title}{error}{prompt_title}{prompt} sqref=\"{}\">{formulas}</dataValidation>",
                    range_ref_string(*range),
                    error_title = text_attr("errorTitle", &rule.error_title),
                    error = text_attr("error", &rule.error_msg),
                    prompt_title = text_attr("promptTitle", &rule.prompt_title),
                    prompt = text_attr("prompt", &rule.prompt_msg),
                ));
            }
            out.push_str("</dataValidations>");
        }
    }
    out.push_str("</worksheet>");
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
#[cfg(test)]
mod tests {
    #[test]
    fn adjusts_relative_references_on_fill() {
        assert_eq!(adjust_formula_refs("=A1+1", 1, 0), "=A2+1");
        assert_eq!(adjust_formula_refs("=A1+1", 3, 0), "=A4+1");
        assert_eq!(adjust_formula_refs("=B2*C2", 0, 2), "=D2*E2");
        assert_eq!(
            adjust_formula_refs("=$A$1+B2", 1, 1),
            "=$A$1+C3",
            "anchors stay"
        );
        assert_eq!(
            adjust_formula_refs("=\"A1\"&A1", 1, 0),
            "=\"A1\"&A2",
            "quoted text is not rewritten"
        );
        assert_eq!(
            adjust_formula_refs("=LOG10(A1)", 1, 0),
            "=LOG10(A2)",
            "function names with digits stay, args shift"
        );
        assert_eq!(
            adjust_formula_refs("=Z99", 0, 5),
            "=AE99",
            "columns roll over"
        );
        assert_eq!(adjust_formula_refs("=A1", -5, 0), "=A1", "row clamps at 1");
    }

    #[test]
    fn renders_currency_and_global_number_codes() {
        assert_eq!(
            render_num_code("\"$\"#,##0.00", 1234.5),
            Some("$1,234.50".into())
        );
        assert_eq!(
            render_num_code("\"€\"#,##0.00", -12.5),
            Some("-€12.50".into())
        );
        assert_eq!(
            render_num_code("#,##0.00 \"€\"", 1234.5),
            Some("1,234.50 €".into())
        );
        assert_eq!(
            render_num_code("\"¥\"", 1500.0),
            None,
            "no digits: not numeric"
        );
        assert_eq!(
            render_num_code("\"₹\"#,##,##0.00", 12345678.0),
            Some("₹1,23,45,678.00".into())
        );
        assert_eq!(render_num_code("0.00%", 0.125), Some("12.50%".into()));
        assert_eq!(
            render_num_code("\"¥\"", 1500.0),
            None,
            "no digits: not numeric"
        );
        assert_eq!(render_num_code("\"¥\"#,##0", 1500.0), Some("¥1,500".into()));
    }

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
    fn saving_preserves_sibling_and_round_trips_vertical_merge() {
        let limits = AnalysisLimits::default();
        let mut grid = read_workbook_grid(&fixture("simple.xlsx"), &limits).unwrap();
        grid.sheets[0].merge_range(0, 0, 4, 0).unwrap();
        let dir = temp_dir("save-merge");
        let dest = dir.join("copy.xlsx");
        let sibling = dir.join("copy.xlsx.gridloom-tmp.xlsx");
        std::fs::write(&sibling, b"existing workbook").unwrap();
        write_workbook_copy(&grid, &dest, false).unwrap();
        assert_eq!(std::fs::read(&sibling).unwrap(), b"existing workbook");
        let saved = read_workbook_grid(&dest, &limits).unwrap();
        assert_eq!(saved.sheets[0].merge_at(4, 0), Some((0, 0, 4, 0)));
        assert_eq!(saved.sheets[0].cell(0, 0).value_text(), "10 30");
        write_workbook_copy(&grid, &dest, true).unwrap();
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 2);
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

    fn sample_sheet() -> SheetGrid {
        let mut sheet = SheetGrid::new("Data".to_string());
        sheet.ensure(2, 2);
        sheet.rows[0].resize(2, GridValue::Empty);
        sheet.rows[1].resize(2, GridValue::Empty);
        sheet.rows[0][0] = GridValue::Text("b".to_string());
        sheet.rows[0][1] = GridValue::Number(2.0);
        sheet.rows[1][0] = GridValue::Text("a".to_string());
        sheet.rows[1][1] = GridValue::Number(1.0);
        sheet.rows[2][0] = GridValue::Text("c".to_string());
        sheet.rows[2][1] = GridValue::Number(3.0);
        sheet
    }

    #[test]
    fn merge_keeps_literal_text_and_rejects_oversize_before_mutation() {
        let mut sheet = sample_sheet();
        sheet.rows[0][0] = GridValue::Text("=A1".into());
        sheet.rows[1][0] = GridValue::Text("notes".into());
        sheet.merge_range(0, 0, 1, 0).unwrap();
        assert_eq!(sheet.cell(0, 0), &GridValue::Text("=A1 notes".into()));
        sheet.unmerge_at(0, 0);
        sheet.rows[1][0] = GridValue::Text("a".repeat(MAX_GRID_TEXT_CHARS));
        let before = sheet.clone();
        assert!(sheet.merge_range(0, 0, 1, 0).is_err());
        assert_eq!(sheet, before);
    }

    #[test]
    fn merge_displayed_uses_preview_text_for_formulas() {
        let mut sheet = sample_sheet();
        // Cached result says 999; the editor preview says 42.
        sheet.rows[0][0] = GridValue::Formula {
            src: "B1*2".into(),
            cached: Some(CachedValue::Number(999.0)),
        };
        sheet.rows[1][0] = GridValue::Text("notes".into());
        let preview = HashMap::from([((0, 0), CachedValue::Number(42.0))]);
        sheet.merge_range_displayed(0, 0, 1, 0, &preview).unwrap();
        assert_eq!(sheet.cell(0, 0), &GridValue::Text("42 notes".into()));
        // A lone formula keeps its formula (and file cache) under merge.
        sheet.unmerge_at(0, 0);
        sheet.rows[0][0] = GridValue::Formula {
            src: "B1*2".into(),
            cached: Some(CachedValue::Number(999.0)),
        };
        sheet.rows[1][0] = GridValue::Empty;
        sheet.merge_range_displayed(0, 0, 1, 0, &preview).unwrap();
        assert_eq!(
            sheet.cell(0, 0),
            &GridValue::Formula {
                src: "B1*2".into(),
                cached: Some(CachedValue::Number(999.0)),
            }
        );
    }

    #[test]
    fn merge_literal_keeps_every_value_and_unmerge_undoes_the_region() {
        let mut sheet = sample_sheet();
        sheet.merge_range(0, 0, 0, 0).unwrap_err(); // single cell rejected
        sheet.merge_range(0, 0, 1, 0).expect("merge down");
        assert_eq!(
            sheet.cell(0, 0),
            &GridValue::Text("b a".to_string()),
            "anchor value first, then covered values row-major"
        );
        assert_eq!(sheet.cell(1, 0), &GridValue::Empty);
        assert_eq!(sheet.merge_at(1, 0), Some((0, 0, 1, 0)));
        // A range with no values anywhere leaves its (empty) anchor alone.
        sheet.ensure(3, 3);
        sheet.merge_range(3, 3, 3, 4).expect("merge empty pair");
        assert_eq!(sheet.cell(3, 3), &GridValue::Empty);
        // Unmerge clears the region; the merged text stays in the anchor.
        assert!(sheet.unmerge_at(1, 0));
        assert!(sheet.merge_at(1, 0).is_none());
        assert_eq!(sheet.cell(0, 0), &GridValue::Text("b a".to_string()));
    }

    #[test]
    fn row_heights_round_trip_populated_hidden_and_empty_rows() {
        let mut sheet = sample_sheet();
        sheet.row_heights = HashMap::from([(0, 24.75), (1, 15.0), (9, 32.25)]);
        sheet.hidden_rows.insert(1);
        let grid = WorkbookGrid {
            sheets: vec![sheet],
            truncated: false,
        };
        let dir = temp_dir("row-heights");
        let dest = dir.join("dimensions.xlsx");
        write_workbook_copy(&grid, &dest, false).expect("save dimensions");
        let xml = read_zip_part(&dest, "xl/worksheets/sheet1.xml").unwrap();
        assert_eq!(xml.matches("customHeight=\"1\"").count(), 3);
        let saved = read_workbook_grid(&dest, &AnalysisLimits::default()).unwrap();
        assert_eq!(saved.sheets[0].row_heights, grid.sheets[0].row_heights);
        assert!(saved.sheets[0].hidden_rows.contains(&1));
        assert_eq!(saved.sheets[0].cell(0, 0), grid.sheets[0].cell(0, 0));
    }

    #[test]
    fn row_heights_shift_through_sparse_insertions_and_deletions() {
        let mut sheet = sample_sheet();
        sheet.row_heights = HashMap::from([(1, 18.0), (8, 25.0), (10, 37.5)]);
        sheet.insert_rows(8, 2);
        assert_eq!(
            sheet.row_heights,
            HashMap::from([(1, 18.0), (10, 25.0), (12, 37.5)])
        );
        sheet.delete_rows(9, 3);
        assert_eq!(sheet.row_heights, HashMap::from([(1, 18.0), (9, 37.5)]));
        sheet.insert_rows(0, 1);
        assert_eq!(sheet.row_heights, HashMap::from([(2, 18.0), (10, 37.5)]));
    }

    #[test]
    fn row_heights_reject_invalid_dimensions_without_losing_visibility() {
        let xml = format!(
            r#"<sheetData>
            <row r="0" ht="9"/><row r="1" ht="NaN"/>
            <row r="2" ht="inf"/><row r="3" ht="-4"/>
            <row r="4" ht="0" hidden="1"/><row r="5" ht="invalid"/>
            <row r="6" ht="1000000"/><row r="7" ht="409"/>
            <row r="{}" ht="13"/>
        </sheetData>"#,
            MAX_GRID_ROWS + 1
        );
        let extras = parse_sheet_extras(&xml, &[], &[]);
        assert_eq!(
            extras.row_heights,
            HashMap::from([(6, MAX_ROW_HEIGHT_POINTS)])
        );
        assert!(extras.hidden_rows.contains(&3));
    }

    #[test]
    fn format_round_trips_through_writer_and_reader() {
        let limits = AnalysisLimits::default();
        let mut sheet = sample_sheet();
        let bold_currency = CellFormat {
            bold: true,
            num_fmt: NumFmt::Currency,
            fill: Some((46, 125, 79)),
            ..CellFormat::default()
        };
        sheet.apply_format(0, 1, 0, 1, bold_currency.clone());
        sheet.col_widths.insert(0, 24.0);
        sheet.merge_range(1, 0, 1, 1).expect("merge");
        sheet.freeze_rows = 1;
        sheet.hidden_rows.insert(2);
        let grid = WorkbookGrid {
            sheets: vec![sheet],
            truncated: false,
        };
        let dir = temp_dir("formats");
        let dest = dir.join("formats.xlsx");
        write_workbook_copy(&grid, &dest, false).expect("write formatted");
        let reread = read_workbook_grid(&dest, &limits).expect("re-read formatted");
        let sheet = &reread.sheets[0];
        assert_eq!(sheet.format_at(0, 1), bold_currency);
        assert_eq!(sheet.col_widths.get(&0), Some(&24.0));
        assert_eq!(sheet.merges, vec![(1, 0, 1, 1)]);
        assert_eq!(sheet.freeze_rows, 1);
        assert!(sheet.hidden_rows.contains(&2));
        // Literal merge: the anchor keeps its value and picks up the
        // covered cell's, and the joined text survives the round trip.
        assert_eq!(sheet.cell(1, 0), &GridValue::Text("a 1".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn number_formats_render_like_excel() {
        let value = GridValue::Number(1234.5);
        let fmt = |num_fmt: NumFmt| CellFormat {
            num_fmt,
            ..CellFormat::default()
        };
        assert_eq!(
            format_value_text(&value, &fmt(NumFmt::Thousands2)),
            "1,234.50"
        );
        assert_eq!(
            format_value_text(&value, &fmt(NumFmt::Currency)),
            "$1,234.50"
        );
        assert_eq!(
            format_value_text(&GridValue::Number(0.125), &fmt(NumFmt::Percent0)),
            "13%"
        );
        assert_eq!(
            format_value_text(&GridValue::Number(45000.0), &fmt(NumFmt::Date)),
            "2023-03-15"
        );
        assert_eq!(
            format_value_text(&GridValue::Number(0.75), &fmt(NumFmt::Time)),
            "18:00"
        );
    }

    #[test]
    fn range_ops_copy_paste_fill_sort_and_shift() {
        let mut sheet = sample_sheet();
        let clip = sheet.copy_range(0, 0, 0, 1);
        sheet.paste_at(3, 0, &clip);
        assert_eq!(sheet.cell(3, 0), &GridValue::Text("b".to_string()));
        sheet.fill_down(0, 0, 2, 0);
        assert_eq!(sheet.cell(2, 0), &GridValue::Text("b".to_string()));
        sheet.sort_range(0, 0, 2, 1, 1, false);
        assert_eq!(sheet.cell(0, 1), &GridValue::Number(1.0));
        assert_eq!(sheet.cell(2, 1), &GridValue::Number(3.0));
        sheet.insert_rows(0, 1);
        assert_eq!(sheet.cell(1, 0), &GridValue::Text("b".to_string()));
        sheet.delete_rows(0, 1);
        assert_eq!(sheet.cell(0, 0), &GridValue::Text("b".to_string()));
        sheet.insert_cols(0, 1);
        assert_eq!(sheet.cell(0, 1), &GridValue::Text("b".to_string()));
        sheet.delete_cols(0, 1);
        assert_eq!(sheet.cell(0, 0), &GridValue::Text("b".to_string()));
        sheet.clear_range(0, 0, 0, 0, ClearMode::Contents);
        assert_eq!(sheet.cell(0, 0), &GridValue::Empty);
    }

    #[test]
    fn percent_currency_and_text_marker_parse() {
        assert_eq!(
            GridValue::parse_edit_text("12.5%"),
            GridValue::Number(0.125)
        );
        assert_eq!(
            GridValue::parse_edit_text("$1,234.50"),
            GridValue::Number(1234.5)
        );
        assert_eq!(
            GridValue::parse_edit_text("'42"),
            GridValue::Text("42".to_string())
        );
    }

    #[test]
    fn cf_patches_come_from_stored_values_only() {
        let mut sheet = SheetGrid::new("Data".to_string());
        sheet.ensure(1, 2);
        sheet.rows[0].resize(3, GridValue::Empty);
        sheet.rows[1].resize(3, GridValue::Empty);
        sheet.rows[0][0] = GridValue::Number(5.0);
        sheet.rows[0][1] = GridValue::Number(52.5);
        sheet.rows[0][2] = GridValue::Number(100.0);
        sheet.rows[1][0] = GridValue::Formula {
            src: "25+25".to_string(),
            cached: Some(CachedValue::Number(50.0)),
        };
        sheet.rows[1][1] = GridValue::Formula {
            src: "100+100".to_string(),
            cached: None,
        };
        sheet.rows[1][2] = GridValue::Text("999".to_string());
        sheet.cf_rules = vec![
            CfRule::color_scale((0, 0, 0, 2), (255, 0, 0), (0, 0, 255), None, None),
            CfRule::cell_is(
                (1, 0, 1, 2),
                CfOp::GreaterThan,
                vec![10.0],
                Some((255, 255, 0)),
                Some((255, 0, 0)),
                true,
            ),
        ];
        assert_eq!(
            cf_color_scale_extremes(&sheet, &sheet.cf_rules[0]),
            Some((5.0, 100.0))
        );
        let mid = cf_style_at(&sheet, 0, 1, &GridValue::Number(52.5)).expect("mid patch");
        assert_eq!(mid.fill, Some((128, 0, 128)));
        assert_eq!(mid.color, None);
        assert!(!mid.bold);
        let low = cf_style_at(&sheet, 0, 0, &GridValue::Number(5.0)).expect("low patch");
        assert_eq!(low.fill, Some((255, 0, 0)));
        // Cached formula results count; uncached formulas are never
        // evaluated, and text never matches a numeric comparison.
        let cached = cf_style_at(&sheet, 1, 0, sheet.cell(1, 0)).expect("cached patch");
        assert_eq!(cached.fill, Some((255, 255, 0)));
        assert_eq!(cached.color, Some((255, 0, 0)));
        assert!(cached.bold);
        assert_eq!(cf_style_at(&sheet, 1, 1, sheet.cell(1, 1)), None);
        assert_eq!(cf_style_at(&sheet, 1, 2, sheet.cell(1, 2)), None);
        assert_eq!(
            cf_style_at(&sheet, 0, 0, &GridValue::Text("50".to_string())),
            None
        );
        // Explicit color-scale bounds replace the auto extremes:
        // 50 is a quarter of the way from 0 to 200.
        let mut bounded = sheet.clone();
        bounded.cf_rules[0] = CfRule::color_scale(
            (0, 0, 0, 2),
            (255, 0, 0),
            (0, 0, 255),
            Some(0.0),
            Some(200.0),
        );
        let quarter = cf_style_at(&bounded, 0, 1, &GridValue::Number(50.0)).expect("quarter patch");
        assert_eq!(quarter.fill, Some((191, 0, 64)));
        // Between needs both thresholds.
        let mut between = SheetGrid::new("Data".to_string());
        between.cf_rules = vec![CfRule::cell_is(
            (0, 0, 0, 0),
            CfOp::Between,
            vec![40.0, 60.0],
            Some((0, 255, 0)),
            None,
            false,
        )];
        assert!(cf_style_at(&between, 0, 0, &GridValue::Number(50.0)).is_some());
        assert!(cf_style_at(&between, 0, 0, &GridValue::Number(61.0)).is_none());
        let mut one_bound = between.clone();
        one_bound.cf_rules[0] = CfRule::cell_is(
            (0, 0, 0, 0),
            CfOp::Between,
            vec![40.0],
            Some((0, 255, 0)),
            None,
            false,
        );
        assert!(cf_style_at(&one_bound, 0, 0, &GridValue::Number(50.0)).is_none());
    }

    #[test]
    fn conditional_formatting_round_trips_through_writer_and_reader() {
        let limits = AnalysisLimits::default();
        let mut sheet = sample_sheet();
        sheet.cf_rules = vec![
            CfRule::cell_is(
                (0, 1, 2, 1),
                CfOp::GreaterOrEqual,
                vec![2.0],
                Some((255, 255, 0)),
                Some((255, 0, 0)),
                true,
            ),
            CfRule::color_scale((0, 1, 2, 1), (255, 0, 0), (0, 0, 255), None, Some(10.0)),
        ];
        let expected = sheet.cf_rules.clone();
        let grid = WorkbookGrid {
            sheets: vec![sheet],
            truncated: false,
        };
        let dir = temp_dir("cf-roundtrip");
        let dest = dir.join("cf.xlsx");
        write_workbook_copy(&grid, &dest, false).expect("write cf");
        let reread = read_workbook_grid(&dest, &limits).expect("re-read cf");
        assert_eq!(reread.sheets[0].cf_rules, expected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_judges_stored_values_only() {
        let list = DvRule::new(
            (0, 0, 9, 0),
            DvKind::List {
                options: vec!["red".to_string(), "light blue".to_string()],
            },
        );
        assert_eq!(
            validate_against(&list, &GridValue::Text("red".to_string())),
            None
        );
        assert_eq!(validate_against(&list, &GridValue::Empty), None);
        assert_eq!(
            validate_against(
                &list,
                &GridValue::Formula {
                    src: "OTHER".to_string(),
                    cached: None,
                }
            ),
            None
        );
        let msg =
            validate_against(&list, &GridValue::Text("blue".to_string())).expect("list error");
        assert!(msg.contains("light blue"), "default list message: {msg}");

        let mut whole = DvRule::new(
            (0, 0, 9, 0),
            DvKind::WholeNumber {
                op: CfOp::Between,
                min: Some(2.0),
                max: Some(5.0),
            },
        );
        whole.error_msg = Some("Whole numbers only.".to_string());
        assert_eq!(validate_against(&whole, &GridValue::Number(3.0)), None);
        assert_eq!(
            validate_against(&whole, &GridValue::Number(2.5)),
            Some("Whole numbers only.".to_string())
        );
        assert!(validate_against(&whole, &GridValue::Number(6.0)).is_some());
        assert!(validate_against(&whole, &GridValue::Text("3".to_string())).is_some());
        assert_eq!(whole.validate(&GridValue::Empty), None);

        let decimal = DvRule::new(
            (0, 0, 9, 0),
            DvKind::Decimal {
                op: CfOp::GreaterThan,
                min: Some(1.5),
                max: None,
            },
        );
        assert_eq!(validate_against(&decimal, &GridValue::Number(2.0)), None);
        assert!(validate_against(&decimal, &GridValue::Number(1.5)).is_some());

        let date = DvRule::new(
            (0, 0, 9, 0),
            DvKind::Date {
                op: CfOp::Between,
                min_serial: Some(45000.0),
                max_serial: Some(46000.0),
            },
        );
        assert_eq!(validate_against(&date, &GridValue::Number(45500.0)), None);
        let msg = validate_against(&date, &GridValue::Number(44999.0)).expect("date error");
        assert!(msg.contains("Enter a date"), "default date message: {msg}");
    }

    #[test]
    fn data_validation_round_trips_through_writer_and_reader() {
        let limits = AnalysisLimits::default();
        let mut sheet = sample_sheet();
        let mut list = DvRule::new(
            (0, 0, 2, 0),
            DvKind::List {
                options: vec![
                    "red".to_string(),
                    "light blue".to_string(),
                    "say \"hi\"".to_string(),
                ],
            },
        );
        list.error_title = Some("Pick".to_string());
        list.error_msg = Some("Nope & <bad>".to_string());
        list.prompt_title = Some("Title".to_string());
        list.prompt_msg = Some("Choose".to_string());
        sheet.dv_rules = vec![
            list,
            DvRule::new(
                (0, 1, 2, 1),
                DvKind::WholeNumber {
                    op: CfOp::Between,
                    min: Some(2.0),
                    max: Some(5.0),
                },
            ),
            DvRule::new(
                (1, 1, 2, 1),
                DvKind::Decimal {
                    op: CfOp::GreaterThan,
                    min: Some(1.5),
                    max: None,
                },
            ),
            DvRule::new(
                (2, 1, 2, 1),
                DvKind::Date {
                    op: CfOp::Between,
                    min_serial: Some(45000.0),
                    max_serial: Some(46000.0),
                },
            ),
        ];
        let expected = sheet.dv_rules.clone();
        let grid = WorkbookGrid {
            sheets: vec![sheet],
            truncated: false,
        };
        let dir = temp_dir("dv-roundtrip");
        let dest = dir.join("dv.xlsx");
        write_workbook_copy(&grid, &dest, false).expect("write dv");
        let reread = read_workbook_grid(&dest, &limits).expect("re-read dv");
        assert_eq!(reread.sheets[0].dv_rules, expected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn autofilter_distinct_apply_and_clear() {
        let mut sheet = SheetGrid::new("Data".to_string());
        for (r, c, v) in [
            (0usize, 0usize, GridValue::Text("name".to_string())),
            (0, 1, GridValue::Text("score".to_string())),
            (1, 0, GridValue::Text("b".to_string())),
            (1, 1, GridValue::Number(2.0)),
            (2, 0, GridValue::Text("a".to_string())),
            (2, 1, GridValue::Number(10.0)),
            (3, 0, GridValue::Text("c".to_string())),
            (3, 1, GridValue::Number(1.0)),
        ] {
            sheet.ensure(r, c);
            sheet.rows[r][c] = v;
        }
        assert_eq!(
            distinct_values(&sheet, 0, 200, 1),
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );
        // Numbers sort numerically, before any text; the header row is
        // skipped, so "score" is not in the list.
        assert_eq!(
            distinct_values(&sheet, 1, 200, 1),
            vec!["1".to_string(), "2".to_string(), "10".to_string()]
        );
        assert_eq!(
            distinct_values(&sheet, 1, 2, 1),
            vec!["1".to_string(), "2".to_string()]
        );
        assert_eq!(sheet.distinct_values(0, 1, 1), vec!["a".to_string()]);
        // Applying with no filter set must not touch manual hides.
        sheet.hidden_rows.insert(2);
        apply_auto_filter(&mut sheet);
        clear_auto_filter(&mut sheet);
        assert!(sheet.hidden_rows.contains(&2));
        sheet.hidden_rows.insert(9);
        let mut state = AutoFilterState::new(0, 0, 3, 1);
        state
            .shown
            .insert(1, HashSet::from(["2".to_string(), "10".to_string()]));
        sheet.auto_filter = Some(state);
        sheet.hidden_rows.insert(0);
        sheet.apply_auto_filter();
        assert!(
            sheet.hidden_rows.contains(&0),
            "header keeps its manual hide"
        );
        assert!(!sheet.hidden_rows.contains(&1));
        assert!(!sheet.hidden_rows.contains(&2));
        assert!(sheet.hidden_rows.contains(&3));
        assert!(sheet.hidden_rows.contains(&9), "outside range untouched");
        sheet.clear_auto_filter();
        assert_eq!(sheet.auto_filter, None);
        assert!(!sheet.hidden_rows.contains(&3));
        assert!(sheet.hidden_rows.contains(&9), "outside range preserved");
    }

    #[test]
    fn autofilter_round_trips_through_writer_and_reader() {
        let limits = AnalysisLimits::default();
        let mut sheet = SheetGrid::new("Data".to_string());
        for (r, name) in [
            (0usize, "city"),
            (1, "light blue"),
            (2, "red"),
            (3, "green"),
        ] {
            sheet.ensure(r, 0);
            sheet.rows[r][0] = GridValue::Text(name.to_string());
        }
        let mut state = AutoFilterState::new(0, 0, 3, 0);
        state.shown.insert(
            0,
            HashSet::from(["light blue".to_string(), "red".to_string()]),
        );
        sheet.auto_filter = Some(state);
        apply_auto_filter(&mut sheet);
        assert!(sheet.hidden_rows.contains(&3));
        let expected = sheet.auto_filter.clone();
        let grid = WorkbookGrid {
            sheets: vec![sheet],
            truncated: false,
        };
        let dir = temp_dir("af-roundtrip");
        let dest = dir.join("af.xlsx");
        write_workbook_copy(&grid, &dest, false).expect("write autofilter");
        let reread = read_workbook_grid(&dest, &limits).expect("re-read autofilter");
        assert_eq!(reread.sheets[0].auto_filter, expected);
        assert!(reread.sheets[0].hidden_rows.contains(&3));
        assert!(!reread.sheets[0].hidden_rows.contains(&1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paste_modes_and_transpose() {
        let mut source = sample_sheet();
        let bold = CellFormat {
            bold: true,
            ..CellFormat::default()
        };
        source.apply_format(0, 0, 0, 0, bold.clone());
        let clip = source.copy_range(0, 0, 1, 1);
        let transposed = clip.transposed();
        assert_eq!(
            transposed.values,
            vec![
                vec![
                    GridValue::Text("b".to_string()),
                    GridValue::Text("a".to_string())
                ],
                vec![GridValue::Number(2.0), GridValue::Number(1.0)]
            ]
        );
        assert_eq!(transposed.formats[0][0], bold);
        assert_eq!(transposed.formats[0][1], CellFormat::default());
        let empty = Clipboard {
            values: Vec::new(),
            formats: Vec::new(),
        };
        assert_eq!(empty.transposed().values.len(), 0);

        let mut target = SheetGrid::new("T".to_string());
        target.ensure(0, 1);
        target.rows[0][0] = GridValue::Text("keep".to_string());
        target.rows[0][1] = GridValue::Number(99.0);
        let italic = CellFormat {
            italic: true,
            ..CellFormat::default()
        };
        target.apply_format(0, 0, 0, 0, italic.clone());
        // Values only: the bold source format must not land.
        target.paste_at_mode(0, 0, &clip, PasteMode::Values);
        assert_eq!(target.cell(0, 0), &GridValue::Text("b".to_string()));
        assert_eq!(target.format_at(0, 0), italic);
        assert_eq!(target.cell(0, 1), &GridValue::Number(2.0));
        // Formats only: values stay, formats land.
        target.paste_at_mode(0, 0, &clip, PasteMode::Formats);
        assert_eq!(target.cell(0, 0), &GridValue::Text("b".to_string()));
        assert_eq!(target.format_at(0, 0), bold);
        // All: both land, at the returned bounds' top-left.
        let bounds = target.paste_at_mode(3, 0, &clip, PasteMode::All);
        assert_eq!(bounds, (3, 0, 4, 1));
        assert_eq!(target.cell(3, 0), &GridValue::Text("b".to_string()));
        assert_eq!(target.format_at(3, 0), bold);
        assert_eq!(target.cell(4, 0), &GridValue::Text("a".to_string()));
    }

    #[test]
    fn text_to_columns_splits_text_only_and_caps_at_grid_edge() {
        let mut sheet = SheetGrid::new("Data".to_string());
        sheet.ensure(0, 1);
        sheet.rows[0][1] = GridValue::Empty;
        sheet.ensure(0, 0);
        sheet.rows[0][0] = GridValue::Text("a,b".to_string());
        sheet.rows[0][1] = GridValue::Text("c,d".to_string());
        sheet.ensure(1, 0);
        sheet.rows[1][0] = GridValue::Number(42.0);
        sheet.ensure(1, 1);
        sheet.rows[1][1] = GridValue::Text("x;y".to_string());
        sheet.ensure(2, 0);
        sheet.rows[2][0] = GridValue::Text("a,,c".to_string());
        sheet.ensure(3, 0);
        sheet.rows[3][0] = GridValue::Formula {
            src: "\"a,b\"".to_string(),
            cached: Some(CachedValue::Text("a,b".to_string())),
        };
        sheet.text_to_columns(0, 0, 2, 1, ',');
        // Snapshotted sources: the second source cell's split lands
        // over the first cell's spill instead of cascading.
        assert_eq!(sheet.cell(0, 0), &GridValue::Text("a".to_string()));
        assert_eq!(sheet.cell(0, 1), &GridValue::Text("c".to_string()));
        assert_eq!(sheet.cell(0, 2), &GridValue::Text("d".to_string()));
        // Non-text source untouched; ';' text untouched by ',' split.
        assert_eq!(sheet.cell(1, 0), &GridValue::Number(42.0));
        assert_eq!(sheet.cell(1, 1), &GridValue::Text("x;y".to_string()));
        // Empty fields become empty cells.
        assert_eq!(sheet.cell(2, 0), &GridValue::Text("a".to_string()));
        assert_eq!(sheet.cell(2, 1), &GridValue::Empty);
        assert_eq!(sheet.cell(2, 2), &GridValue::Text("c".to_string()));
        sheet.text_to_columns(1, 1, 1, 1, ';');
        assert_eq!(sheet.cell(1, 1), &GridValue::Text("x".to_string()));
        assert_eq!(sheet.cell(1, 2), &GridValue::Text("y".to_string()));
        // Formulas are not text-to-column sources.
        sheet.text_to_columns(3, 0, 3, 0, ',');
        assert!(matches!(sheet.cell(3, 0), GridValue::Formula { .. }));
        assert_eq!(sheet.cell(3, 1), &GridValue::Empty);
        // Spill past the final grid column is dropped, never panics.
        sheet.ensure(4, MAX_GRID_COLS - 1);
        sheet.rows[4][MAX_GRID_COLS - 1] = GridValue::Text("x,y,z".to_string());
        sheet.text_to_columns(4, MAX_GRID_COLS - 1, 4, MAX_GRID_COLS - 1, ',');
        assert_eq!(
            sheet.cell(4, MAX_GRID_COLS - 1),
            &GridValue::Text("x".to_string())
        );
        assert!(sheet.rows[4].len() <= MAX_GRID_COLS);
    }
}
