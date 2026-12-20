//! Standalone HTML and CSV exports of a stored scan report.
//!
//! Security contract (`docs/04_SECURITY_AND_PRIVACY.md` section 9):
//! - Every workbook-controlled string is HTML-escaped or CSV-quoted.
//! - CSV fields are defused against spreadsheet formula injection: a value
//!   beginning with `=`, `+`, `-`, or `@` (after leading whitespace) is
//!   prefixed with a single quote so spreadsheet applications treat it as
//!   text. The defense is documented here and in the export itself.
//! - Both exports embed a manifest (project label, versions, status, scope,
//!   counts, limitations) and the honest disclaimer that missing findings are
//!   not proof of safety.
//! - Exports never contain raw formula text, VBA source, cell values, or
//!   absolute paths; the report DTO already excludes them.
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

/// Escape text for safe inclusion in HTML text content and attribute values.
pub fn html_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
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

/// Build a standalone, offline HTML export of the stored report.
///
/// The document has no scripts, no external resources, and no inline event
/// handlers; every workbook-derived string passes through `html_escape`.
pub fn html_report_export(report: &ScanReport, project_label: &str) -> String {
    let mut out = String::with_capacity(16 * 1024);
    let _ = writeln!(out, "<!DOCTYPE html>");
    let _ = writeln!(out, "<html lang=\"en\">");
    let _ = writeln!(out, "<head>");
    let _ = writeln!(out, "<meta charset=\"utf-8\">");
    let _ = writeln!(
        out,
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
    );
    let _ = writeln!(
        out,
        "<title>GridLoom report: {}</title>",
        html_escape(project_label)
    );
    let _ = writeln!(out, "<style>");
    let _ = writeln!(
        out,
        "body{{font-family:system-ui,sans-serif;margin:2rem;color:#1a1a1a;}}"
    );
    let _ = writeln!(
        out,
        "h1{{font-size:1.4rem;}} h2{{font-size:1.1rem;margin-top:2rem;}}"
    );
    let _ = writeln!(
        out,
        "table{{border-collapse:collapse;width:100%;font-size:0.85rem;}}"
    );
    let _ = writeln!(
        out,
        "th,td{{border:1px solid #ccc;padding:4px 8px;text-align:left;vertical-align:top;}}"
    );
    let _ = writeln!(
        out,
        "code{{font-family:monospace;background:#f2f2f2;padding:1px 4px;}}"
    );
    let _ = writeln!(
        out,
        ".callout{{background:#fdf6df;border:1px solid #d9c374;padding:10px 12px;margin:1rem 0;}}"
    );
    let _ = writeln!(out, "</style>");
    let _ = writeln!(out, "</head>");
    let _ = writeln!(out, "<body>");
    let _ = writeln!(out, "<h1>GridLoom rescue report</h1>");
    let _ = writeln!(
        out,
        "<p><strong>Project:</strong> {}</p>",
        html_escape(project_label)
    );

    // Manifest ------------------------------------------------------------
    let _ = writeln!(out, "<h2>Manifest</h2>");
    let _ = writeln!(out, "<table>");
    manifest_row(
        &mut out,
        "Schema version",
        &report.schema_version.to_string(),
    );
    manifest_row(&mut out, "Analyzer version", &report.analyzer_version);
    manifest_row(
        &mut out,
        "Rule catalog version",
        &report.rule_catalog_version,
    );
    manifest_row(&mut out, "Scan status", report_status_label(report.status));
    manifest_row(
        &mut out,
        "Raw formula text",
        if report.scope.raw_formula_text_included {
            "included"
        } else {
            "not included"
        },
    );
    manifest_row(
        &mut out,
        "VBA source",
        if report.scope.vba_source_included {
            "included"
        } else {
            "not included"
        },
    );
    manifest_row(
        &mut out,
        "Absolute paths",
        if report.scope.absolute_paths_included {
            "included"
        } else {
            "not included"
        },
    );
    let totals = &report.totals;
    manifest_row(
        &mut out,
        "Candidate files",
        &totals.candidate_files.to_string(),
    );
    manifest_row(
        &mut out,
        "Findings total",
        &totals.findings_total.to_string(),
    );
    manifest_row(
        &mut out,
        "Findings by severity",
        &format!(
            "critical {}, high {}, medium {}, low {}, info {}",
            totals.findings_by_severity.critical,
            totals.findings_by_severity.high,
            totals.findings_by_severity.medium,
            totals.findings_by_severity.low,
            totals.findings_by_severity.info,
        ),
    );
    manifest_row(
        &mut out,
        "Supported formats",
        &report.scope.supported_formats.join(", "),
    );
    let _ = writeln!(out, "</table>");

    // Limitations ----------------------------------------------------------
    if !report.coverage.is_empty() {
        let _ = writeln!(out, "<h2>Limitations and coverage</h2>");
        let _ = writeln!(out, "<ul>");
        for note in &report.coverage {
            let _ = writeln!(
                out,
                "<li><code>{}</code> {}</li>",
                html_escape(&note.code),
                html_escape(&note.message)
            );
        }
        let _ = writeln!(out, "</ul>");
    }

    // Findings -------------------------------------------------------------
    let _ = writeln!(out, "<h2>Findings ({})</h2>", report.findings.len());
    if report.findings.is_empty() {
        let _ = writeln!(out, "<p>No findings were recorded.</p>");
    } else {
        let _ = writeln!(out, "<table>");
        let _ = writeln!(
            out,
            "<tr><th>Severity</th><th>Rule</th><th>Workbook</th><th>Location</th><th>Evidence</th><th>Explanation</th><th>Why it matters</th><th>Limitations</th><th>Recommendation</th></tr>"
        );
        for finding in &report.findings {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(severity_label(finding.severity)),
                html_escape(&finding.rule_id),
                html_escape(finding.relative_path.as_deref().unwrap_or("(scan level)")),
                html_escape(&location_text(finding)),
                html_escape(&finding.evidence),
                html_escape(&finding.explanation),
                html_escape(&finding.why_it_matters),
                html_escape(&finding.limitations.join("; ")),
                html_escape(&finding.recommendation),
            );
        }
        let _ = writeln!(out, "</table>");
    }

    // Workbook inventory ----------------------------------------------------
    let _ = writeln!(out, "<h2>Workbook inventory ({})</h2>", report.files.len());
    if !report.files.is_empty() {
        let _ = writeln!(out, "<table>");
        let _ = writeln!(
            out,
            "<tr><th>Path</th><th>Format</th><th>Size (bytes)</th><th>Status</th></tr>"
        );
        for file in &report.files {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(&file.relative_path),
                html_escape(format_label(&file.format)),
                file.size_bytes,
                html_escape(file_status_label(file.status)),
            );
        }
        for unsupported in &report.unsupported_files {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>Unsupported format</td></tr>",
                html_escape(&unsupported.relative_path),
                html_escape(&unsupported.extension),
                unsupported
                    .size_bytes
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "-".to_string()),
            );
        }
        let _ = writeln!(out, "</table>");
    }

    // Honest disclaimer ------------------------------------------------------
    let _ = writeln!(out, "<div class=\"callout\">");
    let _ = writeln!(out, "<p>{}</p>", html_escape(DISCLAIMER));
    let _ = writeln!(
        out,
        "<p>Generated by GridLoom. This file is a static report: it contains no scripts and no external resources.</p>"
    );
    let _ = writeln!(out, "</div>");
    let _ = writeln!(out, "</body>");
    let _ = writeln!(out, "</html>");
    out
}

const DISCLAIMER: &str = "A missing finding is not proof that a workbook is safe or correct. Static analysis has \
     blind spots; review the coverage notes and limitations before relying on these results.";

fn manifest_row(out: &mut String, label: &str, value: &str) {
    let _ = writeln!(
        out,
        "<tr><th>{}</th><td>{}</td></tr>",
        html_escape(label),
        html_escape(value)
    );
}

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

fn file_status_label(status: crate::domain::FileStatus) -> &'static str {
    use crate::domain::FileStatus;
    match status {
        FileStatus::Parsed => "Parsed",
        FileStatus::Partial => "Partial",
        FileStatus::Unsupported => "Unsupported format",
        FileStatus::Failed => "Failed",
        FileStatus::Skipped => "Skipped",
    }
}

fn format_label(format: &crate::workbook::SourceFormat) -> &'static str {
    match format {
        crate::workbook::SourceFormat::Xlsx => "XLSX",
        crate::workbook::SourceFormat::Xlsm => "XLSM",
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
