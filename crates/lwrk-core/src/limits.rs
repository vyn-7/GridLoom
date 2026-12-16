//! Resource limits applied while inspecting a workbook and scanning a folder.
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
    /// Maximum number of entries in the workbook ZIP container. Checked
    /// before the workbook parser opens the container.
    pub max_archive_entries: usize,
    /// Maximum sum of declared uncompressed entry sizes in the container.
    pub max_archive_uncompressed_bytes: u64,
    /// Maximum compression ratio (uncompressed / compressed) allowed for one
    /// non-empty archive entry. A high ratio is a zip-bomb signal, not proof
    /// of malice.
    pub max_compression_ratio: u64,
    /// Maximum bytes read from a `vbaProject.bin` entry during preflight. The
    /// entry is decompressed to a sink under this cap before calamine is
    /// allowed to parse it, so a lying central directory cannot force an
    /// unbounded read.
    pub max_vba_project_bytes: u64,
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
            max_archive_entries: 20_000,
            max_archive_uncompressed_bytes: 512 * 1024 * 1024,
            max_compression_ratio: 1_000,
            max_vba_project_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Limits for a folder scan. These wrap per-workbook analysis limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanLimits {
    /// Maximum directory entries visited, including files and directories.
    pub max_entries: usize,
    /// Maximum supported workbook files collected for analysis.
    pub max_files: usize,
    /// Maximum directory depth below the selected root. Depth zero scans only
    /// files directly inside the root.
    pub max_depth: usize,
    /// Maximum unsupported or skipped file records retained for the report.
    pub max_recorded_skips: usize,
    /// Maximum dependency-graph edges retained for the report.
    pub max_graph_edges: usize,
    /// Per-workbook limits.
    pub analysis: AnalysisLimits,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_files: 10_000,
            max_depth: 32,
            max_recorded_skips: 200,
            max_graph_edges: 100_000,
            analysis: AnalysisLimits::default(),
        }
    }
}
