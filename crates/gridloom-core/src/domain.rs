//! Stable report types produced by a folder scan.
//!
//! These types are serializable DTOs for the CLI/test harness and future IPC
//! layer. They deliberately exclude raw formula text, VBA source, and absolute
//! filesystem paths. Workbook-controlled strings (sheet names, defined names,
//! module names, external book tokens) remain data and must be rendered as
//! text by any UI or report.

use serde::Serialize;

use crate::traverse::{DiscoveryLimit, DiscoveryStats};
use crate::workbook::{SheetKind, SheetVisibility, SourceFormat};

/// Version of the analyzer/report schema written into every report.
pub const ANALYZER_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Version of the initial finding catalogue.
pub const RULE_CATALOG_VERSION: &str = "1";
/// Version of the serialized scan report schema.
pub const REPORT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStatus {
    Completed,
    Partial,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Parsed,
    Partial,
    Unsupported,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Confirmed,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingCategory {
    File,
    Sheet,
    Formula,
    Link,
    Vba,
    Analysis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FindingLocation {
    pub sheet: Option<String>,
    /// A1-style cell label when the location is a cell.
    pub cell: Option<String>,
    pub module: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub rule_id: String,
    pub rule_version: u32,
    pub category: FindingCategory,
    pub severity: Severity,
    pub confidence: Confidence,
    pub relative_path: Option<String>,
    pub location: Option<FindingLocation>,
    pub evidence: String,
    pub explanation: String,
    /// Plain-language statement of why the finding matters to a reviewer.
    pub why_it_matters: String,
    pub limitations: Vec<String>,
    pub recommendation: String,
    pub related_nodes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CoverageNote {
    pub code: String,
    pub message: String,
    pub count: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SeverityCounts {
    pub critical: usize,
    pub high: usize,
    pub medium: usize,
    pub low: usize,
    pub info: usize,
}

impl SeverityCounts {
    pub fn add(&mut self, severity: Severity) {
        match severity {
            Severity::Critical => self.critical += 1,
            Severity::High => self.high += 1,
            Severity::Medium => self.medium += 1,
            Severity::Low => self.low += 1,
            Severity::Info => self.info += 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FormulaStatusCounts {
    pub supported: usize,
    pub partial: usize,
    pub unresolved: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SheetSummary {
    pub name: String,
    pub kind: SheetKind,
    pub visibility: SheetVisibility,
    pub formula_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VbaSummary {
    pub module_count: usize,
    pub module_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkbookSummary {
    pub sheets: Vec<SheetSummary>,
    pub formula_count: usize,
    pub formula_status: FormulaStatusCounts,
    pub defined_name_count: usize,
    /// Defined names only. Definitions are omitted from report output to
    /// avoid persisting formula/path text by default.
    pub defined_names: Vec<String>,
    pub vba: Option<VbaSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileRecord {
    pub relative_path: String,
    pub format: SourceFormat,
    pub size_bytes: u64,
    pub modified_at_unix: Option<u64>,
    pub sha256: Option<String>,
    pub status: FileStatus,
    pub error: Option<FileError>,
    pub workbook: Option<WorkbookSummary>,
    pub coverage: Vec<CoverageNote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnsupportedFileRecord {
    pub relative_path: String,
    pub extension: String,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanTotals {
    pub candidate_files: usize,
    pub parsed_files: usize,
    pub partial_files: usize,
    pub failed_files: usize,
    pub skipped_files: usize,
    pub unsupported_files: usize,
    pub formulas_total: usize,
    pub formulas_supported: usize,
    pub formulas_partial: usize,
    pub formulas_unresolved: usize,
    pub graph_nodes: usize,
    pub graph_edges: usize,
    pub graph_truncated: bool,
    pub findings_total: usize,
    pub findings_by_severity: SeverityCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiscoverySummary {
    pub stats: DiscoveryStats,
    pub limit_hits: Vec<DiscoveryLimit>,
}

/// Privacy defaults and format scope disclosed in every report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanScope {
    pub supported_formats: Vec<String>,
    pub raw_formula_text_included: bool,
    pub vba_source_included: bool,
    pub absolute_paths_included: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanReport {
    pub schema_version: u32,
    pub analyzer_version: String,
    pub rule_catalog_version: String,
    pub status: ScanStatus,
    pub scope: ScanScope,
    pub totals: ScanTotals,
    pub discovery: DiscoverySummary,
    pub files: Vec<FileRecord>,
    pub unsupported_files: Vec<UnsupportedFileRecord>,
    pub findings: Vec<Finding>,
    pub graph: DependencyGraph,
    pub coverage: Vec<CoverageNote>,
}

impl ScanReport {
    /// Serialize the report as deterministic pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DependencyGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphNodeKind {
    Workbook,
    Sheet,
    Cell,
    Range,
    Range3D,
    DefinedName,
    ExternalWorkbook,
    Table,
    Unresolved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphNode {
    pub id: String,
    pub kind: GraphNodeKind,
    /// Display label. Untrusted workbook text; render only as text.
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphEdgeKind {
    ContainsSheet,
    FormulaReference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Resolved,
    Unresolved,
    Ambiguous,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EdgeEvidence {
    pub relative_path: String,
    pub sheet: Option<String>,
    pub cell: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
    pub kind: GraphEdgeKind,
    pub resolution: Resolution,
    pub evidence: EdgeEvidence,
}
