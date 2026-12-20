//! Display formatting and plain-language labels for GridLoom's native UI.
//! These helpers only transform values for presentation; they never interpret
//! workbook content. Untrusted workbook strings are always rendered as literal
//! text by the Slint UI.
use chrono::{Local, TimeZone};
use gridloom_core::dependencies::DependencyTargetKind;
use gridloom_core::domain::{
    Confidence, FileStatus, Finding, FindingCategory, FindingLocation, Resolution, ScanStatus,
    Severity,
};
use gridloom_core::persistence::RunStatus;
use gridloom_core::traverse::DiscoveryLimit;
use gridloom_core::workbook::{SheetKind, SheetVisibility, SourceFormat};

pub const SEVERITIES: [Severity; 5] = [
    Severity::Critical,
    Severity::High,
    Severity::Medium,
    Severity::Low,
    Severity::Info,
];

pub const CATEGORIES: [FindingCategory; 6] = [
    FindingCategory::File,
    FindingCategory::Sheet,
    FindingCategory::Formula,
    FindingCategory::Link,
    FindingCategory::Vba,
    FindingCategory::Analysis,
];

pub const CONFIDENCES: [Confidence; 4] = [
    Confidence::Confirmed,
    Confidence::High,
    Confidence::Medium,
    Confidence::Low,
];

pub const RESOLUTIONS: [Resolution; 3] = [
    Resolution::Resolved,
    Resolution::Ambiguous,
    Resolution::Unresolved,
];

#[allow(dead_code)]
pub const TARGET_KINDS: [DependencyTargetKind; 6] = [
    DependencyTargetKind::Sheet,
    DependencyTargetKind::SheetRange,
    DependencyTargetKind::DefinedName,
    DependencyTargetKind::ExternalWorkbook,
    DependencyTargetKind::Table,
    DependencyTargetKind::Unresolved,
];

pub const FILE_STATUSES: [FileStatus; 5] = [
    FileStatus::Parsed,
    FileStatus::Partial,
    FileStatus::Failed,
    FileStatus::Skipped,
    FileStatus::Unsupported,
];

#[allow(dead_code)]
pub struct StageInfo {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub const SCAN_STAGES: [StageInfo; 4] = [
    StageInfo {
        key: "discovering_files",
        label: "Discovering files",
        description: "Walking the selected folder within the configured limits.",
    },
    StageInfo {
        key: "inspecting_workbooks",
        label: "Inspecting workbooks",
        description: "Reading workbook structure, parsing formulas, and evaluating rules one file at a time.",
    },
    StageInfo {
        key: "finalizing_report",
        label: "Finalizing report",
        description: "Assembling totals, coverage notes, and findings.",
    },
    StageInfo {
        key: "saving_results",
        label: "Saving results",
        description: "Writing the report to the local SQLite database.",
    },
];

pub fn scan_stage_index(stage: &str) -> Option<usize> {
    SCAN_STAGES.iter().position(|entry| entry.key == stage)
}

pub fn scan_stage_label(stage: &str) -> String {
    if let Some(index) = scan_stage_index(stage) {
        return SCAN_STAGES[index].label.to_string();
    }
    if stage == "starting" {
        return "Starting scan".to_string();
    }
    stage.replace('_', " ")
}

pub fn format_timestamp(unix_seconds: Option<i64>) -> String {
    let Some(seconds) = unix_seconds else {
        return "Not available".to_string();
    };
    match Local.timestamp_opt(seconds, 0).single() {
        Some(datetime) => datetime.format("%b %d, %Y, %I:%M %p").to_string(),
        None => "Unknown time".to_string(),
    }
}

pub fn format_bytes(bytes: Option<u64>) -> String {
    let Some(bytes) = bytes else {
        return "-".to_string();
    };
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit_index = 0usize;
    while value >= 1024.0 && unit_index < units.len() - 1 {
        value /= 1024.0;
        unit_index += 1;
    }
    if value >= 10.0 {
        format!("{value:.0} {}", units[unit_index])
    } else {
        format!("{value:.1} {}", units[unit_index])
    }
}

#[allow(dead_code)]
pub fn format_count(value: Option<u64>) -> String {
    let Some(value) = value else {
        return "-".to_string();
    };
    let digits = value.to_string();
    let mut result = String::with_capacity(digits.len() + digits.len() / 3);
    let first = digits.len() % 3;
    if first > 0 {
        result.push_str(&digits[..first]);
    }
    let mut index = first;
    while index < digits.len() {
        if !result.is_empty() {
            result.push(',');
        }
        result.push_str(&digits[index..index + 3]);
        index += 3;
    }
    result
}

pub fn format_count_usize(value: usize) -> String {
    let digits = value.to_string();
    let mut result = String::with_capacity(digits.len() + digits.len() / 3);
    let first = digits.len() % 3;
    if first > 0 {
        result.push_str(&digits[..first]);
    }
    let mut index = first;
    while index < digits.len() {
        if !result.is_empty() {
            result.push(',');
        }
        result.push_str(&digits[index..index + 3]);
        index += 3;
    }
    result
}

#[allow(dead_code)]
pub fn group_digits(value: u64) -> String {
    let digits = value.to_string();
    let mut result = String::with_capacity(digits.len() + digits.len() / 3);
    let first = digits.len() % 3;
    if first > 0 {
        result.push_str(&digits[..first]);
    }
    let mut index = first;
    while index < digits.len() {
        if !result.is_empty() {
            result.push(',');
        }
        result.push_str(&digits[index..index + 3]);
        index += 3;
    }
    result
}

pub fn scan_status_label(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Running => "Scanning",
        RunStatus::Completed => "Completed",
        RunStatus::Partial => "Partial scan",
        RunStatus::Cancelled => "Cancelled",
        RunStatus::Failed => "Failed",
    }
}

#[allow(dead_code)]
pub fn report_status_label(status: ScanStatus) -> &'static str {
    match status {
        ScanStatus::Completed => "Completed",
        ScanStatus::Partial => "Partial scan",
        ScanStatus::Cancelled => "Cancelled",
        ScanStatus::Failed => "Failed",
    }
}

pub fn file_status_label(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Parsed => "Parsed",
        FileStatus::Partial => "Partial",
        FileStatus::Unsupported => "Unsupported format",
        FileStatus::Failed => "Failed",
        FileStatus::Skipped => "Skipped",
    }
}

#[allow(dead_code)]
pub fn format_label(format: &str) -> String {
    format.to_uppercase()
}

pub fn source_format_label(format: SourceFormat) -> &'static str {
    match format {
        SourceFormat::Xlsx => "XLSX",
        SourceFormat::Xlsm => "XLSM",
    }
}

pub fn sheet_kind_label(kind: SheetKind) -> &'static str {
    match kind {
        SheetKind::WorkSheet => "Worksheet",
        SheetKind::ChartSheet => "Chart sheet",
        SheetKind::MacroSheet => "Macro sheet",
        SheetKind::DialogSheet => "Dialog sheet",
        SheetKind::Vba => "VBA sheet",
    }
}

pub fn sheet_visibility_label(visibility: SheetVisibility) -> &'static str {
    match visibility {
        SheetVisibility::Visible => "Visible",
        SheetVisibility::Hidden => "Hidden",
        SheetVisibility::VeryHidden => "Very hidden",
    }
}

pub fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical => "Critical",
        Severity::High => "High",
        Severity::Medium => "Medium",
        Severity::Low => "Low",
        Severity::Info => "Info",
    }
}

pub fn severity_key(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical => "critical",
        Severity::High => "high",
        Severity::Medium => "medium",
        Severity::Low => "low",
        Severity::Info => "info",
    }
}

pub fn severity_description(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical => {
            "A severe review signal, such as a workbook-wide integrity problem. Review before relying on the workbook."
        }
        Severity::High => {
            "A strong review candidate that may affect trust or operation. Inspect it before handoff or migration."
        }
        Severity::Medium => {
            "A review candidate worth checking manually. It is not proof of a defect or malicious behavior."
        }
        Severity::Low => {
            "A structural clue that may matter in context, such as a hidden sheet or external reference."
        }
        Severity::Info => {
            "Context or coverage information. Informational findings are not risk claims."
        }
    }
}

pub fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Critical => 0,
        Severity::High => 1,
        Severity::Medium => 2,
        Severity::Low => 3,
        Severity::Info => 4,
    }
}

pub fn category_label(category: FindingCategory) -> &'static str {
    match category {
        FindingCategory::File => "File",
        FindingCategory::Sheet => "Sheet",
        FindingCategory::Formula => "Formula",
        FindingCategory::Link => "External link",
        FindingCategory::Vba => "VBA",
        FindingCategory::Analysis => "Analysis coverage",
    }
}

#[allow(dead_code)]
pub fn category_key(category: FindingCategory) -> &'static str {
    match category {
        FindingCategory::File => "file",
        FindingCategory::Sheet => "sheet",
        FindingCategory::Formula => "formula",
        FindingCategory::Link => "link",
        FindingCategory::Vba => "vba",
        FindingCategory::Analysis => "analysis",
    }
}

pub fn confidence_label(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::Confirmed => "Confirmed",
        Confidence::High => "High confidence",
        Confidence::Medium => "Medium confidence",
        Confidence::Low => "Low confidence",
    }
}

#[allow(dead_code)]
pub fn confidence_key(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::Confirmed => "confirmed",
        Confidence::High => "high",
        Confidence::Medium => "medium",
        Confidence::Low => "low",
    }
}

pub fn confidence_description(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::Confirmed => "Observed directly in the stored file structure or scan result.",
        Confidence::High => "Supported by direct evidence with limited interpretation.",
        Confidence::Medium => "Based on partial structural evidence or parser output.",
        Confidence::Low => "A heuristic hint that needs manual verification.",
    }
}

pub fn format_location(location: Option<&FindingLocation>) -> String {
    let Some(location) = location else {
        return "No specific location recorded".to_string();
    };
    let mut parts = Vec::new();
    if let Some(sheet) = &location.sheet {
        parts.push(format!("Sheet: {sheet}"));
    }
    if let Some(cell) = &location.cell {
        parts.push(format!("Cell: {cell}"));
    }
    if let Some(module) = &location.module {
        parts.push(format!("Module: {module}"));
    }
    if parts.is_empty() {
        "No specific location recorded".to_string()
    } else {
        parts.join(" · ")
    }
}

pub fn dependency_target_kind_label(kind: DependencyTargetKind) -> &'static str {
    match kind {
        DependencyTargetKind::Sheet => "Sheet",
        DependencyTargetKind::SheetRange => "3-D sheet range",
        DependencyTargetKind::DefinedName => "Defined name",
        DependencyTargetKind::ExternalWorkbook => "External workbook",
        DependencyTargetKind::Table => "Table",
        DependencyTargetKind::Unresolved => "Unresolved",
    }
}

#[allow(dead_code)]
pub fn dependency_target_kind_key(kind: DependencyTargetKind) -> &'static str {
    match kind {
        DependencyTargetKind::Sheet => "sheet",
        DependencyTargetKind::SheetRange => "sheet_range",
        DependencyTargetKind::DefinedName => "defined_name",
        DependencyTargetKind::ExternalWorkbook => "external_workbook",
        DependencyTargetKind::Table => "table",
        DependencyTargetKind::Unresolved => "unresolved",
    }
}

pub fn resolution_label(resolution: Resolution) -> &'static str {
    match resolution {
        Resolution::Resolved => "Resolved",
        Resolution::Ambiguous => "Ambiguous",
        Resolution::Unresolved => "Unresolved",
    }
}

pub fn resolution_key(resolution: Resolution) -> &'static str {
    match resolution {
        Resolution::Resolved => "resolved",
        Resolution::Ambiguous => "ambiguous",
        Resolution::Unresolved => "unresolved",
    }
}

#[allow(dead_code)]
pub fn resolution_rank(resolution: Resolution) -> u8 {
    match resolution {
        Resolution::Resolved => 0,
        Resolution::Ambiguous => 1,
        Resolution::Unresolved => 2,
    }
}

pub fn resolution_description(resolution: Resolution) -> &'static str {
    match resolution {
        Resolution::Resolved => {
            "The parser mapped this reference to a known target in the stored graph."
        }
        Resolution::Ambiguous => {
            "The target is only partly known (for example a defined name, table, or numbered external link token). Treat the link as uncertain."
        }
        Resolution::Unresolved => {
            "The parser could not map this reference to a target. The formula may depend on something this scan cannot see."
        }
    }
}

pub fn format_limit_hit(hit: &DiscoveryLimit) -> String {
    match hit {
        DiscoveryLimit::MaxEntries { limit } => {
            format!(
                "Directory entry limit reached ({}).",
                format_count_usize(*limit)
            )
        }
        DiscoveryLimit::MaxFiles { limit } => {
            format!(
                "Workbook file limit reached ({}).",
                format_count_usize(*limit)
            )
        }
        DiscoveryLimit::MaxDepth { limit } => {
            format!(
                "Folder depth limit reached ({}).",
                format_count_usize(*limit)
            )
        }
        DiscoveryLimit::SkipRecordsTruncated { limit } => {
            format!(
                "Skipped-file record limit reached ({}).",
                format_count_usize(*limit)
            )
        }
    }
}

pub fn finding_searchable_text(finding: &Finding) -> String {
    let mut parts: Vec<String> = vec![
        finding.rule_id.clone(),
        finding.rule_version.to_string(),
        category_label(finding.category).to_string(),
        confidence_label(finding.confidence).to_string(),
        finding.relative_path.clone().unwrap_or_default(),
        finding
            .location
            .as_ref()
            .and_then(|location| location.sheet.clone())
            .unwrap_or_default(),
        finding
            .location
            .as_ref()
            .and_then(|location| location.cell.clone())
            .unwrap_or_default(),
        finding
            .location
            .as_ref()
            .and_then(|location| location.module.clone())
            .unwrap_or_default(),
        finding.explanation.clone(),
        finding.evidence.clone(),
        finding.why_it_matters.clone(),
        finding.recommendation.clone(),
    ];
    parts.extend(finding.limitations.iter().cloned());
    parts.join(" ").to_lowercase()
}

/// Convert a signed Unix timestamp into an optional display timestamp.
#[allow(dead_code)]
pub fn optional_timestamp(value: Option<i64>) -> Option<i64> {
    value
}
