//! Deterministic dependency-graph construction with stable domain node IDs.
//!
//! Graph construction never resolves external files or evaluates formulas. A
//! reference is mapped to a node only when its syntactic target is known; an
//! unresolved or ambiguous edge is represented explicitly instead of guessing a
//! target. Graph size is bounded by `ScanLimits::max_graph_edges`.

use std::collections::HashSet;

use crate::domain::{
    DependencyGraph, EdgeEvidence, GraphEdge, GraphEdgeKind, GraphNode, GraphNodeKind, Resolution,
};
use crate::formula::{ExtractedReference, FormulaAnalysis, FormulaStatus};
use crate::workbook::{CellAddress, DefinedName, SheetInfo};

/// One formula cell's effect on the dependency graph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormulaGraphOutcome {
    /// Stable ID of the formula cell node (it exists only if an edge was kept).
    pub cell_node_id: String,
    /// Node IDs connected by accepted edges, in insertion order.
    pub related_nodes: Vec<String>,
    /// Display labels of external targets referenced by the formula.
    pub external_labels: Vec<String>,
    /// External target node IDs whose edges were accepted.
    pub external_node_ids: Vec<String>,
    /// Named references that matched a defined name but have ambiguous scope.
    pub named_ambiguous: usize,
    /// Named references with no matching workbook-level defined name.
    pub named_unresolved: usize,
    /// Cell/range references whose target sheet is not present in the workbook.
    pub missing_sheet_references: usize,
}

/// Bounded graph builder. Insertion order is deterministic.
#[derive(Debug)]
pub struct GraphBuilder {
    nodes: Vec<GraphNode>,
    node_ids: HashSet<String>,
    edges: Vec<GraphEdge>,
    edge_keys: HashSet<EdgeKey>,
    max_edges: usize,
    truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct EdgeKey {
    source: String,
    target: String,
    kind: GraphEdgeKind,
    resolution: Resolution,
    relative_path: String,
    sheet: Option<String>,
    cell: Option<String>,
}

impl GraphBuilder {
    pub fn new(max_edges: usize) -> Self {
        Self {
            nodes: Vec::new(),
            node_ids: HashSet::new(),
            edges: Vec::new(),
            edge_keys: HashSet::new(),
            max_edges,
            truncated: false,
        }
    }

    pub fn has_node(&self, id: &str) -> bool {
        self.node_ids.contains(id)
    }

    /// Insert a workbook node. Workbook nodes are created even when the edge
    /// budget is exhausted because later findings refer to them.
    pub fn ensure_workbook_node(&mut self, relative_path: &str) -> String {
        let id = workbook_node_id(relative_path);
        self.ensure_node(&id, GraphNodeKind::Workbook, relative_path);
        id
    }

    fn ensure_node(&mut self, id: &str, kind: GraphNodeKind, label: &str) {
        if self.node_ids.insert(id.to_string()) {
            self.nodes.push(GraphNode {
                id: id.to_string(),
                kind,
                label: label.to_string(),
            });
        }
    }

    fn try_add_edge(
        &mut self,
        source: (&str, GraphNodeKind, &str),
        target: (&str, GraphNodeKind, &str),
        kind: GraphEdgeKind,
        resolution: Resolution,
        evidence: EdgeEvidence,
    ) -> bool {
        let key = EdgeKey {
            source: source.0.to_string(),
            target: target.0.to_string(),
            kind,
            resolution,
            relative_path: evidence.relative_path.clone(),
            sheet: evidence.sheet.clone(),
            cell: evidence.cell.clone(),
        };
        if self.edge_keys.contains(&key) {
            return true;
        }
        if self.edges.len() >= self.max_edges {
            self.truncated = true;
            return false;
        }
        self.ensure_node(source.0, source.1, source.2);
        self.ensure_node(target.0, target.1, target.2);
        self.edge_keys.insert(key);
        self.edges.push(GraphEdge {
            source: source.0.to_string(),
            target: target.0.to_string(),
            kind,
            resolution,
            evidence,
        });
        true
    }

    pub fn finish(self) -> (DependencyGraph, bool) {
        (
            DependencyGraph {
                nodes: self.nodes,
                edges: self.edges,
                truncated: self.truncated,
            },
            self.truncated,
        )
    }
}

#[derive(Debug, Clone)]
struct SheetEntry {
    name: String,
    folded: String,
    id: String,
}

#[derive(Debug, Clone)]
struct DefinedNameEntry {
    name: String,
    folded: String,
    id: String,
}

/// Per-workbook graph context with stable IDs for sheets and defined names.
#[derive(Debug)]
pub struct GraphWorkbook {
    relative_path: String,
    workbook_id: String,
    sheets: Vec<SheetEntry>,
    defined_names: Vec<DefinedNameEntry>,
}

impl GraphWorkbook {
    pub fn new(
        builder: &mut GraphBuilder,
        relative_path: &str,
        sheets: &[SheetInfo],
        defined_names: &[DefinedName],
    ) -> Self {
        let workbook_id = builder.ensure_workbook_node(relative_path);
        let mut sheet_entries = Vec::with_capacity(sheets.len());
        for (index, sheet) in sheets.iter().enumerate() {
            let sheet_id = sheet_node_id(&workbook_id, index, &sheet.name);
            let _ = builder.try_add_edge(
                (&workbook_id, GraphNodeKind::Workbook, relative_path),
                (&sheet_id, GraphNodeKind::Sheet, &sheet.name),
                GraphEdgeKind::ContainsSheet,
                Resolution::Resolved,
                EdgeEvidence {
                    relative_path: relative_path.to_string(),
                    sheet: Some(sheet.name.clone()),
                    cell: None,
                },
            );
            sheet_entries.push(SheetEntry {
                name: sheet.name.clone(),
                folded: fold_name(&sheet.name),
                id: sheet_id,
            });
        }
        let defined_name_entries = defined_names
            .iter()
            .enumerate()
            .map(|(index, name)| DefinedNameEntry {
                name: name.name.clone(),
                folded: fold_name(&name.name),
                id: defined_name_node_id(&workbook_id, index),
            })
            .collect();
        Self {
            relative_path: relative_path.to_string(),
            workbook_id,
            sheets: sheet_entries,
            defined_names: defined_name_entries,
        }
    }

    pub fn workbook_node_id(&self) -> &str {
        &self.workbook_id
    }

    pub fn sheet_node_id_at(&self, index: usize) -> Option<&str> {
        self.sheets.get(index).map(|sheet| sheet.id.as_str())
    }

    pub fn sheet_node_id_for_name(&self, builder: &GraphBuilder, name: &str) -> Option<String> {
        let entry = self.find_sheet(name)?;
        if builder.has_node(&entry.id) {
            Some(entry.id.clone())
        } else {
            None
        }
    }

    fn find_sheet(&self, name: &str) -> Option<&SheetEntry> {
        let folded = fold_name(name);
        self.sheets.iter().find(|sheet| sheet.folded == folded)
    }

    fn find_defined_name(&self, name: &str) -> Option<&DefinedNameEntry> {
        let folded = fold_name(name);
        self.defined_names
            .iter()
            .find(|entry| entry.folded == folded)
    }

    /// Map one parsed formula's references into graph edges.
    ///
    /// The formula cell node and each target node are created only when an
    /// edge is accepted, so node growth is bounded by the edge budget plus one
    /// workbook node per analysed file.
    pub fn add_formula(
        &self,
        builder: &mut GraphBuilder,
        formula_sheet: &str,
        cell_a1: &str,
        analysis: &FormulaAnalysis,
    ) -> FormulaGraphOutcome {
        let source_sheet = self.find_sheet(formula_sheet);
        let (source_sheet_id, source_sheet_name) = match source_sheet {
            Some(sheet) => (sheet.id.clone(), sheet.name.clone()),
            None => (
                format!(
                    "unresolved-sheet:{}:{}",
                    self.workbook_id,
                    encode_component(formula_sheet)
                ),
                formula_sheet.to_string(),
            ),
        };
        let source_id = cell_node_id(&source_sheet_id, cell_a1);
        let source_label = format!("{source_sheet_name}!{cell_a1}");
        let mut outcome = FormulaGraphOutcome {
            cell_node_id: source_id.clone(),
            ..FormulaGraphOutcome::default()
        };

        macro_rules! connect {
            ($target_id:expr, $target_kind:expr, $target_label:expr, $resolution:expr) => {{
                let target_id_ref: &str = &$target_id;
                let target_label_ref: &str = &$target_label;
                let accepted = builder.try_add_edge(
                    (
                        source_id.as_str(),
                        GraphNodeKind::Cell,
                        source_label.as_str(),
                    ),
                    (target_id_ref, $target_kind, target_label_ref),
                    GraphEdgeKind::FormulaReference,
                    $resolution,
                    EdgeEvidence {
                        relative_path: self.relative_path.clone(),
                        sheet: Some(formula_sheet.to_string()),
                        cell: Some(cell_a1.to_string()),
                    },
                );
                if accepted {
                    push_unique(&mut outcome.related_nodes, &source_id);
                    push_unique(&mut outcome.related_nodes, target_id_ref);
                }
                accepted
            }};
        }

        if analysis.status == FormulaStatus::Unresolved {
            let target_id = unresolved_node_id(
                &self.workbook_id,
                &format!("unparsed:{formula_sheet}:{cell_a1}"),
            );
            connect!(
                target_id,
                GraphNodeKind::Unresolved,
                "Unparseable formula cell",
                Resolution::Unresolved
            );
            return outcome;
        }

        for reference in &analysis.references {
            match reference {
                ExtractedReference::Cell {
                    sheet, row, column, ..
                } => {
                    let target_sheet_name = sheet.as_deref().unwrap_or(formula_sheet);
                    let cell = CellAddress {
                        row: *row,
                        column: *column,
                    }
                    .a1();
                    match self.find_sheet(target_sheet_name) {
                        Some(sheet_entry) => {
                            let target_id = cell_node_id(&sheet_entry.id, &cell);
                            let label = format!("{}!{}", sheet_entry.name, cell);
                            connect!(target_id, GraphNodeKind::Cell, label, Resolution::Resolved);
                        }
                        None => {
                            outcome.missing_sheet_references += 1;
                            let target_id = unresolved_node_id(
                                &self.workbook_id,
                                &format!("missing-sheet:{target_sheet_name}:{cell}"),
                            );
                            let label = format!("Unknown sheet: {target_sheet_name}!{cell}");
                            connect!(
                                target_id,
                                GraphNodeKind::Unresolved,
                                label,
                                Resolution::Unresolved
                            );
                        }
                    }
                }
                ExtractedReference::Range {
                    sheet,
                    start_row,
                    start_column,
                    end_row,
                    end_column,
                } => {
                    let target_sheet_name = sheet.as_deref().unwrap_or(formula_sheet);
                    let range = range_label(*start_row, *start_column, *end_row, *end_column);
                    match self.find_sheet(target_sheet_name) {
                        Some(sheet_entry) => {
                            let target_id = range_node_id(&sheet_entry.id, &range);
                            let label = format!("{}!{range}", sheet_entry.name);
                            connect!(target_id, GraphNodeKind::Range, label, Resolution::Resolved);
                        }
                        None => {
                            outcome.missing_sheet_references += 1;
                            let target_id = unresolved_node_id(
                                &self.workbook_id,
                                &format!("missing-sheet:{target_sheet_name}:{range}"),
                            );
                            let label = format!("Unknown sheet: {target_sheet_name}!{range}");
                            connect!(
                                target_id,
                                GraphNodeKind::Unresolved,
                                label,
                                Resolution::Unresolved
                            );
                        }
                    }
                }
                ExtractedReference::Cell3D {
                    sheet_first,
                    sheet_last,
                    row,
                    column,
                } => {
                    let cell = CellAddress {
                        row: *row,
                        column: *column,
                    }
                    .a1();
                    let descriptor = format!("{sheet_first}:{sheet_last}!{cell}");
                    match (self.find_sheet(sheet_first), self.find_sheet(sheet_last)) {
                        (Some(first), Some(last)) => {
                            let target_id = range3d_node_id(
                                &self.workbook_id,
                                &first.folded,
                                &last.folded,
                                &cell,
                            );
                            let label = format!("{}:{}!{cell}", first.name, last.name);
                            connect!(
                                target_id,
                                GraphNodeKind::Range3D,
                                label,
                                Resolution::Resolved
                            );
                        }
                        _ => {
                            outcome.missing_sheet_references += 1;
                            let target_id = unresolved_node_id(
                                &self.workbook_id,
                                &format!("missing-sheet3d:{descriptor}"),
                            );
                            let label = format!("Unknown sheet range: {descriptor}");
                            connect!(
                                target_id,
                                GraphNodeKind::Unresolved,
                                label,
                                Resolution::Unresolved
                            );
                        }
                    }
                }
                ExtractedReference::Range3D {
                    sheet_first,
                    sheet_last,
                    start_row,
                    start_column,
                    end_row,
                    end_column,
                } => {
                    let range = range_label(*start_row, *start_column, *end_row, *end_column);
                    let descriptor = format!("{sheet_first}:{sheet_last}!{range}");
                    match (self.find_sheet(sheet_first), self.find_sheet(sheet_last)) {
                        (Some(first), Some(last)) => {
                            let target_id = range3d_node_id(
                                &self.workbook_id,
                                &first.folded,
                                &last.folded,
                                &range,
                            );
                            let label = format!("{}:{}!{range}", first.name, last.name);
                            connect!(
                                target_id,
                                GraphNodeKind::Range3D,
                                label,
                                Resolution::Resolved
                            );
                        }
                        _ => {
                            outcome.missing_sheet_references += 1;
                            let target_id = unresolved_node_id(
                                &self.workbook_id,
                                &format!("missing-sheet3d:{descriptor}"),
                            );
                            let label = format!("Unknown sheet range: {descriptor}");
                            connect!(
                                target_id,
                                GraphNodeKind::Unresolved,
                                label,
                                Resolution::Unresolved
                            );
                        }
                    }
                }
                ExtractedReference::External { book, .. } => {
                    let label = external_book_label(book);
                    let resolution = if is_numeric_external_label(&label) {
                        Resolution::Ambiguous
                    } else {
                        Resolution::Resolved
                    };
                    let target_id = external_node_id(&self.workbook_id, &label);
                    push_unique(&mut outcome.external_labels, &label);
                    let accepted = connect!(
                        target_id,
                        GraphNodeKind::ExternalWorkbook,
                        label,
                        resolution
                    );
                    if accepted {
                        push_unique(&mut outcome.external_node_ids, &target_id);
                    }
                }
                ExtractedReference::Table { name, .. } => {
                    let target_id = table_node_id(&self.workbook_id, name);
                    let resolution = Resolution::Ambiguous;
                    connect!(target_id, GraphNodeKind::Table, name, resolution);
                }
                ExtractedReference::NamedReference { name } => match self.find_defined_name(name) {
                    Some(entry) => {
                        outcome.named_ambiguous += 1;
                        let target_id = entry.id.clone();
                        let resolution = Resolution::Ambiguous;
                        connect!(
                            target_id,
                            GraphNodeKind::DefinedName,
                            entry.name,
                            resolution
                        );
                    }
                    None => {
                        outcome.named_unresolved += 1;
                        let target_id =
                            unresolved_node_id(&self.workbook_id, &format!("name:{name}"));
                        let label = format!("Unknown name: {name}");
                        connect!(
                            target_id,
                            GraphNodeKind::Unresolved,
                            label,
                            Resolution::Unresolved
                        );
                    }
                },
            }
        }

        if analysis.status == FormulaStatus::Partial {
            for limitation in &analysis.limitations {
                let target_id =
                    unresolved_node_id(&self.workbook_id, &format!("dynamic:{limitation}"));
                connect!(
                    target_id,
                    GraphNodeKind::Unresolved,
                    limitation,
                    Resolution::Unresolved
                );
            }
        }

        outcome
    }
}

fn push_unique(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|existing| existing == value) {
        values.push(value.to_string());
    }
}

fn fold_name(name: &str) -> String {
    name.to_lowercase()
}

/// Percent-encode a string component for use inside a stable node ID.
///
/// IDs stay ASCII and control-character free even when workbook names contain
/// punctuation, whitespace, or bidi controls.
pub fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Structured meaning of a graph node ID generated by this module.
///
/// IDs are composed from `encode_component` output separated by `:`, so the
/// structure can be recovered without guessing from display labels (workbook
/// sheet names may contain punctuation such as `!` or `:`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeIdentity {
    Workbook {
        workbook: String,
    },
    Sheet {
        workbook: String,
        index: usize,
        name: String,
    },
    Cell {
        workbook: String,
        sheet: String,
        cell: String,
    },
    Range {
        workbook: String,
        sheet: String,
        range: String,
    },
    Range3D {
        workbook: String,
        first_sheet: String,
        last_sheet: String,
        range: String,
    },
    DefinedName {
        workbook: String,
        index: usize,
    },
    Table {
        workbook: String,
        name: String,
    },
    ExternalWorkbook {
        workbook: String,
        label: String,
    },
    Unresolved {
        workbook: String,
        descriptor: String,
    },
}

/// Decode one component produced by [`encode_component`].
///
/// Returns `None` for malformed escapes or non-UTF-8 output. Only malformed
/// stored data can produce such input.
pub fn decode_component(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = value.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Parse a graph node ID back into its structured identity.
pub fn parse_node_id(id: &str) -> Option<NodeIdentity> {
    let parts: Vec<&str> = id.split(':').collect();
    match parts.first().copied()? {
        "workbook" if parts.len() == 2 => Some(NodeIdentity::Workbook {
            workbook: decode_component(parts[1])?,
        }),
        "sheet" if parts.len() == 5 && parts[1] == "workbook" => Some(NodeIdentity::Sheet {
            workbook: decode_component(parts[2])?,
            index: parts[3].parse().ok()?,
            name: decode_component(parts[4])?,
        }),
        "cell" if parts.len() == 7 && parts[1] == "sheet" && parts[2] == "workbook" => {
            parts[4].parse::<usize>().ok()?;
            Some(NodeIdentity::Cell {
                workbook: decode_component(parts[3])?,
                sheet: decode_component(parts[5])?,
                cell: decode_component(parts[6])?,
            })
        }
        "range" if parts.len() == 7 && parts[1] == "sheet" && parts[2] == "workbook" => {
            parts[4].parse::<usize>().ok()?;
            Some(NodeIdentity::Range {
                workbook: decode_component(parts[3])?,
                sheet: decode_component(parts[5])?,
                range: decode_component(parts[6])?,
            })
        }
        "range3d" if parts.len() == 6 && parts[1] == "workbook" => Some(NodeIdentity::Range3D {
            workbook: decode_component(parts[2])?,
            first_sheet: decode_component(parts[3])?,
            last_sheet: decode_component(parts[4])?,
            range: decode_component(parts[5])?,
        }),
        "defined-name" if parts.len() == 4 && parts[1] == "workbook" => {
            Some(NodeIdentity::DefinedName {
                workbook: decode_component(parts[2])?,
                index: parts[3].parse().ok()?,
            })
        }
        "table" if parts.len() == 4 && parts[1] == "workbook" => Some(NodeIdentity::Table {
            workbook: decode_component(parts[2])?,
            name: decode_component(parts[3])?,
        }),
        "external" if parts.len() == 4 && parts[1] == "workbook" => {
            Some(NodeIdentity::ExternalWorkbook {
                workbook: decode_component(parts[2])?,
                label: decode_component(parts[3])?,
            })
        }
        "unresolved" if parts.len() == 4 && parts[1] == "workbook" => {
            Some(NodeIdentity::Unresolved {
                workbook: decode_component(parts[2])?,
                descriptor: decode_component(parts[3])?,
            })
        }
        _ => None,
    }
}

pub fn workbook_node_id(relative_path: &str) -> String {
    format!("workbook:{}", encode_component(relative_path))
}

fn sheet_node_id(workbook_id: &str, index: usize, name: &str) -> String {
    format!("sheet:{workbook_id}:{index}:{}", encode_component(name))
}

fn cell_node_id(sheet_id: &str, a1: &str) -> String {
    format!("cell:{sheet_id}:{}", encode_component(a1))
}

fn range_node_id(sheet_id: &str, range: &str) -> String {
    format!("range:{sheet_id}:{}", encode_component(range))
}

fn range3d_node_id(workbook_id: &str, first: &str, last: &str, range: &str) -> String {
    format!(
        "range3d:{workbook_id}:{}:{}:{}",
        encode_component(first),
        encode_component(last),
        encode_component(range)
    )
}

fn defined_name_node_id(workbook_id: &str, index: usize) -> String {
    format!("defined-name:{workbook_id}:{index}")
}

fn external_node_id(workbook_id: &str, label: &str) -> String {
    format!(
        "external:{workbook_id}:{}",
        encode_component(&fold_name(label))
    )
}

fn table_node_id(workbook_id: &str, name: &str) -> String {
    format!("table:{workbook_id}:{}", encode_component(&fold_name(name)))
}

fn unresolved_node_id(workbook_id: &str, descriptor: &str) -> String {
    format!("unresolved:{workbook_id}:{}", encode_component(descriptor))
}

/// Normalize an external book token for display without exposing local paths.
///
/// Numeric tokens such as `[1]` refer to a workbook relationship that the
/// reader does not expose, so they are preserved as opaque labels.
pub fn external_book_label(book: &str) -> String {
    let trimmed = book.trim();
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(trimmed);
    let base = inner.rsplit(['/', '\\']).next().unwrap_or(inner).trim();
    if base.is_empty() {
        "external workbook".to_string()
    } else if trimmed.starts_with('[')
        && trimmed.ends_with(']')
        && base.chars().all(|c| c.is_ascii_digit())
    {
        format!("[{base}]")
    } else {
        base.to_string()
    }
}

fn is_numeric_external_label(label: &str) -> bool {
    label
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .is_some_and(|inner| !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()))
}

fn column_letters(column: u32) -> String {
    CellAddress { row: 1, column }.column_letters()
}

fn range_label(
    start_row: Option<u32>,
    start_column: Option<u32>,
    end_row: Option<u32>,
    end_column: Option<u32>,
) -> String {
    match (start_row, start_column, end_row, end_column) {
        (Some(sr), Some(sc), Some(er), Some(ec)) => {
            format!("{}{}:{}{}", column_letters(sc), sr, column_letters(ec), er)
        }
        (None, Some(sc), None, Some(ec)) => {
            format!("{}:{}", column_letters(sc), column_letters(ec))
        }
        (Some(sr), None, Some(er), None) => format!("{sr}:{er}"),
        (Some(sr), Some(sc), None, None) => {
            format!("{}{}", column_letters(sc), sr)
        }
        (row_a, col_a, row_b, col_b) => format!(
            "range({},{},{},{})",
            option_u32(row_a),
            option_u32(col_a),
            option_u32(row_b),
            option_u32(col_b)
        ),
    }
}

fn option_u32(value: Option<u32>) -> String {
    value.map_or_else(|| "?".to_string(), |number| number.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::analyse_formula;
    use crate::limits::AnalysisLimits;
    use crate::workbook::{SheetKind, SheetVisibility};

    fn sheet(name: &str) -> SheetInfo {
        SheetInfo {
            name: name.to_string(),
            kind: SheetKind::WorkSheet,
            visibility: SheetVisibility::Visible,
            formula_count: 0,
        }
    }

    #[test]
    fn external_book_labels_drop_local_paths() {
        assert_eq!(
            external_book_label("[C:\\Users\\alice\\Budget.xlsx]"),
            "Budget.xlsx"
        );
        assert_eq!(
            external_book_label("[/home/alice/Budget.xlsx]"),
            "Budget.xlsx"
        );
        assert_eq!(external_book_label("[Budget2024.xlsx]"), "Budget2024.xlsx");
        assert_eq!(external_book_label("[1]"), "[1]");
        assert_eq!(external_book_label("[]"), "external workbook");
    }

    #[test]
    fn node_components_are_ascii_and_escaped() {
        assert_eq!(encode_component("a/b:c d"), "a%2Fb%3Ac%20d");
        assert_eq!(
            encode_component("sheet\u{202e}<x>"),
            "sheet%E2%80%AE%3Cx%3E"
        );
    }

    #[test]
    fn node_ids_round_trip_through_decoding() {
        let workbook_id = workbook_node_id("dir/a:b c.xlsx");
        assert_eq!(
            parse_node_id(&workbook_id),
            Some(NodeIdentity::Workbook {
                workbook: "dir/a:b c.xlsx".to_string(),
            })
        );
        let sheet_id = sheet_node_id(&workbook_id, 2, "Weird:Name!X");
        assert_eq!(
            parse_node_id(&sheet_id),
            Some(NodeIdentity::Sheet {
                workbook: "dir/a:b c.xlsx".to_string(),
                index: 2,
                name: "Weird:Name!X".to_string(),
            })
        );
        let cell_id = cell_node_id(&sheet_id, "A1");
        assert_eq!(
            parse_node_id(&cell_id),
            Some(NodeIdentity::Cell {
                workbook: "dir/a:b c.xlsx".to_string(),
                sheet: "Weird:Name!X".to_string(),
                cell: "A1".to_string(),
            })
        );
        let range_id = range_node_id(&sheet_id, "A1:B2");
        assert_eq!(
            parse_node_id(&range_id),
            Some(NodeIdentity::Range {
                workbook: "dir/a:b c.xlsx".to_string(),
                sheet: "Weird:Name!X".to_string(),
                range: "A1:B2".to_string(),
            })
        );
        let range3d_id = range3d_node_id(&workbook_id, "inputs", "summary", "A1");
        assert_eq!(
            parse_node_id(&range3d_id),
            Some(NodeIdentity::Range3D {
                workbook: "dir/a:b c.xlsx".to_string(),
                first_sheet: "inputs".to_string(),
                last_sheet: "summary".to_string(),
                range: "A1".to_string(),
            })
        );
        assert_eq!(
            parse_node_id(&defined_name_node_id(&workbook_id, 3)),
            Some(NodeIdentity::DefinedName {
                workbook: "dir/a:b c.xlsx".to_string(),
                index: 3,
            })
        );
        assert_eq!(
            parse_node_id(&table_node_id(&workbook_id, "Table1")),
            Some(NodeIdentity::Table {
                workbook: "dir/a:b c.xlsx".to_string(),
                name: "table1".to_string(),
            })
        );
        assert_eq!(
            parse_node_id(&external_node_id(&workbook_id, "Budget 2024.xlsx")),
            Some(NodeIdentity::ExternalWorkbook {
                workbook: "dir/a:b c.xlsx".to_string(),
                label: "budget 2024.xlsx".to_string(),
            })
        );
        assert_eq!(
            parse_node_id(&unresolved_node_id(&workbook_id, "dynamic:INDIRECT")),
            Some(NodeIdentity::Unresolved {
                workbook: "dir/a:b c.xlsx".to_string(),
                descriptor: "dynamic:INDIRECT".to_string(),
            })
        );
        // Malformed IDs are rejected rather than partially interpreted.
        assert_eq!(parse_node_id("cell:not-a-sheet"), None);
        assert_eq!(parse_node_id("workbook:%ZZ"), None);
        assert_eq!(parse_node_id(""), None);
    }

    #[test]
    fn graph_marks_resolved_and_unresolved_edges() {
        let limits = AnalysisLimits::default();
        let mut builder = GraphBuilder::new(100);
        let wb = GraphWorkbook::new(
            &mut builder,
            "book.xlsx",
            &[sheet("Inputs"), sheet("Calc")],
            &[DefinedName {
                name: "TaxRate".to_string(),
                definition: "'Inputs'!$A$1".to_string(),
            }],
        );
        let analysis = analyse_formula(
            "=Inputs!A1+Missing!B2+TaxRate+[Budget.xlsx]Sheet1!C3+Table1[Amount]",
            &limits,
        );
        let outcome = wb.add_formula(&mut builder, "Calc", "D1", &analysis);
        assert_eq!(outcome.named_ambiguous, 1);
        assert_eq!(outcome.missing_sheet_references, 1);
        assert_eq!(outcome.external_labels, vec!["Budget.xlsx".to_string()]);
        assert_eq!(outcome.external_node_ids.len(), 1);

        let (graph, truncated) = builder.finish();
        assert!(!truncated);
        assert!(
            graph
                .nodes
                .iter()
                .any(|node| { node.kind == GraphNodeKind::Cell && node.label == "Inputs!A1" })
        );
        assert!(graph.nodes.iter().any(|node| {
            node.kind == GraphNodeKind::Unresolved && node.label == "Unknown sheet: Missing!B2"
        }));
        assert!(
            graph
                .nodes
                .iter()
                .any(|node| { node.kind == GraphNodeKind::DefinedName && node.label == "TaxRate" })
        );
        assert!(graph.nodes.iter().any(|node| {
            node.kind == GraphNodeKind::ExternalWorkbook && node.label == "Budget.xlsx"
        }));
        assert!(
            graph
                .nodes
                .iter()
                .any(|node| { node.kind == GraphNodeKind::Table && node.label == "Table1" })
        );
        assert_eq!(
            graph
                .edges
                .iter()
                .filter(|edge| edge.resolution == Resolution::Unresolved)
                .count(),
            1
        );
        assert_eq!(
            graph
                .edges
                .iter()
                .filter(|edge| edge.resolution == Resolution::Ambiguous)
                .count(),
            2
        );
        assert!(graph.edges.iter().any(|edge| {
            edge.resolution == Resolution::Ambiguous
                && graph
                    .nodes
                    .iter()
                    .any(|node| node.id == edge.target && node.kind == GraphNodeKind::DefinedName)
        }));
    }

    #[test]
    fn graph_edge_limit_truncates_explicitly() {
        let limits = AnalysisLimits::default();
        let mut builder = GraphBuilder::new(1);
        let wb = GraphWorkbook::new(&mut builder, "book.xlsx", &[sheet("Sheet1")], &[]);
        // One edge is consumed by the sheet containment edge.
        let analysis = analyse_formula("=A1+B1", &limits);
        let outcome = wb.add_formula(&mut builder, "Sheet1", "C1", &analysis);
        assert!(outcome.related_nodes.is_empty());
        let (graph, truncated) = builder.finish();
        assert!(truncated);
        assert_eq!(graph.edges.len(), 1);
    }

    #[test]
    fn unresolved_formula_creates_an_explicit_unresolved_edge() {
        let limits = AnalysisLimits::default();
        let mut builder = GraphBuilder::new(10);
        let wb = GraphWorkbook::new(&mut builder, "book.xlsx", &[sheet("Sheet1")], &[]);
        let analysis = analyse_formula("=SUM(", &limits);
        let outcome = wb.add_formula(&mut builder, "Sheet1", "A1", &analysis);
        assert!(outcome.related_nodes.len() >= 2);
        let (graph, truncated) = builder.finish();
        assert!(!truncated);
        assert!(graph.edges.iter().any(|edge| {
            edge.kind == GraphEdgeKind::FormulaReference
                && edge.resolution == Resolution::Unresolved
        }));
    }
}
