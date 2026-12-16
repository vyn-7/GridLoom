//! Integration tests for the calamine workbook adapter.
//!
//! All fixtures are synthetic and committed under `fixtures/`. Tests read them
//! read-only and verify byte-identical contents before and after inspection.

use std::fs;
use std::path::{Path, PathBuf};

use gridloom_core::limits::AnalysisLimits;
use gridloom_core::workbook::{
    CellAddress, ExtractionWarning, SheetKind, SheetVisibility, SourceFormat, WorkbookError,
    inspect_workbook,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

fn inspect(name: &str) -> gridloom_core::workbook::WorkbookInspection {
    inspect_workbook(&fixture(name), &AnalysisLimits::default())
        .unwrap_or_else(|err| panic!("fixture {name} should inspect: {err}"))
}

#[test]
fn simple_workbook_extracts_sheets_and_formulas() {
    let result = inspect("simple.xlsx");
    assert_eq!(result.format, SourceFormat::Xlsx);
    assert_eq!(result.sheets.len(), 1);
    assert_eq!(result.sheets[0].name, "Sheet1");
    assert_eq!(result.sheets[0].kind, SheetKind::WorkSheet);
    assert_eq!(result.sheets[0].visibility, SheetVisibility::Visible);
    assert_eq!(result.sheets[0].formula_count, 3);
    assert_eq!(result.formula_count(), 3);
    assert!(result.defined_names.is_empty());
    assert!(result.vba.is_none());
    assert!(result.warnings.is_empty());

    let labels: Vec<(String, String)> = result
        .formulas
        .iter()
        .map(|f| (f.sheet.clone(), f.address.a1()))
        .collect();
    assert_eq!(
        labels,
        vec![
            ("Sheet1".to_string(), "C1".to_string()),
            ("Sheet1".to_string(), "C2".to_string()),
            ("Sheet1".to_string(), "C3".to_string()),
        ]
    );
    assert_eq!(result.formulas[0].formula, "A1+B1");
    assert_eq!(result.formulas[1].formula, "SUM(A1:B2)");
    assert_eq!(result.formulas[2].formula, "C1*2");
}

#[test]
fn cell_address_formats_like_spreadsheets() {
    let cases = [
        (1, 1, "A", "A1"),
        (12, 2, "B", "B12"),
        (1, 26, "Z", "Z1"),
        (1, 27, "AA", "AA1"),
        (100, 52, "AZ", "AZ100"),
    ];
    for (row, column, letters, a1) in cases {
        let address = CellAddress { row, column };
        assert_eq!(address.column_letters(), letters);
        assert_eq!(address.a1(), a1);
    }
}

#[test]
fn multi_sheet_reports_visibility_and_cross_sheet_formulas() {
    let result = inspect("multi_sheet.xlsx");
    let names: Vec<&str> = result.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Inputs",
            "My Data",
            "Calc",
            "Summary",
            "Hidden Sheet",
            "Very Hidden",
        ]
    );

    let visibility: Vec<SheetVisibility> = result.sheets.iter().map(|s| s.visibility).collect();
    assert_eq!(
        visibility,
        vec![
            SheetVisibility::Visible,
            SheetVisibility::Visible,
            SheetVisibility::Visible,
            SheetVisibility::Visible,
            SheetVisibility::Hidden,
            SheetVisibility::VeryHidden,
        ]
    );
    assert_eq!(result.hidden_sheet_count(), 2);

    let calc = result
        .sheets
        .iter()
        .find(|s| s.name == "Calc")
        .expect("Calc sheet");
    assert_eq!(calc.formula_count, 6);

    let formulas: Vec<&str> = result
        .formulas
        .iter()
        .filter(|f| f.sheet == "Calc")
        .map(|f| f.formula.as_str())
        .collect();
    assert_eq!(
        formulas,
        vec![
            "Inputs!A1",
            "SUM(Inputs!A1:A2)",
            "'My Data'!B2",
            "$A$1",
            "A$1+$A2",
            "SUM(Inputs:Summary!A1)",
        ]
    );
}

#[test]
fn defined_names_are_exposed_without_scope_information() {
    let result = inspect("defined_names.xlsx");
    let names: Vec<(&str, &str)> = result
        .defined_names
        .iter()
        .map(|n| (n.name.as_str(), n.definition.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("TaxRate", "'Sheet1'!$B$1"),
            ("SalesData", "'Sheet1'!$A$1:$A$5"),
            ("ConstantName", "42"),
            // Sheet-scoped name: calamine exposes the definition but not the
            // localSheetId, so scope is documented as a limitation.
            ("LocalOnly", "'Sheet1'!$A$1"),
        ]
    );
}

#[test]
fn external_reference_formula_text_is_preserved() {
    let result = inspect("external_refs.xlsx");
    let formulas: Vec<&str> = result.formulas.iter().map(|f| f.formula.as_str()).collect();
    assert_eq!(
        formulas,
        vec![
            "'[Budget2024.xlsx]Sheet1'!A1",
            "[1]Sheet1!B2",
            "SUM([2]Data!C1:C5)",
        ]
    );
}

#[test]
fn vba_project_names_are_read_without_running_macros() {
    let result = inspect("vba.xlsm");
    assert_eq!(result.format, SourceFormat::Xlsm);
    assert_eq!(result.sheets.len(), 3);
    let vba = result.vba.as_ref().expect("VBA project should be detected");
    assert!(
        vba.module_names.contains(&"testVBA".to_string()),
        "expected testVBA module, got {:?}",
        vba.module_names
    );
    assert!(
        vba.module_names.contains(&"ThisWorkbook".to_string()),
        "expected ThisWorkbook module, got {:?}",
        vba.module_names
    );
    assert_eq!(vba.module_count, vba.module_names.len());
}

#[test]
fn shared_formulas_are_expanded_by_the_reader() {
    let result = inspect("shared_formula.xlsx");
    let formulas: Vec<(String, String)> = result
        .formulas
        .iter()
        .map(|f| (f.address.a1(), f.formula.clone()))
        .collect();
    // calamine 0.40 translates the shared-formula master into each cell's
    // adjusted formula. This is recorded in the coverage matrix.
    assert_eq!(
        formulas,
        vec![
            ("A2".to_string(), "A1+B1".to_string()),
            ("A3".to_string(), "A2+B2".to_string()),
        ]
    );
}

#[test]
fn values_only_workbook_has_no_formulas() {
    let result = inspect("no_formulas.xlsx");
    assert_eq!(result.sheets.len(), 1);
    assert_eq!(result.formula_count(), 0);
}

#[test]
fn workbook_controlled_strings_remain_plain_data() {
    let result = inspect("evil_strings.xlsx");
    assert_eq!(result.sheets[0].name, "<script>alert(1)</script>");
    // The =HYPERLINK(...) looking string is a text cell, not a formula cell,
    // so the formula extractor never sees it as formula text.
    assert_eq!(result.formula_count(), 0);
}

#[test]
fn malformed_package_returns_read_error() {
    let err = inspect_workbook(&fixture("malformed.xlsx"), &AnalysisLimits::default())
        .expect_err("malformed fixture must fail");
    assert!(
        matches!(err, WorkbookError::ReadFailed { .. }),
        "expected ReadFailed, got {err:?}"
    );
}

#[test]
fn truncated_package_returns_read_error() {
    let err = inspect_workbook(&fixture("truncated.xlsx"), &AnalysisLimits::default())
        .expect_err("truncated fixture must fail");
    assert!(
        matches!(err, WorkbookError::ReadFailed { .. }),
        "expected ReadFailed, got {err:?}"
    );
}

#[test]
fn unsupported_extension_is_rejected_before_reading() {
    let err = inspect_workbook(Path::new("missing.ods"), &AnalysisLimits::default())
        .expect_err("unsupported extension must fail");
    assert!(
        matches!(err, WorkbookError::UnsupportedFormat { .. }),
        "expected UnsupportedFormat, got {err:?}"
    );
}

#[test]
fn oversized_file_is_rejected_before_parsing() {
    let dir = std::env::temp_dir().join(format!("gridloom-oversize-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("big.xlsx");
    let file = fs::File::create(&path).expect("create file");
    let limits = AnalysisLimits {
        max_file_bytes: 1024,
        ..AnalysisLimits::default()
    };
    file.set_len(limits.max_file_bytes + 1)
        .expect("sparse file length");

    let err = inspect_workbook(&path, &limits).expect_err("oversized file must fail");
    match err {
        WorkbookError::FileTooLarge {
            size_bytes,
            limit_bytes,
        } => {
            assert_eq!(size_bytes, 1025);
            assert_eq!(limit_bytes, 1024);
        }
        other => panic!("expected FileTooLarge, got {other:?}"),
    }
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn source_bytes_are_unchanged_after_inspection() {
    for name in [
        "simple.xlsx",
        "multi_sheet.xlsx",
        "defined_names.xlsx",
        "external_refs.xlsx",
        "dynamic.xlsx",
        "structured.xlsx",
        "shared_formula.xlsx",
        "no_formulas.xlsx",
        "evil_strings.xlsx",
        "vba.xlsm",
    ] {
        let path = fixture(name);
        let before = fs::read(&path).expect("read fixture before");
        let _ = inspect(name);
        let after = fs::read(&path).expect("read fixture after");
        assert_eq!(before, after, "fixture {name} changed during inspection");
    }
}

#[test]
fn formula_limit_is_reported_and_truncates_predictably() {
    let limits = AnalysisLimits {
        max_formulas: 2,
        ..AnalysisLimits::default()
    };
    let result = inspect_workbook(&fixture("simple.xlsx"), &limits).expect("inspect");
    assert_eq!(result.formulas.len(), 2);
    assert!(
        result
            .warnings
            .iter()
            .any(|w| matches!(w, ExtractionWarning::FormulasTruncated { limit: 2 })),
        "expected FormulasTruncated warning, got {:?}",
        result.warnings
    );
}

#[test]
fn formula_length_limit_drops_text_and_keeps_location() {
    let limits = AnalysisLimits {
        max_formula_chars: 3,
        ..AnalysisLimits::default()
    };
    let result = inspect_workbook(&fixture("simple.xlsx"), &limits).expect("inspect");
    // "C1*2" is exactly 4 characters; all three fixture formulas exceed 3.
    assert_eq!(result.formulas.len(), 0);
    let too_long: Vec<&ExtractionWarning> = result
        .warnings
        .iter()
        .filter(|w| matches!(w, ExtractionWarning::FormulaTooLong { .. }))
        .collect();
    assert_eq!(too_long.len(), 3);
}
