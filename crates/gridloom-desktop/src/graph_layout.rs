//! Deterministic, bounded layout for the dependency graph overview.
//!
//! The stored graph can hold up to 100,000 edges; this module renders a
//! bounded slice of it: at most [`MAX_LAYOUT_NODES`] nodes and
//! [`MAX_LAYOUT_EDGES`] edges, in stored order, with explicit truncation
//! flags. Layout is deterministic for the same stored report: node columns
//! are grouped by workbook (alphabetical), sheets stack top-to-bottom within
//! a column, and non-workbook targets (external, defined names, tables,
//! unresolved) land in a trailing column. Edges are straight lines between
//! rendered node centers; edges whose endpoints were cut by the caps are
//! dropped and counted.
//!
//! Coordinates live in a fixed virtual canvas (see [`CANVAS_W`], [`CANVAS_H`])
//! so the Slint `Path` commands are stable regardless of window size.

use gridloom_core::domain::{DependencyGraph, GraphNodeKind, Resolution};

/// Virtual canvas width used for node/edge coordinates.
pub const CANVAS_W: f32 = 1600.0;
/// Virtual canvas height used for node/edge coordinates.
pub const CANVAS_H: f32 = 900.0;
/// Maximum number of nodes placed on the canvas.
pub const MAX_LAYOUT_NODES: usize = 120;
/// Maximum number of edges drawn on the canvas.
pub const MAX_LAYOUT_EDGES: usize = 400;

/// One placed node on the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedNode {
    /// Stable node key from the stored graph.
    pub key: String,
    /// Short display label (kind prefix + local label, truncated).
    pub label: String,
    /// Node kind key for coloring (`workbook`, `sheet`, `cell`, `range`,
    /// `range3_d`, `defined_name`, `external_workbook`, `table`, `unresolved`).
    pub kind: String,
    /// Center x on the virtual canvas.
    pub x: f32,
    /// Center y on the virtual canvas.
    pub y: f32,
}

/// One drawn edge as a Slint `Path` commands string.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedEdge {
    /// `M x1 y1 L x2 y2` between rendered node centers.
    pub commands: String,
    /// Resolution key for stroke color (`resolved`, `ambiguous`, `unresolved`).
    pub resolution: String,
}

/// Bounded layout output with honest truncation flags.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LaidGraph {
    pub nodes: Vec<PlacedNode>,
    pub edges: Vec<PlacedEdge>,
    /// True when nodes beyond [`MAX_LAYOUT_NODES`] were not placed.
    pub nodes_truncated: bool,
    /// True when edges beyond [`MAX_LAYOUT_EDGES`] were not drawn (including
    /// edges whose endpoints were cut by the node cap).
    pub edges_truncated: bool,
}

/// Node width/height used for label fitting and column math.
const NODE_W: f32 = 150.0;
const NODE_H: f32 = 34.0;
const MARGIN: f32 = 30.0;

/// Lay out a bounded slice of the stored graph deterministically.
pub fn layout_graph(graph: &DependencyGraph) -> LaidGraph {
    let mut result = LaidGraph::default();

    // Column assignment: workbook name -> column index (alphabetical),
    // non-workbook targets share one trailing column.
    let mut workbook_columns: Vec<(String, Vec<usize>)> = Vec::new();
    let mut other_nodes: Vec<usize> = Vec::new();

    for (index, node) in graph.nodes.iter().enumerate() {
        let workbook = node_workbook(node);
        match workbook {
            Some(name) => {
                if let Some(entry) = workbook_columns.iter_mut().find(|(key, _)| *key == name) {
                    entry.1.push(index);
                } else {
                    workbook_columns.push((name, vec![index]));
                }
            }
            None => other_nodes.push(index),
        }
    }
    workbook_columns.sort_by(|a, b| a.0.cmp(&b.0));

    // Cap: fill columns in order, then the trailing column.
    let mut placed_keys: Vec<String> = Vec::new();
    let mut placed: Vec<(usize, PlacedNode)> = Vec::new();
    let mut truncated = false;

    let mut columns: Vec<Vec<usize>> = workbook_columns
        .iter()
        .map(|(_, members)| members.clone())
        .collect();
    columns.push(other_nodes);

    let total_columns = columns.len().max(1) as f32;
    let col_pitch = (CANVAS_W - 2.0 * MARGIN - NODE_W) / (total_columns - 1.0).max(1.0);

    for (column_index, members) in columns.iter().enumerate() {
        let x = MARGIN + NODE_W / 2.0 + column_index as f32 * col_pitch;
        let rows = members.len().max(1) as f32;
        let row_pitch = if rows > 1.0 {
            (CANVAS_H - 2.0 * MARGIN - NODE_H) / (rows - 1.0)
        } else {
            0.0
        };
        for (row_index, &node_index) in members.iter().enumerate() {
            if placed.len() >= MAX_LAYOUT_NODES {
                truncated = true;
                break;
            }
            let node = &graph.nodes[node_index];
            let y = MARGIN + NODE_H / 2.0 + row_index as f32 * row_pitch;
            let key = node.id.clone();
            if placed_keys.contains(&key) {
                continue;
            }
            placed_keys.push(key.clone());
            placed.push((
                node_index,
                PlacedNode {
                    key,
                    label: short_label(node),
                    kind: kind_key(node.kind).to_string(),
                    x,
                    y,
                },
            ));
        }
        if truncated {
            break;
        }
    }
    result.nodes_truncated = truncated || graph.nodes.len() > placed.len();

    let positions: std::collections::HashMap<&str, (f32, f32)> = placed
        .iter()
        .map(|(_, node)| (node.key.as_str(), (node.x, node.y)))
        .collect();

    let mut edges_truncated = result.nodes_truncated;
    for edge in &graph.edges {
        if result.edges.len() >= MAX_LAYOUT_EDGES {
            edges_truncated = true;
            break;
        }
        let Some(&(x1, y1)) = positions.get(edge.source.as_str()) else {
            edges_truncated = true;
            continue;
        };
        let Some(&(x2, y2)) = positions.get(edge.target.as_str()) else {
            edges_truncated = true;
            continue;
        };
        result.edges.push(PlacedEdge {
            commands: format!("M {x1:.0} {y1:.0} L {x2:.0} {y2:.0}"),
            resolution: resolution_key(edge.resolution).to_string(),
        });
    }
    result.edges_truncated = edges_truncated;

    result.nodes = placed.into_iter().map(|(_, node)| node).collect();
    result
}

/// The workbook token of a node id, when the node has one.
fn node_workbook(node: &gridloom_core::domain::GraphNode) -> Option<String> {
    use gridloom_core::graph::NodeIdentity;
    let identity = gridloom_core::graph::parse_node_id(&node.id)?;
    match identity {
        NodeIdentity::Workbook { workbook }
        | NodeIdentity::Sheet { workbook, .. }
        | NodeIdentity::Cell { workbook, .. }
        | NodeIdentity::Range { workbook, .. }
        | NodeIdentity::Range3D { workbook, .. }
        | NodeIdentity::DefinedName { workbook, .. }
        | NodeIdentity::Table { workbook, .. }
        | NodeIdentity::ExternalWorkbook { workbook, .. }
        | NodeIdentity::Unresolved { workbook, .. } => Some(workbook),
    }
}

fn short_label(node: &gridloom_core::domain::GraphNode) -> String {
    let prefix = match node.kind {
        GraphNodeKind::Workbook => "WB",
        GraphNodeKind::Sheet => "S",
        GraphNodeKind::Cell => "C",
        GraphNodeKind::Range => "R",
        GraphNodeKind::Range3D => "3D",
        GraphNodeKind::DefinedName => "N",
        GraphNodeKind::ExternalWorkbook => "X",
        GraphNodeKind::Table => "T",
        GraphNodeKind::Unresolved => "?",
    };
    let label = node.label.as_str();
    if label.chars().count() <= 20 {
        format!("{prefix} {label}")
    } else {
        let cut: String = label.chars().take(17).collect();
        format!("{prefix} {cut}...")
    }
}

fn kind_key(kind: GraphNodeKind) -> &'static str {
    match kind {
        GraphNodeKind::Workbook => "workbook",
        GraphNodeKind::Sheet => "sheet",
        GraphNodeKind::Cell => "cell",
        GraphNodeKind::Range => "range",
        GraphNodeKind::Range3D => "range3_d",
        GraphNodeKind::DefinedName => "defined_name",
        GraphNodeKind::ExternalWorkbook => "external_workbook",
        GraphNodeKind::Table => "table",
        GraphNodeKind::Unresolved => "unresolved",
    }
}

fn resolution_key(resolution: Resolution) -> &'static str {
    match resolution {
        Resolution::Resolved => "resolved",
        Resolution::Ambiguous => "ambiguous",
        Resolution::Unresolved => "unresolved",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gridloom_core::domain::{EdgeEvidence, GraphEdge, GraphNode};

    fn node(id: &str, kind: GraphNodeKind, label: &str) -> GraphNode {
        GraphNode {
            id: id.to_string(),
            kind,
            label: label.to_string(),
        }
    }

    fn edge(source: &str, target: &str, resolution: Resolution) -> GraphEdge {
        GraphEdge {
            source: source.to_string(),
            target: target.to_string(),
            kind: gridloom_core::domain::GraphEdgeKind::FormulaReference,
            resolution,
            evidence: EdgeEvidence {
                relative_path: "book.xlsx".to_string(),
                sheet: Some("Calc".to_string()),
                cell: Some("A1".to_string()),
            },
        }
    }

    #[test]
    fn layout_is_deterministic_and_groups_by_workbook() {
        let graph = DependencyGraph {
            nodes: vec![
                node(
                    "cell:sheet:workbook:zeta.xlsx:0:In:A1",
                    GraphNodeKind::Cell,
                    "In!A1",
                ),
                node(
                    "cell:sheet:workbook:alpha.xlsx:1:Calc:B2",
                    GraphNodeKind::Cell,
                    "Calc!B2",
                ),
                node(
                    "cell:sheet:workbook:alpha.xlsx:0:In:A1",
                    GraphNodeKind::Cell,
                    "In!A1",
                ),
                node(
                    "external:workbook:book.xlsx:budget.xlsx",
                    GraphNodeKind::ExternalWorkbook,
                    "budget.xlsx",
                ),
            ],
            edges: vec![edge(
                "cell:sheet:workbook:alpha.xlsx:1:Calc:B2",
                "external:workbook:book.xlsx:budget.xlsx",
                Resolution::Ambiguous,
            )],
            truncated: false,
        };

        let first = layout_graph(&graph);
        let second = layout_graph(&graph);
        assert_eq!(first, second, "layout must be deterministic");

        assert_eq!(first.nodes.len(), 4);
        // alpha.xlsx column comes before zeta.xlsx (alphabetical), and the
        // external node sits in the trailing column (rightmost x).
        let alpha_x = first.nodes[0].x;
        let external_x = first.nodes.last().expect("external node").x;
        assert!(
            external_x > alpha_x,
            "non-workbook targets must occupy the trailing column"
        );
        // All four nodes have distinct positions.
        let mut positions: Vec<(f32, f32)> =
            first.nodes.iter().map(|node| (node.x, node.y)).collect();
        positions.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        positions.dedup();
        assert_eq!(positions.len(), 4, "nodes must not overlap exactly");

        // The drawn edge connects the two rendered endpoints.
        assert_eq!(first.edges.len(), 1);
        assert!(first.edges[0].commands.starts_with("M "));
        assert!(first.edges[0].commands.contains(" L "));
        assert_eq!(first.edges[0].resolution, "ambiguous");
        assert!(!first.nodes_truncated && !first.edges_truncated);
    }

    #[test]
    fn caps_are_enforced_and_disclosed() {
        let count = MAX_LAYOUT_NODES + 10;
        let mut nodes = Vec::new();
        for index in 0..count {
            nodes.push(node(
                &format!("cell:sheet:workbook:book.xlsx:0:S{index}:A1"),
                GraphNodeKind::Cell,
                &format!("S{index}!A1"),
            ));
        }
        let mut edges = Vec::new();
        for _ in 0..(MAX_LAYOUT_EDGES + 5) {
            edges.push(edge(&nodes[0].id, &nodes[1].id, Resolution::Resolved));
        }
        let graph = DependencyGraph {
            nodes,
            edges,
            truncated: false,
        };
        let laid = layout_graph(&graph);
        assert_eq!(laid.nodes.len(), MAX_LAYOUT_NODES);
        assert!(laid.nodes_truncated, "node cap must be disclosed");
        assert!(laid.edges_truncated, "edge cap must be disclosed");
        // Every drawn edge endpoint matches a placed node center.
        let centers: std::collections::HashSet<(i64, i64)> = laid
            .nodes
            .iter()
            .map(|node| (node.x as i64, node.y as i64))
            .collect();
        for placed_edge in &laid.edges {
            let parts: Vec<&str> = placed_edge.commands.split(' ').collect();
            assert_eq!(parts[0], "M");
            assert_eq!(parts[3], "L");
            let x1: i64 = parts[1].parse().expect("x1 integer");
            let y1: i64 = parts[2].parse().expect("y1 integer");
            assert!(
                centers.contains(&(x1, y1)),
                "edge endpoint must match a placed node"
            );
            let _ = (x1, y1);
        }
    }
}
