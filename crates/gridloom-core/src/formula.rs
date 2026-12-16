//! Formula syntax adapter built on `formualizer-parse` 4.4.
//!
//! The adapter parses formula text into an AST and extracts reference-shaped
//! nodes. It never evaluates a formula, never mutates a workbook, and never
//! guesses the target of a dynamically constructed reference. Only the
//! parsing crate is used; evaluation and workbook-mutation features are not
//! enabled.
//!
//! Raw formula text is accepted for the duration of the call only. It is not
//! retained in the returned analysis.

use formualizer_parse::parser::ReferenceType;
use formualizer_parse::{ASTNode, ASTNodeType, UnaryOperator};

use crate::limits::AnalysisLimits;

/// How completely a formula could be mapped to static references.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormulaStatus {
    /// Parsed and all reference-shaped nodes were extracted.
    Supported,
    /// Parsed, but at least one construct means the extracted references may
    /// be incomplete (dynamic references, local `LET`/`LAMBDA` names, spill).
    Partial,
    /// Could not be parsed; no dependency mapping was produced.
    Unresolved,
}

/// A reference normalised from the parser AST.
///
/// Rows and columns are 1-based as produced by the parser. `None` bounds mean
/// a whole column (`A:A`) or whole row (`1:1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractedReference {
    Cell {
        sheet: Option<String>,
        row: u32,
        column: u32,
        absolute_row: bool,
        absolute_column: bool,
    },
    Range {
        sheet: Option<String>,
        start_row: Option<u32>,
        start_column: Option<u32>,
        end_row: Option<u32>,
        end_column: Option<u32>,
    },
    /// A sheet-spanning reference such as `Sheet1:Sheet3!A1`.
    Cell3D {
        sheet_first: String,
        sheet_last: String,
        row: u32,
        column: u32,
    },
    Range3D {
        sheet_first: String,
        sheet_last: String,
        start_row: Option<u32>,
        start_column: Option<u32>,
        end_row: Option<u32>,
        end_column: Option<u32>,
    },
    /// A reference into another workbook or file.
    ///
    /// `raw` is the original reference text and may contain a full local path;
    /// reports must exclude it by default.
    External {
        book: String,
        sheet: String,
        raw: String,
    },
    /// A structured table reference such as `Table1[Amount]`.
    Table {
        name: String,
        specifier: Option<String>,
    },
    /// An identifier that may be a defined name or a local `LET`/`LAMBDA`
    /// binding. The parser does not resolve scope.
    NamedReference { name: String },
}

/// Result of analysing one formula.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaAnalysis {
    pub status: FormulaStatus,
    pub references: Vec<ExtractedReference>,
    /// Constructs that explain a `Partial` or `Unresolved` status. These are
    /// parser function/operator names only, never workbook text.
    pub limitations: Vec<String>,
    /// Short parser error message when status is `Unresolved`.
    pub error: Option<String>,
}

impl FormulaAnalysis {
    fn unresolved(error: String) -> Self {
        Self {
            status: FormulaStatus::Unresolved,
            references: Vec::new(),
            limitations: vec!["formula could not be parsed".to_string()],
            error: Some(error),
        }
    }
}

/// Functions whose reference output cannot be statically resolved.
///
/// OFFSET and INDEX still expose their base range in the AST, and CHOOSE
/// exposes every branch; their presence is recorded because the final target
/// depends on runtime values.
const DYNAMIC_REFERENCE_FUNCTIONS: &[&str] = &["INDIRECT", "OFFSET", "INDEX", "CHOOSE"];

/// Functions that introduce local name bindings which the parser reports as
/// `NamedRange` nodes even though they are not workbook defined names.
const LOCAL_NAME_FUNCTIONS: &[&str] = &["LET", "LAMBDA"];

/// Parse one formula and extract references.
///
/// Formula text from OOXML does not include the leading `=`; the adapter
/// accepts text with or without it. Parsing is pure and side-effect free.
pub fn analyse_formula(text: &str, limits: &AnalysisLimits) -> FormulaAnalysis {
    if text.trim().is_empty() {
        return FormulaAnalysis::unresolved("empty formula text".to_string());
    }
    if text.chars().count() > limits.max_formula_chars {
        return FormulaAnalysis::unresolved(format!(
            "formula text is {} characters, above the {} limit",
            text.chars().count(),
            limits.max_formula_chars
        ));
    }

    let source = if text.starts_with('=') {
        text.to_string()
    } else {
        format!("={text}")
    };

    let ast = match formualizer_parse::parse(&source) {
        Ok(ast) => ast,
        Err(err) => {
            return FormulaAnalysis::unresolved(sanitize_error(&err.message));
        }
    };

    let mut walker = Walker::default();
    walker.visit(&ast);

    let status = if walker.limitations.is_empty() {
        FormulaStatus::Supported
    } else {
        FormulaStatus::Partial
    };

    FormulaAnalysis {
        status,
        references: walker.references,
        limitations: walker.limitations,
        error: None,
    }
}

#[derive(Default)]
struct Walker {
    references: Vec<ExtractedReference>,
    limitations: Vec<String>,
}

impl Walker {
    fn visit(&mut self, node: &ASTNode) {
        match &node.node_type {
            ASTNodeType::Literal(_) | ASTNodeType::Omitted => {}
            ASTNodeType::Reference { reference, .. } => {
                self.push_reference(reference);
            }
            ASTNodeType::UnaryOp { op, expr } => {
                if *op == UnaryOperator::Spill {
                    self.note(
                        "spill reference (#): final range size is data-dependent".to_string(),
                    );
                }
                self.visit(expr);
            }
            ASTNodeType::BinaryOp { left, right, .. } => {
                self.visit(left);
                self.visit(right);
            }
            ASTNodeType::Function { name, args } => {
                let upper = name.to_ascii_uppercase();
                if DYNAMIC_REFERENCE_FUNCTIONS.contains(&upper.as_str()) {
                    self.note(format!(
                        "{upper}: reference target cannot be fully resolved statically"
                    ));
                }
                if LOCAL_NAME_FUNCTIONS.contains(&upper.as_str()) {
                    self.note(format!(
                        "{upper}: local name bindings are reported as named references"
                    ));
                }
                for arg in args {
                    self.visit(arg);
                }
            }
            ASTNodeType::Call { callee, args } => {
                self.visit(callee);
                for arg in args {
                    self.visit(arg);
                }
            }
            ASTNodeType::Array(rows) => {
                for row in rows {
                    for cell in row {
                        self.visit(cell);
                    }
                }
            }
        }
    }

    fn push_reference(&mut self, reference: &ReferenceType) {
        let mapped = match reference {
            ReferenceType::Cell {
                sheet,
                row,
                col,
                row_abs,
                col_abs,
            } => ExtractedReference::Cell {
                sheet: sheet.clone(),
                row: *row,
                column: *col,
                absolute_row: *row_abs,
                absolute_column: *col_abs,
            },
            ReferenceType::Range {
                sheet,
                start_row,
                start_col,
                end_row,
                end_col,
                ..
            } => ExtractedReference::Range {
                sheet: sheet.clone(),
                start_row: *start_row,
                start_column: *start_col,
                end_row: *end_row,
                end_column: *end_col,
            },
            ReferenceType::Cell3D {
                sheet_first,
                sheet_last,
                row,
                col,
                ..
            } => ExtractedReference::Cell3D {
                sheet_first: sheet_first.clone(),
                sheet_last: sheet_last.clone(),
                row: *row,
                column: *col,
            },
            ReferenceType::Range3D {
                sheet_first,
                sheet_last,
                start_row,
                start_col,
                end_row,
                end_col,
                ..
            } => ExtractedReference::Range3D {
                sheet_first: sheet_first.clone(),
                sheet_last: sheet_last.clone(),
                start_row: *start_row,
                start_column: *start_col,
                end_row: *end_row,
                end_column: *end_col,
            },
            ReferenceType::External(external) => ExtractedReference::External {
                book: external.book.token().to_string(),
                sheet: external.sheet.clone(),
                raw: external.raw.clone(),
            },
            ReferenceType::Table(table) => ExtractedReference::Table {
                name: table.name.clone(),
                specifier: table.specifier.as_ref().map(ToString::to_string),
            },
            ReferenceType::NamedRange(name) => {
                ExtractedReference::NamedReference { name: name.clone() }
            }
        };
        self.references.push(mapped);
    }

    fn note(&mut self, limitation: String) {
        if !self.limitations.contains(&limitation) {
            self.limitations.push(limitation);
        }
    }
}

/// Keep parser error text short and free of control characters. Parser errors
/// contain positions and generic messages, not cell contents.
fn sanitize_error(message: &str) -> String {
    const MAX_CHARS: usize = 200;
    let cleaned: String = message
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(MAX_CHARS)
        .collect();
    if message.chars().count() > MAX_CHARS {
        format!("{cleaned}…")
    } else {
        cleaned
    }
}
