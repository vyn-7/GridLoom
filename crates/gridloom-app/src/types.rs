use serde::Serialize;

use gridloom_core::persistence::ScanRun;

/// Static app facts and disclosed runtime limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LimitsInfo {
    pub max_file_bytes: u64,
    pub max_files: usize,
    pub max_depth: usize,
    pub max_entries: usize,
    pub max_graph_edges: usize,
    pub max_vba_project_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub static_analysis_only: bool,
    pub database_path: String,
    pub database_ready: bool,
    pub database_error: Option<String>,
    pub database_size_bytes: Option<u64>,
    pub limits: LimitsInfo,
}

/// Project row plus its most recent scan summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectSummary {
    pub id: i64,
    pub name: String,
    pub root_path: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub latest_run: Option<ScanRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanStarted {
    pub scan_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CancelScanResult {
    pub cancellation_requested: bool,
}

/// Progress reported for stage names/counts and the current relative path only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanProgressEvent {
    pub scan_id: i64,
    pub project_id: i64,
    pub stage: &'static str,
    pub files_seen: usize,
    pub files_completed: usize,
    pub current_relative_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanFinishedEvent {
    pub scan_id: i64,
    pub project_id: i64,
    pub status: gridloom_core::persistence::RunStatus,
    pub error_summary: Option<String>,
    pub files_seen: usize,
    pub files_completed: usize,
}
