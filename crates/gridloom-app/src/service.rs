//! Application state, validated actions, and background scan workers.
//!
//! All actions validate arguments here before touching the database or the
//! filesystem. Long scans run on dedicated threads outside the state mutex and
//! report actual stage names/counts through [`EventSink`].

use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gridloom_core::dependencies::{DependencySummary, summarize_dependencies};
use gridloom_core::domain::ScanReport;
use gridloom_core::edit::{EditError, WorkbookGrid, read_workbook_grid, write_workbook_copy};
use gridloom_core::limits::ScanLimits;
use gridloom_core::persistence::{
    Database, PersistenceError, Project, RunStatus, ScanRun, VersionInfo,
};
use gridloom_core::repair::{RepairError, RepairReport, repair_workbook_copy as core_repair};
use gridloom_core::scan::{
    ScanError as CoreScanError, ScanOutcome, ScanProgress, scan_directory_with_progress,
};
use gridloom_core::traverse::DiscoveryError;

use crate::errors::AppError;
use crate::events::{AppEvent, EventSink};
use crate::types::{
    AppInfo, LimitsInfo, ProjectSummary, ScanFinishedEvent, ScanProgressEvent, ScanStarted,
};

/// Maximum number of recent projects returned by `list_projects`.
const MAX_RECENT_PROJECTS: u32 = 200;
/// Maximum number of scan runs read per project summary.
const LATEST_RUN_LIMIT: u32 = 1;

struct ActiveScan {
    project_id: i64,
    cancel: Arc<AtomicBool>,
}

struct Inner {
    database: Option<Database>,
    database_error: Option<String>,
    active_scans: HashMap<i64, ActiveScan>,
}

/// Process-wide application state. One mutex keeps database access and
/// active-scan registration atomic; scans run outside the lock.
pub struct AppState {
    inner: Mutex<Inner>,
    database_path: PathBuf,
    limits: ScanLimits,
}

pub(crate) struct PreparedScan {
    pub(crate) scan_id: i64,
    pub(crate) project_id: i64,
    pub(crate) root_path: PathBuf,
    pub(crate) cancel: Arc<AtomicBool>,
}

impl AppState {
    pub(crate) fn new(database_path: PathBuf, database: Result<Database, String>) -> Self {
        let (database, database_error) = match database {
            Ok(database) => (Some(database), None),
            Err(message) => (None, Some(message)),
        };
        Self {
            inner: Mutex::new(Inner {
                database,
                database_error,
                active_scans: HashMap::new(),
            }),
            database_path,
            limits: ScanLimits::default(),
        }
    }

    fn lock_inner(&self) -> Result<std::sync::MutexGuard<'_, Inner>, AppError> {
        self.inner.lock().map_err(|_| AppError::internal_state())
    }

    pub fn app_info(&self) -> AppInfo {
        let (database_ready, database_error) = match self.inner.lock() {
            Ok(inner) => (inner.database.is_some(), inner.database_error.clone()),
            Err(_) => (false, Some(AppError::internal_state().message)),
        };
        let database_size_bytes = fs::metadata(&self.database_path)
            .ok()
            .filter(|metadata| metadata.is_file())
            .map(|metadata| metadata.len());
        let limits = &self.limits;
        AppInfo {
            name: "GridLoom",
            version: env!("CARGO_PKG_VERSION"),
            static_analysis_only: true,
            database_path: self.database_path.to_string_lossy().into_owned(),
            database_ready,
            database_error,
            database_size_bytes,
            limits: LimitsInfo {
                max_file_bytes: limits.analysis.max_file_bytes,
                max_files: limits.max_files,
                max_depth: limits.max_depth,
                max_entries: limits.max_entries,
                max_graph_edges: limits.max_graph_edges,
                max_vba_project_bytes: limits.analysis.max_vba_project_bytes,
            },
        }
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectSummary>, AppError> {
        let inner = self.lock_inner()?;
        let database = inner
            .database
            .as_ref()
            .ok_or_else(AppError::database_unavailable)?;
        let projects = database
            .list_projects(MAX_RECENT_PROJECTS)
            .map_err(AppError::from_persistence)?;
        projects
            .into_iter()
            .map(|project| project_summary(database, project))
            .collect()
    }

    pub fn get_project(&self, project_id: i64) -> Result<ProjectSummary, AppError> {
        validate_id(project_id, "project id")?;
        let inner = self.lock_inner()?;
        let database = inner
            .database
            .as_ref()
            .ok_or_else(AppError::database_unavailable)?;
        let project = database
            .get_project(project_id)
            .map_err(AppError::from_persistence)?
            .ok_or_else(|| AppError::not_found("The requested project no longer exists."))?;
        project_summary(database, project)
    }

    pub fn create_project(&self, name: &str, root_path: &str) -> Result<ProjectSummary, AppError> {
        let canonical_root = validate_root_path(root_path)?;
        let mut inner = self.lock_inner()?;
        let database = inner
            .database
            .as_mut()
            .ok_or_else(AppError::database_unavailable)?;
        let project = database
            .create_project(name, &canonical_root)
            .map_err(AppError::from_persistence)?;
        Ok(project_to_summary(project, None))
    }

    pub fn delete_project(&self, project_id: i64) -> Result<(), AppError> {
        validate_id(project_id, "project id")?;
        let mut inner = self.lock_inner()?;
        if inner
            .active_scans
            .values()
            .any(|scan| scan.project_id == project_id)
        {
            return Err(AppError::new(
                "invalid_state",
                "A scan for this project is still running. Cancel it or wait for it to finish before deleting the project.",
            ));
        }
        let database = inner
            .database
            .as_mut()
            .ok_or_else(AppError::database_unavailable)?;
        let deleted = database
            .delete_project(project_id)
            .map_err(AppError::from_persistence)?;
        if deleted {
            Ok(())
        } else {
            Err(AppError::not_found(
                "The requested project no longer exists.",
            ))
        }
    }

    pub(crate) fn prepare_scan(&self, project_id: i64) -> Result<PreparedScan, AppError> {
        validate_id(project_id, "project id")?;
        let mut inner = self.lock_inner()?;
        let project = match inner.database.as_ref() {
            Some(database) => database
                .get_project(project_id)
                .map_err(AppError::from_persistence)?
                .ok_or_else(|| AppError::not_found("The requested project no longer exists."))?,
            None => return Err(AppError::database_unavailable()),
        };
        let root_path = resolve_saved_root(&project)?;
        if inner
            .active_scans
            .values()
            .any(|scan| scan.project_id == project_id)
        {
            return Err(AppError::new(
                "invalid_state",
                "A scan for this project is already running.",
            ));
        }
        let database = inner
            .database
            .as_mut()
            .ok_or_else(AppError::database_unavailable)?;
        let run = database
            .start_scan_run(project_id, &VersionInfo::current())
            .map_err(AppError::from_persistence)?;
        let cancel = Arc::new(AtomicBool::new(false));
        inner.active_scans.insert(
            run.id,
            ActiveScan {
                project_id,
                cancel: cancel.clone(),
            },
        );
        Ok(PreparedScan {
            scan_id: run.id,
            project_id,
            root_path,
            cancel,
        })
    }

    pub fn cancel_scan(&self, scan_id: i64) -> Result<bool, AppError> {
        validate_id(scan_id, "scan id")?;
        let inner = self.lock_inner()?;
        if let Some(active) = inner.active_scans.get(&scan_id) {
            active.cancel.store(true, Ordering::SeqCst);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub(crate) fn complete_scan_run(
        &self,
        scan_id: i64,
        report: &ScanReport,
        cancel: &AtomicBool,
    ) -> Result<ScanRun, AppError> {
        let mut inner = self.lock_inner()?;
        let result = match inner.database.as_mut() {
            Some(database) => {
                if cancel.load(Ordering::SeqCst) {
                    database.mark_scan_cancelled(
                        scan_id,
                        Some("Scan cancelled by user before results were saved."),
                    )
                } else {
                    match database.finish_scan_run(scan_id, report) {
                        Ok(run) => Ok(run),
                        Err(error) => {
                            let _ = database.mark_scan_failed(
                                scan_id,
                                "The scan report could not be saved to the local database.",
                            );
                            Err(error)
                        }
                    }
                }
            }
            None => Err(PersistenceError::Configuration(
                "database unavailable while saving scan results",
            )),
        };
        inner.active_scans.remove(&scan_id);
        result.map_err(AppError::from_persistence)
    }

    pub(crate) fn terminate_scan_run(
        &self,
        scan_id: i64,
        cancelled: bool,
        summary: &str,
    ) -> Result<ScanRun, AppError> {
        let mut inner = self.lock_inner()?;
        let result = match inner.database.as_mut() {
            Some(database) => {
                if cancelled {
                    database.mark_scan_cancelled(scan_id, Some(summary))
                } else {
                    database.mark_scan_failed(scan_id, summary)
                }
            }
            None => Err(PersistenceError::Configuration(
                "database unavailable while recording scan status",
            )),
        };
        inner.active_scans.remove(&scan_id);
        result.map_err(AppError::from_persistence)
    }

    pub fn get_scan_report(&self, scan_id: i64) -> Result<ScanReport, AppError> {
        validate_id(scan_id, "scan id")?;
        let inner = self.lock_inner()?;
        let database = inner
            .database
            .as_ref()
            .ok_or_else(AppError::database_unavailable)?;
        let report = database
            .load_scan_report(scan_id)
            .map_err(AppError::from_persistence)?;
        report
            .ok_or_else(|| AppError::not_found("No completed scan report is stored for that scan."))
    }

    /// Derive the workbook/sheet-level dependency table from the stored report.
    ///
    /// This reads the same stored graph as `get_scan_report` and returns only
    /// aggregated rows; no workbook file is opened and nothing is persisted.
    pub fn get_dependency_table(&self, scan_id: i64) -> Result<DependencySummary, AppError> {
        let report = self.get_scan_report(scan_id)?;
        Ok(summarize_dependencies(&report.graph))
    }

    /// Open one workbook from a project as an editable grid. The file is
    /// read live from disk under the project root; nothing is persisted.
    pub fn open_workbook_grid(
        &self,
        project_id: i64,
        relative_path: &str,
    ) -> Result<WorkbookGrid, AppError> {
        let source = self.resolve_project_file(project_id, relative_path)?;
        read_workbook_grid(&source, &self.limits.analysis)
            .map_err(|e| AppError::new("read_failed", e.to_string()))
    }

    /// Absolute path of a workbook inside a project, for user-initiated
    /// "open with the default app" actions. Read-only resolution with the
    /// same traversal rejection as every other file access.
    pub fn workbook_path(&self, project_id: i64, relative_path: &str) -> Result<PathBuf, AppError> {
        self.resolve_project_file(project_id, relative_path)
    }

    /// Canonical project root, used for copy-destination containment checks.
    fn project_root(&self, project_id: i64) -> Result<PathBuf, AppError> {
        let summary = self.get_project(project_id)?;
        validate_root_path(&summary.root_path).map_err(|_| {
            AppError::new(
                "invalid_root",
                "The project folder is no longer accessible. Restore the folder or create a new project.",
            )
        })
    }

    /// Save an edited grid as a NEW `.xlsx` file at `destination`. The
    /// source workbook is never modified; an existing destination needs
    /// `overwrite = true` (the UI asks for confirmation first).
    pub fn save_workbook_copy(
        &self,
        project_id: i64,
        relative_path: &str,
        grid: &WorkbookGrid,
        destination: &Path,
        overwrite: bool,
    ) -> Result<PathBuf, AppError> {
        let source = self.resolve_project_file(project_id, relative_path)?;
        let project_root = self.project_root(project_id)?;
        let dest = validate_copy_destination(&source, &project_root, destination, overwrite)?;
        write_workbook_copy(grid, &dest, overwrite).map_err(map_edit_error)?;
        Ok(dest)
    }

    /// Repair a damaged workbook into a NEW file at `destination` by
    /// rebuilding its package from readable entries. The source is only
    /// read; an existing destination needs `overwrite = true`.
    pub fn repair_workbook_copy(
        &self,
        project_id: i64,
        relative_path: &str,
        destination: &Path,
        overwrite: bool,
    ) -> Result<RepairReport, AppError> {
        let source = self.resolve_project_file(project_id, relative_path)?;
        let project_root = self.project_root(project_id)?;
        let dest = validate_copy_destination(&source, &project_root, destination, overwrite)?;
        core_repair(&source, &dest, &self.limits.analysis, overwrite).map_err(map_repair_error)
    }

    /// Resolve `relative_path` inside the project root to a canonical file
    /// path, rejecting absolute paths, parent traversal, and escapes.
    fn resolve_project_file(
        &self,
        project_id: i64,
        relative_path: &str,
    ) -> Result<PathBuf, AppError> {
        validate_id(project_id, "project id")?;
        if relative_path.is_empty() || relative_path.contains('\0') {
            return Err(AppError::invalid_input(
                "Invalid workbook path for this project.",
            ));
        }
        let rel = Path::new(relative_path);
        let escapes = rel.is_absolute()
            || rel.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            });
        if escapes {
            return Err(AppError::invalid_input(
                "Invalid workbook path for this project.",
            ));
        }
        let summary = self.get_project(project_id)?;
        let root = validate_root_path(&summary.root_path).map_err(|_| {
            AppError::new(
                "invalid_root",
                "The project folder is no longer accessible. Restore the folder or create a new project.",
            )
        })?;
        let joined = root.join(rel);
        let canonical = fs::canonicalize(&joined).map_err(|_| {
            AppError::not_found("The requested workbook no longer exists in this project.")
        })?;
        if !canonical.starts_with(&root) {
            return Err(AppError::invalid_input(
                "Invalid workbook path for this project.",
            ));
        }
        if !canonical.is_file() {
            return Err(AppError::not_found(
                "The requested workbook no longer exists in this project.",
            ));
        }
        Ok(canonical)
    }

    /// Start a background scan after validating the project and its saved root.
    ///
    /// Returns as soon as the scan run is registered and the worker thread has
    /// been spawned. Progress and terminal events go to `events`.
    pub fn start_scan(
        self: &Arc<Self>,
        project_id: i64,
        events: Arc<dyn EventSink>,
    ) -> Result<ScanStarted, AppError> {
        let prepared = self.prepare_scan(project_id)?;
        let scan_id = prepared.scan_id;
        spawn_scan(self.clone(), prepared, events);
        Ok(ScanStarted { scan_id })
    }
}

fn spawn_scan(state: Arc<AppState>, prepared: PreparedScan, events: Arc<dyn EventSink>) {
    let PreparedScan {
        scan_id,
        project_id,
        root_path,
        cancel,
    } = prepared;
    let fallback_state = state.clone();
    let fallback_events = events.clone();
    let spawn_result = std::thread::Builder::new()
        .name("gridloom-scan".to_string())
        .spawn(move || run_scan_worker(state, scan_id, project_id, root_path, cancel, events));
    if spawn_result.is_err() {
        let (status, error_summary) = match fallback_state.terminate_scan_run(
            scan_id,
            false,
            "The scan worker could not be started. Source workbooks were not modified.",
        ) {
            Ok(run) => (run.status, run.error_summary),
            Err(error) => (RunStatus::Failed, Some(error.message)),
        };
        fallback_events.emit(AppEvent::ScanFinished(ScanFinishedEvent {
            scan_id,
            project_id,
            status,
            error_summary,
            files_seen: 0,
            files_completed: 0,
        }));
    }
}

fn run_scan_worker(
    state: Arc<AppState>,
    scan_id: i64,
    project_id: i64,
    root_path: PathBuf,
    cancel: Arc<AtomicBool>,
    events: Arc<dyn EventSink>,
) {
    let files_seen = Cell::new(0usize);
    let files_completed = Cell::new(0usize);

    let body = || -> (RunStatus, Option<String>) {
        let mut on_progress = |progress: &ScanProgress| {
            files_seen.set(progress.files_seen);
            files_completed.set(progress.files_completed);
            events.emit(AppEvent::ScanProgress(ScanProgressEvent {
                scan_id,
                project_id,
                stage: progress.stage.label(),
                files_seen: progress.files_seen,
                files_completed: progress.files_completed,
                current_relative_path: progress.current_relative_path.clone(),
            }));
        };

        let outcome =
            scan_directory_with_progress(&root_path, &state.limits, &mut on_progress, &|| {
                cancel.load(Ordering::SeqCst)
            });

        match outcome {
            Ok(ScanOutcome::Report(report)) => {
                if cancel.load(Ordering::SeqCst) {
                    let summary = "Scan cancelled by user before results were saved.";
                    match state.terminate_scan_run(scan_id, true, summary) {
                        Ok(run) => (run.status, run.error_summary),
                        Err(error) => (RunStatus::Failed, Some(error.message)),
                    }
                } else {
                    files_seen.set(report.totals.candidate_files);
                    files_completed.set(report.totals.candidate_files);
                    events.emit(AppEvent::ScanProgress(ScanProgressEvent {
                        scan_id,
                        project_id,
                        stage: "saving_results",
                        files_seen: report.totals.candidate_files,
                        files_completed: report.totals.candidate_files,
                        current_relative_path: None,
                    }));
                    match state.complete_scan_run(scan_id, &report, &cancel) {
                        Ok(run) => (run.status, run.error_summary),
                        Err(error) => (RunStatus::Failed, Some(error.message)),
                    }
                }
            }
            Ok(ScanOutcome::Cancelled(info)) => {
                let summary = if info.files_seen == 0 {
                    "Cancelled by user before any workbooks were inspected.".to_string()
                } else {
                    format!(
                        "Cancelled by user after {} of {} workbooks.",
                        info.files_completed, info.files_seen
                    )
                };
                match state.terminate_scan_run(scan_id, true, &summary) {
                    Ok(run) => (run.status, run.error_summary),
                    Err(error) => (RunStatus::Failed, Some(error.message)),
                }
            }
            Err(error) => {
                let summary = scan_error_summary(&error);
                match state.terminate_scan_run(scan_id, false, summary) {
                    Ok(run) => (run.status, run.error_summary),
                    Err(error) => (RunStatus::Failed, Some(error.message)),
                }
            }
        }
    };

    let (status, error_summary) = match catch_unwind(AssertUnwindSafe(body)) {
        Ok(outcome) => outcome,
        Err(_) => {
            let summary = "The scan stopped unexpectedly before a report was stored. Source workbooks were not modified.";
            match state.terminate_scan_run(scan_id, false, summary) {
                Ok(run) => (run.status, run.error_summary),
                Err(error) => (RunStatus::Failed, Some(error.message)),
            }
        }
    };

    events.emit(AppEvent::ScanFinished(ScanFinishedEvent {
        scan_id,
        project_id,
        status,
        error_summary,
        files_seen: files_seen.get(),
        files_completed: files_completed.get(),
    }));
}

/// Validate a copy destination: inside an existing folder, named `.xlsx`,
/// never the source file itself, and existing files need `overwrite`.
/// Returns the destination with a canonical parent directory.
fn validate_copy_destination(
    source: &Path,
    project_root: &Path,
    destination: &Path,
    overwrite: bool,
) -> Result<PathBuf, AppError> {
    let invalid = |message: &str| AppError::invalid_input(message.to_string());
    if destination.as_os_str().is_empty() || destination.to_str().is_none() {
        return Err(invalid("Choose a destination file for the copy."));
    }
    let Some(file_name) = destination.file_name() else {
        return Err(invalid("Choose a destination file for the copy."));
    };
    let is_xlsx = Path::new(file_name)
        .extension()
        .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("xlsx"));
    if !is_xlsx {
        return Err(invalid(
            "Copies are saved as .xlsx files. Choose a name ending in .xlsx.",
        ));
    }
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent_canonical =
        fs::canonicalize(parent).map_err(|_| invalid("The destination folder does not exist."))?;
    if !parent_canonical.is_dir() {
        return Err(invalid("The destination folder does not exist."));
    }
    // The project folder can disappear or be redirected after source resolution.
    let root = fs::canonicalize(project_root)
        .ok()
        .filter(|root| root.is_dir() && source.starts_with(root))
        .ok_or_else(|| {
            AppError::new(
                "invalid_root",
                "The project folder is no longer accessible.",
            )
        })?;
    let dest = parent_canonical.join(file_name);
    // Only an absent directory entry is a new name. A dangling symlink
    // also fails canonicalization, but replacing it would overwrite an entry.
    let target = match fs::symlink_metadata(&dest) {
        Ok(_) => Some(
            fs::canonicalize(&dest)
                .map_err(|_| invalid("The destination file cannot be resolved."))?,
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(invalid("The destination file cannot be checked.")),
    };
    if dest == source || target.as_deref() == Some(source) {
        return Err(invalid(
            "Choose a different file. The original workbook is never overwritten.",
        ));
    }
    if dest.starts_with(&root) || target.as_ref().is_some_and(|path| path.starts_with(&root)) {
        return Err(invalid(
            "Choose a folder outside the project. The project folder is never written.",
        ));
    }
    if target.is_some() && !overwrite {
        return Err(AppError::new(
            "destination_exists",
            "That file already exists. Choose a different name or confirm replacing it.",
        ));
    }
    Ok(dest)
}

fn map_edit_error(error: EditError) -> AppError {
    match error {
        EditError::DestinationExists(_) => AppError::new(
            "destination_exists",
            "That file already exists. Choose a different name or confirm replacing it.",
        ),
        EditError::InvalidSheetName(name) => AppError::invalid_input(format!(
            "Sheet name is not valid for a new workbook: {name}"
        )),
        EditError::WriteFailed(reason) => AppError::new("write_failed", reason),
        EditError::Read(err) => AppError::new("read_failed", err.to_string()),
    }
}

fn map_repair_error(error: RepairError) -> AppError {
    match error {
        RepairError::DestinationExists(_) => AppError::new(
            "destination_exists",
            "That file already exists. Choose a different name or confirm replacing it.",
        ),
        RepairError::InvalidDestination(reason) => AppError::invalid_input(reason),
        RepairError::NoRecoverableEntries => AppError::new(
            "no_recoverable_parts",
            "No readable workbook parts could be recovered from this file.",
        ),
        RepairError::ValidationFailed => AppError::new(
            "repair_validation_failed",
            "The rebuilt copy did not open as a workbook, so nothing was saved.",
        ),
        RepairError::SourceUnreadable(reason) => AppError::new("read_failed", reason),
        RepairError::Io(reason) => AppError::new("write_failed", reason),
    }
}

fn validate_id(id: i64, label: &'static str) -> Result<(), AppError> {
    if id <= 0 {
        Err(AppError::invalid_input(format!("{label} is invalid")))
    } else {
        Ok(())
    }
}

fn validate_root_path(root_path: &str) -> Result<PathBuf, AppError> {
    if root_path.is_empty() || root_path.contains('\0') || !Path::new(root_path).is_absolute() {
        return Err(AppError::new(
            "invalid_root",
            "Choose an existing folder using the folder picker.",
        ));
    }
    let canonical = fs::canonicalize(root_path).map_err(|_| {
        AppError::new(
            "invalid_root",
            "The selected folder cannot be accessed. Choose an existing folder.",
        )
    })?;
    let metadata = fs::metadata(&canonical).map_err(|_| {
        AppError::new(
            "invalid_root",
            "The selected folder cannot be accessed. Choose an existing folder.",
        )
    })?;
    if !metadata.is_dir() {
        return Err(AppError::new(
            "invalid_root",
            "The selected path is not a folder.",
        ));
    }
    if canonical.to_str().is_none() {
        return Err(AppError::new(
            "invalid_root",
            "The selected folder path is not valid UTF-8 and cannot be stored safely.",
        ));
    }
    Ok(canonical)
}

fn resolve_saved_root(project: &Project) -> Result<PathBuf, AppError> {
    let root_text = project.root_path.to_str().ok_or_else(|| {
        AppError::new(
            "invalid_root",
            "The project folder path is not valid UTF-8 and cannot be scanned.",
        )
    })?;
    validate_root_path(root_text).map_err(|_| {
        AppError::new(
            "invalid_root",
            "The project folder is no longer accessible. Restore the folder or create a new project.",
        )
    })
}

fn project_to_summary(project: Project, latest_run: Option<ScanRun>) -> ProjectSummary {
    ProjectSummary {
        id: project.id,
        name: project.name,
        root_path: project.root_path.to_string_lossy().into_owned(),
        created_at: project.created_at,
        updated_at: project.updated_at,
        latest_run,
    }
}

fn project_summary(database: &Database, project: Project) -> Result<ProjectSummary, AppError> {
    let latest_run = database
        .list_scan_runs(project.id, LATEST_RUN_LIMIT)
        .map_err(AppError::from_persistence)?
        .into_iter()
        .next();
    Ok(project_to_summary(project, latest_run))
}

fn scan_error_summary(error: &CoreScanError) -> &'static str {
    match error {
        CoreScanError::Discovery(discovery) => match discovery {
            DiscoveryError::RootNotFound { .. } => {
                "The selected folder was not found when the scan started."
            }
            DiscoveryError::RootNotDirectory { .. } => {
                "The selected project path is no longer a folder."
            }
            DiscoveryError::Canonicalize { .. } => {
                "The selected folder could not be resolved when the scan started."
            }
            DiscoveryError::ReadRoot { .. } => {
                "The selected folder could not be opened for reading."
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::ChannelSink;
    use crate::paths::initialize_state;
    use gridloom_core::scan::scan_directory;
    use std::sync::atomic::AtomicU64;
    use std::sync::mpsc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "gridloom-app-{tag}-{}-{id}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn temp_state(temp: &TempDir) -> Arc<AppState> {
        let database_path = temp.path.join("gridloom.sqlite3");
        let database = Database::open(&database_path).expect("open test database");
        Arc::new(AppState::new(database_path, Ok(database)))
    }

    fn fixture_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
    }

    #[test]
    fn copy_destination_requires_the_source_project_to_remain_accessible() {
        let temp = TempDir::new("copy-root");
        let root = temp.path.join("project");
        let source = root.join("book.xlsx");
        let destination = temp.path.join("copy.xlsx");
        for overwrite in [false, true] {
            let error = validate_copy_destination(&source, &root, &destination, overwrite)
                .expect_err("a missing project cannot be checked for containment");
            assert_eq!(error.code, "invalid_root");
        }
        fs::write(&root, b"not a directory").unwrap();
        assert_eq!(
            validate_copy_destination(&source, &root, &destination, true)
                .unwrap_err()
                .code,
            "invalid_root"
        );
        assert!(!destination.exists());
    }

    #[cfg(unix)]
    #[test]
    fn copy_destination_checks_link_targets_and_canonical_parents() {
        use std::os::unix::fs::symlink;
        let temp = TempDir::new("copy-links");
        let root = temp.path.join("project");
        let external = temp.path.join("output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&external).unwrap();
        let source = root.join("book.xlsx");
        fs::write(&source, b"original").unwrap();
        let source = fs::canonicalize(source).unwrap();
        let alias = temp.path.join("alias");
        symlink(&root, &alias).unwrap();
        let linked = external.join("link.xlsx");
        symlink(&source, &linked).unwrap();
        let sibling = external.join("sibling.xlsx");
        fs::write(root.join("other.xlsx"), b"other").unwrap();
        symlink(root.join("other.xlsx"), &sibling).unwrap();
        let dangling = external.join("dangling.xlsx");
        symlink(root.join("missing.xlsx"), &dangling).unwrap();
        for dest in [alias.join("new.xlsx"), linked, sibling, dangling] {
            assert!(validate_copy_destination(&source, &root, &dest, true).is_err());
        }
        let output_alias = temp.path.join("output-alias");
        symlink(&external, &output_alias).unwrap();
        assert_eq!(
            validate_copy_destination(&source, &root, &output_alias.join("new.xlsx"), false)
                .unwrap(),
            fs::canonicalize(&external).unwrap().join("new.xlsx")
        );
        assert_eq!(
            validate_copy_destination(&source, &output_alias, &temp.path.join("new.xlsx"), false)
                .unwrap_err()
                .code,
            "invalid_root"
        );
    }

    #[test]
    fn save_and_repair_write_only_outside_the_project() {
        let temp = TempDir::new("copy");
        let state = temp_state(&temp);
        let root = temp.path.join("books");
        fs::create_dir(&root).unwrap();
        let source = root.join("simple.xlsx");
        fs::copy(fixture_root().join("simple.xlsx"), &source).unwrap();
        let original = fs::read(&source).unwrap();
        let id = state
            .create_project("Books", &root.to_string_lossy())
            .unwrap()
            .id;
        let grid = state.open_workbook_grid(id, "simple.xlsx").unwrap();
        for dest in [&source, &root.join("new.xlsx")] {
            assert!(
                state
                    .save_workbook_copy(id, "simple.xlsx", &grid, dest, true)
                    .is_err()
            );
            assert!(
                state
                    .repair_workbook_copy(id, "simple.xlsx", dest, true)
                    .is_err()
            );
        }
        let copy = temp.path.join("copy.xlsx");
        state
            .save_workbook_copy(id, "simple.xlsx", &grid, &copy, false)
            .unwrap();
        assert_eq!(
            state
                .repair_workbook_copy(id, "simple.xlsx", &copy, false)
                .unwrap_err()
                .code,
            "destination_exists"
        );
        state
            .repair_workbook_copy(id, "simple.xlsx", &copy, true)
            .unwrap();
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }

    #[test]
    fn app_info_reports_limits_and_database_state() {
        let temp = TempDir::new("info");
        let state = temp_state(&temp);
        let info = state.app_info();
        assert_eq!(info.name, "GridLoom");
        assert!(info.static_analysis_only);
        assert!(info.database_ready);
        assert!(info.database_error.is_none());
        assert_eq!(info.limits.max_files, 10_000);
        assert_eq!(info.limits.max_depth, 32);
        assert_eq!(info.limits.max_file_bytes, 64 * 1024 * 1024);
        assert!(info.database_path.ends_with("gridloom.sqlite3"));
        assert!(
            info.database_size_bytes.is_some_and(|size| size > 0),
            "an open database file should report a nonzero size"
        );

        let unavailable = AppState::new(
            PathBuf::from("/unavailable/gridloom.sqlite3"),
            Err("database unavailable".to_string()),
        );
        let unavailable_info = unavailable.app_info();
        assert!(!unavailable_info.database_ready);
        assert!(unavailable_info.database_error.is_some());
        assert!(matches!(
            unavailable.list_projects(),
            Err(AppError {
                code: "database_unavailable",
                ..
            })
        ));
    }

    #[test]
    fn initialize_state_creates_database_inside_data_dir() {
        let temp = TempDir::new("init");
        let data_dir = temp.path.join("app-data");
        let state = initialize_state(&data_dir);
        let info = state.app_info();
        assert!(info.database_ready, "{:?}", info.database_error);
        assert_eq!(
            info.database_path,
            data_dir.join("gridloom.sqlite3").to_string_lossy()
        );
        assert!(data_dir.join("gridloom.sqlite3").is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&data_dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
            let db_mode = fs::metadata(data_dir.join("gridloom.sqlite3"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(db_mode, 0o600);
        }
    }

    #[test]
    fn create_project_validates_root_and_persists_summary() {
        let temp = TempDir::new("create");
        let state = temp_state(&temp);
        let root = temp.path.join("workbooks");
        fs::create_dir_all(&root).expect("create workbook folder");

        assert!(matches!(
            state.create_project("Bad", "relative/path"),
            Err(AppError {
                code: "invalid_root",
                ..
            })
        ));
        assert!(matches!(
            state.create_project("Bad", &temp.path.join("missing").to_string_lossy()),
            Err(AppError {
                code: "invalid_root",
                ..
            })
        ));
        let file = temp.path.join("not-a-folder.txt");
        fs::write(&file, b"x").expect("write file");
        assert!(matches!(
            state.create_project("Bad", &file.to_string_lossy()),
            Err(AppError {
                code: "invalid_root",
                ..
            })
        ));
        assert!(matches!(
            state.create_project("   ", &root.to_string_lossy()),
            Err(AppError {
                code: "invalid_input",
                ..
            })
        ));

        let created = state
            .create_project("  Budget Review  ", &root.to_string_lossy())
            .expect("create project");
        assert_eq!(created.name, "Budget Review");
        assert_eq!(
            created.root_path,
            root.canonicalize().unwrap().to_string_lossy()
        );
        assert!(created.latest_run.is_none());

        let listed = state.list_projects().expect("list projects");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, created.id);
        assert_eq!(
            state.get_project(created.id).expect("get project").id,
            created.id
        );
        assert!(matches!(
            state.get_project(999_999),
            Err(AppError {
                code: "not_found",
                ..
            })
        ));

        state.delete_project(created.id).expect("delete project");
        assert!(state.list_projects().expect("list after delete").is_empty());
        assert!(matches!(
            state.delete_project(created.id),
            Err(AppError {
                code: "not_found",
                ..
            })
        ));
    }

    #[test]
    fn scan_lifecycle_persists_report_and_blocks_deletion_while_active() {
        let temp = TempDir::new("scan");
        let state = temp_state(&temp);
        let root = fixture_root();
        let project = state
            .create_project("Fixtures", &root.to_string_lossy())
            .expect("create project");

        let prepared = state.prepare_scan(project.id).expect("prepare scan");
        assert!(matches!(
            state.prepare_scan(project.id),
            Err(AppError {
                code: "invalid_state",
                ..
            })
        ));
        assert!(matches!(
            state.delete_project(project.id),
            Err(AppError {
                code: "invalid_state",
                ..
            })
        ));
        assert!(state.cancel_scan(prepared.scan_id).expect("request cancel"));

        let report = scan_directory(&root, &state.limits).expect("fixture scan");
        let cancelled_run = state
            .complete_scan_run(prepared.scan_id, &report, &prepared.cancel)
            .expect("finish cancelled scan");
        assert_eq!(cancelled_run.status, RunStatus::Cancelled);
        assert!(cancelled_run.totals.is_none());
        assert!(
            !state
                .cancel_scan(prepared.scan_id)
                .expect("cancel finished")
        );
        assert!(matches!(
            state.get_scan_report(prepared.scan_id),
            Err(AppError {
                code: "not_found",
                ..
            })
        ));

        let prepared = state.prepare_scan(project.id).expect("prepare second scan");
        let run = state
            .complete_scan_run(prepared.scan_id, &report, &prepared.cancel)
            .expect("finish scan");
        assert_eq!(run.status, RunStatus::Partial);
        assert_eq!(run.totals.as_ref(), Some(&report.totals));
        assert!(
            !state
                .cancel_scan(prepared.scan_id)
                .expect("cancel finished")
        );

        let loaded = state
            .get_scan_report(prepared.scan_id)
            .expect("load stored report");
        assert_eq!(loaded, report);

        let refreshed = state.get_project(project.id).expect("refresh project");
        let latest = refreshed.latest_run.expect("latest run");
        assert_eq!(latest.id, prepared.scan_id);
        assert_eq!(latest.status, RunStatus::Partial);
        assert_eq!(latest.totals.as_ref().expect("totals").candidate_files, 13);

        state.delete_project(project.id).expect("delete project");
        assert!(matches!(
            state.get_scan_report(prepared.scan_id),
            Err(AppError {
                code: "not_found",
                ..
            })
        ));
    }

    #[test]
    fn cancelled_failed_and_missing_root_scans_are_recorded_honestly() {
        let temp = TempDir::new("transitions");
        let state = temp_state(&temp);
        let root = temp.path.join("source");
        fs::create_dir_all(&root).expect("create source folder");
        let project = state
            .create_project("Transitions", &root.to_string_lossy())
            .expect("create project");

        let cancelled = state.prepare_scan(project.id).expect("prepare cancel scan");
        let run = state
            .terminate_scan_run(
                cancelled.scan_id,
                true,
                "Cancelled by user after 2 of 13 workbooks.",
            )
            .expect("mark cancelled");
        assert_eq!(run.status, RunStatus::Cancelled);
        assert!(matches!(
            state.get_scan_report(cancelled.scan_id),
            Err(AppError {
                code: "not_found",
                ..
            })
        ));

        let failed = state.prepare_scan(project.id).expect("prepare failed scan");
        let run = state
            .terminate_scan_run(
                failed.scan_id,
                false,
                "The selected folder could not be read.",
            )
            .expect("mark failed");
        assert_eq!(run.status, RunStatus::Failed);

        fs::remove_dir_all(&root).expect("remove source folder");
        assert!(matches!(
            state.prepare_scan(project.id),
            Err(AppError {
                code: "invalid_root",
                ..
            })
        ));
        let latest = state
            .get_project(project.id)
            .expect("project summary")
            .latest_run
            .expect("latest run");
        assert_eq!(latest.id, failed.scan_id);
        assert_eq!(latest.status, RunStatus::Failed);
    }

    #[test]
    fn dependency_table_is_derived_from_stored_report() {
        let temp = TempDir::new("deps");
        let state = temp_state(&temp);
        let root = fixture_root();
        let project = state
            .create_project("Fixtures", &root.to_string_lossy())
            .expect("create project");
        let prepared = state.prepare_scan(project.id).expect("prepare scan");
        let report = scan_directory(&root, &state.limits).expect("fixture scan");
        let run = state
            .complete_scan_run(prepared.scan_id, &report, &prepared.cancel)
            .expect("finish scan");
        assert_eq!(run.status, RunStatus::Partial);

        let table = state
            .get_dependency_table(prepared.scan_id)
            .expect("dependency table");
        let direct = gridloom_core::dependencies::summarize_dependencies(&report.graph);
        assert_eq!(table, direct);
        assert!(!table.rows.is_empty());
        assert!(!table.truncated);
        assert_eq!(table.unclassified_edges_skipped, 0);

        assert!(matches!(
            state.get_dependency_table(0),
            Err(AppError {
                code: "invalid_input",
                ..
            })
        ));
        assert!(matches!(
            state.get_dependency_table(999_999),
            Err(AppError {
                code: "not_found",
                ..
            })
        ));

        let cancelled = state.prepare_scan(project.id).expect("prepare cancel scan");
        state
            .terminate_scan_run(cancelled.scan_id, true, "Cancelled by user.")
            .expect("mark cancelled");
        assert!(matches!(
            state.get_dependency_table(cancelled.scan_id),
            Err(AppError {
                code: "not_found",
                ..
            })
        ));
    }

    #[test]
    fn start_scan_worker_emits_progress_and_finished_events() {
        let temp = TempDir::new("worker");
        let state = temp_state(&temp);
        let root = fixture_root();
        let project = state
            .create_project("Fixtures", &root.to_string_lossy())
            .expect("create project");
        let (sender, receiver) = mpsc::channel();
        let started = state
            .start_scan(project.id, Arc::new(ChannelSink::new(sender)))
            .expect("start scan");

        let mut progress_events = 0usize;
        let finished = loop {
            match receiver
                .recv_timeout(Duration::from_secs(30))
                .expect("scan event")
            {
                AppEvent::ScanProgress(event) => {
                    assert_eq!(event.scan_id, started.scan_id);
                    assert_eq!(event.project_id, project.id);
                    progress_events += 1;
                }
                AppEvent::ScanFinished(event) => break event,
            }
        };
        assert_eq!(finished.scan_id, started.scan_id);
        assert_eq!(finished.project_id, project.id);
        assert_eq!(finished.status, RunStatus::Partial);
        assert!(finished.files_seen > 0);
        assert!(progress_events > 0);

        let report = state
            .get_scan_report(started.scan_id)
            .expect("stored report");
        assert_eq!(report.status, gridloom_core::domain::ScanStatus::Partial);
    }
}
