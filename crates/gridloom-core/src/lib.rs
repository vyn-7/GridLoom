//! Analysis core for GridLoom.
//!
//! This crate reads supported Excel workbooks as untrusted data. It never
//! executes VBA, evaluates formulas, activates external links, or writes to
//! source files. Every module here is independent of Tauri so it can be
//! tested and reused without a desktop shell.
//!
//! Phase 2 scope: bounded scan pipeline, archive preflight hardening,
//! fingerprinting, dependency graph, findings, and deterministic report DTOs.
//! Phase 3 adds SQLite persistence and migrations. UI IPC integration lands in
//! later phases.

pub mod archive;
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
