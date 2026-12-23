//! Bounded, read-only folder scan pipeline.
//!
//! `scan_directory` discovers supported workbooks, fingerprints each file,
//! inspects structure and formulas, builds a bounded dependency graph, and
//! emits deterministic findings and coverage notes. Per-file failures are
//! isolated: one malformed or hostile file never aborts the scan.

use std::fmt;
use std::path::Path;

use crate::domain::{
    ANALYZER_VERSION, CoverageNote, DiscoverySummary, FileError, FileRecord, FileStatus, Finding,
    FormulaStatusCounts, REPORT_SCHEMA_VERSION, RULE_CATALOG_VERSION, ScanReport, ScanScope,
    ScanStatus, ScanTotals, SeverityCounts, SheetSummary, UnsupportedFileRecord, VbaSummary,
    WorkbookSummary,
};
use crate::findings;
use crate::fingerprint::{FingerprintError, fingerprint_file};
use crate::formula::{FormulaStatus, analyse_formula};
use crate::graph::{GraphBuilder, GraphWorkbook};
use crate::limits::{AnalysisLimits, ScanLimits};
use crate::text::sanitize_reason;
use crate::traverse::{
    CandidateFile, Discovery, DiscoveryError, DiscoveryLimit, discover_with_cancel,
};
use crate::workbook::{
    ExtractionWarning, SheetVisibility, WorkbookError, WorkbookFeatures, inspect_workbook,
};

/// Fatal scan startup error. Per-file errors are represented in the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanError {
    Discovery(DiscoveryError),
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Discovery(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ScanError {}

/// Pipeline stage reported through the scan progress observer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanStage {
    DiscoveringFiles,
    InspectingWorkbooks,
    FinalizingReport,
}

impl ScanStage {
    /// Stable snake_case label for IPC/event payloads.
    pub fn label(self) -> &'static str {
        match self {
            Self::DiscoveringFiles => "discovering_files",
            Self::InspectingWorkbooks => "inspecting_workbooks",
            Self::FinalizingReport => "finalizing_report",
        }
    }
}

/// Progress update for one scan. Only counts, stage names, and the current
/// relative path are carried; no workbook content, formula text, or VBA source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanProgress {
    pub stage: ScanStage,
    pub files_seen: usize,
    pub files_completed: usize,
    pub current_relative_path: Option<String>,
}

/// Files already scheduled/completed when a scan is cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanCancellation {
    pub files_seen: usize,
    pub files_completed: usize,
}

/// Result of a cancellable scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanOutcome {
    Report(Box<ScanReport>),
    Cancelled(ScanCancellation),
}

/// Scan a folder under explicit traversal and analysis limits.
pub fn scan_directory(root: &Path, limits: &ScanLimits) -> Result<ScanReport, ScanError> {
    let mut on_progress = |_: &ScanProgress| {};
    match scan_directory_with_progress(root, limits, &mut on_progress, &|| false)? {
        ScanOutcome::Report(report) => Ok(*report),
        // The cancellation probe always returns false in this wrapper.
        ScanOutcome::Cancelled(_) => unreachable!("non-cancellable scan reported cancellation"),
    }
}

/// Scan a folder while reporting actual stages/counts and honouring a
/// cancellation probe at traversal, per-file, and finalization boundaries.
///
/// Cancellation stops scheduling new work and discards the partial report;
/// callers record a cancelled scan run rather than a completed report.
pub fn scan_directory_with_progress(
    root: &Path,
    limits: &ScanLimits,
    on_progress: &mut dyn FnMut(&ScanProgress),
    is_cancelled: &dyn Fn() -> bool,
) -> Result<ScanOutcome, ScanError> {
    on_progress(&ScanProgress {
        stage: ScanStage::DiscoveringFiles,
        files_seen: 0,
        files_completed: 0,
        current_relative_path: None,
    });
    if is_cancelled() {
        return Ok(ScanOutcome::Cancelled(ScanCancellation {
            files_seen: 0,
            files_completed: 0,
        }));
    }

    let discovery =
        match discover_with_cancel(root, limits, is_cancelled).map_err(ScanError::Discovery)? {
            Some(discovery) => discovery,
            None => {
                return Ok(ScanOutcome::Cancelled(ScanCancellation {
                    files_seen: 0,
                    files_completed: 0,
                }));
            }
        };

    let files_seen = discovery.candidates.len();
    let mut files_completed = 0usize;
    let cancelled = |files_completed| {
        Ok(ScanOutcome::Cancelled(ScanCancellation {
            files_seen,
            files_completed,
        }))
    };
    on_progress(&ScanProgress {
        stage: ScanStage::InspectingWorkbooks,
        files_seen,
        files_completed,
        current_relative_path: None,
    });
    if is_cancelled() {
        return cancelled(files_completed);
    }

    let mut findings: Vec<Finding> = discovery
        .unsupported
        .iter()
        .map(|file| findings::unsupported_format(&file.relative_path, &file.extension))
        .collect();

    let mut graph_builder = GraphBuilder::new(limits.max_graph_edges);
    let mut files = Vec::with_capacity(discovery.candidates.len());
    for candidate in &discovery.candidates {
        if is_cancelled() {
            return cancelled(files_completed);
        }
        on_progress(&ScanProgress {
            stage: ScanStage::InspectingWorkbooks,
            files_seen,
            files_completed,
            current_relative_path: Some(candidate.relative_path.clone()),
        });
        if is_cancelled() {
            return cancelled(files_completed);
        }
        let record = scan_candidate(
            candidate,
            &limits.analysis,
            &mut graph_builder,
            &mut findings,
        );
        files.push(record);
        files_completed += 1;
        on_progress(&ScanProgress {
            stage: ScanStage::InspectingWorkbooks,
            files_seen,
            files_completed,
            current_relative_path: Some(candidate.relative_path.clone()),
        });
    }
    if is_cancelled() {
        return cancelled(files_completed);
    }
    on_progress(&ScanProgress {
        stage: ScanStage::FinalizingReport,
        files_seen,
        files_completed,
        current_relative_path: None,
    });
    if is_cancelled() {
        return cancelled(files_completed);
    }
    let (graph, graph_truncated) = graph_builder.finish();

    let mut coverage = base_coverage_notes();
    if graph_truncated {
        coverage.push(note(
            "GRAPH_EDGES_TRUNCATED",
            format!(
                "Dependency graph edges were capped at the configured limit of {}.",
                limits.max_graph_edges
            ),
            None,
        ));
        findings.push(findings::feature_graph_truncated(limits.max_graph_edges));
    }
    coverage.extend(discovery_coverage(&discovery));
    if discovery.candidates.is_empty() {
        coverage.push(note(
            "NO_SUPPORTED_WORKBOOKS",
            "No supported .xlsx or .xlsm workbook files were found under the selected folder.",
            None,
        ));
    }

    check_external_link_targets(&graph, &discovery, &mut findings, &mut coverage);

    sort_findings(&mut findings);

    let mut totals = ScanTotals {
        candidate_files: files.len(),
        parsed_files: 0,
        partial_files: 0,
        failed_files: 0,
        skipped_files: discovery.stats.candidate_files_skipped_after_limit,
        unsupported_files: discovery.stats.unsupported_spreadsheet_files,
        formulas_total: 0,
        formulas_supported: 0,
        formulas_partial: 0,
        formulas_unresolved: 0,
        graph_nodes: graph.nodes.len(),
        graph_edges: graph.edges.len(),
        graph_truncated,
        findings_total: 0,
        findings_by_severity: SeverityCounts::default(),
    };
    for file in &files {
        match file.status {
            FileStatus::Parsed => totals.parsed_files += 1,
            FileStatus::Partial => totals.partial_files += 1,
            FileStatus::Failed => totals.failed_files += 1,
            FileStatus::Skipped | FileStatus::Unsupported => totals.skipped_files += 1,
        }
        if let Some(workbook) = &file.workbook {
            totals.formulas_total += workbook.formula_count;
            totals.formulas_supported += workbook.formula_status.supported;
            totals.formulas_partial += workbook.formula_status.partial;
            totals.formulas_unresolved += workbook.formula_status.unresolved;
        }
    }
    totals.findings_total = findings.len();
    for finding in &findings {
        totals.findings_by_severity.add(finding.severity);
    }

    let is_partial = discovery.is_partial()
        || graph_truncated
        || files.iter().any(|file| file.status != FileStatus::Parsed);
    let status = if is_partial {
        ScanStatus::Partial
    } else {
        ScanStatus::Completed
    };

    let unsupported_files = discovery
        .unsupported
        .iter()
        .map(|file| UnsupportedFileRecord {
            relative_path: file.relative_path.clone(),
            extension: file.extension.clone(),
            size_bytes: file.size_bytes,
        })
        .collect();

    if is_cancelled() {
        return cancelled(files_completed);
    }
    Ok(ScanOutcome::Report(Box::new(ScanReport {
        schema_version: REPORT_SCHEMA_VERSION,
        analyzer_version: ANALYZER_VERSION.to_string(),
        rule_catalog_version: RULE_CATALOG_VERSION.to_string(),
        status,
        scope: ScanScope {
            supported_formats: vec!["xlsx".to_string(), "xlsm".to_string()],
            raw_formula_text_included: false,
            vba_source_included: false,
            absolute_paths_included: false,
        },
        totals,
        discovery: DiscoverySummary {
            stats: discovery.stats,
            limit_hits: discovery.limit_hits,
        },
        files,
        unsupported_files,
        findings,
        graph,
        coverage,
    })))
}

fn base_coverage_notes() -> Vec<CoverageNote> {
    vec![
        note(
            "SCOPE_SUPPORTED_FORMATS",
            "Only .xlsx and .xlsm workbook files are inspected in this build.",
            None,
        ),
        note(
            "LIMITATION_FORMULA_EXECUTION",
            "Formulas are parsed for static references only. They are never evaluated, and cached values are not inspected or reported.",
            None,
        ),
        note(
            "LIMITATION_CELL_VALUES",
            "Cell values and cell text are not extracted or reported.",
            None,
        ),
        note(
            "LIMITATION_EXTERNAL_LINK_METADATA",
            "External-link relationship parts are not inspected. External references are detected only in formula text, and targets are never opened or fetched.",
            None,
        ),
        note(
            "LIMITATION_VBA_INSPECTION",
            "VBA source code, declared references, and macro behavior are not inspected. Only VBA project presence and module names are read.",
            None,
        ),
        note(
            "LIMITATION_DEFINED_NAME_SCOPE",
            "Defined-name scope (workbook vs sheet) is not available from the reader. Defined names are listed without scope, and named references are marked ambiguous.",
            None,
        ),
        note(
            "LIMITATION_STRUCTURED_TABLES",
            "Worksheet table definitions are not validated. Structured references are mapped by table name and marked ambiguous.",
            None,
        ),
        note(
            "LIMITATION_FEATURE_INVENTORY",
            "Static feature inventory counts conditional formatting rules, data validations, tables, pivot caches, merged cells, comments, charts, images, and drawings from package parts and worksheet XML. Their rules, contents, and effects were not evaluated.",
            None,
        ),
    ]
}

fn discovery_coverage(discovery: &Discovery) -> Vec<CoverageNote> {
    let stats = &discovery.stats;
    let mut notes = Vec::new();

    for limit in &discovery.limit_hits {
        match limit {
            DiscoveryLimit::MaxEntries { limit } => notes.push(note(
                "DISCOVERY_MAX_ENTRIES",
                format!(
                    "Traversal stopped after reaching the configured limit of {limit} directory entries."
                ),
                None,
            )),
            DiscoveryLimit::MaxFiles { limit } => notes.push(note(
                "DISCOVERY_MAX_FILES",
                format!(
                    "Supported workbook limit of {limit} files was reached; {} additional workbook(s) were skipped.",
                    stats.candidate_files_skipped_after_limit
                ),
                Some(stats.candidate_files_skipped_after_limit),
            )),
            DiscoveryLimit::MaxDepth { limit } => notes.push(note(
                "DISCOVERY_MAX_DEPTH",
                format!(
                    "Directories deeper than the configured limit of {limit} levels were skipped."
                ),
                Some(stats.depth_skipped_directories),
            )),
            DiscoveryLimit::SkipRecordsTruncated { limit } => notes.push(note(
                "DISCOVERY_UNSUPPORTED_RECORDS_TRUNCATED",
                format!(
                    "Unsupported file records were capped at {limit}; {} additional record(s) were omitted.",
                    stats.unsupported_records_omitted
                ),
                Some(stats.unsupported_records_omitted),
            )),
        }
    }

    if stats.symlinks_skipped > 0 {
        notes.push(note(
            "DISCOVERY_SYMLINKS_SKIPPED",
            "Symbolic links were skipped and not followed.",
            Some(stats.symlinks_skipped),
        ));
    }
    if stats.unreadable_directories > 0 {
        notes.push(note(
            "DISCOVERY_UNREADABLE_DIRECTORIES",
            "One or more subdirectories could not be read.",
            Some(stats.unreadable_directories),
        ));
    }
    if stats.unreadable_files > 0 {
        notes.push(note(
            "DISCOVERY_UNREADABLE_ENTRIES",
            "One or more directory entries or files could not be read during discovery.",
            Some(stats.unreadable_files),
        ));
    }
    if stats.path_escape_skipped > 0 {
        notes.push(note(
            "DISCOVERY_PATH_ESCAPE_SKIPPED",
            "Files whose canonical path left the selected root were skipped.",
            Some(stats.path_escape_skipped),
        ));
    }
    if stats.special_entries_skipped > 0 {
        notes.push(note(
            "DISCOVERY_SPECIAL_ENTRIES_SKIPPED",
            "Special filesystem entries that were not regular files or directories were skipped.",
            Some(stats.special_entries_skipped),
        ));
    }
    if stats.non_utf8_paths > 0 {
        notes.push(note(
            "DISCOVERY_NON_UTF8_PATHS",
            "Some file or folder names were not valid UTF-8 and are displayed with replacement characters.",
            Some(stats.non_utf8_paths),
        ));
    }
    if stats.unsupported_spreadsheet_files > 0 {
        notes.push(note(
            "DISCOVERY_UNSUPPORTED_FILES",
            "Spreadsheet files outside the supported formats were not analyzed.",
            Some(stats.unsupported_spreadsheet_files),
        ));
    }
    if stats.candidate_files_skipped_after_limit > 0
        && !discovery
            .limit_hits
            .iter()
            .any(|limit| matches!(limit, DiscoveryLimit::MaxFiles { .. }))
    {
        notes.push(note(
            "DISCOVERY_MAX_FILES",
            "Additional supported workbooks were skipped after the file limit was reached.",
            Some(stats.candidate_files_skipped_after_limit),
        ));
    }

    notes
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    Parse,
    ResourceLimit,
}

struct WorkbookFailure {
    code: &'static str,
    message: String,
    kind: FailureKind,
}

fn classify_workbook_error(error: &WorkbookError) -> WorkbookFailure {
    match error {
        WorkbookError::UnsupportedFormat { .. } => WorkbookFailure {
            code: "unsupported_format",
            message: "File extension is outside the supported .xlsx/.xlsm scope.".to_string(),
            kind: FailureKind::Parse,
        },
        WorkbookError::FileTooLarge {
            size_bytes,
            limit_bytes,
        } => WorkbookFailure {
            code: "file_too_large",
            message: format!(
                "File is {size_bytes} bytes, above the {limit_bytes}-byte limit."
            ),
            kind: FailureKind::ResourceLimit,
        },
        WorkbookError::NotAFile { .. } => WorkbookFailure {
            code: "not_a_file",
            message: "Path is not a regular file.".to_string(),
            kind: FailureKind::Parse,
        },
        WorkbookError::Io { message, .. } => WorkbookFailure {
            code: "read_failed",
            message: format!("The file could not be read: {}", sanitize_reason(message)),
            kind: FailureKind::Parse,
        },
        // Parser error text can echo workbook XML, so the report stays generic.
        WorkbookError::ReadFailed { .. } => WorkbookFailure {
            code: "parse_failed",
            message:
                "Workbook parsing failed; the file may be malformed, truncated, encrypted, or unsupported."
                    .to_string(),
            kind: FailureKind::Parse,
        },
        WorkbookError::ArchiveLimit { message, .. } => WorkbookFailure {
            code: "archive_limit",
            message: format!("Archive preflight rejected the file: {}", sanitize_reason(message)),
            kind: FailureKind::ResourceLimit,
        },
    }
}

struct FailureInfo {
    code: &'static str,
    message: String,
    coverage_code: &'static str,
    kind: FailureKind,
}

fn failed_record(
    candidate: &CandidateFile,
    size_bytes: u64,
    sha256: Option<String>,
    failure: FailureInfo,
    findings_out: &mut Vec<Finding>,
) -> FileRecord {
    let finding = match failure.kind {
        FailureKind::ResourceLimit => {
            findings::resource_limit(&candidate.relative_path, &failure.message)
        }
        FailureKind::Parse => findings::parse_failed(&candidate.relative_path, &failure.message),
    };
    findings_out.push(finding);
    FileRecord {
        relative_path: candidate.relative_path.clone(),
        format: candidate.format,
        size_bytes,
        modified_at_unix: candidate.modified_at_unix,
        sha256,
        status: FileStatus::Failed,
        error: Some(FileError {
            code: failure.code.to_string(),
            message: failure.message.clone(),
        }),
        workbook: None,
        coverage: vec![note(failure.coverage_code, failure.message, None)],
    }
}

fn scan_candidate(
    candidate: &CandidateFile,
    limits: &AnalysisLimits,
    graph: &mut GraphBuilder,
    findings_out: &mut Vec<Finding>,
) -> FileRecord {
    let relative = candidate.relative_path.clone();

    if candidate.size_bytes > limits.max_file_bytes {
        let message = format!(
            "File is {} bytes, above the {}-byte limit.",
            candidate.size_bytes, limits.max_file_bytes
        );
        return failed_record(
            candidate,
            candidate.size_bytes,
            None,
            FailureInfo {
                code: "file_too_large",
                message,
                coverage_code: "FILE_TOO_LARGE",
                kind: FailureKind::ResourceLimit,
            },
            findings_out,
        );
    }

    let fingerprint = match fingerprint_file(&candidate.absolute_path, limits.max_file_bytes) {
        Ok(fingerprint) => fingerprint,
        Err(FingerprintError::TooLarge {
            read_bytes,
            limit_bytes,
        }) => {
            let message = format!(
                "File read reached {read_bytes} bytes, above the {limit_bytes}-byte limit."
            );
            return failed_record(
                candidate,
                read_bytes,
                None,
                FailureInfo {
                    code: "file_too_large",
                    message,
                    coverage_code: "FILE_TOO_LARGE",
                    kind: FailureKind::ResourceLimit,
                },
                findings_out,
            );
        }
        Err(FingerprintError::Io { message: reason }) => {
            let message = format!("The file could not be read: {}", sanitize_reason(&reason));
            return failed_record(
                candidate,
                candidate.size_bytes,
                None,
                FailureInfo {
                    code: "read_failed",
                    message,
                    coverage_code: "FILE_NOT_ANALYZED",
                    kind: FailureKind::Parse,
                },
                findings_out,
            );
        }
    };

    let inspection = match inspect_workbook(&candidate.absolute_path, limits) {
        Ok(inspection) => inspection,
        Err(error) => {
            let failure = classify_workbook_error(&error);
            let coverage_code = match failure.kind {
                FailureKind::ResourceLimit => {
                    if failure.code == "file_too_large" {
                        "FILE_TOO_LARGE"
                    } else {
                        "FILE_RESOURCE_LIMIT"
                    }
                }
                FailureKind::Parse => "FILE_NOT_ANALYZED",
            };
            return failed_record(
                candidate,
                fingerprint.bytes_read,
                Some(fingerprint.sha256),
                FailureInfo {
                    code: failure.code,
                    message: failure.message,
                    coverage_code,
                    kind: failure.kind,
                },
                findings_out,
            );
        }
    };

    let mut coverage = Vec::new();
    let mut record_error = None;

    match fingerprint_file(&candidate.absolute_path, limits.max_file_bytes) {
        Ok(after)
            if after.sha256 == fingerprint.sha256 && after.bytes_read == fingerprint.bytes_read => {
        }
        Ok(_) => {
            let message = "The file changed while it was being scanned; results may not match the recorded fingerprint.";
            coverage.push(note("SOURCE_CHANGED_DURING_SCAN", message, None));
            record_error = Some(FileError {
                code: "source_changed_during_scan".to_string(),
                message: message.to_string(),
            });
        }
        Err(_) => {
            let message =
                "The file could not be re-read after scanning to verify it was unchanged.";
            coverage.push(note("SOURCE_CHANGED_DURING_SCAN", message, None));
            record_error = Some(FileError {
                code: "source_recheck_failed".to_string(),
                message: message.to_string(),
            });
        }
    }

    let had_warnings = !inspection.warnings.is_empty();
    let wb_graph = GraphWorkbook::new(
        graph,
        &relative,
        &inspection.sheets,
        &inspection.defined_names,
        limits,
    );
    process_warnings(
        &inspection.warnings,
        limits,
        &relative,
        &wb_graph,
        graph,
        findings_out,
        &mut coverage,
    );

    for (index, sheet) in inspection.sheets.iter().enumerate() {
        if sheet.visibility != SheetVisibility::Visible {
            let related = wb_graph
                .sheet_node_id_at(index)
                .filter(|id| graph.has_node(id))
                .map(|id| vec![id.to_string()])
                .unwrap_or_default();
            findings_out.push(findings::hidden_sheet(
                &relative,
                &sheet.name,
                sheet.visibility,
                related,
            ));
        }
    }

    let mut formula_status = FormulaStatusCounts::default();
    let mut partial_count = 0usize;
    let mut unresolved_count = 0usize;
    let mut partial_limitations = std::collections::BTreeSet::new();
    let mut named_ambiguous = 0usize;
    let mut named_unresolved = 0usize;
    let mut missing_sheet_references = 0usize;

    let mut volatile_count = 0usize;
    let mut volatile_functions: std::collections::BTreeSet<String> = Default::default();
    let mut unbounded_count = 0usize;
    let mut circular_cells: Vec<String> = Vec::new();

    for cell in &inspection.formulas {
        let analysis = analyse_formula(&cell.formula, limits);
        // Pre-open risk classes: the scanner warns so the editor's bounded
        // preview never surprises the user.
        let upper = cell.formula.to_uppercase();
        for name in [
            "NOW(",
            "TODAY(",
            "RAND(",
            "RANDBETWEEN(",
            "INDIRECT(",
            "OFFSET(",
        ] {
            if upper.contains(name) {
                volatile_count += 1;
                volatile_functions.insert(name.trim_end_matches('(').to_string());
            }
        }
        if upper
            .split(|c: char| !c.is_ascii_alphanumeric() && c != ':')
            .any(|token| {
                let mut parts = token.split(':');
                matches!(
                    (parts.next(), parts.next(), parts.next()),
                    (Some(a), Some(b), None)
                        if !a.is_empty()
                            && !b.is_empty()
                            && ((a.chars().all(|c| c.is_ascii_alphabetic())
                                && b.chars().all(|c| c.is_ascii_alphabetic()))
                                || (a.chars().all(|c| c.is_ascii_digit())
                                    && b.chars().all(|c| c.is_ascii_digit())))
                )
            })
        {
            unbounded_count += 1;
        }
        let label = cell.address.a1();
        if contains_cell_ref(&upper, &label.replace('$', "").to_uppercase()) {
            circular_cells.push(format!("{}!{}", cell.sheet, label));
        }
        match analysis.status {
            FormulaStatus::Supported => formula_status.supported += 1,
            FormulaStatus::Partial => formula_status.partial += 1,
            FormulaStatus::Unresolved => formula_status.unresolved += 1,
        }
        let cell_label = cell.address.a1();
        let outcome = wb_graph.add_formula(graph, &cell.sheet, &cell_label, &analysis);

        match analysis.status {
            FormulaStatus::Unresolved => {
                unresolved_count += 1;
                findings_out.push(findings::formula_unresolved(
                    &relative,
                    &cell.sheet,
                    &cell_label,
                    outcome.related_nodes.clone(),
                ));
            }
            FormulaStatus::Partial => {
                partial_count += 1;
                for limitation in &analysis.limitations {
                    partial_limitations.insert(limitation.clone());
                }
            }
            FormulaStatus::Supported => {}
        }

        named_ambiguous += outcome.named_ambiguous;
        named_unresolved += outcome.named_unresolved;
        missing_sheet_references += outcome.missing_sheet_references;

        if !outcome.external_labels.is_empty() {
            let mut related = Vec::new();
            if graph.has_node(&outcome.cell_node_id) {
                related.push(outcome.cell_node_id.clone());
            }
            for id in &outcome.external_node_ids {
                if graph.has_node(id) && !related.contains(id) {
                    related.push(id.clone());
                }
            }
            findings_out.push(findings::external_reference(
                &relative,
                &cell.sheet,
                &cell_label,
                &outcome.external_labels,
                related,
            ));
        }
    }

    if volatile_count > 0 {
        findings_out.push(findings::formula_volatile(
            &relative,
            volatile_count,
            &volatile_functions.into_iter().collect::<Vec<_>>(),
        ));
    }
    if unbounded_count > 0 {
        findings_out.push(findings::formula_unbounded_range(
            &relative,
            unbounded_count,
        ));
    }
    if !circular_cells.is_empty() {
        findings_out.push(findings::formula_circular(&relative, &circular_cells));
    }

    if unresolved_count > 0 {
        coverage.push(note(
            "FORMULA_PARSE_UNRESOLVED",
            format!(
                "{unresolved_count} formula cell(s) could not be parsed into dependencies; no references were inferred from them."
            ),
            Some(unresolved_count),
        ));
    }
    if partial_count > 0 {
        coverage.push(note(
            "PARTIAL_FORMULAS",
            format!(
                "{partial_count} formula cell(s) use constructs that cannot be fully mapped to static dependencies."
            ),
            Some(partial_count),
        ));
        let limitations: Vec<String> = partial_limitations.into_iter().collect();
        findings_out.push(findings::feature_partial_formulas(
            &relative,
            partial_count,
            &limitations,
        ));
    }
    let named_limits = named_ambiguous + named_unresolved;
    if named_limits > 0 {
        coverage.push(note(
            "NAMED_REFERENCES_UNRESOLVED",
            format!("{named_limits} named reference(s) could not be fully resolved."),
            Some(named_limits),
        ));
        findings_out.push(findings::feature_named_references(
            &relative,
            named_ambiguous,
            named_unresolved,
        ));
    }
    if missing_sheet_references > 0 {
        coverage.push(note(
            "UNRESOLVED_SHEET_REFERENCES",
            format!(
                "{missing_sheet_references} reference(s) point to a sheet not present in the parsed workbook."
            ),
            Some(missing_sheet_references),
        ));
        findings_out.push(findings::feature_missing_sheet_references(
            &relative,
            missing_sheet_references,
        ));
    }

    if let Some(vba) = &inspection.vba {
        let mut related = Vec::new();
        if graph.has_node(wb_graph.workbook_node_id()) {
            related.push(wb_graph.workbook_node_id().to_string());
        }
        findings_out.push(findings::vba_present(&relative, vba.module_count, related));
    }

    process_feature_inventory(&inspection.features, &relative, findings_out, &mut coverage);

    let summary = WorkbookSummary {
        sheets: inspection
            .sheets
            .iter()
            .map(|sheet| SheetSummary {
                name: sheet.name.clone(),
                kind: sheet.kind,
                visibility: sheet.visibility,
                formula_count: sheet.formula_count,
            })
            .collect(),
        formula_count: inspection.formulas.len(),
        formula_status,
        defined_name_count: inspection.defined_names.len(),
        defined_names: inspection
            .defined_names
            .iter()
            .map(|name| name.name.clone())
            .collect(),
        vba: inspection.vba.as_ref().map(|vba| VbaSummary {
            module_count: vba.module_count,
            module_names: vba.module_names.clone(),
        }),
    };

    let mut status = if had_warnings
        || partial_count > 0
        || unresolved_count > 0
        || named_limits > 0
        || missing_sheet_references > 0
    {
        FileStatus::Partial
    } else {
        FileStatus::Parsed
    };
    if record_error.is_some() {
        status = FileStatus::Partial;
    }

    coverage.sort_by(|a, b| a.code.cmp(&b.code).then_with(|| a.message.cmp(&b.message)));

    FileRecord {
        relative_path: relative,
        format: candidate.format,
        size_bytes: fingerprint.bytes_read,
        modified_at_unix: candidate.modified_at_unix,
        sha256: Some(fingerprint.sha256),
        status,
        error: record_error,
        workbook: Some(summary),
        coverage,
    }
}

#[allow(clippy::too_many_arguments)]
fn process_warnings(
    warnings: &[ExtractionWarning],
    limits: &AnalysisLimits,
    relative: &str,
    wb_graph: &GraphWorkbook,
    graph: &GraphBuilder,
    findings_out: &mut Vec<Finding>,
    coverage: &mut Vec<CoverageNote>,
) {
    let mut sheets_truncated = None;
    let mut formulas_truncated = None;
    let mut defined_names_truncated = None;
    let mut vba_modules_truncated = None;
    let mut formula_too_long = 0usize;
    let mut sheet_formula_failures: Vec<String> = Vec::new();
    let mut vba_read_failed = false;
    let mut vba_project_too_large = None;
    let mut feature_inventory_truncated = None;
    let mut archive_recovered: Option<(usize, usize)> = None;

    for warning in warnings {
        match warning {
            ExtractionWarning::SheetsTruncated { limit } => sheets_truncated = Some(*limit),
            ExtractionWarning::FormulasTruncated { limit } => formulas_truncated = Some(*limit),
            ExtractionWarning::DefinedNamesTruncated { limit } => {
                defined_names_truncated = Some(*limit)
            }
            ExtractionWarning::VbaModulesTruncated { limit } => {
                vba_modules_truncated = Some(*limit)
            }
            ExtractionWarning::FormulaTooLong { .. } => formula_too_long += 1,
            ExtractionWarning::SheetFormulaReadFailed { sheet, .. } => {
                if !sheet_formula_failures.contains(sheet) {
                    sheet_formula_failures.push(sheet.clone());
                }
            }
            ExtractionWarning::VbaReadFailed { .. } => vba_read_failed = true,
            ExtractionWarning::VbaProjectTooLarge { limit_bytes } => {
                vba_project_too_large = Some(*limit_bytes)
            }
            ExtractionWarning::ArchiveRecovered { entries, skipped } => {
                archive_recovered = Some((*entries, *skipped))
            }
            ExtractionWarning::FeatureInventoryTruncated { limit_bytes } => {
                feature_inventory_truncated = Some(*limit_bytes)
            }
        }
    }

    if let Some((entries, skipped)) = archive_recovered {
        let message = format!(
            "The workbook package was damaged; {entries} parts were recovered and {skipped} skipped during inspection."
        );
        coverage.push(note("ARCHIVE_RECOVERED", &message, None));
    }
    if let Some(limit) = sheets_truncated {
        let message =
            format!("Sheet list was truncated at the configured limit of {limit} sheets.");
        push_resource_limit(
            relative,
            "SHEETS_TRUNCATED",
            message,
            findings_out,
            coverage,
        );
    }
    if let Some(limit) = formulas_truncated {
        let message =
            format!("Formula list was truncated at the configured limit of {limit} formula cells.");
        push_resource_limit(
            relative,
            "FORMULAS_TRUNCATED",
            message,
            findings_out,
            coverage,
        );
    }
    if let Some(limit) = defined_names_truncated {
        let message =
            format!("Defined-name list was truncated at the configured limit of {limit} names.");
        push_resource_limit(
            relative,
            "DEFINED_NAMES_TRUNCATED",
            message,
            findings_out,
            coverage,
        );
    }
    if let Some(limit) = vba_modules_truncated {
        let message = format!(
            "VBA module name list was truncated at the configured limit of {limit} modules."
        );
        push_resource_limit(
            relative,
            "VBA_MODULES_TRUNCATED",
            message,
            findings_out,
            coverage,
        );
    }
    if formula_too_long > 0 {
        let message = format!(
            "{formula_too_long} formula cell(s) exceeded the configured {}-character formula length limit and were skipped.",
            limits.max_formula_chars
        );
        coverage.push(note(
            "FORMULA_TOO_LONG",
            message.clone(),
            Some(formula_too_long),
        ));
        findings_out.push(findings::resource_limit(relative, &message));
    }
    if !sheet_formula_failures.is_empty() {
        let count = sheet_formula_failures.len();
        coverage.push(note(
            "SHEET_FORMULA_READ_FAILED",
            format!("Formulas could not be read from {count} sheet(s)."),
            Some(count),
        ));
        for sheet in &sheet_formula_failures {
            let related = wb_graph
                .sheet_node_id_for_name(graph, sheet)
                .map(|id| vec![id])
                .unwrap_or_default();
            findings_out.push(findings::feature_sheet_formulas_unreadable(
                relative, sheet, related,
            ));
        }
    }
    if vba_read_failed {
        coverage.push(note(
            "VBA_READ_FAILED",
            "The VBA project could not be read.",
            None,
        ));
        findings_out.push(findings::feature_vba_unreadable(relative));
    }
    if let Some(limit_bytes) = vba_project_too_large {
        let message = format!(
            "The VBA project entry exceeded the {limit_bytes}-byte preflight cap and was not parsed."
        );
        push_resource_limit(
            relative,
            "VBA_PROJECT_TOO_LARGE",
            message,
            findings_out,
            coverage,
        );
    }
    if let Some(limit_bytes) = feature_inventory_truncated {
        let message = format!(
            "The static feature inventory stopped at the {limit_bytes}-byte per-part scan cap; feature counts for this file may be lower bounds."
        );
        push_resource_limit(
            relative,
            "FEATURE_INVENTORY_TRUNCATED",
            message,
            findings_out,
            coverage,
        );
    }
}

/// Surface the static feature inventory as per-file coverage notes and
/// Info findings. Presence is confirmed only; no feature is evaluated,
/// validated, or interpreted, and no finding claims a workbook is safe or
/// unsafe because a feature is present or absent.
fn process_feature_inventory(
    features: &WorkbookFeatures,
    relative: &str,
    findings_out: &mut Vec<Finding>,
    coverage: &mut Vec<CoverageNote>,
) {
    if features.conditional_formatting_rules > 0 {
        let count = features.conditional_formatting_rules;
        coverage.push(note(
            "CONDITIONAL_FORMATTING_PRESENT",
            format!(
                "{count} conditional formatting rule(s) counted in worksheet XML; their rules were not evaluated."
            ),
            Some(count),
        ));
        findings_out.push(findings::feature_conditional_formatting(relative, count));
    }
    if features.data_validations > 0 {
        let count = features.data_validations;
        coverage.push(note(
            "DATA_VALIDATIONS_PRESENT",
            format!(
                "{count} data validation(s) counted in worksheet XML; their conditions were not evaluated."
            ),
            Some(count),
        ));
        findings_out.push(findings::feature_data_validations(relative, count));
    }
    if features.tables > 0 {
        let count = features.tables;
        coverage.push(note(
            "TABLES_PRESENT",
            format!(
                "{count} worksheet table part(s) present in the package; their definitions were not validated."
            ),
            Some(count),
        ));
        findings_out.push(findings::feature_tables(relative, count));
    }
    if features.pivot_cache_count > 0 {
        let count = features.pivot_cache_count;
        coverage.push(note(
            "PIVOT_CACHES_PRESENT",
            format!(
                "{count} pivot cache definition(s) present in the package; cached pivot data was not inspected."
            ),
            Some(count),
        ));
        findings_out.push(findings::feature_pivot_caches(relative, count));
    }
    if features.merged_cell_count > 0 {
        let count = features.merged_cell_count;
        coverage.push(note(
            "MERGED_CELLS_PRESENT",
            format!(
                "{count} merged cell range(s) counted in worksheet XML; the ranges were not interpreted."
            ),
            Some(count),
        ));
        findings_out.push(findings::feature_merged_cells(relative, count));
    }
    if features.comments_present {
        coverage.push(note(
            "COMMENTS_PRESENT",
            "Comment parts are present in the package; comment content was not read.",
            None,
        ));
        findings_out.push(findings::feature_comments(relative));
    }
    if features.charts_count > 0 || features.images_count > 0 || features.drawings_count > 0 {
        coverage.push(note(
            "DRAWING_PARTS_PRESENT",
            format!(
                "Chart parts: {}. Image parts: {}. Drawing parts: {}. Their contents were not inspected.",
                features.charts_count, features.images_count, features.drawings_count
            ),
            None,
        ));
        findings_out.push(findings::feature_drawing_parts(
            relative,
            features.charts_count,
            features.images_count,
            features.drawings_count,
        ));
    }
}

fn push_resource_limit(
    relative: &str,
    code: &str,
    message: String,
    findings_out: &mut Vec<Finding>,
    coverage: &mut Vec<CoverageNote>,
) {
    coverage.push(note(code, message.clone(), None));
    findings_out.push(findings::resource_limit(relative, &message));
}

fn note(code: &str, message: impl Into<String>, count: Option<usize>) -> CoverageNote {
    CoverageNote {
        code: code.to_string(),
        message: message.into(),
        count,
    }
}

/// Compare named targets with the local inventory only. Opaque relationship
/// tokens such as [1] contain no filename to match.
fn check_external_link_targets(
    graph: &crate::domain::DependencyGraph,
    discovery: &Discovery,
    findings_out: &mut Vec<Finding>,
    coverage: &mut Vec<CoverageNote>,
) {
    use crate::domain::GraphNodeKind;
    use crate::graph::{NodeIdentity, parse_node_id};
    use std::collections::HashSet;

    let names: HashSet<_> = discovery
        .candidates
        .iter()
        .map(|file| &file.relative_path)
        .chain(discovery.unsupported.iter().map(|file| &file.relative_path))
        .filter_map(|path| path.rsplit('/').next().map(str::to_lowercase))
        .collect();

    let mut uncertain = 0;
    for node in &graph.nodes {
        if node.kind != GraphNodeKind::ExternalWorkbook {
            continue;
        }
        let label = node.label.trim();
        if !label.contains('.') || names.contains(&label.to_lowercase()) {
            continue;
        }
        if discovery.has_incomplete_inventory() {
            uncertain += 1;
            continue;
        }
        // Each external node already identifies its source workbook. Looking
        // up the first incoming edge for every missing target is quadratic.
        if let Some(NodeIdentity::ExternalWorkbook { workbook, .. }) = parse_node_id(&node.id) {
            findings_out.push(findings::link_target_missing(
                &workbook,
                label,
                vec![node.id.clone()],
            ));
        }
    }
    if uncertain > 0 {
        coverage.push(note(
            "LINK_TARGET_CHECK_INCOMPLETE",
            format!("The folder inventory was incomplete. {uncertain} linked workbook name(s) could not be checked for absence."),
            Some(uncertain),
        ));
    }
}

fn sort_findings(findings: &mut [Finding]) {
    findings.sort_by(|a, b| {
        let empty = "";
        a.relative_path
            .as_deref()
            .unwrap_or(empty)
            .cmp(b.relative_path.as_deref().unwrap_or(empty))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
            .then_with(|| a.rule_version.cmp(&b.rule_version))
            .then_with(|| {
                let a_loc = a.location.as_ref();
                let b_loc = b.location.as_ref();
                a_loc
                    .and_then(|loc| loc.sheet.as_deref())
                    .unwrap_or(empty)
                    .cmp(b_loc.and_then(|loc| loc.sheet.as_deref()).unwrap_or(empty))
                    .then_with(|| {
                        a_loc
                            .and_then(|loc| loc.cell.as_deref())
                            .unwrap_or(empty)
                            .cmp(b_loc.and_then(|loc| loc.cell.as_deref()).unwrap_or(empty))
                    })
                    .then_with(|| {
                        a_loc
                            .and_then(|loc| loc.module.as_deref())
                            .unwrap_or(empty)
                            .cmp(b_loc.and_then(|loc| loc.module.as_deref()).unwrap_or(empty))
                    })
            })
            .then_with(|| a.evidence.cmp(&b.evidence))
    });
}

/// True when `label` (e.g. "A1") appears in `text` as a standalone cell
/// reference — not swallowed by a longer token like "A10" or "SUMA1".
fn contains_cell_ref(text: &str, label: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0usize;
    while let Some(at) = text[from..].find(label) {
        let start = from + at;
        let end = start + label.len();
        let before_ok =
            start == 0 || !bytes[start - 1].is_ascii_alphanumeric() && bytes[start - 1] != b'$';
        let after_ok =
            end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'(');
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding_sort_is_deterministic() {
        let a = findings::hidden_sheet("b.xlsx", "Z", SheetVisibility::Hidden, Vec::new());
        let b = findings::hidden_sheet("a.xlsx", "A", SheetVisibility::Hidden, Vec::new());
        let c = findings::hidden_sheet("a.xlsx", "B", SheetVisibility::Hidden, Vec::new());
        let mut list = vec![a, b, c];
        sort_findings(&mut list);
        let keys: Vec<(String, Option<String>)> = list
            .iter()
            .map(|finding| {
                (
                    finding.relative_path.clone().unwrap_or_default(),
                    finding
                        .location
                        .as_ref()
                        .and_then(|location| location.sheet.clone()),
                )
            })
            .collect();
        assert_eq!(
            keys,
            vec![
                ("a.xlsx".to_string(), Some("A".to_string())),
                ("a.xlsx".to_string(), Some("B".to_string())),
                ("b.xlsx".to_string(), Some("Z".to_string())),
            ]
        );
    }
}
