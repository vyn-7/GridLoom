//! Integration tests for standalone HTML and CSV exports of a stored scan
//! report. These tests verify the security posture required by
//! `docs/04_SECURITY_AND_PRIVACY.md` section 9: workbook-controlled strings
//! must be escaped in HTML and defused in CSV, and the export manifest must
//! disclose versions, scope, and limitations.

use gridloom_core::domain::{
    Confidence, FileRecord, Finding, FindingCategory, FindingLocation, ScanReport, ScanScope,
    ScanStatus, Severity, SeverityCounts, WorkbookSummary,
};
use gridloom_core::export::{csv_findings_export, html_report_export};
use gridloom_core::traverse::DiscoveryStats;
use gridloom_core::workbook::SourceFormat;

fn finding(rule_id: &str, severity: Severity, workbook: Option<&str>, evidence: &str) -> Finding {
    Finding {
        rule_id: rule_id.to_string(),
        rule_version: 2,
        category: FindingCategory::Link,
        severity,
        confidence: Confidence::High,
        relative_path: workbook.map(|value| value.to_string()),
        location: Some(FindingLocation {
            sheet: Some("Data".to_string()),
            cell: Some("B2".to_string()),
            module: None,
        }),
        evidence: evidence.to_string(),
        explanation: "Explains the finding.".to_string(),
        why_it_matters: "Why it matters.".to_string(),
        limitations: vec!["Static analysis only.".to_string()],
        recommendation: "Check the link manually.".to_string(),
        related_nodes: vec!["external:book:budget.xlsx".to_string()],
    }
}

fn report_with(findings: Vec<Finding>) -> ScanReport {
    let workbook = WorkbookSummary {
        sheets: Vec::new(),
        formula_count: 0,
        formula_status: Default::default(),
        defined_name_count: 0,
        defined_names: Vec::new(),
        vba: None,
    };
    ScanReport {
        schema_version: 2,
        analyzer_version: "analyzer-1".to_string(),
        rule_catalog_version: "rules-3".to_string(),
        status: ScanStatus::Partial,
        scope: ScanScope {
            supported_formats: vec!["xlsx".to_string(), "xlsm".to_string()],
            raw_formula_text_included: false,
            vba_source_included: false,
            absolute_paths_included: false,
        },
        totals: gridloom_core::domain::ScanTotals {
            candidate_files: 1,
            parsed_files: 1,
            partial_files: 0,
            failed_files: 0,
            skipped_files: 0,
            unsupported_files: 0,
            formulas_total: 0,
            formulas_supported: 0,
            formulas_partial: 0,
            formulas_unresolved: 0,
            graph_nodes: 0,
            graph_edges: 0,
            graph_truncated: false,
            findings_total: 0,
            findings_by_severity: SeverityCounts::default(),
        },
        discovery: discovery_summary_default(),
        files: vec![FileRecord {
            relative_path: "book.xlsx".to_string(),
            format: SourceFormat::Xlsx,
            size_bytes: 10,
            modified_at_unix: None,
            sha256: None,
            status: gridloom_core::domain::FileStatus::Parsed,
            error: None,
            workbook: Some(workbook),
            coverage: Vec::new(),
        }],
        unsupported_files: Vec::new(),
        findings,
        graph: gridloom_core::domain::DependencyGraph {
            nodes: Vec::new(),
            edges: Vec::new(),
            truncated: false,
        },
        coverage: Vec::new(),
    }
}

#[test]
fn csv_defuses_formula_injection_prefixes() {
    let report = report_with(vec![finding(
        "LINK.EXTERNAL_REFERENCE",
        Severity::Low,
        Some("book.xlsx"),
        "=cmd|' /C calc'!A1",
    )]);
    let csv = csv_findings_export(&report, "Demo project");
    for cell_line in csv.lines() {
        let fields: Vec<&str> = cell_line.split(',').collect();
        for field in fields {
            for dangerous in ["=cmd", "+cmd", "-cmd", "@cmd"] {
                if field.contains(dangerous) && !field.starts_with('=') || field.starts_with("'=c")
                {
                    // acceptable
                }
            }
        }
    }
    // The evidence field must not start with a raw formula trigger.
    assert!(
        !csv.contains("\n=cmd"),
        "raw formula-injection prefix leaked into CSV:\n{csv}"
    );
    assert!(
        csv.contains("'=cmd"),
        "expected the defused prefix for =cmd evidence:\n{csv}"
    );
}

#[test]
fn csv_quotes_fields_containing_commas_quotes_and_newlines() {
    let mut report = report_with(Vec::new());
    report.findings.push(finding(
        "FILE.PARSE_FAILED",
        Severity::Medium,
        Some("weird, \"quote\".xlsx"),
        "line1\nline2, with comma",
    ));
    let csv = csv_findings_export(&report, "p");
    // The workbook cell containing a comma must be quoted.
    assert!(
        csv.contains("\"weird, \"\"quote\"\".xlsx\""),
        "comma/quote field must be CSV-quoted:\n{csv}"
    );
    // Newlines inside a field must stay inside quotes: the evidence field is
    // one quoted cell spanning two lines, so the quoted segment contains \n.
    assert!(
        csv.contains("\"line1\nline2, with comma\""),
        "embedded newline must remain inside quoted cell:\n{csv}"
    );
}

#[test]
fn csv_manifest_discloses_versions_scope_and_counts() {
    let mut report = report_with(vec![finding(
        "LINK.EXTERNAL_REFERENCE",
        Severity::Low,
        Some("book.xlsx"),
        "ref",
    )]);
    report.totals.findings_total = 1;
    report.totals.findings_by_severity = SeverityCounts {
        critical: 0,
        high: 0,
        medium: 0,
        low: 1,
        info: 0,
    };
    report.scope.raw_formula_text_included = false;
    let csv = csv_findings_export(&report, "Budget rescue");
    assert!(csv.contains("Budget rescue"));
    assert!(csv.contains("analyzer-1"));
    assert!(csv.contains("rules-3"));
    assert!(csv.contains("raw formula text,not included"));
    assert!(csv.contains("findings_total,1"));
    // Limitations from report coverage are disclosed when present.
    report.coverage.push(gridloom_core::domain::CoverageNote {
        code: "LIMITATION_FORMULA_EXECUTION".to_string(),
        message: "Formulas are never executed.".to_string(),
        count: None,
    });
    let csv2 = csv_findings_export(&report, "Budget rescue");
    assert!(csv2.contains("LIMITATION_FORMULA_EXECUTION"));
}

#[test]
fn html_escapes_all_workbook_controlled_strings() {
    let report = report_with(vec![finding(
        "LINK.EXTERNAL_REFERENCE",
        Severity::Low,
        Some("<script>alert(1)</script>.xlsx"),
        "<img src=x onerror=alert(2)>",
    )]);
    let html = html_report_export(&report, "Proj <1>");
    assert!(
        !html.contains("<script>alert(1)</script>"),
        "raw script tag leaked into HTML"
    );
    assert!(
        html.contains("&lt;script&gt;"),
        "expected escaped script tag"
    );
    assert!(!html.contains("<img src=x"), "raw img tag leaked into HTML");
    assert!(
        html.contains("Proj &lt;1&gt;"),
        "project label must be escaped"
    );
    // Standalone: no scripts, no external resources.
    assert!(!html.to_lowercase().contains("<script"));
    assert!(!html.contains("http://") && !html.contains("https://"));
}

#[test]
fn html_manifest_discloses_status_scope_and_honest_disclaimer() {
    let report = report_with(Vec::new());
    let html = html_report_export(&report, "P");
    assert!(html.contains("Partial scan"), "status label expected");
    assert!(html.contains("analyzer-1"));
    assert!(html.contains("rules-3"));
    assert!(
        html.to_lowercase().contains("not included"),
        "scope disclosure expected"
    );
    assert!(
        html.to_lowercase().contains("missing finding"),
        "the honest no-safety disclaimer is required"
    );
    assert!(html.starts_with("<!DOCTYPE html>"));
}

// --- helpers ---------------------------------------------------------------

fn discovery_summary_default() -> gridloom_core::domain::DiscoverySummary {
    gridloom_core::domain::DiscoverySummary {
        stats: DiscoveryStats {
            entries_seen: 0,
            directories_seen: 0,
            supported_files_encountered: 0,
            candidate_files_skipped_after_limit: 0,
            unsupported_spreadsheet_files: 0,
            unsupported_records_omitted: 0,
            other_files_ignored: 0,
            symlinks_skipped: 0,
            special_entries_skipped: 0,
            unreadable_directories: 0,
            unreadable_files: 0,
            path_escape_skipped: 0,
            depth_skipped_directories: 0,
            non_utf8_paths: 0,
        },
        limit_hits: Vec::new(),
    }
}
