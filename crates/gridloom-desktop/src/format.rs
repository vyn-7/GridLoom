//! Display formatting and plain-language labels for GridLoom's native UI.
//! These helpers only transform values for presentation; they never interpret
//! workbook content. Untrusted workbook strings are always rendered as literal
//! text by the egui UI.
use chrono::{Local, TimeZone};
use gridloom_core::dependencies::DependencyTargetKind;
use gridloom_core::domain::{FileStatus, FindingCategory, FindingLocation, Severity};
use gridloom_core::persistence::RunStatus;
use gridloom_core::workbook::SourceFormat;

pub const SEVERITIES: [Severity; 5] = [
    Severity::Critical,
    Severity::High,
    Severity::Medium,
    Severity::Low,
    Severity::Info,
];

pub struct StageInfo {
    pub key: &'static str,
    pub label: &'static str,
}

pub const SCAN_STAGES: [StageInfo; 4] = [
    StageInfo {
        key: "discovering_files",
        label: "Discovering files",
    },
    StageInfo {
        key: "inspecting_workbooks",
        label: "Inspecting workbooks",
    },
    StageInfo {
        key: "finalizing_report",
        label: "Finalizing report",
    },
    StageInfo {
        key: "saving_results",
        label: "Saving results",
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

pub fn scan_status_label(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Running => "Scanning",
        RunStatus::Completed => "Completed",
        RunStatus::Partial => "Partial scan",
        RunStatus::Cancelled => "Cancelled",
        RunStatus::Failed => "Failed",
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

pub fn source_format_label(format: SourceFormat) -> &'static str {
    match format {
        SourceFormat::Xlsx => "XLSX",
        SourceFormat::Xlsm => "XLSM",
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

pub fn confidence_label(confidence: gridloom_core::domain::Confidence) -> &'static str {
    match confidence {
        gridloom_core::domain::Confidence::Confirmed => "Confirmed",
        gridloom_core::domain::Confidence::High => "High confidence",
        gridloom_core::domain::Confidence::Medium => "Medium confidence",
        gridloom_core::domain::Confidence::Low => "Low confidence",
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

pub fn resolution_label(resolution: gridloom_core::domain::Resolution) -> &'static str {
    match resolution {
        gridloom_core::domain::Resolution::Resolved => "Resolved",
        gridloom_core::domain::Resolution::Ambiguous => "Ambiguous",
        gridloom_core::domain::Resolution::Unresolved => "Unresolved",
    }
}
