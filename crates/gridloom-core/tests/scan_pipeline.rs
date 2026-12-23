//! End-to-end tests for the bounded, deterministic Phase 2 scan pipeline.
//!
//! Tests use the committed synthetic fixtures plus temporary directories and
//! crafted ZIP containers built in-memory with the `zip` writer. All scans are
//! read-only; several tests verify source bytes are unchanged.

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use gridloom_core::archive::{ArchiveError, VbaPreflight, preflight_archive};
use gridloom_core::domain::{
    ANALYZER_VERSION, Confidence, FileStatus, Finding, GraphEdgeKind, GraphNodeKind,
    REPORT_SCHEMA_VERSION, RULE_CATALOG_VERSION, Resolution, ScanReport, ScanStatus, Severity,
};
use gridloom_core::findings::IMPLEMENTED_RULES;
use gridloom_core::fingerprint::fingerprint_file;
use gridloom_core::limits::{AnalysisLimits, ScanLimits};
use gridloom_core::scan::{ScanError, scan_directory};
use gridloom_core::traverse::{DiscoveryError, DiscoveryLimit};
use gridloom_core::workbook::{ExtractionWarning, WorkbookError, inspect_workbook};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "gridloom-scan-{tag}-{}-{id}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(name: &str) -> PathBuf {
    fixture_root().join(name)
}

fn copy_fixture(name: &str, destination: &Path) {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).expect("create destination parent");
    }
    fs::copy(fixture(name), destination)
        .unwrap_or_else(|err| panic!("copy fixture {name} to {}: {err}", destination.display()));
}

fn snapshot_files(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("read snapshot dir") {
            let entry = entry.expect("snapshot entry");
            let file_type = entry.file_type().expect("snapshot file type");
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                let relative = entry
                    .path()
                    .strip_prefix(root)
                    .expect("relative path")
                    .to_string_lossy()
                    .replace('\\', "/");
                files.push((relative, fs::read(entry.path()).expect("snapshot bytes")));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

fn details_with_rule<'a>(report: &'a ScanReport, rule_id: &str) -> Vec<&'a Finding> {
    report
        .findings
        .iter()
        .filter(|finding| finding.rule_id == rule_id)
        .collect()
}

fn file_record<'a>(
    report: &'a ScanReport,
    relative_path: &str,
) -> &'a gridloom_core::domain::FileRecord {
    report
        .files
        .iter()
        .find(|file| file.relative_path == relative_path)
        .unwrap_or_else(|| panic!("missing file record for {relative_path}"))
}

fn coverage_codes(report: &ScanReport) -> Vec<&str> {
    report
        .coverage
        .iter()
        .map(|note| note.code.as_str())
        .collect()
}

fn write_zip(path: &Path, entries: &[(&str, &[u8], CompressionMethod)]) {
    let file = fs::File::create(path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    for (name, bytes, method) in entries {
        let options = SimpleFileOptions::default().compression_method(*method);
        writer.start_file(*name, options).expect("start zip entry");
        writer.write_all(bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip");
}

/// Rebuild `vba.xlsm` with a replaced `xl/vbaProject.bin` entry so preflight
/// can be tested against a structurally valid workbook.
fn write_vba_workbook(destination: &Path, replacement_vba: &[u8]) {
    let source = fs::File::open(fixture("vba.xlsm")).expect("open vba fixture");
    let mut archive = ZipArchive::new(source).expect("read vba fixture zip");
    let output = fs::File::create(destination).expect("create vba test workbook");
    let mut writer = ZipWriter::new(output);
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("fixture entry");
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().expect("fixture entry name").to_string();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("read fixture entry");
        if name == "xl/vbaProject.bin" {
            bytes.clear();
            bytes.extend_from_slice(replacement_vba);
        }
        writer
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .expect("start rebuilt entry");
        writer.write_all(&bytes).expect("write rebuilt entry");
    }
    writer.finish().expect("finish rebuilt workbook");
}

#[test]
fn external_link_targets_absent_from_the_folder_are_flagged() {
    let report = scan_directory(&fixture_root(), &ScanLimits::default()).expect("fixture scan");
    // external_refs.xlsx references Budget2024.xlsx, which is not among the
    // scanned files; opaque numeric tokens ([1], [2]) are skipped.
    let missing: Vec<&gridloom_core::domain::Finding> = report
        .findings
        .iter()
        .filter(|finding| finding.rule_id == "LINK.TARGET_MISSING")
        .collect();
    assert_eq!(missing.len(), 1, "exactly one missing-target finding");
    assert_eq!(
        missing[0].relative_path.as_deref(),
        Some("external_refs.xlsx")
    );
    assert!(missing[0].evidence.contains("Budget2024.xlsx"));
    assert_eq!(missing[0].severity, Severity::Medium);
    assert_eq!(missing[0].confidence, Confidence::Confirmed);
}

#[test]
fn external_link_targets_present_in_the_folder_are_not_flagged() {
    let dir = TempDir::new("link-target-present");
    let source = fixture_root().join("external_refs.xlsx");
    std::fs::copy(&source, dir.path().join("external_refs.xlsx")).expect("copy workbook");
    std::fs::copy(
        fixture_root().join("simple.xlsx"),
        dir.path().join("Budget2024.xlsx"),
    )
    .expect("provide the linked target");
    let report = scan_directory(dir.path(), &ScanLimits::default()).expect("scan");
    assert!(
        !report
            .findings
            .iter()
            .any(|finding| finding.rule_id == "LINK.TARGET_MISSING"),
        "a target present in the folder must not be flagged missing"
    );
}

#[test]
fn incomplete_discovery_does_not_confirm_missing_links() {
    let temp = TempDir::new("link-target-skipped");
    copy_fixture("external_refs.xlsx", &temp.path().join("A.xlsx"));
    copy_fixture("simple.xlsx", &temp.path().join("Budget2024.xlsx"));
    let limits = ScanLimits {
        max_files: 1,
        ..ScanLimits::default()
    };
    let report = scan_directory(temp.path(), &limits).expect("limited scan");
    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.totals.skipped_files, 1);
    assert_eq!(
        details_with_rule(&report, "LINK.EXTERNAL_REFERENCE").len(),
        3
    );
    assert!(details_with_rule(&report, "LINK.TARGET_MISSING").is_empty());
    assert!(coverage_codes(&report).contains(&"LINK_TARGET_CHECK_INCOMPLETE"));
}

#[test]
fn fixture_scan_reports_inventory_findings_and_coverage() {
    let report = scan_directory(&fixture_root(), &ScanLimits::default()).expect("fixture scan");

    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.schema_version, REPORT_SCHEMA_VERSION);
    assert_eq!(report.analyzer_version, ANALYZER_VERSION);
    assert_eq!(report.rule_catalog_version, RULE_CATALOG_VERSION);

    // defined_names.xlsx is fully parsed since defined names resolve through
    // their definitions; the two unreadable files carry High-severity
    // FILE.PARSE_FAILED findings.
    assert_eq!(report.totals.candidate_files, 13);
    assert_eq!(report.totals.parsed_files, 9);
    assert_eq!(report.totals.partial_files, 2);
    assert_eq!(report.totals.failed_files, 2);
    assert_eq!(report.totals.skipped_files, 0);
    assert_eq!(report.totals.unsupported_files, 1);
    assert_eq!(report.totals.formulas_total, 26);
    assert_eq!(report.totals.formulas_supported, 20);
    assert_eq!(report.totals.formulas_partial, 4);
    assert_eq!(report.totals.formulas_unresolved, 2);
    assert!(!report.totals.graph_truncated);
    assert_eq!(report.totals.graph_nodes, report.graph.nodes.len());
    assert_eq!(report.totals.graph_edges, report.graph.edges.len());
    assert_eq!(report.totals.findings_total, report.findings.len());
    // The extra Medium is LINK.TARGET_MISSING for external_refs.xlsx's
    // Budget2024.xlsx, absent from the fixture folder.
    assert_eq!(report.totals.findings_by_severity.critical, 0);
    assert_eq!(report.totals.findings_by_severity.high, 2);
    assert_eq!(report.totals.findings_by_severity.medium, 5);
    assert_eq!(report.totals.findings_by_severity.low, 7);
    assert_eq!(report.totals.findings_by_severity.info, 4);

    assert_eq!(report.files.len(), 13);
    assert_eq!(
        file_record(&report, "simple.xlsx").status,
        FileStatus::Parsed
    );
    assert_eq!(
        file_record(&report, "unresolved_formula.xlsx").status,
        FileStatus::Partial
    );
    assert_eq!(
        file_record(&report, "malformed.xlsx").status,
        FileStatus::Failed
    );
    assert_eq!(
        file_record(&report, "truncated.xlsx").status,
        FileStatus::Failed
    );
    assert_eq!(
        file_record(&report, "malformed.xlsx")
            .error
            .as_ref()
            .unwrap()
            .code,
        "parse_failed"
    );
    assert_eq!(report.unsupported_files.len(), 1);
    assert_eq!(report.unsupported_files[0].relative_path, "legacy.xls");
    assert_eq!(report.unsupported_files[0].extension, "xls");
    assert_eq!(report.unsupported_files[0].size_bytes, Some(77));

    assert_eq!(
        details_with_rule(&report, "LINK.EXTERNAL_REFERENCE").len(),
        3
    );
    assert_eq!(details_with_rule(&report, "SHEET.HIDDEN").len(), 2);
    assert_eq!(details_with_rule(&report, "VBA.PRESENT").len(), 1);
    assert_eq!(
        details_with_rule(&report, "FORMULA.PARSE_UNRESOLVED").len(),
        2
    );
    assert_eq!(details_with_rule(&report, "FILE.PARSE_FAILED").len(), 2);
    assert_eq!(
        details_with_rule(&report, "FILE.UNSUPPORTED_FORMAT").len(),
        1
    );
    // Static feature inventory counts table parts separately from formula
    // dependencies. Defined names resolve without an additional finding.
    let uninspected = details_with_rule(&report, "ANALYSIS.FEATURE_UNINSPECTED");
    assert_eq!(
        uninspected
            .iter()
            .map(|f| (f.relative_path.as_deref(), f.severity))
            .collect::<Vec<_>>(),
        vec![
            (Some("dynamic.xlsx"), Severity::Low),
            (Some("structured.xlsx"), Severity::Info),
        ]
    );
    assert_eq!(
        file_record(&report, "structured.xlsx")
            .coverage
            .iter()
            .find(|note| note.code == "TABLES_PRESENT")
            .and_then(|note| note.count),
        Some(1)
    );
    assert!(details_with_rule(&report, "FILE.RESOURCE_LIMIT").is_empty());

    let vba = file_record(&report, "vba.xlsm")
        .workbook
        .as_ref()
        .and_then(|workbook| workbook.vba.as_ref())
        .expect("vba summary");
    assert_eq!(vba.module_count, 5);
    assert!(vba.module_names.contains(&"testVBA".to_string()));

    let unresolved_file = file_record(&report, "unresolved_formula.xlsx");
    let unresolved_summary = unresolved_file.workbook.as_ref().expect("workbook summary");
    assert_eq!(unresolved_summary.formula_count, 3);
    assert_eq!(unresolved_summary.formula_status.unresolved, 2);
    assert_eq!(unresolved_summary.formula_status.supported, 1);
    assert_eq!(
        unresolved_file
            .coverage
            .iter()
            .map(|note| note.code.as_str())
            .collect::<Vec<_>>(),
        vec!["FORMULA_PARSE_UNRESOLVED"]
    );

    let hidden = details_with_rule(&report, "SHEET.HIDDEN");
    assert!(hidden.iter().any(|finding| {
        finding
            .location
            .as_ref()
            .and_then(|location| location.sheet.as_deref())
            == Some("Very Hidden")
            && finding.evidence.contains("very hidden")
    }));

    let unresolved = details_with_rule(&report, "FORMULA.PARSE_UNRESOLVED");
    assert!(unresolved.iter().all(|finding| {
        finding.severity == Severity::Medium
            && finding
                .location
                .as_ref()
                .and_then(|location| location.sheet.as_deref())
                == Some("Calc")
    }));
    let mut unresolved_cells: Vec<&str> = unresolved
        .iter()
        .map(|finding| {
            finding
                .location
                .as_ref()
                .and_then(|location| location.cell.as_deref())
                .expect("formula cell location")
        })
        .collect();
    unresolved_cells.sort_unstable();
    assert_eq!(unresolved_cells, vec!["A1", "A2"]);

    assert_eq!(
        coverage_codes(&report),
        vec![
            "SCOPE_SUPPORTED_FORMATS",
            "LIMITATION_FORMULA_EXECUTION",
            "LIMITATION_CELL_VALUES",
            "LIMITATION_EXTERNAL_LINK_METADATA",
            "LIMITATION_VBA_INSPECTION",
            "LIMITATION_DEFINED_NAME_SCOPE",
            "LIMITATION_STRUCTURED_TABLES",
            "LIMITATION_FEATURE_INVENTORY",
            "DISCOVERY_UNSUPPORTED_FILES",
        ]
    );
    assert_eq!(
        report
            .coverage
            .iter()
            .find(|note| note.code == "DISCOVERY_UNSUPPORTED_FILES")
            .and_then(|note| note.count),
        Some(1)
    );
}

#[test]
fn fixture_scan_is_deterministic_and_privacy_scoped() {
    let first = scan_directory(&fixture_root(), &ScanLimits::default()).expect("first scan");
    let second = scan_directory(&fixture_root(), &ScanLimits::default()).expect("second scan");
    assert_eq!(first, second);

    let json = first.to_json_pretty().expect("serialize first report");
    let json_again = second.to_json_pretty().expect("serialize second report");
    assert_eq!(json, json_again);

    assert_eq!(
        first.scope.supported_formats,
        vec!["xlsx".to_string(), "xlsm".to_string()]
    );
    assert!(!first.scope.raw_formula_text_included);
    assert!(!first.scope.vba_source_included);
    assert!(!first.scope.absolute_paths_included);

    let value: serde_json::Value = serde_json::from_str(&json).expect("valid json");
    let object = value.as_object().expect("top-level object");
    for key in [
        "schema_version",
        "analyzer_version",
        "rule_catalog_version",
        "status",
        "scope",
        "totals",
        "discovery",
        "files",
        "unsupported_files",
        "findings",
        "graph",
        "coverage",
    ] {
        assert!(object.contains_key(key), "missing report key {key}");
    }
    assert!(!object.contains_key("timestamp"));
    assert!(!object.contains_key("scanned_at"));

    // No absolute path from the selected root or source tree may leak.
    let root_text = fixture_root().to_string_lossy().into_owned();
    assert!(!json.contains(&root_text));
    assert!(!json.contains("/home/"));
    assert!(!json.contains("crates/gridloom-core"));

    // Raw formula text, defined-name definitions, and VBA source are excluded.
    for forbidden in [
        "A1+B1",
        "C1*2",
        "SUM(A1:B2)",
        "INDIRECT(",
        "OFFSET(A1",
        "CHOOSE(B1",
        "TaxRate*100",
        "SUM(SalesData)",
        "ConstantName+1",
        "'Sheet1'!$B$1",
        "'Sheet1'!$A$1:$A$5",
        "Attribute VB_Name",
        "VB_Name",
    ] {
        assert!(
            !json.contains(forbidden),
            "report leaked raw workbook content: {forbidden}"
        );
    }

    let node_ids: HashSet<&str> = first
        .graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    assert_eq!(
        node_ids.len(),
        first.graph.nodes.len(),
        "duplicate node ids"
    );
    assert!(first.graph.nodes.iter().all(|node| node.id.is_ascii()));
    assert!(first.graph.edges.iter().all(|edge| {
        node_ids.contains(edge.source.as_str()) && node_ids.contains(edge.target.as_str())
    }));

    let rule_ids: HashSet<&str> = IMPLEMENTED_RULES.iter().map(|rule| rule.id).collect();
    for finding in &first.findings {
        assert!(rule_ids.contains(finding.rule_id.as_str()));
        assert_eq!(finding.rule_version, 1);
        assert!(!finding.evidence.trim().is_empty());
        assert!(!finding.explanation.trim().is_empty());
        assert!(!finding.why_it_matters.trim().is_empty());
        assert!(!finding.recommendation.trim().is_empty());
        assert!(!finding.limitations.is_empty());
        assert!(
            finding
                .related_nodes
                .iter()
                .all(|id| { node_ids.contains(id.as_str()) })
        );
    }
}

#[test]
fn cli_emits_report_and_rejects_bad_arguments() {
    let binary = env!("CARGO_BIN_EXE_gridloom-scan");
    let expected = scan_directory(&fixture_root(), &ScanLimits::default()).expect("scan");
    let expected_value = serde_json::to_value(&expected).expect("serialize expected report");

    let first = Command::new(binary)
        .arg(fixture_root())
        .output()
        .expect("run cli");
    assert!(first.status.success(), "cli failed: {:?}", first.status);
    assert!(
        first.stderr.is_empty(),
        "unexpected stderr: {:?}",
        first.stderr
    );
    let first_value: serde_json::Value =
        serde_json::from_slice(&first.stdout).expect("valid cli json");
    assert_eq!(first_value, expected_value);

    let second = Command::new(binary)
        .arg(fixture_root())
        .output()
        .expect("run cli again");
    assert!(second.status.success());
    assert_eq!(first.stdout, second.stdout);

    let no_args = Command::new(binary).output().expect("run cli without args");
    assert_eq!(no_args.status.code(), Some(2));
    assert!(no_args.stdout.is_empty());
    assert!(String::from_utf8_lossy(&no_args.stderr).contains("usage:"));

    let extra_args = Command::new(binary)
        .args([fixture_root().as_os_str(), std::ffi::OsStr::new("extra")])
        .output()
        .expect("run cli with extra args");
    assert_eq!(extra_args.status.code(), Some(2));

    let help = Command::new(binary)
        .arg("--help")
        .output()
        .expect("run cli help");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("usage:"));

    let missing = fixture_root().join("definitely-missing-gridloom-root");
    let missing_result = Command::new(binary)
        .arg(&missing)
        .output()
        .expect("run cli on missing root");
    assert_eq!(missing_result.status.code(), Some(1));
    assert!(missing_result.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&missing_result.stderr).contains("selected root does not exist")
    );

    let file_root = Command::new(binary)
        .arg(fixture("simple.xlsx"))
        .output()
        .expect("run cli on file root");
    assert_eq!(file_root.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&file_root.stderr).contains("not a directory"));
}

#[test]
fn mixed_folder_isolates_failures_and_limits_without_aborting() {
    let temp = TempDir::new("mixed");
    copy_fixture("simple.xlsx", &temp.path().join("simple.xlsx"));
    copy_fixture("malformed.xlsx", &temp.path().join("malformed.xlsx"));
    copy_fixture("truncated.xlsx", &temp.path().join("truncated.xlsx"));
    copy_fixture(
        "unresolved_formula.xlsx",
        &temp.path().join("unresolved_formula.xlsx"),
    );
    copy_fixture("simple.xlsx", &temp.path().join("nested/nested.xlsx"));
    copy_fixture("legacy.xls", &temp.path().join("legacy.xls"));
    fs::write(temp.path().join("notes.txt"), b"not a workbook").expect("write notes");
    // Above the custom 4096-byte file limit; rejected before parsing.
    fs::write(temp.path().join("big.xlsx"), vec![0u8; 4097]).expect("write oversized file");

    let source_bytes_before = snapshot_files(temp.path());
    let limits = ScanLimits {
        analysis: AnalysisLimits {
            max_file_bytes: 4096,
            ..AnalysisLimits::default()
        },
        ..ScanLimits::default()
    };
    let report = scan_directory(temp.path(), &limits).expect("mixed scan");

    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.totals.candidate_files, 6);
    assert_eq!(report.totals.parsed_files, 2);
    assert_eq!(report.totals.partial_files, 1);
    assert_eq!(report.totals.failed_files, 3);
    assert_eq!(report.totals.unsupported_files, 1);
    assert_eq!(report.discovery.stats.other_files_ignored, 1);

    assert_eq!(
        file_record(&report, "simple.xlsx").status,
        FileStatus::Parsed
    );
    assert_eq!(
        file_record(&report, "nested/nested.xlsx").status,
        FileStatus::Parsed
    );
    assert_eq!(
        file_record(&report, "unresolved_formula.xlsx").status,
        FileStatus::Partial
    );
    assert_eq!(
        file_record(&report, "malformed.xlsx").status,
        FileStatus::Failed
    );
    assert_eq!(
        file_record(&report, "truncated.xlsx").status,
        FileStatus::Failed
    );
    let big = file_record(&report, "big.xlsx");
    assert_eq!(big.status, FileStatus::Failed);
    assert_eq!(big.error.as_ref().unwrap().code, "file_too_large");
    assert_eq!(big.size_bytes, 4097);
    assert_eq!(
        big.coverage
            .iter()
            .map(|note| note.code.as_str())
            .collect::<Vec<_>>(),
        vec!["FILE_TOO_LARGE"]
    );

    let resource = details_with_rule(&report, "FILE.RESOURCE_LIMIT");
    assert_eq!(resource.len(), 1);
    assert_eq!(resource[0].relative_path.as_deref(), Some("big.xlsx"));
    assert!(resource[0].evidence.contains("4097"));
    assert!(resource[0].evidence.contains("4096"));
    assert_eq!(details_with_rule(&report, "FILE.PARSE_FAILED").len(), 2);
    assert_eq!(
        details_with_rule(&report, "FORMULA.PARSE_UNRESOLVED").len(),
        2
    );
    assert_eq!(
        details_with_rule(&report, "FILE.UNSUPPORTED_FORMAT").len(),
        1
    );

    assert_eq!(source_bytes_before, snapshot_files(temp.path()));
}

#[test]
fn empty_folder_completes_with_an_explicit_no_workbooks_note() {
    let temp = TempDir::new("empty");
    let report = scan_directory(temp.path(), &ScanLimits::default()).expect("empty scan");
    assert_eq!(report.status, ScanStatus::Completed);
    assert_eq!(report.totals.candidate_files, 0);
    assert_eq!(report.totals.findings_total, 0);
    assert!(report.files.is_empty());
    assert!(report.findings.is_empty());
    assert!(report.graph.nodes.is_empty());
    assert!(report.graph.edges.is_empty());
    assert!(coverage_codes(&report).contains(&"NO_SUPPORTED_WORKBOOKS"));
}

#[test]
fn valid_folder_without_findings_completes() {
    let temp = TempDir::new("valid");
    copy_fixture("simple.xlsx", &temp.path().join("simple.xlsx"));
    let report = scan_directory(temp.path(), &ScanLimits::default()).expect("valid scan");

    assert_eq!(report.status, ScanStatus::Completed);
    assert_eq!(report.totals.candidate_files, 1);
    assert_eq!(report.totals.parsed_files, 1);
    assert_eq!(report.totals.partial_files, 0);
    assert_eq!(report.totals.failed_files, 0);
    assert_eq!(report.totals.findings_total, 0);
    assert!(report.findings.is_empty());
    assert_eq!(report.totals.findings_by_severity, Default::default());

    assert!(!coverage_codes(&report).contains(&"NO_SUPPORTED_WORKBOOKS"));
    let record = file_record(&report, "simple.xlsx");
    assert_eq!(record.status, FileStatus::Parsed);
    assert!(record.error.is_none());
    let workbook = record.workbook.as_ref().expect("workbook summary");
    assert_eq!(workbook.sheets.len(), 1);
    assert_eq!(workbook.formula_count, 3);
    assert_eq!(workbook.formula_status.supported, 3);
    assert_eq!(workbook.formula_status.partial, 0);
    assert_eq!(workbook.formula_status.unresolved, 0);
    let expected = fingerprint_file(&temp.path().join("simple.xlsx"), u64::MAX).expect("hash");
    assert_eq!(record.sha256.as_deref(), Some(expected.sha256.as_str()));
    assert_eq!(record.size_bytes, expected.bytes_read);
}

#[test]
fn rescan_after_file_change_updates_fingerprint_and_results() {
    let temp = TempDir::new("rescan");
    let path = temp.path().join("workbook.xlsx");
    copy_fixture("simple.xlsx", &path);

    let first = scan_directory(temp.path(), &ScanLimits::default()).expect("first scan");
    assert_eq!(first.status, ScanStatus::Completed);
    let first_record = file_record(&first, "workbook.xlsx");
    let first_hash = first_record.sha256.clone().expect("hash");
    assert_eq!(first_record.status, FileStatus::Parsed);
    assert!(first.findings.is_empty());

    copy_fixture("unresolved_formula.xlsx", &path);
    let second = scan_directory(temp.path(), &ScanLimits::default()).expect("second scan");
    assert_eq!(second.status, ScanStatus::Partial);
    let second_record = file_record(&second, "workbook.xlsx");
    let second_hash = second_record.sha256.clone().expect("hash");
    assert_ne!(first_hash, second_hash);
    assert_eq!(second_record.status, FileStatus::Partial);
    let summary = second_record.workbook.as_ref().expect("summary");
    assert_eq!(summary.formula_status.unresolved, 2);
    assert_eq!(
        details_with_rule(&second, "FORMULA.PARSE_UNRESOLVED").len(),
        2
    );
    let expected = fingerprint_file(&path, u64::MAX).expect("hash changed file");
    assert_eq!(second_hash, expected.sha256);
    assert_eq!(second_record.size_bytes, fs::metadata(&path).unwrap().len());
}

#[test]
fn scan_does_not_modify_any_fixture_source_file() {
    let before = snapshot_files(&fixture_root());
    assert!(before.len() >= 15);
    let report = scan_directory(&fixture_root(), &ScanLimits::default()).expect("fixture scan");
    assert_eq!(report.totals.candidate_files, 13);
    let after = snapshot_files(&fixture_root());
    assert_eq!(before, after, "fixture bytes changed during scan");
}

#[test]
fn traversal_respects_file_and_depth_limits() {
    let temp = TempDir::new("limits");
    for name in ["a.xlsx", "b.xlsx", "c.xlsx"] {
        copy_fixture("simple.xlsx", &temp.path().join(name));
    }
    copy_fixture("simple.xlsx", &temp.path().join("sub1/one.xlsx"));
    copy_fixture("simple.xlsx", &temp.path().join("sub1/sub2/two.xlsx"));

    // Boundary: max_files equal to the number of workbooks completes cleanly.
    let all_limits = ScanLimits {
        max_files: 5,
        max_depth: 2,
        ..ScanLimits::default()
    };
    let all = scan_directory(temp.path(), &all_limits).expect("scan all");
    assert_eq!(all.status, ScanStatus::Completed);
    assert_eq!(all.totals.candidate_files, 5);
    assert_eq!(all.totals.skipped_files, 0);
    assert!(all.discovery.limit_hits.is_empty());

    // One fewer than needed is reported and sorted deterministically.
    let file_limits = ScanLimits {
        max_files: 2,
        ..ScanLimits::default()
    };
    let limited = scan_directory(temp.path(), &file_limits).expect("limited scan");
    assert_eq!(limited.status, ScanStatus::Partial);
    assert_eq!(
        limited
            .files
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect::<Vec<_>>(),
        vec!["a.xlsx", "b.xlsx"]
    );
    assert_eq!(limited.totals.candidate_files, 2);
    assert_eq!(limited.totals.skipped_files, 3);
    assert_eq!(limited.discovery.stats.supported_files_encountered, 5);
    assert_eq!(
        limited.discovery.limit_hits,
        vec![DiscoveryLimit::MaxFiles { limit: 2 }]
    );
    let note = limited
        .coverage
        .iter()
        .find(|note| note.code == "DISCOVERY_MAX_FILES")
        .expect("max files coverage note");
    assert_eq!(note.count, Some(3));

    // Depth 1 includes root files and the immediate child directory only.
    let depth_limits = ScanLimits {
        max_depth: 1,
        ..ScanLimits::default()
    };
    let depth_limited = scan_directory(temp.path(), &depth_limits).expect("depth scan");
    assert_eq!(depth_limited.status, ScanStatus::Partial);
    assert_eq!(
        depth_limited
            .files
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect::<Vec<_>>(),
        vec!["a.xlsx", "b.xlsx", "c.xlsx", "sub1/one.xlsx"]
    );
    assert_eq!(depth_limited.discovery.stats.depth_skipped_directories, 1);
    assert_eq!(
        depth_limited.discovery.limit_hits,
        vec![DiscoveryLimit::MaxDepth { limit: 1 }]
    );
    let depth_note = depth_limited
        .coverage
        .iter()
        .find(|note| note.code == "DISCOVERY_MAX_DEPTH")
        .expect("max depth coverage note");
    assert_eq!(depth_note.count, Some(1));
}

#[test]
fn traversal_stops_at_max_entries_and_records_the_limit() {
    let temp = TempDir::new("entries");
    for name in ["a.xlsx", "b.xlsx", "c.xlsx"] {
        copy_fixture("simple.xlsx", &temp.path().join(name));
    }
    let limits = ScanLimits {
        max_entries: 2,
        ..ScanLimits::default()
    };
    let report = scan_directory(temp.path(), &limits).expect("entry-limited scan");
    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.discovery.stats.entries_seen, 2);
    assert_eq!(report.totals.candidate_files, 2);
    assert_eq!(report.totals.parsed_files, 2);
    assert_eq!(
        report.discovery.limit_hits,
        vec![DiscoveryLimit::MaxEntries { limit: 2 }]
    );
    assert!(coverage_codes(&report).contains(&"DISCOVERY_MAX_ENTRIES"));
}

#[test]
fn nested_entry_limit_keeps_already_counted_siblings() {
    let temp = TempDir::new("nested-entries");
    for name in ["a/child.xlsx", "a/second.xlsx", "z.xlsx"] {
        copy_fixture("simple.xlsx", &temp.path().join(name));
    }
    // The root directory accounts for two entries before descending into a/.
    let limits = ScanLimits {
        max_entries: 3,
        ..ScanLimits::default()
    };
    let report = scan_directory(temp.path(), &limits).expect("nested scan");
    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.discovery.stats.entries_seen, 3);
    assert_eq!(report.totals.parsed_files, 2);
    assert_eq!(file_record(&report, "z.xlsx").status, FileStatus::Parsed);
}

#[test]
fn unsupported_file_records_and_findings_are_capped_explicitly() {
    let temp = TempDir::new("unsupported-cap");
    for name in ["a.xls", "b.xls", "c.xls"] {
        fs::write(temp.path().join(name), b"placeholder").expect("write unsupported");
    }
    let limits = ScanLimits {
        max_recorded_skips: 2,
        ..ScanLimits::default()
    };
    let report = scan_directory(temp.path(), &limits).expect("unsupported scan");
    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.totals.unsupported_files, 3);
    assert_eq!(report.unsupported_files.len(), 2);
    assert_eq!(report.discovery.stats.unsupported_spreadsheet_files, 3);
    assert_eq!(report.discovery.stats.unsupported_records_omitted, 1);
    assert_eq!(
        report.discovery.limit_hits,
        vec![DiscoveryLimit::SkipRecordsTruncated { limit: 2 }]
    );
    assert_eq!(
        details_with_rule(&report, "FILE.UNSUPPORTED_FORMAT").len(),
        2
    );
    let truncated = report
        .coverage
        .iter()
        .find(|note| note.code == "DISCOVERY_UNSUPPORTED_RECORDS_TRUNCATED")
        .expect("truncation coverage note");
    assert_eq!(truncated.count, Some(1));
}

#[test]
fn invalid_roots_are_startup_errors_without_a_report() {
    let temp = TempDir::new("root-errors");
    let missing = temp.path().join("missing");
    match scan_directory(&missing, &ScanLimits::default()) {
        Err(ScanError::Discovery(DiscoveryError::RootNotFound { .. })) => {}
        other => panic!("expected RootNotFound, got {other:?}"),
    }
    let file = temp.path().join("not-a-dir");
    fs::write(&file, b"x").expect("write file");
    match scan_directory(&file, &ScanLimits::default()) {
        Err(ScanError::Discovery(DiscoveryError::RootNotDirectory { .. })) => {}
        other => panic!("expected RootNotDirectory, got {other:?}"),
    }
}

#[test]
fn weird_names_remain_plain_data_with_ascii_graph_ids() {
    let temp = TempDir::new("weird-names");
    // Win32 reserves ASCII double quotes and angle brackets in file names.
    #[cfg(windows)]
    let name = "spaced “quoted” \u{202e}＜tag＞.xlsx";
    #[cfg(not(windows))]
    let name = "spaced \"quoted\" \u{202e}<tag>.xlsx";
    let destination = temp.path().join(name);
    copy_fixture("evil_strings.xlsx", &destination);

    let report = scan_directory(temp.path(), &ScanLimits::default()).expect("weird scan");
    assert_eq!(report.status, ScanStatus::Completed);
    let record = &report.files[0];
    assert_eq!(record.relative_path, name);
    let workbook = record.workbook.as_ref().expect("summary");
    assert_eq!(workbook.sheets[0].name, "<script>alert(1)</script>");
    assert!(report.graph.nodes.iter().all(|node| node.id.is_ascii()));
    assert!(report.graph.nodes.iter().any(|node| {
        node.kind == GraphNodeKind::Sheet && node.label == "<script>alert(1)</script>"
    }));
    let json = report.to_json_pretty().expect("serialize");
    assert!(json.contains("<script>alert(1)</script>"));
}

#[test]
fn graph_resolves_known_targets_and_marks_ambiguous_or_unresolved_edges() {
    let report = scan_directory(&fixture_root(), &ScanLimits::default()).expect("fixture scan");
    let nodes_by_id: std::collections::HashMap<&str, &gridloom_core::domain::GraphNode> = report
        .graph
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();

    // Multi-sheet workbook: workbook containment, cross-sheet cell, range, 3D.
    let multi_workbook = report
        .graph
        .nodes
        .iter()
        .find(|node| node.kind == GraphNodeKind::Workbook && node.label == "multi_sheet.xlsx")
        .expect("multi_sheet workbook node");
    assert_eq!(multi_workbook.id, "workbook:multi_sheet.xlsx");
    let multi_sheets: Vec<&gridloom_core::domain::GraphNode> = report
        .graph
        .nodes
        .iter()
        .filter(|node| node.kind == GraphNodeKind::Sheet && node.id.contains("multi_sheet.xlsx"))
        .collect();
    assert_eq!(multi_sheets.len(), 6);
    assert!(multi_sheets.iter().any(|node| {
        node.id == "sheet:workbook:multi_sheet.xlsx:1:My%20Data" && node.label == "My Data"
    }));
    let multi_edges: Vec<&gridloom_core::domain::GraphEdge> = report
        .graph
        .edges
        .iter()
        .filter(|edge| edge.evidence.relative_path == "multi_sheet.xlsx")
        .collect();
    assert_eq!(
        multi_edges
            .iter()
            .filter(|edge| edge.kind == GraphEdgeKind::ContainsSheet)
            .count(),
        6
    );
    assert!(multi_edges.iter().any(|edge| {
        edge.kind == GraphEdgeKind::FormulaReference
            && edge.resolution == Resolution::Resolved
            && edge.evidence.sheet.as_deref() == Some("Calc")
            && nodes_by_id.get(edge.target.as_str()).is_some_and(|node| {
                node.kind == GraphNodeKind::Range && node.label == "Inputs!A1:A2"
            })
    }));
    assert!(multi_edges.iter().any(|edge| {
        edge.kind == GraphEdgeKind::FormulaReference
            && edge.resolution == Resolution::Resolved
            && nodes_by_id.get(edge.target.as_str()).is_some_and(|node| {
                node.kind == GraphNodeKind::Range3D && node.label == "Inputs:Summary!A1"
            })
    }));

    // External references: filename resolved, numeric relationship tokens ambiguous.
    let external_nodes: Vec<(&str, &str)> = report
        .graph
        .nodes
        .iter()
        .filter(|node| node.kind == GraphNodeKind::ExternalWorkbook)
        .map(|node| (node.label.as_str(), node.id.as_str()))
        .collect();
    assert_eq!(external_nodes.len(), 3);
    assert!(
        external_nodes
            .iter()
            .any(|(label, _)| *label == "Budget2024.xlsx")
    );
    assert!(external_nodes.iter().any(|(label, _)| *label == "[1]"));
    assert!(external_nodes.iter().any(|(label, _)| *label == "[2]"));
    assert!(
        external_nodes
            .iter()
            .all(|(_, id)| { id.starts_with("external:workbook:external_refs.xlsx:") })
    );
    let external_edges: Vec<&gridloom_core::domain::GraphEdge> = report
        .graph
        .edges
        .iter()
        .filter(|edge| {
            edge.kind == GraphEdgeKind::FormulaReference
                && edge.evidence.relative_path == "external_refs.xlsx"
        })
        .collect();
    assert_eq!(external_edges.len(), 3);
    let resolved_labels: Vec<&str> = external_edges
        .iter()
        .filter(|edge| edge.resolution == Resolution::Resolved)
        .filter_map(|edge| nodes_by_id.get(edge.target.as_str()))
        .map(|node| node.label.as_str())
        .collect();
    assert_eq!(resolved_labels, vec!["Budget2024.xlsx"]);
    assert_eq!(
        external_edges
            .iter()
            .filter(|edge| edge.resolution == Resolution::Ambiguous)
            .count(),
        2
    );

    // Defined names resolve through their definition text: TaxRate and
    // SalesData land on their referenced cell/range, LocalOnly on its scoped
    // cell, and ConstantName (a literal) on the defined-name node itself -
    // all Resolved. Dynamic definitions would stay ambiguous.
    let defined_edges: Vec<&gridloom_core::domain::GraphEdge> = report
        .graph
        .edges
        .iter()
        .filter(|edge| edge.evidence.relative_path == "defined_names.xlsx")
        .collect();
    assert_eq!(defined_edges.len(), 4);
    assert_eq!(
        defined_edges
            .iter()
            .filter(|edge| {
                edge.kind == GraphEdgeKind::FormulaReference
                    && edge.resolution == Resolution::Ambiguous
            })
            .count(),
        0
    );
    let defined_labels: HashSet<&str> = defined_edges
        .iter()
        .filter_map(|edge| nodes_by_id.get(edge.target.as_str()))
        .filter(|node| node.kind == GraphNodeKind::DefinedName)
        .map(|node| node.label.as_str())
        .collect();
    assert_eq!(defined_labels, HashSet::from(["ConstantName"]));

    // Unparseable formulas produce explicit unresolved edges, not guessed cells.
    let unresolved_edges: Vec<&gridloom_core::domain::GraphEdge> = report
        .graph
        .edges
        .iter()
        .filter(|edge| edge.evidence.relative_path == "unresolved_formula.xlsx")
        .collect();
    assert_eq!(unresolved_edges.len(), 4);
    assert_eq!(
        unresolved_edges
            .iter()
            .filter(|edge| edge.resolution == Resolution::Unresolved)
            .count(),
        2
    );
    assert!(unresolved_edges.iter().any(|edge| {
        edge.resolution == Resolution::Resolved
            && nodes_by_id
                .get(edge.target.as_str())
                .is_some_and(|node| node.kind == GraphNodeKind::Cell && node.label == "Calc!B1")
    }));

    // Structured references are mapped to table nodes but remain ambiguous.
    let table_edges: Vec<&gridloom_core::domain::GraphEdge> = report
        .graph
        .edges
        .iter()
        .filter(|edge| edge.evidence.relative_path == "structured.xlsx")
        .collect();
    assert_eq!(
        table_edges
            .iter()
            .filter(|edge| {
                edge.resolution == Resolution::Ambiguous
                    && nodes_by_id
                        .get(edge.target.as_str())
                        .is_some_and(|node| node.kind == GraphNodeKind::Table)
            })
            .count(),
        2
    );
}

#[test]
fn graph_edge_limit_truncates_and_marks_scan_partial() {
    let temp = TempDir::new("graph-limit");
    copy_fixture("simple.xlsx", &temp.path().join("simple.xlsx"));
    let limits = ScanLimits {
        max_graph_edges: 2,
        ..ScanLimits::default()
    };
    let report = scan_directory(temp.path(), &limits).expect("graph-limited scan");
    assert_eq!(report.status, ScanStatus::Partial);
    assert!(report.graph.truncated);
    assert!(report.totals.graph_truncated);
    assert_eq!(report.graph.edges.len(), 2);
    assert_eq!(report.totals.graph_edges, 2);
    assert_eq!(
        file_record(&report, "simple.xlsx").status,
        FileStatus::Parsed
    );
    assert_eq!(
        file_record(&report, "simple.xlsx")
            .workbook
            .as_ref()
            .unwrap()
            .formula_count,
        3
    );

    let truncated = details_with_rule(&report, "ANALYSIS.FEATURE_UNINSPECTED");
    assert_eq!(truncated.len(), 1);
    assert!(truncated[0].relative_path.is_none());
    assert!(truncated[0].evidence.contains("limit of 2"));
    assert_eq!(
        coverage_codes(&report)
            .iter()
            .filter(|code| **code == "GRAPH_EDGES_TRUNCATED")
            .count(),
        1
    );
    assert!(report.coverage.iter().any(|note| {
        note.code == "GRAPH_EDGES_TRUNCATED" && note.message.contains("limit of 2")
    }));
}

#[test]
fn preflight_reports_valid_vba_and_enforces_the_vba_byte_cap() {
    let default_limits = AnalysisLimits::default();
    let preflight = preflight_archive(&fixture("vba.xlsm"), &default_limits).expect("preflight");
    assert!(preflight.entry_count > 0);
    assert!(preflight.declared_uncompressed_bytes > 0);
    let (declared, verified) = match preflight.vba {
        VbaPreflight::Present {
            declared_bytes,
            verified_bytes,
        } => {
            assert_eq!(declared_bytes, verified_bytes);
            (declared_bytes, verified_bytes)
        }
        other => panic!("expected Present VBA preflight, got {other:?}"),
    };

    let exact_limits = AnalysisLimits {
        max_vba_project_bytes: verified,
        ..AnalysisLimits::default()
    };
    let exact = preflight_archive(&fixture("vba.xlsm"), &exact_limits).expect("boundary preflight");
    assert_eq!(
        exact.vba,
        VbaPreflight::Present {
            declared_bytes: declared,
            verified_bytes: verified,
        }
    );

    let tiny_limits = AnalysisLimits {
        max_vba_project_bytes: verified - 1,
        ..AnalysisLimits::default()
    };
    let too_large =
        preflight_archive(&fixture("vba.xlsm"), &tiny_limits).expect("capped preflight");
    assert_eq!(
        too_large.vba,
        VbaPreflight::TooLarge {
            limit_bytes: verified - 1,
        }
    );
}

#[test]
fn oversized_vba_project_is_skipped_with_a_resource_limit_finding() {
    let temp = TempDir::new("vba-cap");
    let workbook_path = temp.path().join("capped.xlsm");
    let replacement: Vec<u8> = (0..4096u32).map(|i| ((i * 37 + 11) % 251) as u8).collect();
    write_vba_workbook(&workbook_path, &replacement);
    let before = fs::read(&workbook_path).expect("read before");

    let limits = AnalysisLimits {
        max_vba_project_bytes: 1024,
        ..AnalysisLimits::default()
    };
    let preflight = preflight_archive(&workbook_path, &limits).expect("preflight");
    assert_eq!(preflight.vba, VbaPreflight::TooLarge { limit_bytes: 1024 });

    let inspection = inspect_workbook(&workbook_path, &limits).expect("inspect capped workbook");
    assert_eq!(inspection.sheets.len(), 3);
    assert!(inspection.vba.is_none());
    assert!(inspection.warnings.iter().any(|warning| matches!(
        warning,
        ExtractionWarning::VbaProjectTooLarge { limit_bytes: 1024 }
    )));

    let scan_limits = ScanLimits {
        analysis: limits,
        ..ScanLimits::default()
    };
    let report = scan_directory(temp.path(), &scan_limits).expect("capped scan");
    assert_eq!(report.status, ScanStatus::Partial);
    let record = file_record(&report, "capped.xlsm");
    assert_eq!(record.status, FileStatus::Partial);
    assert!(record.workbook.as_ref().unwrap().vba.is_none());
    assert!(record.error.is_none());
    assert_eq!(
        record
            .coverage
            .iter()
            .map(|note| note.code.as_str())
            .collect::<Vec<_>>(),
        vec!["VBA_PROJECT_TOO_LARGE"]
    );
    let resource = details_with_rule(&report, "FILE.RESOURCE_LIMIT");
    assert_eq!(resource.len(), 1);
    assert_eq!(resource[0].relative_path.as_deref(), Some("capped.xlsm"));
    assert!(resource[0].evidence.contains("1024"));
    assert!(details_with_rule(&report, "VBA.PRESENT").is_empty());
    assert_eq!(before, fs::read(&workbook_path).expect("read after"));
}

#[test]
fn workbook_limit_warnings_become_findings_and_mark_files_partial() {
    // Formula too long: every formula is dropped with a bounded warning.
    let chars_dir = TempDir::new("limit-chars");
    copy_fixture("simple.xlsx", &chars_dir.path().join("simple.xlsx"));
    let chars_limits = ScanLimits {
        analysis: AnalysisLimits {
            max_formula_chars: 3,
            ..AnalysisLimits::default()
        },
        ..ScanLimits::default()
    };
    let chars_report = scan_directory(chars_dir.path(), &chars_limits).expect("char-limit scan");
    assert_eq!(chars_report.status, ScanStatus::Partial);
    let chars_record = file_record(&chars_report, "simple.xlsx");
    assert_eq!(chars_record.status, FileStatus::Partial);
    assert_eq!(chars_record.workbook.as_ref().unwrap().formula_count, 0);
    assert_eq!(
        chars_record
            .coverage
            .iter()
            .map(|note| note.code.as_str())
            .collect::<Vec<_>>(),
        vec!["FORMULA_TOO_LONG"]
    );
    assert_eq!(chars_record.coverage[0].count, Some(3));
    let resource = details_with_rule(&chars_report, "FILE.RESOURCE_LIMIT");
    assert_eq!(resource.len(), 1);
    assert!(resource[0].evidence.contains("3 formula cell(s)"));
    assert!(resource[0].evidence.contains("3-character"));

    // Formula count limit: truncation is explicit rather than silent.
    let count_dir = TempDir::new("limit-count");
    copy_fixture("simple.xlsx", &count_dir.path().join("simple.xlsx"));
    let count_limits = ScanLimits {
        analysis: AnalysisLimits {
            max_formulas: 2,
            ..AnalysisLimits::default()
        },
        ..ScanLimits::default()
    };
    let count_report = scan_directory(count_dir.path(), &count_limits).expect("count scan");
    assert_eq!(count_report.status, ScanStatus::Partial);
    let count_record = file_record(&count_report, "simple.xlsx");
    assert_eq!(count_record.status, FileStatus::Partial);
    assert_eq!(count_record.workbook.as_ref().unwrap().formula_count, 2);
    assert_eq!(
        count_record
            .coverage
            .iter()
            .map(|note| note.code.as_str())
            .collect::<Vec<_>>(),
        vec!["FORMULAS_TRUNCATED"]
    );
    let resource = details_with_rule(&count_report, "FILE.RESOURCE_LIMIT");
    assert_eq!(resource.len(), 1);
    assert!(resource[0].evidence.contains("limit of 2"));

    // VBA module list truncation retains the real total module count.
    let vba_dir = TempDir::new("limit-vba");
    copy_fixture("vba.xlsm", &vba_dir.path().join("vba.xlsm"));
    let vba_limits = ScanLimits {
        analysis: AnalysisLimits {
            max_vba_modules: 2,
            ..AnalysisLimits::default()
        },
        ..ScanLimits::default()
    };
    let vba_report = scan_directory(vba_dir.path(), &vba_limits).expect("vba-limit scan");
    assert_eq!(vba_report.status, ScanStatus::Partial);
    let vba_record = file_record(&vba_report, "vba.xlsm");
    assert_eq!(vba_record.status, FileStatus::Partial);
    let vba = vba_record
        .workbook
        .as_ref()
        .and_then(|workbook| workbook.vba.as_ref())
        .expect("vba summary");
    assert_eq!(vba.module_count, 5);
    assert_eq!(vba.module_names.len(), 2);
    assert!(
        vba_record
            .coverage
            .iter()
            .any(|note| note.code == "VBA_MODULES_TRUNCATED")
    );
    let resource = details_with_rule(&vba_report, "FILE.RESOURCE_LIMIT");
    assert_eq!(resource.len(), 1);
    assert!(resource[0].evidence.contains("limit of 2"));
    assert_eq!(details_with_rule(&vba_report, "VBA.PRESENT").len(), 1);
}

#[test]
fn archive_entry_limit_is_rejected_before_workbook_parsing() {
    let temp = TempDir::new("archive-entries");
    let path = temp.path().join("many.xlsx");
    write_zip(
        &path,
        &[
            ("a", b"1", CompressionMethod::Stored),
            ("b", b"2", CompressionMethod::Stored),
            ("c", b"3", CompressionMethod::Stored),
        ],
    );
    let limits = AnalysisLimits {
        max_archive_entries: 2,
        ..AnalysisLimits::default()
    };
    assert_eq!(
        preflight_archive(&path, &limits),
        Err(ArchiveError::EntryLimit { count: 3, limit: 2 })
    );
    match inspect_workbook(&path, &limits) {
        Err(WorkbookError::ArchiveLimit { message, .. }) => {
            assert!(message.contains("entries"));
            assert!(message.contains("2"));
        }
        other => panic!("expected ArchiveLimit, got {other:?}"),
    }

    let scan_limits = ScanLimits {
        analysis: limits,
        ..ScanLimits::default()
    };
    let report = scan_directory(temp.path(), &scan_limits).expect("archive-limited scan");
    assert_eq!(report.status, ScanStatus::Partial);
    let record = file_record(&report, "many.xlsx");
    assert_eq!(record.status, FileStatus::Failed);
    assert_eq!(record.error.as_ref().unwrap().code, "archive_limit");
    assert_eq!(
        record
            .coverage
            .iter()
            .map(|note| note.code.as_str())
            .collect::<Vec<_>>(),
        vec!["FILE_RESOURCE_LIMIT"]
    );
    let resource = details_with_rule(&report, "FILE.RESOURCE_LIMIT");
    assert_eq!(resource.len(), 1);
    assert!(resource[0].evidence.contains("archive"));
    assert!(
        !report
            .to_json_pretty()
            .unwrap()
            .contains(&temp.path().to_string_lossy().to_string())
    );
}

#[test]
fn archive_declared_uncompressed_limit_is_enforced_at_the_boundary() {
    let temp = TempDir::new("archive-size");
    let path = temp.path().join("sizes.xlsx");
    let first = vec![b'a'; 150];
    let second = vec![b'b'; 150];
    write_zip(
        &path,
        &[
            ("first", &first, CompressionMethod::Stored),
            ("second", &second, CompressionMethod::Stored),
        ],
    );

    let boundary_limits = AnalysisLimits {
        max_archive_uncompressed_bytes: 300,
        ..AnalysisLimits::default()
    };
    let ok = preflight_archive(&path, &boundary_limits).expect("boundary allowed");
    assert_eq!(ok.declared_uncompressed_bytes, 300);
    assert_eq!(ok.entry_count, 2);

    let below_limits = AnalysisLimits {
        max_archive_uncompressed_bytes: 299,
        ..AnalysisLimits::default()
    };
    assert_eq!(
        preflight_archive(&path, &below_limits),
        Err(ArchiveError::UncompressedLimit {
            bytes: 300,
            limit: 299,
        })
    );
}

#[test]
fn archive_compression_ratio_limit_rejects_a_zip_bomb_entry() {
    let temp = TempDir::new("archive-ratio");
    let path = temp.path().join("bomb.xlsx");
    let zeros = vec![0u8; 200_000];
    write_zip(
        &path,
        &[(
            "xl/worksheets/sheet1.xml",
            &zeros,
            CompressionMethod::Deflated,
        )],
    );

    let limits = AnalysisLimits {
        max_archive_uncompressed_bytes: 1_000_000,
        max_compression_ratio: 5,
        ..AnalysisLimits::default()
    };
    match preflight_archive(&path, &limits) {
        Err(ArchiveError::CompressionRatio { ratio, limit }) => {
            assert!(ratio > 5, "ratio {ratio} should exceed limit 5");
            assert_eq!(limit, 5);
        }
        other => panic!("expected CompressionRatio, got {other:?}"),
    }

    // Stored (uncompressed) entries have ratio 1 and remain allowed at limit 1.
    let stored_path = temp.path().join("stored.xlsx");
    let data = vec![7u8; 128];
    write_zip(&stored_path, &[("entry", &data, CompressionMethod::Stored)]);
    let stored_limits = AnalysisLimits {
        max_compression_ratio: 1,
        ..AnalysisLimits::default()
    };
    let stored = preflight_archive(&stored_path, &stored_limits).expect("stored ratio 1 allowed");
    assert_eq!(stored.declared_uncompressed_bytes, 128);
}

#[test]
fn zip_that_is_not_a_workbook_fails_parsing_without_leaking_details() {
    let temp = TempDir::new("not-a-workbook");
    let path = temp.path().join("not_a_workbook.xlsx");
    write_zip(
        &path,
        &[("hello.txt", b"not a spreadsheet", CompressionMethod::Stored)],
    );
    match inspect_workbook(&path, &AnalysisLimits::default()) {
        Err(WorkbookError::ReadFailed { .. }) => {}
        other => panic!("expected ReadFailed, got {other:?}"),
    }

    let report = scan_directory(temp.path(), &ScanLimits::default()).expect("scan");
    assert_eq!(report.status, ScanStatus::Partial);
    let record = file_record(&report, "not_a_workbook.xlsx");
    assert_eq!(record.status, FileStatus::Failed);
    assert_eq!(record.error.as_ref().unwrap().code, "parse_failed");
    assert!(
        record
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("malformed, truncated, encrypted, or unsupported")
    );
    assert_eq!(
        record
            .coverage
            .iter()
            .map(|note| note.code.as_str())
            .collect::<Vec<_>>(),
        vec!["FILE_NOT_ANALYZED"]
    );
    assert_eq!(details_with_rule(&report, "FILE.PARSE_FAILED").len(), 1);
    let json = report.to_json_pretty().expect("serialize");
    assert!(!json.contains(&temp.path().to_string_lossy().to_string()));
    assert!(!json.contains("hello.txt"));
}

#[test]
fn preflight_reports_malformed_containers_as_read_failures() {
    let err = preflight_archive(&fixture("malformed.xlsx"), &AnalysisLimits::default())
        .expect_err("malformed is not a zip");
    match err {
        ArchiveError::ReadFailed { reason } => {
            assert!(!reason.is_empty());
            assert!(!reason.contains('\n'));
        }
        other => panic!("expected ReadFailed, got {other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn symlinks_are_skipped_and_never_followed_outside_the_root() {
    use std::os::unix::fs::symlink;

    let root = TempDir::new("symlink-root");
    let outside = TempDir::new("symlink-outside");
    copy_fixture("simple.xlsx", &root.path().join("simple.xlsx"));
    copy_fixture("simple.xlsx", &outside.path().join("secret.xlsx"));
    symlink(outside.path(), root.path().join("escape-dir")).expect("dir symlink");
    symlink(
        outside.path().join("secret.xlsx"),
        root.path().join("escape-file.xlsx"),
    )
    .expect("file symlink");
    let outside_before = snapshot_files(outside.path());

    let report = scan_directory(root.path(), &ScanLimits::default()).expect("symlink scan");
    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.totals.candidate_files, 1);
    assert_eq!(report.files[0].relative_path, "simple.xlsx");
    assert_eq!(report.discovery.stats.symlinks_skipped, 2);
    let note = report
        .coverage
        .iter()
        .find(|note| note.code == "DISCOVERY_SYMLINKS_SKIPPED")
        .expect("symlink coverage note");
    assert_eq!(note.count, Some(2));
    let json = report.to_json_pretty().expect("serialize");
    assert!(!json.contains("secret.xlsx"));
    assert!(!json.contains(&outside.path().to_string_lossy().to_string()));
    assert_eq!(outside_before, snapshot_files(outside.path()));
}

#[cfg(unix)]
#[test]
fn non_utf8_paths_are_rendered_lossily_and_flagged() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let temp = TempDir::new("non-utf8");
    let name = OsString::from_vec(b"bad-\xff-name.xlsx".to_vec());
    match fs::copy(fixture("simple.xlsx"), temp.path().join(&name)) {
        Ok(_) => {}
        // macOS can reject invalid filename bytes with EILSEQ. A literal
        // replacement character is valid Unicode and must not count as loss.
        #[cfg(target_os = "macos")]
        Err(error) if error.raw_os_error() == Some(92) => {
            let literal = "bad-\u{FFFD}-name.xlsx";
            copy_fixture("simple.xlsx", &temp.path().join(literal));
            let report = scan_directory(temp.path(), &ScanLimits::default()).expect("Unicode scan");
            assert_eq!(report.status, ScanStatus::Completed);
            assert_eq!(report.totals.candidate_files, 1);
            assert_eq!(report.discovery.stats.non_utf8_paths, 0);
            assert_eq!(report.files[0].relative_path, literal);
            assert_eq!(report.files[0].status, FileStatus::Parsed);
            assert!(
                !report
                    .coverage
                    .iter()
                    .any(|note| note.code == "DISCOVERY_NON_UTF8_PATHS")
            );
            report.to_json_pretty().expect("serialize Unicode report");
            return;
        }
        Err(error) => panic!("copy to non-utf8 path: {error}"),
    }

    let report = scan_directory(temp.path(), &ScanLimits::default()).expect("non-utf8 scan");
    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.totals.candidate_files, 1);
    assert_eq!(report.discovery.stats.non_utf8_paths, 1);
    assert!(report.files[0].relative_path.contains('\u{FFFD}'));
    assert_eq!(report.files[0].status, FileStatus::Parsed);
    let note = report
        .coverage
        .iter()
        .find(|note| note.code == "DISCOVERY_NON_UTF8_PATHS")
        .expect("non-utf8 coverage note");
    assert_eq!(note.count, Some(1));
    let _ = report.to_json_pretty().expect("serialize non-utf8 report");
}

#[cfg(unix)]
#[test]
fn unreadable_files_and_directories_are_reported_without_aborting() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("unreadable");
    let readable = temp.path().join("readable.xlsx");
    let locked_dir = temp.path().join("locked-dir");
    let locked_file = temp.path().join("locked.xlsx");
    copy_fixture("simple.xlsx", &readable);
    copy_fixture("simple.xlsx", &locked_dir.join("hidden.xlsx"));
    copy_fixture("simple.xlsx", &locked_file);

    fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o000)).expect("lock dir");
    fs::set_permissions(&locked_file, fs::Permissions::from_mode(0o000)).expect("lock file");

    let result = scan_directory(temp.path(), &ScanLimits::default());
    // Restore permissions immediately so cleanup works even if assertions fail.
    let _ = fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o755));
    let _ = fs::set_permissions(&locked_file, fs::Permissions::from_mode(0o644));

    let report = result.expect("unreadable scan should still return a report");
    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.totals.candidate_files, 2);
    assert_eq!(
        file_record(&report, "readable.xlsx").status,
        FileStatus::Parsed
    );
    let locked = file_record(&report, "locked.xlsx");
    assert_eq!(locked.status, FileStatus::Failed);
    assert_eq!(locked.error.as_ref().unwrap().code, "read_failed");
    assert_eq!(
        locked
            .coverage
            .iter()
            .map(|note| note.code.as_str())
            .collect::<Vec<_>>(),
        vec!["FILE_NOT_ANALYZED"]
    );
    assert!(
        !report
            .files
            .iter()
            .any(|file| file.relative_path.contains("hidden.xlsx"))
    );
    assert_eq!(report.discovery.stats.unreadable_directories, 1);
    let codes = coverage_codes(&report);
    assert!(codes.contains(&"DISCOVERY_UNREADABLE_DIRECTORIES"));
    assert_eq!(details_with_rule(&report, "FILE.PARSE_FAILED").len(), 1);
    let json = report.to_json_pretty().expect("serialize");
    assert!(!json.contains(&temp.path().to_string_lossy().to_string()));
}
