//! Workbook/sheet-level dependency table derived from a stored dependency graph.
//!
//! The graph stores cell-level formula-reference edges. This module folds them
//! into deterministic, bounded rows grouped by source workbook, source sheet,
//! target kind, target label, and resolution. Unresolved and ambiguous
//! references keep their own rows and never borrow a resolved target. Nothing
//! here evaluates formulas, reads workbook files, or invents a target.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::domain::{
    CoverageNote, DependencyGraph, GraphEdgeKind, GraphNode, GraphNodeKind, Resolution,
};
use crate::graph::{NodeIdentity, parse_node_id};

/// Maximum number of aggregated rows returned in one summary.
pub const MAX_DEPENDENCY_ROWS: usize = 500;

/// Maximum number of source cell labels retained as samples per row.
pub const MAX_SAMPLE_CELLS: usize = 5;

/// Broad category of the target side of a dependency row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyTargetKind {
    /// A cell or range on a sheet in the same workbook.
    Sheet,
    /// A 3-D sheet-range reference (`First:Last!Cell`).
    SheetRange,
    /// A workbook-level defined name.
    DefinedName,
    /// Another workbook referenced by an external link token.
    ExternalWorkbook,
    /// A structured table reference.
    Table,
    /// A reference the parser could not resolve to a concrete target.
    Unresolved,
}

/// One aggregated dependency between a source sheet and a target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DependencyRow {
    pub source_workbook: String,
    pub source_sheet: Option<String>,
    pub target_kind: DependencyTargetKind,
    /// Untrusted display label taken from the graph node. Render as text.
    pub target_label: String,
    pub resolution: Resolution,
    /// Distinct stored formula-reference edges folded into this row.
    pub reference_count: usize,
    /// Bounded sample of source formula cells (A1 labels) in stored order.
    pub sample_cells: Vec<String>,
}

/// Deterministic dependency summary plus honest coverage metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DependencySummary {
    pub rows: Vec<DependencyRow>,
    /// True when the row count exceeded [`MAX_DEPENDENCY_ROWS`].
    pub truncated: bool,
    pub max_rows: usize,
    /// True when the stored graph itself hit the scan's edge limit.
    pub graph_truncated: bool,
    /// Formula-reference edges present in the stored graph.
    pub formula_edges_total: usize,
    /// Sheet-containment edges excluded from the dependency table.
    pub containment_edges_skipped: usize,
    /// Edges whose source/target could not be interpreted from stored data.
    pub unclassified_edges_skipped: usize,
    pub coverage: Vec<CoverageNote>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RowKey {
    source_workbook: String,
    source_sheet: Option<String>,
    target_kind: DependencyTargetKind,
    target_label: String,
    resolution_rank: u8,
}

struct RowAccumulator {
    resolution: Resolution,
    reference_count: usize,
    sample_cells: Vec<String>,
}

fn resolution_rank(resolution: Resolution) -> u8 {
    match resolution {
        Resolution::Resolved => 0,
        Resolution::Ambiguous => 1,
        Resolution::Unresolved => 2,
    }
}

/// Classify a formula-reference target node. Returns `None` for node kinds
/// that cannot be a reference target (or malformed IDs), so the caller can
/// report the edge as unclassified instead of guessing.
fn classify_target(node: &GraphNode) -> Option<(DependencyTargetKind, String)> {
    match node.kind {
        GraphNodeKind::Cell | GraphNodeKind::Range => {
            let sheet = match parse_node_id(&node.id)? {
                NodeIdentity::Cell { sheet, .. } | NodeIdentity::Range { sheet, .. } => sheet,
                _ => return None,
            };
            Some((DependencyTargetKind::Sheet, sheet))
        }
        GraphNodeKind::Range3D => Some((DependencyTargetKind::SheetRange, node.label.clone())),
        GraphNodeKind::DefinedName => Some((DependencyTargetKind::DefinedName, node.label.clone())),
        GraphNodeKind::ExternalWorkbook => {
            Some((DependencyTargetKind::ExternalWorkbook, node.label.clone()))
        }
        GraphNodeKind::Table => Some((DependencyTargetKind::Table, node.label.clone())),
        GraphNodeKind::Unresolved => Some((DependencyTargetKind::Unresolved, node.label.clone())),
        GraphNodeKind::Workbook | GraphNodeKind::Sheet => None,
    }
}

/// Fold a stored dependency graph into workbook/sheet-level dependency rows.
///
/// Output order is deterministic: rows sort by source workbook, source sheet
/// (rows without a sheet first), target kind, identifier, and resolution
/// (resolved before ambiguous before unresolved). Rows or samples beyond the
/// documented caps are dropped and flagged rather than summarized with
/// invented data.
pub fn summarize_dependencies(graph: &DependencyGraph) -> DependencySummary {
    let nodes: HashMap<&str, &GraphNode> = graph
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut accumulator: BTreeMap<RowKey, RowAccumulator> = BTreeMap::new();
    let mut formula_edges_total = 0usize;
    let mut containment_edges_skipped = 0usize;
    let mut unclassified_edges_skipped = 0usize;

    for edge in &graph.edges {
        match edge.kind {
            GraphEdgeKind::ContainsSheet => {
                containment_edges_skipped += 1;
                continue;
            }
            GraphEdgeKind::FormulaReference => formula_edges_total += 1,
        }
        let Some(target_node) = nodes.get(edge.target.as_str()) else {
            unclassified_edges_skipped += 1;
            continue;
        };
        let Some((target_kind, target_label)) = classify_target(target_node) else {
            unclassified_edges_skipped += 1;
            continue;
        };
        let key = RowKey {
            source_workbook: edge.evidence.relative_path.clone(),
            source_sheet: edge.evidence.sheet.clone(),
            target_kind,
            target_label,
            resolution_rank: resolution_rank(edge.resolution),
        };
        let entry = accumulator.entry(key).or_insert_with(|| RowAccumulator {
            resolution: edge.resolution,
            reference_count: 0,
            sample_cells: Vec::new(),
        });
        entry.reference_count += 1;
        if let Some(cell) = &edge.evidence.cell
            && entry.sample_cells.len() < MAX_SAMPLE_CELLS
            && !entry.sample_cells.iter().any(|existing| existing == cell)
        {
            entry.sample_cells.push(cell.clone());
        }
    }

    let mut rows: Vec<DependencyRow> = accumulator
        .into_iter()
        .map(|(key, value)| DependencyRow {
            source_workbook: key.source_workbook,
            source_sheet: key.source_sheet,
            target_kind: key.target_kind,
            target_label: key.target_label,
            resolution: value.resolution,
            reference_count: value.reference_count,
            sample_cells: value.sample_cells,
        })
        .collect();

    let truncated = rows.len() > MAX_DEPENDENCY_ROWS;
    if truncated {
        rows.truncate(MAX_DEPENDENCY_ROWS);
    }

    let mut coverage = Vec::new();
    coverage.push(CoverageNote {
        code: "dependencies_sheet_level".to_string(),
        message: "Rows group stored formula references by source workbook, source sheet, \
                  target kind, target, and resolution. Sample cells list up to five source \
                  formula cells per row; raw formula text and cell values are not stored."
            .to_string(),
        count: None,
    });
    if graph.truncated {
        coverage.push(CoverageNote {
            code: "dependency_graph_truncated".to_string(),
            message: "The stored dependency graph reached the scan edge limit, so this table \
                      is incomplete."
                .to_string(),
            count: None,
        });
    }
    if truncated {
        coverage.push(CoverageNote {
            code: "dependency_row_limit".to_string(),
            message: "The dependency table reached its row limit; additional dependencies \
                      are not shown."
                .to_string(),
            count: Some(MAX_DEPENDENCY_ROWS),
        });
    }
    if unclassified_edges_skipped > 0 {
        coverage.push(CoverageNote {
            code: "dependency_edges_unclassified".to_string(),
            message: "Some stored graph edges could not be classified from their node data \
                      and are omitted from this table."
                .to_string(),
            count: Some(unclassified_edges_skipped),
        });
    }

    DependencySummary {
        rows,
        truncated,
        max_rows: MAX_DEPENDENCY_ROWS,
        graph_truncated: graph.truncated,
        formula_edges_total,
        containment_edges_skipped,
        unclassified_edges_skipped,
        coverage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{EdgeEvidence, GraphEdge, GraphNode, GraphNodeKind};

    fn node(id: &str, kind: GraphNodeKind, label: &str) -> GraphNode {
        GraphNode {
            id: id.to_string(),
            kind,
            label: label.to_string(),
        }
    }

    fn formula_edge(source: &str, target: &str, resolution: Resolution, cell: &str) -> GraphEdge {
        GraphEdge {
            source: source.to_string(),
            target: target.to_string(),
            kind: GraphEdgeKind::FormulaReference,
            resolution,
            evidence: EdgeEvidence {
                relative_path: "book.xlsx".to_string(),
                sheet: Some("Calc".to_string()),
                cell: Some(cell.to_string()),
            },
        }
    }

    #[test]
    fn aggregates_same_sheet_targets_and_bounds_samples() {
        let cell = "cell:sheet:workbook:book.xlsx:0:Inputs";
        let sheet_target = "cell:sheet:workbook:book.xlsx:0:Inputs:B1";
        let mut graph = DependencyGraph {
            nodes: vec![
                node(
                    "cell:sheet:workbook:book.xlsx:1:Calc",
                    GraphNodeKind::Cell,
                    "Calc!A1",
                ),
                node(sheet_target, GraphNodeKind::Cell, "Inputs!B1"),
            ],
            edges: Vec::new(),
            truncated: false,
        };
        for (column, resolution) in [
            ("A1", Resolution::Resolved),
            ("A2", Resolution::Resolved),
            ("A3", Resolution::Resolved),
            ("A4", Resolution::Resolved),
            ("A5", Resolution::Resolved),
            ("A6", Resolution::Resolved),
            ("A7", Resolution::Resolved),
        ] {
            graph.edges.push(formula_edge(
                &format!("cell:sheet:workbook:book.xlsx:1:Calc:{column}"),
                sheet_target,
                resolution,
                column,
            ));
        }
        // A containment-style edge must not appear as a dependency row.
        graph.nodes.push(node(cell, GraphNodeKind::Sheet, "Inputs"));
        graph.edges.push(GraphEdge {
            source: "workbook:book.xlsx".to_string(),
            target: cell.to_string(),
            kind: GraphEdgeKind::ContainsSheet,
            resolution: Resolution::Resolved,
            evidence: EdgeEvidence {
                relative_path: "book.xlsx".to_string(),
                sheet: Some("Inputs".to_string()),
                cell: None,
            },
        });

        let summary = summarize_dependencies(&graph);
        assert!(!summary.truncated);
        assert_eq!(summary.formula_edges_total, 7);
        assert_eq!(summary.containment_edges_skipped, 1);
        assert_eq!(summary.unclassified_edges_skipped, 0);
        assert_eq!(summary.rows.len(), 1);
        let row = &summary.rows[0];
        assert_eq!(row.source_workbook, "book.xlsx");
        assert_eq!(row.source_sheet.as_deref(), Some("Calc"));
        assert_eq!(row.target_kind, DependencyTargetKind::Sheet);
        assert_eq!(row.target_label, "Inputs");
        assert_eq!(row.resolution, Resolution::Resolved);
        assert_eq!(row.reference_count, 7);
        assert_eq!(row.sample_cells, vec!["A1", "A2", "A3", "A4", "A5"]);
    }

    #[test]
    fn keeps_resolutions_and_target_kinds_separate() {
        let mut graph = DependencyGraph {
            nodes: vec![
                node(
                    "cell:sheet:workbook:book.xlsx:0:Inputs:A1",
                    GraphNodeKind::Cell,
                    "Inputs!A1",
                ),
                node(
                    "unresolved:workbook:book.xlsx:Unknown%20sheet",
                    GraphNodeKind::Unresolved,
                    "Unknown sheet: Missing!B2",
                ),
                node(
                    "external:workbook:book.xlsx:budget.xlsx",
                    GraphNodeKind::ExternalWorkbook,
                    "Budget.xlsx",
                ),
                node(
                    "defined-name:workbook:book.xlsx:0",
                    GraphNodeKind::DefinedName,
                    "TaxRate",
                ),
                node(
                    "table:workbook:book.xlsx:table1",
                    GraphNodeKind::Table,
                    "Table1",
                ),
                node(
                    "range3d:workbook:book.xlsx:inputs:summary:A1",
                    GraphNodeKind::Range3D,
                    "Inputs:Summary!A1",
                ),
            ],
            edges: Vec::new(),
            truncated: false,
        };
        graph.edges.push(formula_edge(
            "src",
            "cell:sheet:workbook:book.xlsx:0:Inputs:A1",
            Resolution::Resolved,
            "A1",
        ));
        graph.edges.push(formula_edge(
            "src",
            "unresolved:workbook:book.xlsx:Unknown%20sheet",
            Resolution::Unresolved,
            "A2",
        ));
        graph.edges.push(formula_edge(
            "src",
            "external:workbook:book.xlsx:budget.xlsx",
            Resolution::Ambiguous,
            "A3",
        ));
        graph.edges.push(formula_edge(
            "src",
            "defined-name:workbook:book.xlsx:0",
            Resolution::Ambiguous,
            "A4",
        ));
        graph.edges.push(formula_edge(
            "src",
            "table:workbook:book.xlsx:table1",
            Resolution::Ambiguous,
            "A5",
        ));
        graph.edges.push(formula_edge(
            "src",
            "range3d:workbook:book.xlsx:inputs:summary:A1",
            Resolution::Resolved,
            "A6",
        ));

        let summary = summarize_dependencies(&graph);
        assert_eq!(summary.rows.len(), 6);
        let kinds: Vec<DependencyTargetKind> =
            summary.rows.iter().map(|row| row.target_kind).collect();
        // Sorted by target kind (enum declaration order), then target label.
        assert_eq!(kinds[0], DependencyTargetKind::Sheet);
        assert_eq!(kinds[1], DependencyTargetKind::SheetRange);
        assert_eq!(summary.rows[1].target_label, "Inputs:Summary!A1");
        assert_eq!(summary.rows[2].target_label, "TaxRate");
        assert_eq!(summary.rows[2].resolution, Resolution::Ambiguous);
        assert_eq!(summary.rows[3].target_label, "Budget.xlsx");
        assert_eq!(summary.rows[3].resolution, Resolution::Ambiguous);
        assert_eq!(summary.rows[4].target_label, "Table1");
        assert_eq!(
            summary.rows[5].target_kind,
            DependencyTargetKind::Unresolved
        );
        assert_eq!(summary.rows[5].resolution, Resolution::Unresolved);
        assert_eq!(summary.rows[5].target_label, "Unknown sheet: Missing!B2");
    }

    #[test]
    fn reports_row_cap_and_missing_target_nodes() {
        let mut graph = DependencyGraph {
            nodes: vec![node(
                "cell:sheet:workbook:book.xlsx:0:Inputs:B1",
                GraphNodeKind::Cell,
                "Inputs!B1",
            )],
            edges: Vec::new(),
            truncated: false,
        };
        for index in 0..(MAX_DEPENDENCY_ROWS + 1) {
            graph.edges.push(GraphEdge {
                source: format!("src-{index}"),
                target: "cell:sheet:workbook:book.xlsx:0:Inputs:B1".to_string(),
                kind: GraphEdgeKind::FormulaReference,
                resolution: Resolution::Resolved,
                evidence: EdgeEvidence {
                    relative_path: format!("book-{index:04}.xlsx"),
                    sheet: Some("Calc".to_string()),
                    cell: Some("A1".to_string()),
                },
            });
        }
        // A dangling target with no node cannot be classified.
        graph.edges.push(formula_edge(
            "src",
            "cell:sheet:workbook:book.xlsx:0:Inputs:C1",
            Resolution::Resolved,
            "A9",
        ));

        let summary = summarize_dependencies(&graph);
        assert!(summary.truncated);
        assert_eq!(summary.rows.len(), MAX_DEPENDENCY_ROWS);
        assert_eq!(summary.unclassified_edges_skipped, 1);
        assert_eq!(summary.formula_edges_total, MAX_DEPENDENCY_ROWS + 2);
        assert!(
            summary
                .coverage
                .iter()
                .any(|note| note.code == "dependency_row_limit")
        );
        assert!(
            summary
                .coverage
                .iter()
                .any(|note| note.code == "dependency_edges_unclassified")
        );
        // Deterministic across calls.
        assert_eq!(summary, summarize_dependencies(&graph));
    }

    #[test]
    fn propagates_graph_truncation_disclosure() {
        let graph = DependencyGraph {
            nodes: Vec::new(),
            edges: Vec::new(),
            truncated: true,
        };
        let summary = summarize_dependencies(&graph);
        assert!(summary.graph_truncated);
        assert!(summary.rows.is_empty());
        assert!(
            summary
                .coverage
                .iter()
                .any(|note| note.code == "dependency_graph_truncated")
        );
    }
}
