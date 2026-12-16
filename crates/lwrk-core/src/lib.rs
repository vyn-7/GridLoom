//! Analysis core for Legacy Workbook Rescue Kit (LWRK).
//!
//! This crate reads supported Excel workbooks as untrusted data. It never
//! executes VBA, evaluates formulas, activates external links, or writes to
//! source files. Every module here is independent of Tauri so it can be
//! tested and reused without a desktop shell.
//!
//! Phase 1 scope: workbook metadata extraction (calamine adapter) and formula
//! reference extraction (formualizer adapter). Higher-level scan orchestration,
//! persistence, and reports land in later phases.

pub mod formula;
pub mod limits;
pub mod workbook;
