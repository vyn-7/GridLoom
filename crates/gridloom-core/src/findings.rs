//! Versioned initial finding rules and their plain-language text.
//!
//! Rules operate only on facts extracted by the adapters. Evidence strings are
//! composed from safe counts, configured limits, normalized reference labels,
//! and parser-owned limitation text; raw formula text, defined-name formulas,
//! VBA source, and absolute paths are never included.

use crate::domain::{Confidence, Finding, FindingCategory, FindingLocation, Severity};
use crate::workbook::SheetVisibility;

/// A versioned finding rule identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub id: &'static str,
    pub version: u32,
    pub category: FindingCategory,
}

pub const FILE_UNSUPPORTED_FORMAT: Rule = Rule {
    id: "FILE.UNSUPPORTED_FORMAT",
    version: 1,
    category: FindingCategory::File,
};
pub const FILE_PARSE_FAILED: Rule = Rule {
    id: "FILE.PARSE_FAILED",
    version: 1,
    category: FindingCategory::File,
};
pub const FILE_RESOURCE_LIMIT: Rule = Rule {
    id: "FILE.RESOURCE_LIMIT",
    version: 1,
    category: FindingCategory::File,
};
pub const SHEET_HIDDEN: Rule = Rule {
    id: "SHEET.HIDDEN",
    version: 1,
    category: FindingCategory::Sheet,
};
pub const FORMULA_PARSE_UNRESOLVED: Rule = Rule {
    id: "FORMULA.PARSE_UNRESOLVED",
    version: 1,
    category: FindingCategory::Formula,
};
pub const LINK_EXTERNAL_REFERENCE: Rule = Rule {
    id: "LINK.EXTERNAL_REFERENCE",
    version: 1,
    category: FindingCategory::Link,
};
pub const LINK_TARGET_MISSING: Rule = Rule {
    id: "LINK.TARGET_MISSING",
    version: 1,
    category: FindingCategory::Link,
};
pub const VBA_PRESENT: Rule = Rule {
    id: "VBA.PRESENT",
    version: 1,
    category: FindingCategory::Vba,
};
pub const FORMULA_VOLATILE: Rule = Rule {
    id: "FORMULA.VOLATILE",
    version: 1,
    category: FindingCategory::Formula,
};
pub const FORMULA_UNBOUNDED_RANGE: Rule = Rule {
    id: "FORMULA.UNBOUNDED_RANGE",
    version: 1,
    category: FindingCategory::Formula,
};
pub const FORMULA_CIRCULAR: Rule = Rule {
    id: "FORMULA.CIRCULAR",
    version: 1,
    category: FindingCategory::Formula,
};
pub const ANALYSIS_FEATURE_UNINSPECTED: Rule = Rule {
    id: "ANALYSIS.FEATURE_UNINSPECTED",
    version: 1,
    category: FindingCategory::Analysis,
};

/// The rules implemented in this build, in catalogue order.
pub const IMPLEMENTED_RULES: &[Rule] = &[
    FILE_UNSUPPORTED_FORMAT,
    FILE_PARSE_FAILED,
    FILE_RESOURCE_LIMIT,
    SHEET_HIDDEN,
    FORMULA_PARSE_UNRESOLVED,
    LINK_EXTERNAL_REFERENCE,
    LINK_TARGET_MISSING,
    VBA_PRESENT,
    FORMULA_VOLATILE,
    FORMULA_UNBOUNDED_RANGE,
    FORMULA_CIRCULAR,
    ANALYSIS_FEATURE_UNINSPECTED,
];

/// Volatile formulas recompute on every edit; many of them on a large
/// sheet slow the live preview down.
pub fn formula_volatile(relative_path: &str, count: usize, functions: &[String]) -> Finding {
    make(
        FORMULA_VOLATILE,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "{count} volatile formula(s) use {}.",
            if functions.is_empty() {
                "volatile functions".to_string()
            } else {
                functions.join(", ")
            }
        ),
        "Volatile functions (NOW, TODAY, RAND, INDIRECT, OFFSET, ...) recalculate every time any cell changes.",
        "The editor re-evaluates them live under per-edit work caps; long volatile chains make large sheets slower.",
        vec!["Evaluation is bounded: the editor reports #WORK! instead of hanging.".to_string()],
        "Expected for live dates; review INDIRECT/OFFSET chains on large sheets.",
        vec![],
    )
}

/// Whole-column or whole-row references force evaluation over the grid's
/// full extent per use.
pub fn formula_unbounded_range(relative_path: &str, count: usize) -> Finding {
    make(
        FORMULA_UNBOUNDED_RANGE,
        Severity::Low,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!("{count} formula(s) reference whole columns or rows (for example A:A)."),
        "Whole-column and whole-row references make every lookup walk the grid's full extent.",
        "The editor evaluates them over its grid limit, so large sheets recalculate slower than needed.",
        vec!["Bounded to the editor's grid limit; memory use stays flat.".to_string()],
        "Constrain ranges to the used area for faster recalculation.",
        vec![],
    )
}

/// A formula whose own cell is inside its references never resolves.
pub fn formula_circular(relative_path: &str, cells: &[String]) -> Finding {
    make(
        FORMULA_CIRCULAR,
        Severity::Medium,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "{} circular formula(s), e.g. {}.",
            cells.len(),
            cells.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
        ),
        "A formula that references its own cell cannot resolve to a value.",
        "The editor shows #CYCLE! for these cells instead of iterating toward a solution.",
        vec![
            "Iterative calculation (Excel's circular-reference option) is not supported yet."
                .to_string(),
        ],
        "Break the cycle so the formula reads its inputs from other cells.",
        vec![],
    )
}

#[allow(clippy::too_many_arguments)]
fn make(
    rule: Rule,
    severity: Severity,
    confidence: Confidence,
    relative_path: Option<String>,
    location: Option<FindingLocation>,
    evidence: String,
    explanation: &str,
    why_it_matters: &str,
    limitations: Vec<String>,
    recommendation: &str,
    related_nodes: Vec<String>,
) -> Finding {
    Finding {
        rule_id: rule.id.to_string(),
        rule_version: rule.version,
        category: rule.category,
        severity,
        confidence,
        relative_path,
        location,
        evidence,
        explanation: explanation.to_string(),
        why_it_matters: why_it_matters.to_string(),
        limitations,
        recommendation: recommendation.to_string(),
        related_nodes,
    }
}

fn file_location(sheet: Option<&str>, cell: Option<&str>) -> Option<FindingLocation> {
    if sheet.is_none() && cell.is_none() {
        None
    } else {
        Some(FindingLocation {
            sheet: sheet.map(str::to_string),
            cell: cell.map(str::to_string),
            module: None,
        })
    }
}

pub fn unsupported_format(relative_path: &str, extension: &str) -> Finding {
    make(
        FILE_UNSUPPORTED_FORMAT,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!("File extension .{extension} is outside the supported .xlsx/.xlsm scope."),
        "This file looks like a spreadsheet format, but this build only inspects .xlsx and .xlsm workbooks. Its contents were not read.",
        "Formulas, sheets, links, or macros in this file are not represented in the report.",
        vec![
            "The file was not opened or parsed by the analysis engine.".to_string(),
            "Scope is based on the file extension; a misnamed file may be classified incorrectly."
                .to_string(),
        ],
        "If appropriate, export a copy to .xlsx and rescan. Keep the original file unchanged.",
        Vec::new(),
    )
}

pub fn parse_failed(relative_path: &str, evidence: &str) -> Finding {
    make(
        FILE_PARSE_FAILED,
        Severity::High,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        evidence.to_string(),
        "The file was found in the selected folder, but it could not be read or parsed as a workbook. It may be malformed, truncated, encrypted, or inaccessible.",
        "The workbook was not analysed, so missing findings for it do not mean it is clean.",
        vec![
            "The failure is confirmed, but its root cause is not determined.".to_string(),
            "No workbook structure or formulas from this file were inspected.".to_string(),
        ],
        "Try opening a copy in a trusted spreadsheet application to check whether the file is valid, encrypted, or damaged.",
        Vec::new(),
    )
}

pub fn resource_limit(relative_path: &str, evidence: &str) -> Finding {
    make(
        FILE_RESOURCE_LIMIT,
        Severity::Medium,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        evidence.to_string(),
        "A configured analysis limit was reached, so part or all of this file was not inspected. The limit keeps scanning bounded on large, complex, or hostile files.",
        "Some workbook structure may be missing from the report. Reaching a limit is a coverage warning, not proof of malice.",
        vec![
            "Content beyond the limit was not analysed.".to_string(),
            "The limit is fixed for this scan; it was not raised automatically.".to_string(),
        ],
        "Inspect a trusted copy manually if needed, and review whether the file's size or structure explains the limit.",
        Vec::new(),
    )
}

pub fn hidden_sheet(
    relative_path: &str,
    sheet: &str,
    visibility: SheetVisibility,
    related_nodes: Vec<String>,
) -> Finding {
    let state = match visibility {
        SheetVisibility::Visible => "visible",
        SheetVisibility::Hidden => "hidden",
        SheetVisibility::VeryHidden => "very hidden",
    };
    make(
        SHEET_HIDDEN,
        Severity::Low,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        file_location(Some(sheet), None),
        format!("Sheet visibility is set to {state}."),
        "The workbook marks this sheet as hidden, so it may not be visible during a normal review.",
        "Hidden sheets can contain inputs, formulas, or dependencies that are easy to overlook.",
        vec![
            "Visibility comes from workbook metadata and does not explain the sheet's purpose or content."
                .to_string(),
        ],
        "Unhide or inspect the sheet in a copy of the workbook to understand its role.",
        related_nodes,
    )
}

pub fn formula_unresolved(
    relative_path: &str,
    sheet: &str,
    cell: &str,
    related_nodes: Vec<String>,
) -> Finding {
    make(
        FORMULA_PARSE_UNRESOLVED,
        Severity::Medium,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        file_location(Some(sheet), Some(cell)),
        "Formula text could not be parsed into dependency references.".to_string(),
        "The formula parser did not understand this cell's syntax, so no dependency references were extracted from it.",
        "Dependencies feeding this cell may be missing from the dependency graph.",
        vec![
            "This is a parser coverage limitation, not proof that the formula is invalid in Excel."
                .to_string(),
            "Raw formula text is omitted from the report by default.".to_string(),
        ],
        "Review this formula in a copy of the original workbook and note any dependencies it needs.",
        related_nodes,
    )
}

pub fn external_reference(
    relative_path: &str,
    sheet: &str,
    cell: &str,
    labels: &[String],
    related_nodes: Vec<String>,
) -> Finding {
    let shown = if labels.is_empty() {
        "an external workbook or file".to_string()
    } else {
        labels.join(", ")
    };
    make(
        LINK_EXTERNAL_REFERENCE,
        Severity::Low,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        file_location(Some(sheet), Some(cell)),
        format!("Formula references an external workbook or file: {shown}."),
        "The formula points to a workbook or file outside this workbook. The scanner did not open, fetch, or verify that target.",
        "External links can be broken, point to locations unavailable on another machine, or depend on files that need separate review.",
        vec![
            "The external target was not accessed, resolved against the filesystem, or checked for existence."
                .to_string(),
            "External-link relationship parts are not inspected; only references in formula text are detected."
                .to_string(),
            "Full external paths are omitted from the report.".to_string(),
        ],
        "Review the link target in a spreadsheet application and confirm whether the dependency is still needed.",
        related_nodes,
    )
}

/// A named external-link target that is absent from the scanned folder.
///
/// Confidence is Confirmed for the *absence within the scanned set* only; the
/// target may exist on another drive or machine, which the limitations state.
pub fn link_target_missing(
    relative_path: &str,
    target_label: &str,
    related_nodes: Vec<String>,
) -> Finding {
    make(
        LINK_TARGET_MISSING,
        Severity::Medium,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "Formulas reference the external workbook \"{target_label}\", but no file with that name was found in the scanned folder."
        ),
        "The workbook depends on another file that is not next to it in the scanned folder. Opening the workbook elsewhere, or after the linked file moves, will show broken-link errors or stale values.",
        "External dependencies are a common source of silent data loss during handoffs: values keep displaying, but they stopped updating when the link broke.",
        vec![
            "The target was confirmed absent only from the scanned folder; it may exist elsewhere on disk or on a network drive.".to_string(),
            "The scanner did not open or fetch the target, and opaque relationship tokens (for example [1]) cannot be checked at all.".to_string(),
        ],
        "Locate the linked workbook and place it in the folder, or update the formulas to remove the dependency before relying on the values.",
        related_nodes,
    )
}

pub fn vba_present(
    relative_path: &str,
    module_count: usize,
    related_nodes: Vec<String>,
) -> Finding {
    make(
        VBA_PRESENT,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!("Workbook contains a VBA project with {module_count} module(s)."),
        "A VBA project is present in this workbook. Presence alone is not malicious or an error.",
        "Macros can implement business logic or side effects that are outside static structure analysis.",
        vec![
            "VBA source code and declared references were not inspected; only module names are listed."
                .to_string(),
            "No macro was executed.".to_string(),
        ],
        "Review the macro source in a trusted environment if its behavior matters.",
        related_nodes,
    )
}

pub fn feature_partial_formulas(
    relative_path: &str,
    count: usize,
    limitations: &[String],
) -> Finding {
    let mut notes = vec![
        "Graph edges include only references the parser could extract statically.".to_string(),
    ];
    notes.extend(limitations.iter().cloned());
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Low,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "{count} formula cell(s) use constructs whose dependencies cannot be fully resolved statically."
        ),
        "Dynamic or local-binding formula constructs can depend on runtime values, so their final targets are not fully mapped.",
        "The dependency graph may be missing relationships for these formulas.",
        notes,
        "Review formulas that use dynamic references or local names in a copy of the workbook.",
        Vec::new(),
    )
}

pub fn feature_named_references(
    relative_path: &str,
    ambiguous: usize,
    unresolved: usize,
) -> Finding {
    let total = ambiguous + unresolved;
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Low,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "{total} named reference(s) could not be fully resolved ({ambiguous} ambiguous against defined names, {unresolved} with no matching defined name)."
        ),
        "Named references could be workbook-level names, sheet-scoped names, or local LET/LAMBDA bindings. The reader does not expose enough scope information to decide.",
        "Named references in the dependency graph are marked unresolved or ambiguous rather than guessed.",
        vec![
            "Defined-name scope (workbook vs sheet) is not available from the reader.".to_string(),
            "Local LET/LAMBDA names can appear as named references in parsed formulas.".to_string(),
        ],
        "Review named references and defined names in a copy of the workbook if the dependency matters.",
        Vec::new(),
    )
}

pub fn feature_missing_sheet_references(relative_path: &str, count: usize) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Low,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!("{count} reference(s) point to a sheet not present in the parsed workbook."),
        "The parser extracted the reference, but the target sheet name was not found in the workbook's sheet list.",
        "The target might be missing, renamed, malformed, or represented differently by the reader; its dependencies are not mapped to a sheet node.",
        vec![
            "The missing target was not guessed or created as a real sheet.".to_string(),
            "Unresolved edges remain visible in the dependency graph.".to_string(),
        ],
        "Check the referenced sheet name in a copy of the workbook.",
        Vec::new(),
    )
}

pub fn feature_sheet_formulas_unreadable(
    relative_path: &str,
    sheet: &str,
    related_nodes: Vec<String>,
) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Low,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        file_location(Some(sheet), None),
        "Formulas on this sheet could not be read by the parser.".to_string(),
        "The workbook opened, but the formula table for this sheet could not be extracted.",
        "Formula dependencies and unresolved-formula findings for this sheet may be missing.",
        vec![
            "Only this sheet's formulas were affected; other metadata may still be present."
                .to_string(),
        ],
        "Check the sheet in a copy of the workbook and review formulas manually if needed.",
        related_nodes,
    )
}

pub fn feature_vba_unreadable(relative_path: &str) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Low,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        "A VBA project entry was present but could not be read as a VBA project.".to_string(),
        "The archive or reader reported a VBA project entry, but its structure could not be parsed.",
        "VBA presence, module names, and macro-related review items may be missing for this file.",
        vec![
            "VBA source code and declared references were not inspected.".to_string(),
            "No macro was executed.".to_string(),
        ],
        "Inspect the workbook's macro project in a trusted environment if needed.",
        Vec::new(),
    )
}

pub fn feature_conditional_formatting(relative_path: &str, count: usize) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "{count} conditional formatting rule(s) are present. Their rules were not evaluated."
        ),
        "Conditional formatting is present; its rules were not evaluated. The scanner counts cfRule elements in worksheet XML but does not apply, validate, or interpret any rule.",
        "Formatting rules can highlight or hide patterns in cells during review. A static formula scan does not explain why those cells were emphasized.",
        vec![
            "Rules were counted from worksheet XML; their priorities, ranges, formulas, and effects were not evaluated."
                .to_string(),
            "Cell values and cached results were not inspected.".to_string(),
        ],
        "Review conditional formatting in a copy of the workbook if the highlighted cells matter.",
        Vec::new(),
    )
}

pub fn feature_data_validations(relative_path: &str, count: usize) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!("{count} data validation(s) are present. Their conditions were not evaluated."),
        "Data validations are present; their conditions were not evaluated. The scanner counts dataValidation elements in worksheet XML but does not check any cell against them.",
        "Input restrictions that look enforced in a spreadsheet application are not verified here, and cell values are not read against them.",
        vec![
            "Validation types, ranges, lists, and error behaviour were not evaluated.".to_string(),
            "Cell values were not inspected or checked against the validations.".to_string(),
        ],
        "Review data validations in a copy of the workbook if input restrictions matter.",
        Vec::new(),
    )
}

pub fn feature_tables(relative_path: &str, count: usize) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "{count} worksheet table part(s) are present. Their definitions were not validated."
        ),
        "Worksheet tables (ListObject parts) are present in the package. The scanner counts the parts but does not validate their definitions.",
        "Structured references are mapped by table name and marked ambiguous in the dependency graph, so table-based dependencies are not fully resolved.",
        vec![
            "Table definitions, columns, and ranges were not validated against the worksheets.".to_string(),
            "Presence of a table part is confirmed; whether any formula uses it is reported separately in the graph.".to_string(),
        ],
        "Review table definitions in a copy of the workbook if structured references matter.",
        Vec::new(),
    )
}

pub fn feature_pivot_caches(relative_path: &str, count: usize) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "{count} pivot cache definition(s) are present. Cached pivot data was not inspected or refreshed."
        ),
        "Pivot cache definitions are present in the package. The scanner does not inspect cached pivot records and never refreshes them.",
        "Pivot results displayed from a cache can be stale relative to their source data, and that freshness is not checked here.",
        vec![
            "Only pivot cache definition parts were counted; cached records and pivot tables were not inspected."
                .to_string(),
            "No recalculation was performed.".to_string(),
        ],
        "Refresh and review pivot tables in a copy of the workbook if their current values matter.",
        Vec::new(),
    )
}

pub fn feature_merged_cells(relative_path: &str, count: usize) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!("{count} merged cell range(s) are present. The merged ranges were counted, not interpreted."),
        "Merged cells are present; the merged ranges were counted, not interpreted. The scanner counts mergeCell elements in worksheet XML but does not use them to interpret values or references.",
        "Merged ranges change which cell anchors a value and can make row-and-column review misleading.",
        vec![
            "Merged ranges were counted from worksheet XML; their anchors and contents were not interpreted."
                .to_string(),
            "Cell values were not inspected.".to_string(),
        ],
        "Review merged ranges in a copy of the workbook if cell layout matters.",
        Vec::new(),
    )
}

pub fn feature_comments(relative_path: &str) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        "Comment parts are present. Comment content was not read.".to_string(),
        "Comment parts are present in the package. The scanner only notes their presence from part names; comment text, authors, and threads were not read.",
        "Reviewer notes in comments may contain explanations or warnings that this report does not show.",
        vec![
            "Comment content was not read, extracted, or reported.".to_string(),
            "Absence of comment parts in this inventory does not prove a workbook has no annotations elsewhere.".to_string(),
        ],
        "Read comments in a copy of the workbook if reviewer notes matter.",
        Vec::new(),
    )
}

pub fn feature_drawing_parts(
    relative_path: &str,
    charts_count: usize,
    images_count: usize,
    drawings_count: usize,
) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Info,
        Confidence::Confirmed,
        Some(relative_path.to_string()),
        None,
        format!(
            "Chart parts: {charts_count}. Image parts: {images_count}. Drawing parts: {drawings_count}. Their contents were not inspected."
        ),
        "Chart, image, or drawing parts are present in the package. The scanner counts the parts but does not inspect what they display.",
        "Values presented only in charts or drawings are not represented in cell or formula findings, so a missing finding here is not proof that the workbook shows nothing extra.",
        vec![
            "Part contents were not parsed or read; only part counts are reported.".to_string(),
            "Chart data ranges may point at worksheet cells, but those links are not resolved by this inventory.".to_string(),
        ],
        "Review charts and drawings in a copy of the workbook if what they display matters.",
        Vec::new(),
    )
}

pub fn feature_graph_truncated(limit: usize) -> Finding {
    make(
        ANALYSIS_FEATURE_UNINSPECTED,
        Severity::Low,
        Confidence::Confirmed,
        None,
        None,
        format!(
            "Dependency graph edge limit of {limit} was reached; additional references were not recorded."
        ),
        "The scan stopped adding graph edges after the configured safety limit.",
        "The dependency graph is incomplete for at least one workbook.",
        vec![
            "Edges after the limit were not recorded or counted.".to_string(),
            "Per-file formula counts are separate from graph edge counts and may still be complete."
                .to_string(),
        ],
        "Inspect dependency details in the workbook or scan a narrower folder if the full graph matters.",
        Vec::new(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implemented_rules_have_unique_versioned_ids() {
        let mut seen = std::collections::HashSet::new();
        for rule in IMPLEMENTED_RULES {
            assert!(seen.insert(rule.id), "duplicate rule id {}", rule.id);
            assert!(rule.version >= 1);
        }
        assert_eq!(seen.len(), 12);
    }

    #[test]
    fn rule_constructors_set_rule_identity_and_location() {
        let finding = hidden_sheet(
            "book.xlsx",
            "Secret",
            SheetVisibility::VeryHidden,
            vec!["sheet:id".to_string()],
        );
        assert_eq!(finding.rule_id, "SHEET.HIDDEN");
        assert_eq!(finding.rule_version, 1);
        assert_eq!(finding.category, FindingCategory::Sheet);
        assert_eq!(finding.severity, Severity::Low);
        assert_eq!(finding.confidence, Confidence::Confirmed);
        assert_eq!(
            finding
                .location
                .as_ref()
                .and_then(|loc| loc.sheet.as_deref()),
            Some("Secret")
        );
        assert!(finding.evidence.contains("very hidden"));
        assert_eq!(finding.related_nodes, vec!["sheet:id".to_string()]);
    }

    #[test]
    fn feature_presence_findings_are_info_without_certainty_claims() {
        let finding = feature_conditional_formatting("book.xlsx", 3);
        assert_eq!(finding.rule_id, "ANALYSIS.FEATURE_UNINSPECTED");
        assert_eq!(finding.severity, Severity::Info);
        assert_eq!(finding.confidence, Confidence::Confirmed);
        assert!(
            finding
                .evidence
                .contains("3 conditional formatting rule(s)")
        );
        assert!(finding.evidence.contains("not evaluated"));
        assert!(finding.explanation.contains("not evaluated"));

        let comments = feature_comments("book.xlsx");
        assert_eq!(comments.severity, Severity::Info);
        assert!(comments.evidence.contains("not read"));

        let drawings = feature_drawing_parts("book.xlsx", 1, 2, 3);
        assert!(drawings.evidence.contains("Chart parts: 1"));
        assert!(drawings.why_it_matters.contains("not proof"));
    }
}
