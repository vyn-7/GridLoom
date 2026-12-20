//! Tests for the workbook/sheet-level dependency summary derived from scans.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gridloom_core::dependencies::{DependencyTargetKind, summarize_dependencies};
use gridloom_core::domain::{GraphEdge, GraphEdgeKind, Resolution};
use gridloom_core::limits::ScanLimits;
use gridloom_core::scan::scan_directory;

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

#[test]
fn fixture_scan_dependency_summary_is_consistent_and_explicit() {
    let report =
        scan_directory(&fixture_root(), &ScanLimits::default()).expect("fixture scan succeeds");
    let summary = summarize_dependencies(&report.graph);

    assert!(!summary.truncated);
    assert_eq!(summary.graph_truncated, report.graph.truncated);
    assert_eq!(
        summary.containment_edges_skipped,
        report
            .graph
            .edges
            .iter()
            .filter(|edge| edge.kind == GraphEdgeKind::ContainsSheet)
            .count()
    );
    assert_eq!(
        summary.formula_edges_total,
        report
            .graph
            .edges
            .iter()
            .filter(|edge| edge.kind == GraphEdgeKind::FormulaReference)
            .count()
    );
    assert_eq!(summary.unclassified_edges_skipped, 0);
    let folded: usize = summary.rows.iter().map(|row| row.reference_count).sum();
    assert_eq!(folded, summary.formula_edges_total);

    let known_workbooks: HashSet<&str> = report
        .files
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect();
    assert!(
        summary
            .rows
            .iter()
            .all(|row| known_workbooks.contains(row.source_workbook.as_str())),
        "every row must reference a workbook in the scan report"
    );

    let find = |target_kind: DependencyTargetKind, label: &str| {
        summary
            .rows
            .iter()
            .find(|row| row.target_kind == target_kind && row.target_label == label)
            .unwrap_or_else(|| panic!("missing row for {target_kind:?} {label}"))
    };

    let budget = find(DependencyTargetKind::ExternalWorkbook, "Budget2024.xlsx");
    assert_eq!(budget.resolution, Resolution::Resolved);
    assert_eq!(budget.source_workbook, "external_refs.xlsx");
    assert_eq!(budget.source_sheet.as_deref(), Some("Links"));

    // Numeric external tokens are relationship IDs the reader does not
    // resolve, so they stay ambiguous instead of being shown as resolved.
    let opaque = find(DependencyTargetKind::ExternalWorkbook, "[1]");
    assert_eq!(opaque.resolution, Resolution::Ambiguous);
    let opaque = find(DependencyTargetKind::ExternalWorkbook, "[2]");
    assert_eq!(opaque.resolution, Resolution::Ambiguous);

    // The TaxRate name's definition ('Sheet1'!$B$1) now resolves through to
    // the actual cell, so the table folds it into a resolved Sheet row instead
    // of an ambiguous defined-name row.
    let tax_rate = find(DependencyTargetKind::Sheet, "Sheet1");
    assert_eq!(tax_rate.resolution, Resolution::Resolved);
    assert_eq!(tax_rate.source_workbook, "defined_names.xlsx");

    let table = find(DependencyTargetKind::Table, "Table1");
    assert_eq!(table.resolution, Resolution::Ambiguous);
    assert_eq!(table.source_workbook, "structured.xlsx");

    let sheet_target = find(DependencyTargetKind::Sheet, "Inputs");
    assert_eq!(sheet_target.source_workbook, "multi_sheet.xlsx");
    assert_eq!(sheet_target.source_sheet.as_deref(), Some("Calc"));
    assert_eq!(sheet_target.resolution, Resolution::Resolved);
    assert_eq!(
        sheet_target.sample_cells,
        vec!["A1".to_string(), "A2".to_string()]
    );

    let range_3d = find(DependencyTargetKind::SheetRange, "Inputs:Summary!A1");
    assert_eq!(range_3d.source_workbook, "multi_sheet.xlsx");
    assert_eq!(range_3d.source_sheet.as_deref(), Some("Calc"));

    let unparseable = find(DependencyTargetKind::Unresolved, "Unparseable formula cell");
    assert_eq!(unparseable.resolution, Resolution::Unresolved);
    assert_eq!(unparseable.source_workbook, "unresolved_formula.xlsx");
    assert_eq!(unparseable.reference_count, 2);
    assert_eq!(
        unparseable.sample_cells,
        vec!["A1".to_string(), "A2".to_string()]
    );

    let dynamic_reference = summary.rows.iter().any(|row| {
        row.target_kind == DependencyTargetKind::Unresolved
            && row.resolution == Resolution::Unresolved
            && row.target_label.starts_with("INDIRECT:")
    });
    assert!(dynamic_reference);

    // No containment edge leaks into the table.
    assert!(summary.rows.iter().all(|row| {
        !row.target_label.is_empty()
            && !row.source_workbook.starts_with("workbook:")
            && row.source_sheet.is_some()
    }));

    assert_eq!(summary, summarize_dependencies(&report.graph));
}

#[test]
fn summary_does_not_infer_targets_from_dangling_edges() {
    let report =
        scan_directory(&fixture_root(), &ScanLimits::default()).expect("fixture scan succeeds");
    let graph = gridloom_core::domain::DependencyGraph {
        nodes: report.graph.nodes.clone(),
        edges: report
            .graph
            .edges
            .iter()
            .cloned()
            .chain(std::iter::once(GraphEdge {
                source: "cell:missing".to_string(),
                target: "cell:sheet:unknown".to_string(),
                kind: GraphEdgeKind::FormulaReference,
                resolution: Resolution::Resolved,
                evidence: gridloom_core::domain::EdgeEvidence {
                    relative_path: "external_refs.xlsx".to_string(),
                    sheet: Some("Links".to_string()),
                    cell: Some("Z9".to_string()),
                },
            }))
            .collect(),
        truncated: report.graph.truncated,
    };
    let summary = summarize_dependencies(&graph);
    assert_eq!(summary.unclassified_edges_skipped, 1);
    assert!(
        summary
            .coverage
            .iter()
            .any(|note| note.code == "dependency_edges_unclassified" && note.count == Some(1))
    );
    assert!(
        summary
            .rows
            .iter()
            .all(|row| !row.sample_cells.contains(&"Z9".to_string()))
    );
}
