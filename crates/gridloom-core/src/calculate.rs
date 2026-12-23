//! Bounded formula previews for the in-memory editor.
//!
//! The preview evaluates a deliberately small, same-workbook subset of
//! spreadsheet formulas for display: arithmetic, comparisons and text
//! concatenation, SUM/AVERAGE/MIN/MAX/COUNT, IF/IFERROR/AND/OR/NOT,
//! TRUE/FALSE, and INDEX/MATCH/VLOOKUP over bounded ranges, including
//! references to other sheets in the same workbook. Everything else
//! (whole-column references, array formulas, external-workbook links,
//! volatile and text-formatting functions) is omitted, so the grid
//! falls back to the file's cached result. Work, depth, AST size, and
//! formula length are capped, cycles are reported, and preview values
//! never mutate the grid or reach a saved copy.

use crate::edit::{CachedValue, GridValue, MAX_GRID_COLS, MAX_GRID_ROWS, WorkbookGrid};
use formualizer_parse::parser::ReferenceType;
use formualizer_parse::{
    ASTNode, ASTNodeType, BinaryOperator, LiteralValue, Parser, ParserLimits, UnaryOperator,
};
use std::cmp::Ordering;
use std::collections::HashMap;

type Address = (usize, usize);
type CellKey = (usize, usize, usize);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Failure {
    Unsupported,
    Cycle,
    DivisionByZero,
    Overflow,
    Value,
    NotAvailable,
    Ref,
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Num(f64),
    Text(String),
    Bool(bool),
    Blank,
}

type EvalResult = Result<Val, Failure>;
type Number = Result<f64, Failure>;

/// Calculate previews for one worksheet, without changing the saved
/// formula caches. Dependencies on other sheets in the same workbook
/// are evaluated but only the requested sheet's results are returned.
/// Missing entries require the normal cached-value/source view.
pub fn preview(grid: &WorkbookGrid, sheet: usize) -> HashMap<Address, CachedValue> {
    let Some(sheet_grid) = grid.sheets.get(sheet) else {
        return HashMap::new();
    };
    let mut calc = Calculator {
        grid,
        memo: HashMap::new(),
        remaining: 250_000,
    };
    for (r, row) in sheet_grid.rows.iter().take(MAX_GRID_ROWS).enumerate() {
        for (c, value) in row.iter().take(MAX_GRID_COLS).enumerate() {
            if value.is_formula() && calc.remaining > 0 {
                let _ = calc.cell(sheet, (r, c), 0);
            }
        }
    }
    calc.memo
        .into_iter()
        .filter_map(|((s, r, c), value)| {
            if s != sheet {
                return None;
            }
            let result = match value {
                Ok(Val::Num(n)) => CachedValue::Number(n),
                Ok(Val::Text(t)) => CachedValue::Text(t),
                Ok(Val::Bool(b)) => CachedValue::Bool(b),
                Ok(Val::Blank) => CachedValue::Number(0.0),
                Err(Failure::Unsupported) => return None,
                Err(Failure::Cycle) => CachedValue::Text("#CYCLE!".into()),
                Err(Failure::DivisionByZero) => CachedValue::Text("#DIV/0!".into()),
                Err(Failure::Overflow) => CachedValue::Text("#NUM!".into()),
                Err(Failure::Value) => CachedValue::Text("#VALUE!".into()),
                Err(Failure::NotAvailable) => CachedValue::Text("#N/A!".into()),
                Err(Failure::Ref) => CachedValue::Text("#REF!".into()),
            };
            Some(((r, c), result))
        })
        .collect()
}

struct Calculator<'a> {
    grid: &'a WorkbookGrid,
    memo: HashMap<CellKey, EvalResult>,
    // Shared across all roots, including range walks and parser input bytes.
    remaining: usize,
}

fn address(row: u32, col: u32) -> Result<Address, Failure> {
    let (r, c) = (row as usize, col as usize);
    if !(1..=MAX_GRID_ROWS).contains(&r) || !(1..=MAX_GRID_COLS).contains(&c) {
        return Err(Failure::Unsupported);
    }
    Ok((r - 1, c - 1))
}

fn finite(n: f64) -> Number {
    n.is_finite().then_some(n).ok_or(Failure::Overflow)
}

fn unquote_sheet(spec: &str) -> String {
    let inner = spec
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .unwrap_or(spec);
    inner.replace("''", "'")
}

/// Excel-style criteria: a bare value means equality; a string may carry
/// a comparison operator (">=5", "<>x", "=*ton") and wildcards.
fn criteria_matches(value: &Val, criteria: &Val) -> bool {
    let (op, operand) = match criteria {
        Val::Text(t) => {
            let t = t.trim();
            let mut found = None;
            for prefix in [">=", "<=", "<>", ">", "<", "="] {
                if let Some(rest) = t.strip_prefix(prefix) {
                    found = Some((prefix, rest));
                    break;
                }
            }
            match found {
                Some((op, rest)) => {
                    let operand = match rest.trim().parse::<f64>() {
                        Ok(n) => Val::Num(n),
                        Err(_) => Val::Text(rest.trim().to_string()),
                    };
                    (op, operand)
                }
                None => ("=", Val::Text(t.to_string())),
            }
        }
        Val::Blank => {
            return matches!(value, Val::Blank) || matches!(to_number(value), Ok(n) if n == 0.0);
        }
        other => ("=", other.clone()),
    };
    match op {
        "=" | "<>" => {
            let eq = match (value, &operand) {
                (Val::Text(text), Val::Text(pattern))
                    if pattern.contains('*') || pattern.contains('?') =>
                {
                    wildcard_match(pattern, text)
                }
                _ => compare_values(value, &operand) == Ordering::Equal,
            };
            if op == "<>" { !eq } else { eq }
        }
        _ => {
            let ord = match (to_number(value), to_number(&operand)) {
                (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
                _ => compare_values(value, &operand),
            };
            match op {
                ">" => ord == Ordering::Greater,
                "<" => ord == Ordering::Less,
                ">=" => ord != Ordering::Less,
                _ => ord != Ordering::Greater,
            }
        }
    }
}

/// Excel-style wildcard match for text lookups: `*` any run, `?` one
/// character, `~` escapes the next character. Case-insensitive.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    fn tokenize(pattern: &str) -> Vec<Option<char>> {
        let mut tokens = Vec::new();
        let mut chars = pattern.chars();
        while let Some(c) = chars.next() {
            match c {
                '~' => match chars.next() {
                    Some(escaped) => {
                        tokens.push(Some(escaped.to_lowercase().next().unwrap_or(escaped)))
                    }
                    None => tokens.push(Some('~')),
                },
                '*' => tokens.push(None),
                other => tokens.push(Some(other.to_lowercase().next().unwrap_or(other))),
            }
        }
        tokens
    }
    let pattern: Vec<Option<char>> = tokenize(pattern);
    let text: Vec<char> = text.chars().flat_map(|c| c.to_lowercase()).collect();
    // Greedy scan with backtracking to the most recent `*`.
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star_p, mut star_t): (Option<usize>, usize) = (None, 0);
    while t < text.len() {
        if p < pattern.len() {
            match pattern[p] {
                Some(c) if c == text[t] => {
                    p += 1;
                    t += 1;
                    continue;
                }
                None => {
                    star_p = Some(p);
                    star_t = t;
                    p += 1;
                    continue;
                }
                _ => {}
            }
        }
        match star_p {
            Some(sp) => {
                p = sp + 1;
                star_t += 1;
                t = star_t;
            }
            None => return false,
        }
    }
    while p < pattern.len() && pattern[p].is_none() {
        p += 1;
    }
    p == pattern.len()
}

impl Calculator<'_> {
    fn spend(&mut self, amount: usize, depth: usize) -> Result<(), Failure> {
        if depth > 512 || amount > self.remaining {
            return Err(Failure::Unsupported);
        }
        self.remaining -= amount;
        Ok(())
    }

    fn sheet_index(&self, spec: &str) -> Result<usize, Failure> {
        if spec.contains('[') {
            // External-workbook references are never followed.
            return Err(Failure::Unsupported);
        }
        let name = unquote_sheet(spec);
        self.grid
            .sheets
            .iter()
            .position(|s| s.name == name || s.name.eq_ignore_ascii_case(&name))
            .ok_or(Failure::Ref)
    }

    fn resolve_sheet(&self, spec: &Option<String>, current: usize) -> Result<usize, Failure> {
        match spec {
            None => Ok(current),
            Some(spec) => self.sheet_index(spec),
        }
    }

    fn resolve_cell_ref(
        &self,
        reference: &ReferenceType,
        current: usize,
    ) -> Result<(usize, Address), Failure> {
        match reference {
            ReferenceType::Cell {
                sheet, row, col, ..
            } => Ok((self.resolve_sheet(sheet, current)?, address(*row, *col)?)),
            _ => Err(Failure::Unsupported),
        }
    }

    /// (sheet, r0, c0, r1, c1) for a cell or bounded range reference.
    fn resolve_range_ref(
        &self,
        reference: &ReferenceType,
        current: usize,
    ) -> Result<(usize, usize, usize, usize, usize), Failure> {
        match reference {
            ReferenceType::Cell {
                sheet, row, col, ..
            } => {
                let at = address(*row, *col)?;
                let s = self.resolve_sheet(sheet, current)?;
                Ok((s, at.0, at.1, at.0, at.1))
            }
            ReferenceType::Range {
                sheet,
                start_row: Some(sr),
                start_col: Some(sc),
                end_row: Some(er),
                end_col: Some(ec),
                ..
            } => {
                let s = self.resolve_sheet(sheet, current)?;
                let (a, b) = (address(*sr, *sc)?, address(*er, *ec)?);
                Ok((s, a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)))
            }
            _ => Err(Failure::Unsupported),
        }
    }

    fn cell(&mut self, sheet: usize, at: Address, depth: usize) -> EvalResult {
        self.spend(1, depth)?;
        let key = (sheet, at.0, at.1);
        let Some(grid_sheet) = self.grid.sheets.get(sheet) else {
            return Err(Failure::Ref);
        };
        match grid_sheet.cell(at.0, at.1) {
            GridValue::Number(n) => finite(*n).map(Val::Num),
            GridValue::Empty => Ok(Val::Blank),
            GridValue::Bool(b) => Ok(Val::Bool(*b)),
            GridValue::Text(s) => Ok(Val::Text(s.clone())),
            GridValue::Formula { src, .. } => {
                if let Some(value) = self.memo.get(&key) {
                    return value.clone();
                }
                if src.len() > 8192 {
                    return Err(Failure::Unsupported);
                }
                self.spend(src.len() + 8, depth)?;
                // Any dependency that reaches this unfinished cell is cyclic.
                self.memo.insert(key, Err(Failure::Cycle));
                let limits = ParserLimits::default()
                    .with_ast_nodes(512)
                    .with_pratt_frames(24)
                    .with_ast_height(32);
                let value = Parser::builder()
                    .limits(limits)
                    .parse(format!("={src}"))
                    .map_err(|_| Failure::Unsupported)
                    .and_then(|node| self.eval(&node, sheet, depth + 1));
                self.memo.insert(key, value.clone());
                value
            }
        }
    }

    fn eval(&mut self, node: &ASTNode, sheet: usize, depth: usize) -> EvalResult {
        self.spend(1, depth)?;
        match &node.node_type {
            ASTNodeType::Literal(literal) => match literal {
                LiteralValue::Int(n) => finite(*n as f64).map(Val::Num),
                LiteralValue::Number(n) => finite(*n).map(Val::Num),
                LiteralValue::Text(s) => Ok(Val::Text(s.clone())),
                LiteralValue::Boolean(b) => Ok(Val::Bool(*b)),
                LiteralValue::Empty => Ok(Val::Blank),
                // Date/time literals stay unsupported; dates in cells
                // already arrive as serial numbers.
                LiteralValue::Date(_)
                | LiteralValue::DateTime(_)
                | LiteralValue::Time(_)
                | LiteralValue::Duration(_) => Err(Failure::Unsupported),
                LiteralValue::Error(e) => Err(match e.kind {
                    formualizer_parse::ExcelErrorKind::Div => Failure::DivisionByZero,
                    formualizer_parse::ExcelErrorKind::Num => Failure::Overflow,
                    formualizer_parse::ExcelErrorKind::Na => Failure::NotAvailable,
                    formualizer_parse::ExcelErrorKind::Ref => Failure::Ref,
                    formualizer_parse::ExcelErrorKind::Value => Failure::Value,
                    _ => Failure::Unsupported,
                }),
                _ => Err(Failure::Unsupported),
            },
            ASTNodeType::Omitted => Ok(Val::Blank),
            ASTNodeType::Reference { reference, .. } => {
                let (target_sheet, at) = self.resolve_cell_ref(reference, sheet)?;
                self.cell(target_sheet, at, depth + 1)
            }
            ASTNodeType::UnaryOp { op, expr } => {
                let n = to_number(&self.eval(expr, sheet, depth + 1)?)?;
                match op {
                    UnaryOperator::Plus => Ok(Val::Num(n)),
                    UnaryOperator::Minus => Ok(Val::Num(finite(-n)?)),
                    UnaryOperator::Percent => Ok(Val::Num(finite(n / 100.0)?)),
                    _ => Err(Failure::Unsupported),
                }
            }
            ASTNodeType::BinaryOp { op, left, right } => {
                self.eval_binary(op, left, right, sheet, depth)
            }
            ASTNodeType::Function { name, args } => {
                let upper = name.trim().to_ascii_uppercase();
                self.function(&upper, args, sheet, depth + 1)
            }
            _ => Err(Failure::Unsupported),
        }
    }

    fn eval_binary(
        &mut self,
        op: &BinaryOperator,
        left: &ASTNode,
        right: &ASTNode,
        sheet: usize,
        depth: usize,
    ) -> EvalResult {
        use BinaryOperator::*;
        let a = self.eval(left, sheet, depth + 1)?;
        let b = self.eval(right, sheet, depth + 1)?;
        match op {
            Add | Subtract | Multiply | Divide | Power => {
                let (x, y) = (to_number(&a)?, to_number(&b)?);
                let result = match op {
                    Add => x + y,
                    Subtract => x - y,
                    Multiply => x * y,
                    Divide if y == 0.0 => return Err(Failure::DivisionByZero),
                    Divide => x / y,
                    Power if x == 0.0 && y < 0.0 => return Err(Failure::DivisionByZero),
                    Power if x == 0.0 && y == 0.0 => return Err(Failure::Overflow),
                    Power => x.powf(y),
                    _ => unreachable!(),
                };
                finite(result).map(Val::Num)
            }
            Concat => {
                let text = format!("{}{}", to_text(&a), to_text(&b));
                if text.len() > 32_768 {
                    return Err(Failure::Unsupported);
                }
                Ok(Val::Text(text))
            }
            Equal | NotEqual | Less | Greater | LessEqual | GreaterEqual => {
                let ord = compare_values(&a, &b);
                let result = match op {
                    Equal => ord == Ordering::Equal,
                    NotEqual => ord != Ordering::Equal,
                    Less => ord == Ordering::Less,
                    Greater => ord == Ordering::Greater,
                    LessEqual => ord != Ordering::Greater,
                    GreaterEqual => ord != Ordering::Less,
                    _ => unreachable!(),
                };
                Ok(Val::Bool(result))
            }
            _ => Err(Failure::Unsupported),
        }
    }

    fn function(&mut self, name: &str, args: &[ASTNode], sheet: usize, depth: usize) -> EvalResult {
        match name {
            "TRUE" if args.is_empty() => Ok(Val::Bool(true)),
            "FALSE" if args.is_empty() => Ok(Val::Bool(false)),
            "SUM" | "AVERAGE" | "MIN" | "MAX" | "COUNT" if !args.is_empty() => {
                self.aggregate(name, args, sheet, depth)
            }
            "IF" if args.len() == 2 || args.len() == 3 => {
                // Lazy: the untaken branch is never evaluated.
                let cond = to_bool(&self.eval(&args[0], sheet, depth + 1)?)?;
                if cond {
                    self.eval(&args[1], sheet, depth + 1)
                } else if args.len() == 3 {
                    self.eval(&args[2], sheet, depth + 1)
                } else {
                    Ok(Val::Bool(false))
                }
            }
            "IFERROR" if args.len() == 2 => match self.eval(&args[0], sheet, depth + 1) {
                Ok(value) => Ok(value),
                Err(Failure::Cycle) => Err(Failure::Cycle),
                Err(_) => self.eval(&args[1], sheet, depth + 1),
            },
            "AND" | "OR" if !args.is_empty() => self.logic(name == "AND", args, sheet, depth),
            "NOT" if args.len() == 1 => {
                let value = to_bool(&self.eval(&args[0], sheet, depth + 1)?)?;
                Ok(Val::Bool(!value))
            }
            "VLOOKUP" if args.len() == 3 || args.len() == 4 => self.vlookup(args, sheet, depth),
            "INDEX" if args.len() == 2 || args.len() == 3 || args.len() == 4 => {
                self.index(args, sheet, depth)
            }
            "MATCH" if args.len() == 2 || args.len() == 3 => self.match_lookup(args, sheet, depth),
            "LEN" if args.len() == 1 => Ok(Val::Num(
                self.text_arg(&args[0], sheet, depth + 1)?.chars().count() as f64,
            )),
            "LEFT" | "RIGHT" if args.len() == 1 || args.len() == 2 => {
                let text = self.text_arg(&args[0], sheet, depth + 1)?;
                let n = match args.get(1) {
                    Some(node) => self.number_arg(node, sheet, depth + 1)?.max(0.0) as usize,
                    None => 1,
                };
                let chars: Vec<char> = text.chars().collect();
                let taken = if name == "LEFT" {
                    chars.into_iter().take(n).collect()
                } else {
                    let start = chars.len().saturating_sub(n);
                    chars[start..].iter().collect()
                };
                Ok(Val::Text(taken))
            }
            "MID" if args.len() == 3 => {
                let text = self.text_arg(&args[0], sheet, depth + 1)?;
                let start = self.number_arg(&args[1], sheet, depth + 1)?.max(1.0) as usize;
                let len = self.number_arg(&args[2], sheet, depth + 1)?.max(0.0) as usize;
                let taken: String = text
                    .chars()
                    .skip(start.saturating_sub(1))
                    .take(len)
                    .collect();
                Ok(Val::Text(taken))
            }
            "CONCAT" if !args.is_empty() => {
                let mut joined = String::new();
                for arg in args {
                    joined.push_str(&self.display_text(arg, sheet, depth + 1)?);
                }
                Ok(Val::Text(joined))
            }
            "ROUND" if args.len() == 2 => {
                let x = self.number_arg(&args[0], sheet, depth + 1)?;
                let digits = self.number_arg(&args[1], sheet, depth + 1)?;
                let factor = 10f64.powf(digits);
                Ok(Val::Num((x * factor).round() / factor))
            }
            "ABS" if args.len() == 1 => {
                Ok(Val::Num(self.number_arg(&args[0], sheet, depth + 1)?.abs()))
            }
            "TODAY" if args.is_empty() => Ok(Val::Num(excel_serial(secs_now(), false))),
            "NOW" if args.is_empty() => Ok(Val::Num(excel_serial(secs_now(), true))),
            "MOD" if args.len() == 2 => {
                let a = self.number_arg(&args[0], sheet, depth + 1)?;
                let b = self.number_arg(&args[1], sheet, depth + 1)?;
                if b == 0.0 {
                    return Err(Failure::DivisionByZero);
                }
                Ok(Val::Num(a - b * (a / b).floor()))
            }
            "INT" if args.len() == 1 => Ok(Val::Num(
                self.number_arg(&args[0], sheet, depth + 1)?.floor(),
            )),
            "POWER" if args.len() == 2 => {
                let base = self.number_arg(&args[0], sheet, depth + 1)?;
                let exp = self.number_arg(&args[1], sheet, depth + 1)?;
                finite(base.powf(exp)).map(Val::Num)
            }
            "SQRT" if args.len() == 1 => {
                let x = self.number_arg(&args[0], sheet, depth + 1)?;
                if x < 0.0 {
                    return Err(Failure::Value);
                }
                Ok(Val::Num(x.sqrt()))
            }
            "ROUNDUP" | "ROUNDDOWN" if args.len() == 2 => {
                let x = self.number_arg(&args[0], sheet, depth + 1)?;
                let digits = self.number_arg(&args[1], sheet, depth + 1)?;
                let factor = 10f64.powf(digits);
                let scaled = x.abs() * factor;
                let away = if name == "ROUNDUP" {
                    scaled.ceil()
                } else {
                    scaled.floor()
                };
                Ok(Val::Num(x.signum() * away / factor))
            }
            "FLOOR" | "CEILING" if args.len() == 2 => {
                let x = self.number_arg(&args[0], sheet, depth + 1)?;
                let step = self.number_arg(&args[1], sheet, depth + 1)?;
                if step == 0.0 {
                    return Err(Failure::DivisionByZero);
                }
                let quotient = x / step;
                let multiple = if name == "FLOOR" {
                    quotient.floor()
                } else {
                    quotient.ceil()
                };
                finite(multiple * step).map(Val::Num)
            }
            "UPPER" | "LOWER" | "TRIM" | "PROPER" if args.len() == 1 => {
                let text = self.text_arg(&args[0], sheet, depth + 1)?;
                let out = match name {
                    "UPPER" => text.to_uppercase(),
                    "LOWER" => text.to_lowercase(),
                    "TRIM" => text.split_whitespace().collect::<Vec<_>>().join(" "),
                    _ => {
                        // PROPER: capitalize each word's first letter,
                        // lowercase the rest.
                        let mut out = String::with_capacity(text.len());
                        let mut at_word_start = true;
                        for c in text.chars() {
                            if c.is_alphanumeric() {
                                if at_word_start {
                                    out.extend(c.to_uppercase());
                                    at_word_start = false;
                                } else {
                                    out.extend(c.to_lowercase());
                                }
                            } else {
                                out.push(c);
                                at_word_start = true;
                            }
                        }
                        out
                    }
                };
                Ok(Val::Text(out))
            }
            "COUNTBLANK" if args.len() == 1 => {
                let (target, r0, c0, r1, c1) = self.range_arg(&args[0], sheet, depth + 1)?;
                let mut count = 0usize;
                for r in r0..=r1 {
                    for c in c0..=c1 {
                        self.spend(1, depth)?;
                        if matches!(self.grid.sheets[target].cell(r, c), GridValue::Empty) {
                            count += 1;
                        }
                    }
                }
                Ok(Val::Num(count as f64))
            }
            "SUMPRODUCT" if args.len() >= 2 => {
                let (t0, a0, b0, a1, b1) = self.range_arg(&args[0], sheet, depth + 1)?;
                let dims = (a1 - a0 + 1, b1 - b0 + 1);
                let mut ranges = vec![(t0, a0, b0)];
                for arg in &args[1..] {
                    let (t, r0, c0, r1, c1) = self.range_arg(arg, sheet, depth + 1)?;
                    if (r1 - r0 + 1, c1 - c0 + 1) != dims {
                        return Err(Failure::Value);
                    }
                    ranges.push((t, r0, c0));
                }
                let mut sum = 0.0_f64;
                for dr in 0..dims.0 {
                    for dc in 0..dims.1 {
                        self.spend(1, depth)?;
                        let mut product = 1.0_f64;
                        for (t, r0, c0) in &ranges {
                            match self.cell(*t, (r0 + dr, c0 + dc), depth + 1)? {
                                Val::Num(n) => product *= n,
                                Val::Bool(b) => product *= if b { 1.0 } else { 0.0 },
                                Val::Blank => product = 0.0,
                                Val::Text(_) => return Err(Failure::Value),
                            }
                        }
                        sum += product;
                    }
                }
                finite(sum).map(Val::Num)
            }
            "TEXT" if args.len() == 2 => {
                let value = self.eval(&args[0], sheet, depth + 1)?;
                let code = self.text_arg(&args[1], sheet, depth + 1)?;
                match &value {
                    Val::Num(n) => match crate::edit::render_num_code(&code, *n) {
                        Some(text) => Ok(Val::Text(text)),
                        None => Err(Failure::Value),
                    },
                    Val::Blank => Ok(Val::Text(
                        crate::edit::render_num_code(&code, 0.0).ok_or(Failure::Value)?,
                    )),
                    _ => Ok(Val::Text(self.val_display(&value))),
                }
            }
            "COUNTA" if !args.is_empty() => self.counta(args, sheet, depth),
            "COUNTIF" if args.len() == 2 => self.conditional("COUNTIF", args, sheet, depth),
            "SUMIF" if args.len() == 2 || args.len() == 3 => {
                self.conditional("SUMIF", args, sheet, depth)
            }
            "AVERAGEIF" if args.len() == 2 || args.len() == 3 => {
                self.conditional("AVERAGEIF", args, sheet, depth)
            }
            _ => Err(Failure::Unsupported),
        }
    }

    /// COUNTA: every non-blank cell counts, including formulas that
    /// evaluate to empty text (Excel semantics).
    fn counta(&mut self, args: &[ASTNode], sheet: usize, depth: usize) -> EvalResult {
        let mut count = 0usize;
        for arg in args {
            if let ASTNodeType::Reference { reference, .. } = &arg.node_type {
                let (target, r0, c0, r1, c1) = self.resolve_range_ref(reference, sheet)?;
                for r in r0..=r1 {
                    for c in c0..=c1 {
                        self.spend(1, depth)?;
                        if !matches!(self.grid.sheets[target].cell(r, c), GridValue::Empty) {
                            count += 1;
                        }
                    }
                }
                continue;
            }
            if !matches!(self.eval(arg, sheet, depth + 1)?, Val::Blank) {
                count += 1;
            }
        }
        Ok(Val::Num(count as f64))
    }

    /// COUNTIF / SUMIF / AVERAGEIF: one shared criteria walk. The optional
    /// third range is matched positionally, like Excel.
    fn conditional(
        &mut self,
        name: &str,
        args: &[ASTNode],
        sheet: usize,
        depth: usize,
    ) -> EvalResult {
        let (target, r0, c0, r1, c1) = self.range_arg(&args[0], sheet, depth + 1)?;
        let criteria = self.eval(&args[1], sheet, depth + 1)?;
        let (out_target, out_dr, out_dc) = if args.len() == 3 {
            let (t, or0, oc0, _, _) = self.range_arg(&args[2], sheet, depth + 1)?;
            (
                t,
                (or0.saturating_sub(r0)) as i64,
                (oc0.saturating_sub(c0)) as i64,
            )
        } else {
            (target, 0, 0)
        };
        let mut sum = 0.0_f64;
        let mut count = 0usize;
        for r in r0..=r1 {
            for c in c0..=c1 {
                self.spend(1, depth)?;
                let value = self.cell(target, (r, c), depth + 1)?;
                if !criteria_matches(&value, &criteria) {
                    continue;
                }
                if name == "COUNTIF" {
                    count += 1;
                    continue;
                }
                let out_r = (r as i64 + out_dr).max(0) as usize;
                let out_c = (c as i64 + out_dc).max(0) as usize;
                if let Ok(Val::Num(n)) = self.cell(out_target, (out_r, out_c), depth + 1) {
                    sum += n;
                    count += 1;
                }
            }
        }
        match name {
            "COUNTIF" => Ok(Val::Num(count as f64)),
            "SUMIF" => finite(sum).map(Val::Num),
            _ if count == 0 => Err(Failure::DivisionByZero),
            _ => finite(sum / count as f64).map(Val::Num),
        }
    }

    fn text_arg(&mut self, node: &ASTNode, sheet: usize, depth: usize) -> Result<String, Failure> {
        let val = self.eval(node, sheet, depth)?;
        Ok(self.val_display(&val))
    }

    fn number_arg(&mut self, node: &ASTNode, sheet: usize, depth: usize) -> Number {
        to_number(&self.eval(node, sheet, depth)?)
    }

    fn display_text(
        &mut self,
        node: &ASTNode,
        sheet: usize,
        depth: usize,
    ) -> Result<String, Failure> {
        let val = self.eval(node, sheet, depth)?;
        Ok(self.val_display(&val))
    }

    fn val_display(&self, val: &Val) -> String {
        match val {
            Val::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    format!("{}", n)
                }
            }
            Val::Text(t) => t.clone(),
            Val::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
            Val::Blank => String::new(),
        }
    }

    fn logic(&mut self, is_and: bool, args: &[ASTNode], sheet: usize, depth: usize) -> EvalResult {
        let mut seen = false;
        let mut result = is_and;
        for arg in args {
            if let ASTNodeType::Reference { reference, .. } = &arg.node_type {
                let (target, r0, c0, r1, c1) = self.resolve_range_ref(reference, sheet)?;
                for r in r0..=r1 {
                    for c in c0..=c1 {
                        self.spend(1, depth)?;
                        match self.cell(target, (r, c), depth + 1)? {
                            Val::Bool(b) => {
                                seen = true;
                                result = if is_and { result && b } else { result || b };
                            }
                            Val::Num(n) => {
                                seen = true;
                                result = if is_and {
                                    result && n != 0.0
                                } else {
                                    result || n != 0.0
                                };
                            }
                            Val::Blank | Val::Text(_) => {}
                        }
                    }
                }
            } else {
                let b = to_bool(&self.eval(arg, sheet, depth + 1)?)?;
                seen = true;
                result = if is_and { result && b } else { result || b };
            }
            if !is_and && result {
                return Ok(Val::Bool(true));
            }
            if is_and && !result {
                return Ok(Val::Bool(false));
            }
        }
        if seen {
            Ok(Val::Bool(result))
        } else {
            Err(Failure::Value)
        }
    }

    fn range_arg(
        &mut self,
        node: &ASTNode,
        sheet: usize,
        depth: usize,
    ) -> Result<(usize, usize, usize, usize, usize), Failure> {
        self.spend(1, depth)?;
        match &node.node_type {
            ASTNodeType::Reference { reference, .. } => self.resolve_range_ref(reference, sheet),
            _ => Err(Failure::Unsupported),
        }
    }

    fn int_arg(&mut self, node: &ASTNode, sheet: usize, depth: usize) -> Result<i64, Failure> {
        let n = to_number(&self.eval(node, sheet, depth + 1)?)?;
        Ok(n.trunc() as i64)
    }

    fn vlookup(&mut self, args: &[ASTNode], sheet: usize, depth: usize) -> EvalResult {
        let lookup = self.eval(&args[0], sheet, depth + 1)?;
        let (target, r0, c0, r1, c1) = self.range_arg(&args[1], sheet, depth + 1)?;
        let col = self.int_arg(&args[2], sheet, depth + 1)?;
        if col < 1 {
            return Err(Failure::Value);
        }
        if col > (c1 - c0 + 1) as i64 {
            return Err(Failure::Ref);
        }
        let exact = if args.len() == 4 {
            to_bool(&self.eval(&args[3], sheet, depth + 1)?)?
        } else {
            false
        };
        let mut found_row = None;
        for r in r0..=r1 {
            self.spend(1, depth)?;
            let key = self.cell(target, (r, c0), depth + 1)?;
            if exact {
                if lookup_matches(&lookup, &key) {
                    found_row = Some(r);
                    break;
                }
            } else if compare_values(&key, &lookup) != Ordering::Greater {
                found_row = Some(r);
            }
        }
        let r = found_row.ok_or(Failure::NotAvailable)?;
        self.cell(target, (r, c0 + (col as usize - 1)), depth + 1)
    }

    fn index(&mut self, args: &[ASTNode], sheet: usize, depth: usize) -> EvalResult {
        let (target, r0, c0, r1, c1) = self.range_arg(&args[0], sheet, depth + 1)?;
        let first = self.int_arg(&args[1], sheet, depth + 1)?;
        let (row, col) = if args.len() >= 3 {
            (first, self.int_arg(&args[2], sheet, depth + 1)?)
        } else if r0 == r1 {
            (1, first)
        } else if c0 == c1 {
            (first, 1)
        } else {
            return Err(Failure::Unsupported);
        };
        if row < 1 || col < 1 || row > (r1 - r0 + 1) as i64 || col > (c1 - c0 + 1) as i64 {
            return Err(Failure::Ref);
        }
        self.cell(
            target,
            (r0 + row as usize - 1, c0 + col as usize - 1),
            depth + 1,
        )
    }

    fn match_lookup(&mut self, args: &[ASTNode], sheet: usize, depth: usize) -> EvalResult {
        let lookup = self.eval(&args[0], sheet, depth + 1)?;
        let (target, r0, c0, r1, c1) = self.range_arg(&args[1], sheet, depth + 1)?;
        if r0 != r1 && c0 != c1 {
            return Err(Failure::Unsupported);
        }
        let match_type = if args.len() == 3 {
            self.int_arg(&args[2], sheet, depth + 1)?
        } else {
            1
        };
        let len = if r0 == r1 { c1 - c0 + 1 } else { r1 - r0 + 1 };
        let mut found = None;
        for i in 0..len {
            self.spend(1, depth)?;
            let at = if r0 == r1 { (r0, c0 + i) } else { (r0 + i, c0) };
            let key = self.cell(target, at, depth + 1)?;
            let hit = match match_type {
                0 => lookup_matches(&lookup, &key),
                1 => compare_values(&key, &lookup) != Ordering::Greater,
                -1 => compare_values(&key, &lookup) != Ordering::Less,
                _ => return Err(Failure::Value),
            };
            if hit {
                found = Some(i as i64 + 1);
                if match_type == 0 {
                    break;
                }
            }
        }
        match found {
            Some(n) => finite(n as f64).map(Val::Num),
            None => Err(Failure::NotAvailable),
        }
    }

    fn aggregate(
        &mut self,
        name: &str,
        args: &[ASTNode],
        sheet: usize,
        depth: usize,
    ) -> EvalResult {
        let mut count = 0usize;
        let mut result = 0.0_f64;
        let add = |n: f64, count: &mut usize, result: &mut f64| {
            *result = match name {
                "MIN" | "MAX" if *count == 0 => n,
                "MIN" => result.min(n),
                "MAX" => result.max(n),
                _ => *result + n,
            };
            *count += 1;
        };
        for arg in args {
            if let ASTNodeType::Reference { reference, .. } = &arg.node_type {
                let (target, r0, c0, r1, c1) = self.resolve_range_ref(reference, sheet)?;
                for r in r0..=r1 {
                    for c in c0..=c1 {
                        self.spend(1, depth)?;
                        let raw = self.grid.sheets[target].cell(r, c);
                        match raw {
                            GridValue::Number(n) => {
                                let n = finite(*n)?;
                                add(n, &mut count, &mut result);
                            }
                            GridValue::Formula { .. } => {
                                match self.cell(target, (r, c), depth + 1) {
                                    Ok(Val::Num(n)) => add(n, &mut count, &mut result),
                                    Ok(_) => {}
                                    Err(e)
                                        if name == "COUNT"
                                            && matches!(
                                                e,
                                                Failure::DivisionByZero
                                                    | Failure::Overflow
                                                    | Failure::Value
                                                    | Failure::NotAvailable
                                                    | Failure::Ref
                                            ) => {}
                                    Err(e) => return Err(e),
                                }
                            }
                            _ => {}
                        }
                    }
                }
                continue;
            }
            let value = self.eval(arg, sheet, depth + 1)?;
            if name == "COUNT" {
                match &value {
                    Val::Num(_) | Val::Bool(_) => count += 1,
                    Val::Text(_) if to_number(&value).is_ok() => count += 1,
                    _ => {}
                }
            } else {
                add(to_number(&value)?, &mut count, &mut result);
            }
        }
        match name {
            "COUNT" => Ok(Val::Num(count as f64)),
            "AVERAGE" if count == 0 => Err(Failure::DivisionByZero),
            "AVERAGE" => finite(result / count as f64).map(Val::Num),
            _ => finite(result).map(Val::Num),
        }
    }
}

fn to_number(value: &Val) -> Number {
    match value {
        Val::Num(n) => finite(*n),
        Val::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Val::Blank => Ok(0.0),
        Val::Text(s) => {
            let text = s.trim();
            if let Some(percent) = text.strip_suffix('%') {
                percent
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .map(|n| n / 100.0)
                    .ok_or(Failure::Value)
            } else {
                text.parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or(Failure::Value)
            }
        }
    }
}

fn to_bool(value: &Val) -> Result<bool, Failure> {
    match value {
        Val::Bool(b) => Ok(*b),
        Val::Num(n) => Ok(*n != 0.0),
        Val::Blank => Ok(false),
        Val::Text(s) => {
            let text = s.trim();
            if text.eq_ignore_ascii_case("TRUE") {
                Ok(true)
            } else if text.eq_ignore_ascii_case("FALSE") {
                Ok(false)
            } else {
                Err(Failure::Value)
            }
        }
    }
}

fn to_text(value: &Val) -> String {
    match value {
        Val::Num(n) => crate::edit::format_number(*n),
        Val::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        Val::Blank => String::new(),
        Val::Text(s) => s.clone(),
    }
}

/// Excel ordering: numbers below text below logicals; blanks take the
/// other operand's kind (0, "", or FALSE).
fn compare_values(a: &Val, b: &Val) -> Ordering {
    use Val::*;
    match (a, b) {
        (Blank, Blank) => Ordering::Equal,
        (Blank, other) => compare_values(&zero_of(other), other),
        (other, Blank) => compare_values(other, &zero_of(other)),
        (Num(x), Num(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Text(x), Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Bool(x), Bool(y)) => x.cmp(y),
        _ => kind_rank(a).cmp(&kind_rank(b)),
    }
}

fn zero_of(value: &Val) -> Val {
    match value {
        Val::Text(_) => Val::Text(String::new()),
        Val::Bool(_) => Val::Bool(false),
        _ => Val::Num(0.0),
    }
}

fn kind_rank(value: &Val) -> u8 {
    match value {
        Val::Num(_) => 0,
        Val::Text(_) => 1,
        Val::Bool(_) => 2,
        Val::Blank => 0,
    }
}

/// Exact-lookup equality: numbers numerically, text case-insensitively
/// with wildcards in the lookup, logicals directly, blank as zero.
fn lookup_matches(lookup: &Val, candidate: &Val) -> bool {
    use Val::*;
    match (lookup, candidate) {
        (Blank, Blank) => true,
        (Blank, Num(n)) | (Num(n), Blank) => *n == 0.0,
        (Num(x), Num(y)) => x == y,
        (Text(x), Text(y)) => wildcard_match(x, y),
        (Bool(x), Bool(y)) => x == y,
        _ => false,
    }
}

/// Seconds since the Unix epoch, read from the system clock.
fn secs_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Excel serial number for a Unix timestamp: days since 1899-12-30
/// (Excel's leap-year-bug baseline), with the day fraction included for
/// NOW. Pure UTC — the preview documents this limit.
fn excel_serial(unix_secs: f64, with_time: bool) -> f64 {
    const UNIX_EPOCH_SERIAL: f64 = 25569.0; // 1970-01-01 in Excel serials
    const SECS_PER_DAY: f64 = 86400.0;
    let days = unix_secs / SECS_PER_DAY;
    if with_time {
        UNIX_EPOCH_SERIAL + days
    } else {
        (UNIX_EPOCH_SERIAL + days).floor()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CachedValue::{Bool, Number, Text};

    fn workbook(rows: &[&[&str]]) -> WorkbookGrid {
        let mut sheet = crate::edit::SheetGrid::new("Data".into());
        sheet.rows = rows
            .iter()
            .map(|row| row.iter().map(|s| GridValue::parse_edit_text(s)).collect())
            .collect();
        WorkbookGrid {
            sheets: vec![sheet],
            truncated: false,
        }
    }

    fn workbook2(sheets: &[(&str, Vec<Vec<&str>>)]) -> WorkbookGrid {
        WorkbookGrid {
            sheets: sheets
                .iter()
                .map(|(name, rows)| {
                    let mut sheet = crate::edit::SheetGrid::new((*name).into());
                    sheet.rows = rows
                        .iter()
                        .map(|row| row.iter().map(|s| GridValue::parse_edit_text(s)).collect())
                        .collect();
                    sheet
                })
                .collect(),
            truncated: false,
        }
    }

    #[test]
    fn evaluates_math_text_and_format_functions() {
        let grid = workbook(&[
            &[
                "-7.3",
                "3",
                "=MOD(A1,B1)",
                "=INT(A1)",
                "=POWER(B1,2)",
                "=SQRT(B1)",
                "=ROUNDUP(A1,0)",
                "=ROUNDDOWN(A1,0)",
                "=FLOOR(A1,B1)",
                "=CEILING(A1,B1)",
            ],
            &[
                "alice",
                "bob",
                "  a  b ",
                "hello world",
                "=UPPER(A2)",
                "=LOWER(B2)",
                "=TRIM(C2)",
                "=PROPER(D2)",
            ],
            &[
                "4",
                "5",
                "6",
                "",
                "",
                "",
                "=COUNTBLANK(E3:F3)",
                "=SUMPRODUCT(A3:C3,A3:C3)",
                "=TEXT(1234.5,\"$#,##0.00\")",
                "",
            ],
        ]);
        let r = preview(&grid, 0);
        let num = |rc: (usize, usize)| match &r[&rc] {
            Number(n) => *n,
            other => panic!("numeric at {rc:?}, got {other:?}"),
        };
        assert!(
            (num((0, 2)) - 1.7).abs() < 1e-9,
            "MOD keeps the divisor's sign"
        );
        assert_eq!(num((0, 3)), -8.0, "INT floors toward -inf");
        assert_eq!(num((0, 4)), 9.0);
        assert!((num((0, 5)) - 3.0_f64.sqrt()).abs() < 1e-9);
        assert_eq!(num((0, 6)), -8.0, "ROUNDUP away from zero");
        assert_eq!(num((0, 7)), -7.0, "ROUNDDOWN toward zero");
        assert_eq!(num((0, 8)), -9.0, "FLOOR steps down");
        assert_eq!(num((0, 9)), -6.0, "CEILING steps up");
        let txt = |rc: (usize, usize)| match &r[&rc] {
            Text(t) => t.clone(),
            other => panic!("text at {rc:?}, got {other:?}"),
        };
        assert_eq!(txt((1, 4)), "ALICE");
        assert_eq!(txt((1, 5)), "bob");
        assert_eq!(txt((1, 6)), "a b");
        assert_eq!(txt((1, 7)), "Hello World");
        assert_eq!(num((2, 6)), 2.0, "COUNTBLANK over two empty cells");
        assert_eq!(num((2, 7)), 77.0, "SUMPRODUCT squares the row and sums");
        assert_eq!(txt((2, 8)), "$1,234.50", "TEXT with a currency code");
    }

    #[test]
    fn evaluates_criteria_functions_like_excel() {
        let gt75 = "=COUNTIF(A1:A3,\">75\")";
        let awild = "=COUNTIF(B1:B3,\"a*\")";
        let sumif = "=SUMIF(A1:A3,\">75\")";
        let sumif3 = "=SUMIF(A1:A3,\">75\",C1:C3)";
        let avgif = "=AVERAGEIF(A1:A3,\">75\")";
        let grid = workbook(&[
            &["80", "alice", "west", gt75, awild],
            &["60", "bob", "east", sumif, sumif3],
            &["90", "carol", "west", avgif, "=COUNTA(A1:C3)"],
        ]);
        let r = preview(&grid, 0);
        assert_eq!(r[&(0, 3)], Number(2.0), "COUNTIF >75: 80 and 90");
        assert_eq!(r[&(0, 4)], Number(1.0), "COUNTIF wildcard a*: alice only");
        assert_eq!(r[&(1, 3)], Number(170.0), "SUMIF >75: 80+90");
        assert_eq!(r[&(2, 4)], Number(9.0), "COUNTA over 3x3 filled range");
        let avg = match &r[&(2, 3)] {
            Number(n) => *n,
            other => panic!("AVERAGEIF numeric, got {other:?}"),
        };
        assert_eq!(avg, 85.0);
        // COUNTA with blanks: only filled cells count.
        let sparse = workbook(&[&["1", "", "=A1+1", "=COUNTA(A1:C1)"]]);
        let rs = preview(&sparse, 0);
        assert_eq!(
            rs[&(0, 3)],
            Number(2.0),
            "empty B1 not counted, formula C1 counted"
        );
    }

    #[test]
    fn evaluates_text_math_and_date_functions() {
        let grid = workbook(&[&[
            "hello world",
            "=LEN(A1)",
            "=LEFT(A1,5)",
            "=RIGHT(A1,5)",
            "=MID(A1,7,5)",
            "=UPPERCASE?",
        ]]);
        // UPPERCASE is not a supported function: it must fall back to the
        // cache (unsupported), while the real text functions evaluate.
        let results = preview(&grid, 0);
        assert_eq!(results[&(0, 1)], Number(11.0));
        assert_eq!(results[&(0, 2)], Text("hello".into()));
        assert_eq!(results[&(0, 3)], Text("world".into()));
        assert_eq!(results[&(0, 4)], Text("world".into()));
        let grid2 = workbook(&[&[
            "5",
            "2.4",
            "=ROUND(B1,0)",
            "=ABS(-A1)",
            "=CONCAT(A1,\"-\",B1)",
        ]]);
        let r2 = preview(&grid2, 0);
        assert_eq!(r2[&(0, 2)], Number(2.0));
        assert_eq!(r2[&(0, 3)], Number(5.0));
        assert_eq!(r2[&(0, 4)], Text("5-2.4".into()));
        let today = workbook(&[&["=TODAY()", "=NOW()"]]);
        let r3 = preview(&today, 0);
        let (Number(t), Number(n)) = (r3[&(0, 0)].clone(), r3[&(0, 1)].clone()) else {
            panic!("TODAY/NOW must evaluate to numbers");
        };
        assert!(
            (45000.0..=60000.0).contains(&t),
            "TODAY serial in a sane range: {t}"
        );
        assert!(n >= t, "NOW >= TODAY");
    }

    #[test]
    fn recomputes_dependencies_without_changing_saved_caches() {
        let mut grid = workbook(&[&["3", "=C1*2+1", "=-$A$1+50%", "=A1^2", "=A1+A2"]]);
        if let GridValue::Formula { cached, .. } = &mut grid.sheets[0].rows[0][2] {
            *cached = Some(Number(900.0));
        }
        let original = grid.clone();
        let results = preview(&grid, 0);
        assert_eq!(results[&(0, 1)], Number(-4.0));
        assert_eq!(results[&(0, 3)], Number(9.0));
        assert_eq!(results[&(0, 4)], Number(3.0));
        assert_eq!(grid, original);
        grid.sheets[0].rows[0][0] = GridValue::Number(5.0);
        assert_eq!(preview(&grid, 0)[&(0, 1)], Number(-8.0));
    }

    #[test]
    fn numeric_aggregates_ignore_blanks_text_and_logicals_in_references() {
        let grid = workbook(&[
            &["1", "text", "=SUM(A1:B3,5)", "=COUNT(A1:B3)"],
            &["4", "TRUE", "=MIN(A1:B3)", "=MAX(A1:B3)"],
            &["=A1+3", "", "=average(A1:B3)", "=AVERAGE(B1:B3)"],
        ]);
        let results = preview(&grid, 0);
        for (row, col, n) in [(0, 2, 14.), (0, 3, 3.), (1, 2, 1.), (1, 3, 4.), (2, 2, 3.)] {
            assert_eq!(results[&(row, col)], Number(n));
        }
        assert_eq!(results[&(2, 3)], Text("#DIV/0!".into()));
    }

    #[test]
    fn cycles_and_arithmetic_errors_propagate() {
        let grid = workbook(&[&["=B1", "=SUM(A1:A2)", "=3/0", "=C1+1", "=10^500"]]);
        let results = preview(&grid, 0);
        for (col, error) in ["#CYCLE!", "#CYCLE!", "#DIV/0!", "#DIV/0!", "#NUM!"]
            .iter()
            .enumerate()
        {
            assert_eq!(results[&(0, col)], Text(error.to_string()));
        }
    }

    #[test]
    fn unsupported_or_expensive_inputs_are_omitted() {
        let long = format!("={}1", "-".repeat(10_000));
        let grid = workbook(&[&[
            "=INDIRECT(A2)",
            "=A1+1",
            "=[Other.xlsx]Data!A1",
            "=SUM(A1:B999999)",
            "=SUM(A:A)",
            "=1+",
            &long,
        ]]);
        assert!(preview(&grid, 0).is_empty());
        assert!(preview(&grid, 1).is_empty());
    }

    #[test]
    fn text_bool_concat_and_comparison_results() {
        let grid = workbook(&[&[
            "hello",
            "=A1&\"!\"",
            "=IF(3>2,\"big\",\"small\")",
            "=3<2",
            "=\"5\"+1",
            "=TRUE+1",
            "=A1",
        ]]);
        let results = preview(&grid, 0);
        assert_eq!(results[&(0, 1)], Text("hello!".into()));
        assert_eq!(results[&(0, 2)], Text("big".into()));
        assert_eq!(results[&(0, 3)], Bool(false));
        assert_eq!(results[&(0, 4)], Number(6.0));
        assert_eq!(results[&(0, 5)], Number(2.0));
        assert_eq!(results[&(0, 6)], Text("hello".into()));
    }

    #[test]
    fn if_is_lazy_and_iferror_recovers() {
        let grid = workbook(&[&[
            "=IF(FALSE,1/0,42)",
            "=IF(TRUE,7,1/0)",
            "=IFERROR(1/0,9)",
            "=A1+1",
            "=AND(1<2,2<3)",
            "=NOT(FALSE)",
            "=OR(1>2,3>2)",
        ]]);
        let results = preview(&grid, 0);
        assert_eq!(results[&(0, 0)], Number(42.0));
        assert_eq!(results[&(0, 1)], Number(7.0));
        assert_eq!(results[&(0, 2)], Number(9.0));
        assert_eq!(results[&(0, 3)], Number(43.0));
        assert_eq!(results[&(0, 4)], Bool(true));
        assert_eq!(results[&(0, 5)], Bool(true));
        assert_eq!(results[&(0, 6)], Bool(true));
    }

    #[test]
    fn cross_sheet_and_lookup_formulas() {
        let grid = workbook2(&[
            (
                "Data",
                vec![
                    vec!["a", "10", "", "1", "100"],
                    vec!["b", "20", "", "2", "200"],
                    vec!["c", "30", "", "3", "300"],
                    vec!["='Second'!A1*2"],
                    vec!["=Second!A1+1"],
                    vec!["=VLOOKUP(\"b\",A1:B3,2,FALSE)"],
                    vec!["=INDEX(B1:B3,MATCH(\"c\",A1:A3,0))"],
                    vec!["=MATCH(\"zz\",A1:A3,0)"],
                    vec!["=VLOOKUP(2,D1:E3,2,TRUE)"],
                ],
            ),
            ("Second", vec![vec!["21"]]),
        ]);
        let results = preview(&grid, 0);
        assert_eq!(results[&(3, 0)], Number(42.0), "quoted cross-sheet ref");
        assert_eq!(results[&(4, 0)], Number(22.0), "plain cross-sheet ref");
        assert_eq!(results[&(5, 0)], Number(20.0), "exact VLOOKUP");
        assert_eq!(results[&(6, 0)], Number(30.0), "INDEX/MATCH");
        assert_eq!(results[&(7, 0)], Text("#N/A!".into()), "MATCH miss");
        assert_eq!(results[&(8, 0)], Number(200.0), "approximate VLOOKUP");
        // Only the requested sheet's entries are returned.
        let other = preview(&grid, 1);
        assert!(other.is_empty(), "Second has no formulas: {other:?}");
    }
}
