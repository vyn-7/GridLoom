//! Resource limits applied while inspecting a workbook.
//!
//! These limits are guardrails, not a proof of bounded memory use. The
//! underlying reader (calamine 0.40) performs its own allocation before this
//! crate can observe individual entries, so the adapter applies limits to the
//! data it iterates and reports every limit trigger as an explicit warning
//! rather than silently truncating results.

/// Default limits for a single workbook inspection.
///
/// Values are deliberately conservative for the MVP and must be revisited
/// against measured synthetic fixtures before being presented to users.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisLimits {
    /// Maximum source file size in bytes accepted by the adapter.
    pub max_file_bytes: u64,
    /// Maximum number of sheets read before the sheet list is truncated.
    pub max_sheets: usize,
    /// Maximum number of cells with formulas read per workbook.
    pub max_formulas: usize,
    /// Maximum formula text length in characters. Excel itself limits a
    /// formula to 8192 characters.
    pub max_formula_chars: usize,
    /// Maximum number of defined names read.
    pub max_defined_names: usize,
    /// Maximum number of VBA modules whose names are read.
    pub max_vba_modules: usize,
}

impl Default for AnalysisLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: 64 * 1024 * 1024,
            max_sheets: 512,
            max_formulas: 200_000,
            max_formula_chars: 8_192,
            max_defined_names: 65_536,
            max_vba_modules: 512,
        }
    }
}
