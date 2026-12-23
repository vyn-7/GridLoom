//! Analysis core for GridLoom.
//!
//! The scanner treats workbooks as untrusted data and never evaluates
//! formulas. The editor separately previews a bounded subset of formulas
//! within the same workbook for display (`calculate`).
//! Neither runs VBA, activates external links, or writes to source files.
//!
//! Phase 2 scope: bounded scan pipeline, archive preflight hardening,
//! fingerprinting, dependency graph, findings, and deterministic report DTOs.
//! Phase 3 adds SQLite persistence and migrations. UI IPC integration lands in
//! later phases.

pub mod archive;
pub mod calculate;
pub mod dependencies;
pub mod domain;
pub mod edit;
pub mod export;
pub mod findings;
pub mod fingerprint;
pub mod formula;
pub mod graph;
pub mod limits;
pub mod persistence;
pub mod repair;
pub mod scan;
mod text;
pub mod traverse;
pub mod workbook;
