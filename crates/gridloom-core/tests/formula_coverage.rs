//! Formula coverage matrix as executable tests.
//!
//! Each test maps to a row in `docs/15_FORMULA_COVERAGE_MATRIX.md`. Statuses
//! describe what was observed with formualizer-parse 4.4.1 and are not claims
//! of complete Excel compatibility.

use gridloom_core::formula::{ExtractedReference, FormulaStatus, analyse_formula};
use gridloom_core::limits::AnalysisLimits;

fn analyse(text: &str) -> gridloom_core::formula::FormulaAnalysis {
    analyse_formula(text, &AnalysisLimits::default())
}

fn cells(analysis: &gridloom_core::formula::FormulaAnalysis) -> Vec<(Option<String>, u32, u32)> {
    analysis
        .references
        .iter()
        .filter_map(|reference| match reference {
            ExtractedReference::Cell {
                sheet, row, column, ..
            } => Some((sheet.clone(), *row, *column)),
            _ => None,
        })
        .collect()
}

#[test]
fn a1_cell_references_are_supported() {
    let result = analyse("=A1+B1");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(cells(&result), vec![(None, 1, 1), (None, 1, 2)]);
    assert!(result.limitations.is_empty());
    assert!(result.error.is_none());
}

#[test]
fn formulas_without_leading_equals_are_accepted() {
    // calamine returns OOXML formula text without the "=" prefix.
    let result = analyse("A1+B1");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(cells(&result), vec![(None, 1, 1), (None, 1, 2)]);
}

#[test]
fn range_references_carry_sheet_and_bounds() {
    let result = analyse("=SUM(Sheet1!A1:A10)");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(
        result.references,
        vec![ExtractedReference::Range {
            sheet: Some("Sheet1".to_string()),
            start_row: Some(1),
            start_column: Some(1),
            end_row: Some(10),
            end_column: Some(1),
        }]
    );
}

#[test]
fn quoted_sheet_names_are_unescaped() {
    let result = analyse("='My Data'!B2");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(cells(&result), vec![(Some("My Data".to_string()), 2, 2)]);

    let result = analyse("=SUM('Sheet name with ''quote'''!A1)");
    assert_eq!(
        cells(&result),
        vec![(Some("Sheet name with 'quote'".to_string()), 1, 1)]
    );
}

#[test]
fn absolute_and_mixed_references_preserve_flags() {
    let result = analyse("=$A$1+A$2+$B3");
    assert_eq!(result.status, FormulaStatus::Supported);
    let expected = vec![(true, true, 1, 1), (true, false, 2, 1), (false, true, 3, 2)];
    let actual: Vec<(bool, bool, u32, u32)> = result
        .references
        .iter()
        .map(|reference| match reference {
            ExtractedReference::Cell {
                row,
                column,
                absolute_row,
                absolute_column,
                ..
            } => (*absolute_row, *absolute_column, *row, *column),
            other => panic!("expected cell reference, got {other:?}"),
        })
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn whole_column_and_row_ranges_are_supported() {
    let result = analyse("=SUM(A:A)");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(
        result.references,
        vec![ExtractedReference::Range {
            sheet: None,
            start_row: None,
            start_column: Some(1),
            end_row: None,
            end_column: Some(1),
        }]
    );

    let result = analyse("=SUM(1:1)");
    assert_eq!(
        result.references,
        vec![ExtractedReference::Range {
            sheet: None,
            start_row: Some(1),
            start_column: None,
            end_row: Some(1),
            end_column: None,
        }]
    );
}

#[test]
fn three_dimensional_references_are_supported() {
    let result = analyse("=SUM(Inputs:Summary!A1)");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(
        result.references,
        vec![ExtractedReference::Cell3D {
            sheet_first: "Inputs".to_string(),
            sheet_last: "Summary".to_string(),
            row: 1,
            column: 1,
        }]
    );

    let result = analyse("=SUM(Inputs:Summary!A1:B2)");
    assert_eq!(
        result.references,
        vec![ExtractedReference::Range3D {
            sheet_first: "Inputs".to_string(),
            sheet_last: "Summary".to_string(),
            start_row: Some(1),
            start_column: Some(1),
            end_row: Some(2),
            end_column: Some(2),
        }]
    );
}

#[test]
fn defined_names_are_extracted_as_named_references() {
    let result = analyse("=TaxRate*100");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(
        result.references,
        vec![ExtractedReference::NamedReference {
            name: "TaxRate".to_string(),
        }]
    );
}

#[test]
fn external_workbook_references_are_extracted() {
    let result = analyse("='[Budget2024.xlsx]Sheet1'!A1");
    assert_eq!(result.status, FormulaStatus::Supported);
    match &result.references[0] {
        ExtractedReference::External { book, sheet, raw } => {
            assert_eq!(book, "[Budget2024.xlsx]");
            assert_eq!(sheet, "Sheet1");
            assert!(raw.contains("Budget2024.xlsx"));
        }
        other => panic!("expected external reference, got {other:?}"),
    }
}

#[test]
fn numeric_external_references_are_extracted() {
    let result = analyse("=[1]Sheet1!B2");
    assert_eq!(result.status, FormulaStatus::Supported);
    match &result.references[0] {
        ExtractedReference::External { book, sheet, .. } => {
            assert_eq!(book, "[1]");
            assert_eq!(sheet, "Sheet1");
        }
        other => panic!("expected external reference, got {other:?}"),
    }
}

#[test]
fn external_paths_are_kept_but_never_fetched() {
    // Parsing is passive. No network or filesystem access happens here; the
    // raw reference is retained in memory and must be redacted in reports.
    let result = analyse("=SUM('C:\\dir\\[Book.xlsx]Sheet1'!A1)");
    assert_eq!(result.status, FormulaStatus::Supported);
    match &result.references[0] {
        ExtractedReference::External { book, .. } => {
            assert!(book.contains("C:\\dir\\[Book.xlsx]"));
        }
        other => panic!("expected external reference, got {other:?}"),
    }

    let result = analyse("=SUM('http://example.invalid/[Book.xlsx]Sheet1'!A1)");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert!(
        result.limitations.is_empty(),
        "URL references are parsed as data, not as a limitation"
    );
}

#[test]
fn structured_references_are_extracted() {
    let result = analyse("=SUM(Table1[Amount])");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(
        result.references,
        vec![ExtractedReference::Table {
            name: "Table1".to_string(),
            specifier: Some("Amount".to_string()),
        }]
    );

    let result = analyse("=Table1[[#Headers],[Amount]]");
    match &result.references[0] {
        ExtractedReference::Table { name, specifier } => {
            assert_eq!(name, "Table1");
            let specifier = specifier.as_deref().expect("specifier");
            assert!(specifier.contains("#Headers"));
            assert!(specifier.contains("Amount"));
        }
        other => panic!("expected table reference, got {other:?}"),
    }
}

#[test]
fn indirect_is_partial_with_unresolved_target() {
    let result = analyse("=INDIRECT(\"A\"&B1)");
    assert_eq!(result.status, FormulaStatus::Partial);
    // B1 is a genuine input dependency of the formula; the indirect target is
    // not invented.
    assert_eq!(cells(&result), vec![(None, 1, 2)]);
    assert!(
        result.limitations.iter().any(|l| l.contains("INDIRECT")),
        "limitations should name INDIRECT: {:?}",
        result.limitations
    );
}

#[test]
fn indirect_with_literal_target_is_still_partial() {
    // The parser does not resolve INDIRECT targets even when the argument is a
    // literal string, so the adapter must not invent the dependency.
    let result = analyse("=INDIRECT(\"Sheet1!A1\")");
    assert_eq!(result.status, FormulaStatus::Partial);
    assert!(result.references.is_empty());
}

#[test]
fn offset_and_choose_are_partial() {
    let offset = analyse("=OFFSET(A1,1,0)");
    assert_eq!(offset.status, FormulaStatus::Partial);
    assert_eq!(cells(&offset), vec![(None, 1, 1)]);
    assert!(offset.limitations.iter().any(|l| l.contains("OFFSET")));

    let choose = analyse("=CHOOSE(B1,A1,A2)");
    assert_eq!(choose.status, FormulaStatus::Partial);
    assert_eq!(
        cells(&choose),
        vec![(None, 1, 2), (None, 1, 1), (None, 2, 1)]
    );
    assert!(choose.limitations.iter().any(|l| l.contains("CHOOSE")));
}

#[test]
fn let_and_lambda_local_names_are_partial() {
    let result = analyse("=LET(x,A1,x+1)");
    assert_eq!(result.status, FormulaStatus::Partial);
    // "x" is a local binding, not a workbook defined name. It is reported as a
    // named reference with an explicit limitation instead of being resolved.
    assert_eq!(
        result.references,
        vec![
            ExtractedReference::NamedReference {
                name: "x".to_string(),
            },
            ExtractedReference::Cell {
                sheet: None,
                row: 1,
                column: 1,
                absolute_row: false,
                absolute_column: false,
            },
            ExtractedReference::NamedReference {
                name: "x".to_string(),
            },
        ]
    );
    assert!(result.limitations.iter().any(|l| l.contains("LET")));
}

#[test]
fn spill_references_are_partial() {
    let result = analyse("=A1#");
    assert_eq!(result.status, FormulaStatus::Partial);
    assert_eq!(cells(&result), vec![(None, 1, 1)]);
    assert!(result.limitations.iter().any(|l| l.contains("spill")));
}

#[test]
fn malformed_formula_is_unresolved_not_guessed() {
    for text in ["=A1+", "=SUM(", "=1+"] {
        let result = analyse(text);
        assert_eq!(result.status, FormulaStatus::Unresolved, "{text}");
        assert!(result.references.is_empty(), "{text}");
        assert!(result.error.is_some(), "{text}");
        assert!(!result.limitations.is_empty(), "{text}");
    }
}

#[test]
fn empty_formula_text_is_unresolved() {
    let result = analyse("");
    assert_eq!(result.status, FormulaStatus::Unresolved);
    assert!(result.references.is_empty());
}

#[test]
fn formula_over_length_limit_is_unresolved() {
    let limits = AnalysisLimits {
        max_formula_chars: 3,
        ..AnalysisLimits::default()
    };
    let result = analyse_formula("=A1+B1", &limits);
    assert_eq!(result.status, FormulaStatus::Unresolved);
    assert!(result.references.is_empty());
    assert!(
        result
            .error
            .as_deref()
            .is_some_and(|e| e.contains("above the 3 limit"))
    );
}

#[test]
fn literal_only_formula_has_no_references() {
    let result = analyse("=1+2");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert!(result.references.is_empty());
}

#[test]
fn lowercase_and_future_functions_are_parsed() {
    let result = analyse("=sum(a1:b2)");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(
        result.references,
        vec![ExtractedReference::Range {
            sheet: None,
            start_row: Some(1),
            start_column: Some(1),
            end_row: Some(2),
            end_column: Some(2),
        }]
    );

    let result = analyse("=_xlfn.XLOOKUP(A1,B:B,C:C)");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert_eq!(result.references.len(), 3);
}

#[test]
fn union_and_intersection_operators_are_supported() {
    let union = analyse("=SUM((A1,B2))");
    assert_eq!(union.status, FormulaStatus::Supported);
    assert_eq!(cells(&union), vec![(None, 1, 1), (None, 2, 2)]);

    let intersection = analyse("=SUM(A1 B2)");
    assert_eq!(intersection.status, FormulaStatus::Supported);
    assert_eq!(cells(&intersection), vec![(None, 1, 1), (None, 2, 2)]);
}

#[test]
fn array_constants_are_supported_without_references() {
    let result = analyse("=SUM({1,2;3,4})");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert!(result.references.is_empty());
}

#[test]
fn semicolon_argument_separators_are_rejected() {
    // Stored OOXML formulas use commas; Excel translates locale separators on
    // save. A semicolon-separated formula is reported unresolved rather than
    // guessed at.
    let result = analyse("=SUM(A1;A2)");
    assert_eq!(result.status, FormulaStatus::Unresolved);
    assert!(result.error.is_some());
}

#[test]
fn deleted_reference_errors_are_not_dependencies() {
    let result = analyse("=SUM(#REF!)");
    assert_eq!(result.status, FormulaStatus::Supported);
    assert!(result.references.is_empty());
}
