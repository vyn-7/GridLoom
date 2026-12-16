# Formula Coverage Matrix

- **Parser:** `formualizer-parse` 4.4.1, parsing features only (no evaluation,
  no mutation).
- **Workbook reader:** `calamine` 0.40.0.
- **Adapter:** `crates/gridloom-core/src/formula.rs`.
- **Executable tests:** `crates/gridloom-core/tests/formula_coverage.rs`.
- **Date verified:** 2026-12-16.

Status meanings:

- **supported** — parsed and references extracted as expected in the test.
- **partial** — parsed, but a construct means extracted dependencies may be
  incomplete; the limitation is explicit in the result.
- **unresolved** — not parsed; no dependency mapping is produced.
- **unsupported** — deliberately out of scope for the current build.

| # | Syntax / feature | Test | Expected | Actual (2026-12-16) | Status | Caveat |
|---|---|---|---|---|---|---|
| 1 | Simple A1 cell references | `a1_cell_references_are_supported` | Two `Cell` refs | Two `Cell` refs, 1-based | supported | — |
| 2 | OOXML text without `=` | `formulas_without_leading_equals_are_accepted` | Two `Cell` refs | Adapter prepends `=`, two refs | supported | calamine returns formula text without `=` |
| 3 | A1 ranges | `range_references_carry_sheet_and_bounds` | `Range` with sheet + bounds | `Range` `Sheet1!A1:A10` | supported | — |
| 4 | Quoted sheet names with spaces | `quoted_sheet_names_are_unescaped` | Sheet `My Data` | `My Data` | supported | — |
| 5 | Escaped quotes in sheet names | `quoted_sheet_names_are_unescaped` | `Sheet name with 'quote'` | Unescaped correctly | supported | — |
| 6 | Absolute and mixed references | `absolute_and_mixed_references_preserve_flags` | Abs flags per cell | Flags preserved | supported | Flags are exposed but not yet used for graph identity |
| 7 | Whole-column ranges | `whole_column_and_row_ranges_are_supported` | `Range` with `None` rows | `A:A` → rows `None` | supported | Callers must interpret `None` bounds |
| 8 | Whole-row ranges | `whole_column_and_row_ranges_are_supported` | `Range` with `None` columns | `1:1` → cols `None` | supported | — |
| 9 | 3D cell references | `three_dimensional_references_are_supported` | `Cell3D` with first/last sheet | `Inputs:Summary!A1` | supported | Sheet span order given, not expanded |
| 10 | 3D range references | `three_dimensional_references_are_supported` | `Range3D` | `Inputs:Summary!A1:B2` | supported | — |
| 11 | Defined names | `defined_names_are_extracted_as_named_references` | `NamedReference("TaxRate")` | Same | supported | Parse only; existence/scope resolution is Phase 2 |
| 12 | Workbook filename external refs | `external_workbook_references_are_extracted` | `External` with book/sheet/raw | `[Budget2024.xlsx]` | supported | `raw` may contain full paths; exclude from reports by default |
| 13 | Numeric external refs (`[1]`) | `numeric_external_references_are_extracted` | `External` with `[1]` | Same | supported | Index-to-file mapping is not exposed by calamine |
| 14 | External path references | `external_paths_are_kept_but_never_fetched` | `External` with path | Path text preserved | supported | Never opened or fetched; text only |
| 15 | External URL-looking references | `external_paths_are_kept_but_never_fetched` | `External`, passive | No network access in adapter | supported | No URL resolution by design |
| 16 | Structured table refs | `structured_references_are_extracted` | `Table { name, specifier }` | `Table1[Amount]` | supported | Table existence is not verified by the parser |
| 17 | Structured `#Headers` combinations | `structured_references_are_extracted` | Specifier contains `#Headers`/column | Same | supported | Specifier string is parser-normalised |
| 18 | `INDIRECT` | `indirect_is_partial_with_unresolved_target` | `Partial`, argument refs only | `Partial`, `B1` extracted, target not invented | partial | Target depends on runtime values |
| 19 | `INDIRECT` with literal text | `indirect_with_literal_target_is_still_partial` | `Partial`, no invented target | `Partial`, no refs | partial | Adapter conservatively does not resolve even literal targets |
| 20 | `OFFSET` | `offset_and_choose_are_partial` | `Partial`, base ref | `A1` extracted | partial | Returned range depends on runtime offsets |
| 21 | `CHOOSE` | `offset_and_choose_are_partial` | `Partial`, all branch refs | `B1`, `A1`, `A2` | partial | Selected branch depends on runtime values; over-approximated |
| 22 | `LET` / `LAMBDA` local names | `let_and_lambda_local_names_are_partial` | `Partial`, local names flagged | `NamedReference("x")` + `A1` | partial | Parser has no lexical scope; local names look like defined names |
| 23 | Spill operator `#` | `spill_references_are_partial` | `Partial`, anchor ref | `A1` extracted | partial | Spill extent is data-dependent |
| 24 | Shared formulas | `shared_formulas_are_expanded_by_the_reader` (workbook test) | Adjusted formula per cell | calamine returns `A2+B2` for the dependent cell | supported | Expansion happens in calamine 0.40, not in our adapter |
| 25 | Malformed formulas | `malformed_formula_is_unresolved_not_guessed` | `Unresolved`, no refs | `Unresolved`, short error | unresolved | Error text bounded to 200 chars |
| 26 | Empty formula text | `empty_formula_text_is_unresolved` | `Unresolved` | `Unresolved` | unresolved | — |
| 27 | Formula over length limit | `formula_over_length_limit_is_unresolved` | `Unresolved` before parsing | `Unresolved` | unresolved | Limit is `AnalysisLimits::max_formula_chars` (default 8192) |
| 28 | Literal-only formulas | `literal_only_formula_has_no_references` | `Supported`, no refs | Same | supported | — |
| 29 | Lowercase function names | `lowercase_and_future_functions_are_parsed` | `Supported` | `SUM` parsed | supported | — |
| 30 | `_xlfn` future functions | `lowercase_and_future_functions_are_parsed` | `Supported`, 3 refs | `_xlfn.XLOOKUP` parsed | supported | Function semantics are not evaluated |
| 31 | Union operator | `union_and_intersection_operators_are_supported` | Two cell refs | `A1`, `B2` | supported | — |
| 32 | Intersection operator | `union_and_intersection_operators_are_supported` | Two cell refs | `A1`, `B2` | supported | Semantics not validated |
| 33 | Array constants | `array_constants_are_supported_without_references` | `Supported`, no refs | Same | supported | Values are not analysed |
| 34 | Semicolon argument separators | `semicolon_argument_separators_are_rejected` | `Unresolved` | Parser error | unresolved | Stored OOXML formulas are comma-separated |
| 35 | Deleted-reference literals (`#REF!`) | `deleted_reference_errors_are_not_dependencies` | `Supported`, no refs | Same | supported | Error literals are not dependencies |

## Constructs deliberately not mapped yet

| Construct | Why | Handling |
|---|---|---|
| `INDIRECT` target | Runtime string construction | Reported as partial; argument-scoped refs only |
| External-link part metadata (`xl/externalLinks/*`) | calamine 0.40 exposes no public API | Only formula-text external references are reported; documented as a coverage gap |
| Sheet-scoped defined names | calamine drops `localSheetId` | Name/definition reported without scope |
| `LET`/`LAMBDA` scope | Parser does not resolve lexical names | Reported as partial with explicit limitation |
| Formula evaluation results | Static analysis only | Never evaluated; cached values are not read |

## Re-verification

If either parser version changes, re-run:

```sh
cargo test -p gridloom-core --test formula_coverage
```

and update this table. A row marked supported is supported **by this test
suite**, not proven against all real-world workbooks.
