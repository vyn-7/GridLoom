//! CSV export of a stored scan report's findings.
//!
//! Security contract (`docs/04_SECURITY_AND_PRIVACY.md` section 9):
//! - Every workbook-controlled string is CSV-quoted (RFC 4180).
//! - Fields are defused against spreadsheet formula injection: a value
//!   beginning with `=`, `+`, `-`, or `@` (after leading whitespace) is
//!   prefixed with a single quote so spreadsheet applications treat it as
//!   text. The defense is documented here and in the export itself.
//! - The export embeds a manifest (project label, versions, status, scope,
//!   counts, limitations) and the honest disclaimer that missing findings are
//!   not proof of safety.
//! - Exports never contain raw formula text, VBA source, cell values, or
//!   absolute paths; the report DTO already excludes them.
//! - The product exports CSV only: HTML output was removed on 2026-12-20 per
//!   the no-HTML-artifacts direction for the native desktop + mobile product
//!   (see D-008 in `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`). If HTML output
//!   is ever reintroduced it requires escaping plus a security review.
//!
//! These functions return strings. Writing files is the caller's job: the UI
//! must use a user-selected destination and an explicit overwrite
//! confirmation (product invariant 7).

use std::fmt::Write as _;

use crate::domain::{
    Confidence, Finding, FindingCategory, Resolution, ScanReport, ScanStatus, Severity,
    SeverityCounts,
};

/// Escape a value for safe inclusion in a CSV cell and defuse spreadsheet
/// formula injection.
///
/// 1. Trim nothing; detect the first non-whitespace character.
/// 2. If it is `=`, `+`, `-`, or `@`, prefix the value with `'` so Excel,
///    LibreOffice, and Google Sheets treat the cell as text (OWASP CSV
///    injection defense). The prefix is a documented, reversible escape.
/// 3. If the value contains a comma, quote, newline, or carriage return,
///    wrap it in double quotes and double any embedded quotes (RFC 4180).
pub fn csv_cell(value: &str) -> String {
    let defused = if matches!(
        value.trim_start().chars().next(),
        Some('=') | Some('+') | Some('-') | Some('@')
    ) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    if defused.contains(',')
        || defused.contains('"')
        || defused.contains('\n')
        || defused.contains('\r')
    {
        format!("\"{}\"", defused.replace('"', "\"\""))
    } else {
        defused
    }
}

/// Build a standalone CSV findings export for the stored report.
///
/// Row order: two manifest rows, then one row per finding in stored order.
pub fn csv_findings_export(report: &ScanReport, project_label: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "gridloom_export,findings");
    let _ = writeln!(
        out,
        "project,{project_label}",
        project_label = csv_cell(project_label)
    );
    let _ = writeln!(out, "schema_version,{}", report.schema_version);
    let _ = writeln!(
        out,
        "analyzer_version,{}",
        csv_cell(&report.analyzer_version)
    );
    let _ = writeln!(
        out,
        "rule_catalog_version,{}",
        csv_cell(&report.rule_catalog_version)
    );
    let _ = writeln!(
        out,
        "scan_status,{}",
        csv_cell(report_status_label(report.status))
    );
    let _ = writeln!(
        out,
        "raw formula text,{}",
        if report.scope.raw_formula_text_included {
            "included"
        } else {
            "not included"
        }
    );
    let _ = writeln!(
        out,
        "vba source,{}",
        if report.scope.vba_source_included {
            "included"
        } else {
            "not included"
        }
    );
    let _ = writeln!(
        out,
        "absolute paths,{}",
        if report.scope.absolute_paths_included {
            "included"
        } else {
            "not included"
        }
    );
    let _ = writeln!(out, "findings_total,{}", report.totals.findings_total);
    let _ = writeln!(
        out,
        "findings_by_severity,critical:{},high:{},medium:{},low:{},info:{}",
        report.totals.findings_by_severity.critical,
        report.totals.findings_by_severity.high,
        report.totals.findings_by_severity.medium,
        report.totals.findings_by_severity.low,
        report.totals.findings_by_severity.info,
    );
    for note in &report.coverage {
        let _ = writeln!(
            out,
            "limitation,{}",
            csv_cell(&format!("{}: {}", note.code, note.message))
        );
    }
    let _ = writeln!(out, "disclaimer,{}", csv_cell(DISCLAIMER));

    // Header row, then findings.
    let _ = writeln!(
        out,
        "severity,rule_id,rule_version,category,confidence,workbook,location,evidence,explanation,why_it_matters,limitations,recommendation"
    );
    for finding in &report.findings {
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{}",
            csv_cell(severity_label(finding.severity)),
            csv_cell(&finding.rule_id),
            finding.rule_version,
            csv_cell(category_label(finding.category)),
            csv_cell(confidence_label(finding.confidence)),
            csv_cell(finding.relative_path.as_deref().unwrap_or("(scan level)")),
            csv_cell(&location_text(finding)),
            csv_cell(&finding.evidence),
            csv_cell(&finding.explanation),
            csv_cell(&finding.why_it_matters),
            csv_cell(&finding.limitations.join("; ")),
            csv_cell(&finding.recommendation),
        );
    }
    out
}

const DISCLAIMER: &str = "A missing finding is not proof that a workbook is safe or correct. Static analysis has \
     blind spots; review the coverage notes and limitations before relying on these results.";

fn location_text(finding: &Finding) -> String {
    let Some(location) = &finding.location else {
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

fn report_status_label(status: ScanStatus) -> &'static str {
    match status {
        ScanStatus::Completed => "Completed",
        ScanStatus::Partial => "Partial scan",
        ScanStatus::Cancelled => "Cancelled",
        ScanStatus::Failed => "Failed",
    }
}

fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical => "Critical",
        Severity::High => "High",
        Severity::Medium => "Medium",
        Severity::Low => "Low",
        Severity::Info => "Info",
    }
}

fn category_label(category: FindingCategory) -> &'static str {
    match category {
        FindingCategory::File => "File",
        FindingCategory::Sheet => "Sheet",
        FindingCategory::Formula => "Formula",
        FindingCategory::Link => "External link",
        FindingCategory::Vba => "VBA",
        FindingCategory::Analysis => "Analysis coverage",
    }
}

fn confidence_label(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::Confirmed => "Confirmed",
        Confidence::High => "High confidence",
        Confidence::Medium => "Medium confidence",
        Confidence::Low => "Low confidence",
    }
}

#[allow(unused)]
fn _resolution(resolution: Resolution, counts: &SeverityCounts) -> (Resolution, usize) {
    (resolution, counts.critical)
}
