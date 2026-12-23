//! Local SQLite persistence for GridLoom projects and scan history.
//!
//! The persistence layer owns schema migrations, parameterized repository
//! functions, and scan-run state transitions. Raw formula text, defined-name
//! definitions, VBA source, and cell values are not represented in the schema.
//! The selected project root path is stored on the project row because a
//! rescan needs it; callers showing project metadata must disclose that path.
//!
//! All write operations run inside SQLite transactions. A failed finish,
//! cancellation, or failure transition leaves no partial report behind.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::Serialize;

use crate::domain::{
    ANALYZER_VERSION, Confidence, CoverageNote, DependencyGraph, DiscoverySummary, EdgeEvidence,
    FileError, FileRecord, FileStatus, Finding, FindingCategory, FindingLocation,
    FormulaStatusCounts, GraphEdge, GraphEdgeKind, GraphNode, GraphNodeKind, RULE_CATALOG_VERSION,
    Resolution, ScanReport, ScanScope, ScanStatus, ScanTotals, Severity, SeverityCounts,
    SheetSummary, VbaSummary, WorkbookSummary,
};
use crate::text::sanitize_reason;
use crate::traverse::{DiscoveryLimit, DiscoveryStats};
use crate::workbook::{SheetKind, SheetVisibility, SourceFormat};

/// Current schema version stored in SQLite's `user_version` pragma.
pub const SCHEMA_VERSION: u32 = 1;

/// Version of graph node/edge normalization stored on every dependency row.
pub const DEPENDENCY_NORMALIZATION_VERSION: &str = "1";

const MAX_LIST_LIMIT: u32 = 1000;
const MAX_PROJECT_NAME_CHARS: usize = 200;
const MAX_ROOT_PATH_CHARS: usize = 4096;
const MAX_VERSION_CHARS: usize = 128;
const INTERRUPTED_RUN_SUMMARY: &str = "Scan interrupted before completion (application closed).";

struct Migration {
    version: u32,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: include_str!("../migrations/0001_initial.sql"),
}];

/// Persistence-layer error with static, non-sensitive messages.
#[derive(Debug)]
pub enum PersistenceError {
    Sqlite(rusqlite::Error),
    Configuration(&'static str),
    InvalidInput(&'static str),
    NotFound(&'static str),
    InvalidTransition {
        from: RunStatus,
        action: &'static str,
    },
    InvalidReport(&'static str),
    InvalidStoredData(&'static str),
    UnsupportedSchema {
        found: u32,
        supported: u32,
    },
}

impl fmt::Display for PersistenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(f, "database error: {error}"),
            Self::Configuration(message) => write!(f, "database configuration error: {message}"),
            Self::InvalidInput(message) => write!(f, "invalid input: {message}"),
            Self::NotFound(message) => write!(f, "not found: {message}"),
            Self::InvalidTransition { from, action } => {
                write!(f, "cannot {action} a scan run in status {}", from.label())
            }
            Self::InvalidReport(message) => write!(f, "invalid scan report: {message}"),
            Self::InvalidStoredData(message) => write!(f, "stored data error: {message}"),
            Self::UnsupportedSchema { found, supported } => write!(
                f,
                "database schema version {found} is newer than supported version {supported}"
            ),
        }
    }
}

impl std::error::Error for PersistenceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for PersistenceError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

/// Lifecycle state of a persisted scan run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Completed,
    Partial,
    Cancelled,
    Failed,
}

impl RunStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Partial => "partial",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }

    fn parse(value: &str) -> Result<Self, PersistenceError> {
        match value {
            "running" => Ok(Self::Running),
            "completed" => Ok(Self::Completed),
            "partial" => Ok(Self::Partial),
            "cancelled" => Ok(Self::Cancelled),
            "failed" => Ok(Self::Failed),
            _ => Err(PersistenceError::InvalidStoredData(
                "unknown scan run status",
            )),
        }
    }
}

/// A saved GridLoom project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    pub id: i64,
    pub name: String,
    /// Absolute root selected for rescans. Stored deliberately and disclosed.
    pub root_path: PathBuf,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Analyzer/application version stamps recorded with a scan run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionInfo {
    pub app_version: String,
    pub analyzer_version: String,
    pub rule_catalog_version: String,
}

impl VersionInfo {
    /// Versions compiled into the current core crate.
    pub fn current() -> Self {
        Self {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            analyzer_version: ANALYZER_VERSION.to_string(),
            rule_catalog_version: RULE_CATALOG_VERSION.to_string(),
        }
    }
}

/// One persisted scan run. `totals` is present only once a completed or
/// partial report has been stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanRun {
    pub id: i64,
    pub project_id: i64,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub status: RunStatus,
    pub app_version: String,
    pub analyzer_version: String,
    pub rule_catalog_version: String,
    pub report_schema_version: Option<u32>,
    pub totals: Option<ScanTotals>,
    pub error_summary: Option<String>,
}

const SCAN_RUN_SELECT: &str = "SELECT id, project_id, started_at, finished_at, status, app_version, \
    analyzer_version, rule_catalog_version, report_schema_version, candidate_files, parsed_files, \
    partial_files, failed_files, skipped_files, unsupported_files, formulas_total, \
    formulas_supported, formulas_partial, formulas_unresolved, graph_nodes, graph_edges, \
    graph_truncated, findings_total, findings_critical, findings_high, findings_medium, \
    findings_low, findings_info, error_summary FROM scan_runs";

/// SQLite database handle for GridLoom persistence.
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Open or create a database file, enable safety pragmas, migrate it, and
    /// recover any scan runs that were still `running` when the previous
    /// process stopped.
    pub fn open(path: &Path) -> Result<Self, PersistenceError> {
        Self::open_with_key(path, None)
    }

    /// Open the database encrypted with `key` (SQLCipher).
    ///
    /// A key must be provided again on every open; losing it makes the data
    /// unrecoverable by design. A legacy database that was created before
    /// encryption existed (readable without a key) is transparently migrated
    /// with `sqlcipher_export` on the first keyed open.
    pub fn open_with_key(path: &Path, key: Option<&str>) -> Result<Self, PersistenceError> {
        let Some(key) = key else {
            let conn = Connection::open(path)?;
            configure_connection(&conn)?;
            let mut db = Self { conn };
            db.migrate()?;
            db.recover_interrupted_runs()?;
            return Ok(db);
        };

        // Try the keyed open first; SQLCipher reports garbage-schema errors
        // for the wrong key.
        let conn = Connection::open(path)?;
        apply_key(&conn, key)?;
        match probe_schema(&conn) {
            Ok(()) => {
                configure_connection(&conn)?;
                let mut db = Self { conn };
                db.migrate()?;
                db.recover_interrupted_runs()?;
                Ok(db)
            }
            Err(keyed_error) => {
                // Legacy plaintext database? Probe without any key (SQLCipher
                // reads plaintext files fine when no key is applied), then
                // migrate with the documented sqlcipher_export procedure:
                // export into a key-attached copy and swap it over the
                // original.
                drop(conn);
                let plain = Connection::open(path)?;
                if probe_schema(&plain).is_err() {
                    return Err(keyed_error);
                }
                migrate_plaintext_to_encrypted(plain, path, key)?;
                let conn = Connection::open(path)?;
                apply_key(&conn, key)?;
                probe_schema(&conn)?;
                configure_connection(&conn)?;
                let mut db = Self { conn };
                db.migrate()?;
                db.recover_interrupted_runs()?;
                Ok(db)
            }
        }
    }

    /// Open an ephemeral in-memory database and apply migrations.
    pub fn open_in_memory() -> Result<Self, PersistenceError> {
        let conn = Connection::open_in_memory()?;
        configure_connection(&conn)?;
        let mut db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    /// Schema version recorded in the database.
    pub fn schema_version(&self) -> Result<u32, PersistenceError> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        db_u32(version)
    }

    fn migrate(&mut self) -> Result<(), PersistenceError> {
        let mut current = self.schema_version()?;
        if current > SCHEMA_VERSION {
            return Err(PersistenceError::UnsupportedSchema {
                found: current,
                supported: SCHEMA_VERSION,
            });
        }
        for migration in MIGRATIONS {
            if migration.version > current {
                let transaction = self.conn.transaction()?;
                transaction.execute_batch(migration.sql)?;
                transaction.pragma_update(None, "user_version", i64::from(migration.version))?;
                transaction.commit()?;
                current = migration.version;
            }
        }
        if current != SCHEMA_VERSION {
            return Err(PersistenceError::Configuration(
                "migration list does not reach the supported schema version",
            ));
        }
        Ok(())
    }

    fn recover_interrupted_runs(&mut self) -> Result<(), PersistenceError> {
        let transaction = self.conn.transaction()?;
        let project_ids = {
            let mut statement = transaction
                .prepare("SELECT DISTINCT project_id FROM scan_runs WHERE status = 'running'")?;
            let mapped = statement.query_map([], |row| row.get::<_, i64>(0))?;
            let mut ids = Vec::new();
            for row in mapped {
                ids.push(row?);
            }
            ids
        };
        if project_ids.is_empty() {
            return Ok(());
        }

        let now = now_unix();
        transaction.execute(
            "UPDATE scan_runs SET status = 'failed', \
             finished_at = CASE WHEN started_at > ?1 THEN started_at ELSE ?1 END, \
             error_summary = ?2 WHERE status = 'running'",
            params![now, INTERRUPTED_RUN_SUMMARY],
        )?;
        for project_id in project_ids {
            transaction.execute(
                "UPDATE projects SET updated_at = CASE WHEN updated_at > ?1 THEN updated_at ELSE ?1 END \
                 WHERE id = ?2",
                params![now, project_id],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Create a project row. Name and root path are validated before insert.
    pub fn create_project(
        &mut self,
        name: &str,
        root_path: &Path,
    ) -> Result<Project, PersistenceError> {
        let name = name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_PROJECT_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Err(PersistenceError::InvalidInput(
                "project name must be 1-200 characters without control characters",
            ));
        }
        let root_text = root_path.to_str().ok_or(PersistenceError::InvalidInput(
            "project root path must be valid UTF-8",
        ))?;
        if !root_path.is_absolute()
            || root_text.is_empty()
            || root_text.chars().count() > MAX_ROOT_PATH_CHARS
            || root_text.contains('\0')
        {
            return Err(PersistenceError::InvalidInput(
                "project root path must be a non-empty absolute UTF-8 path",
            ));
        }

        let now = now_unix();
        self.conn.execute(
            "INSERT INTO projects (name, root_path, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![name, root_text, now, now],
        )?;
        Ok(Project {
            id: self.conn.last_insert_rowid(),
            name: name.to_string(),
            root_path: root_path.to_path_buf(),
            created_at: now,
            updated_at: now,
        })
    }

    /// Fetch one project by id.
    pub fn get_project(&self, project_id: i64) -> Result<Option<Project>, PersistenceError> {
        self.conn
            .query_row(
                "SELECT id, name, root_path, created_at, updated_at FROM projects WHERE id = ?1",
                params![project_id],
                map_project,
            )
            .optional()
            .map_err(PersistenceError::from)
    }

    /// List recently updated projects, newest first, bounded by `limit`.
    pub fn list_projects(&self, limit: u32) -> Result<Vec<Project>, PersistenceError> {
        let limit = validate_limit(limit)?;
        let mut statement = self.conn.prepare(
            "SELECT id, name, root_path, created_at, updated_at FROM projects \
             ORDER BY updated_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = statement.query_map(params![limit], map_project)?;
        let mut projects = Vec::new();
        for row in rows {
            projects.push(row?);
        }
        Ok(projects)
    }

    /// Delete a project and all stored scan data via foreign-key cascades.
    ///
    /// Original workbook files and exported reports are not touched.
    pub fn delete_project(&mut self, project_id: i64) -> Result<bool, PersistenceError> {
        let deleted = self
            .conn
            .execute("DELETE FROM projects WHERE id = ?1", params![project_id])?;
        Ok(deleted > 0)
    }

    /// Begin a scan run in the `running` state.
    pub fn start_scan_run(
        &mut self,
        project_id: i64,
        versions: &VersionInfo,
    ) -> Result<ScanRun, PersistenceError> {
        validate_version(&versions.app_version)?;
        validate_version(&versions.analyzer_version)?;
        validate_version(&versions.rule_catalog_version)?;

        let now = now_unix();
        let transaction = self.conn.transaction()?;
        let project_exists: Option<i64> = transaction
            .query_row(
                "SELECT id FROM projects WHERE id = ?1",
                params![project_id],
                |row| row.get(0),
            )
            .optional()?;
        if project_exists.is_none() {
            return Err(PersistenceError::NotFound("project not found"));
        }
        transaction.execute(
            "INSERT INTO scan_runs \
             (project_id, started_at, status, app_version, analyzer_version, rule_catalog_version) \
             VALUES (?1, ?2, 'running', ?3, ?4, ?5)",
            params![
                project_id,
                now,
                versions.app_version,
                versions.analyzer_version,
                versions.rule_catalog_version
            ],
        )?;
        let scan_id = transaction.last_insert_rowid();
        transaction.execute(
            "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
            params![now, project_id],
        )?;
        transaction.commit()?;

        Ok(ScanRun {
            id: scan_id,
            project_id,
            started_at: now,
            finished_at: None,
            status: RunStatus::Running,
            app_version: versions.app_version.clone(),
            analyzer_version: versions.analyzer_version.clone(),
            rule_catalog_version: versions.rule_catalog_version.clone(),
            report_schema_version: None,
            totals: None,
            error_summary: None,
        })
    }

    /// Fetch one scan run summary.
    pub fn get_scan_run(&self, scan_id: i64) -> Result<Option<ScanRun>, PersistenceError> {
        let sql = format!("{SCAN_RUN_SELECT} WHERE id = ?1");
        let mut statement = self.conn.prepare(&sql)?;
        let mut rows = statement.query(params![scan_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(map_scan_run(row)?)),
            None => Ok(None),
        }
    }

    /// List scan runs for a project, newest first, bounded by `limit`.
    pub fn list_scan_runs(
        &self,
        project_id: i64,
        limit: u32,
    ) -> Result<Vec<ScanRun>, PersistenceError> {
        let limit = validate_limit(limit)?;
        let sql = format!(
            "{SCAN_RUN_SELECT} WHERE project_id = ?1 ORDER BY started_at DESC, id DESC LIMIT ?2"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let mut rows = statement.query(params![project_id, limit])?;
        let mut runs = Vec::new();
        while let Some(row) = rows.next()? {
            runs.push(map_scan_run(row)?);
        }
        Ok(runs)
    }

    /// Store a completed or partial scan report and finish the run atomically.
    ///
    /// The run must currently be `running`. Any validation, constraint, or
    /// SQLite error rolls the whole batch back, leaving the run untouched.
    pub fn finish_scan_run(
        &mut self,
        scan_id: i64,
        report: &ScanReport,
    ) -> Result<ScanRun, PersistenceError> {
        let target_status = match report.status {
            ScanStatus::Completed => RunStatus::Completed,
            ScanStatus::Partial => RunStatus::Partial,
            ScanStatus::Cancelled | ScanStatus::Failed => {
                return Err(PersistenceError::InvalidReport(
                    "only completed or partial scan reports can be stored",
                ));
            }
        };
        validate_version(&report.analyzer_version)?;
        validate_version(&report.rule_catalog_version)?;
        if report.totals.graph_truncated != report.graph.truncated {
            return Err(PersistenceError::InvalidReport(
                "report graph truncation flags disagree",
            ));
        }
        if report.totals.graph_nodes != report.graph.nodes.len()
            || report.totals.graph_edges != report.graph.edges.len()
        {
            return Err(PersistenceError::InvalidReport(
                "report graph counts do not match graph data",
            ));
        }
        if report.totals.findings_total != report.findings.len() {
            return Err(PersistenceError::InvalidReport(
                "report finding total does not match findings",
            ));
        }
        if report.totals.candidate_files != report.files.len() {
            return Err(PersistenceError::InvalidReport(
                "report candidate file total does not match file records",
            ));
        }
        if report.totals.unsupported_files != report.unsupported_files.len() {
            return Err(PersistenceError::InvalidReport(
                "report unsupported file total does not match unsupported records",
            ));
        }
        let mut severity_counts = SeverityCounts::default();
        for finding in &report.findings {
            severity_counts.add(finding.severity);
        }
        if report.totals.findings_by_severity != severity_counts {
            return Err(PersistenceError::InvalidReport(
                "report severity counts do not match findings",
            ));
        }
        for file in &report.files {
            if file.status == FileStatus::Unsupported {
                return Err(PersistenceError::InvalidReport(
                    "supported file records cannot have unsupported status",
                ));
            }
        }

        let transaction = self.conn.transaction()?;
        let (project_id, started_at, current_status) = fetch_run_state(&transaction, scan_id)?
            .ok_or(PersistenceError::NotFound("scan run not found"))?;
        if current_status != RunStatus::Running {
            return Err(PersistenceError::InvalidTransition {
                from: current_status,
                action: "finish",
            });
        }

        let finished_at = now_unix().max(started_at);
        let totals = &report.totals;
        transaction.execute(
            "UPDATE scan_runs SET finished_at = ?1, status = ?2, analyzer_version = ?3, \
             rule_catalog_version = ?4, report_schema_version = ?5, \
             scope_raw_formula_text_included = ?6, scope_vba_source_included = ?7, \
             scope_absolute_paths_included = ?8, candidate_files = ?9, parsed_files = ?10, \
             partial_files = ?11, failed_files = ?12, skipped_files = ?13, \
             unsupported_files = ?14, formulas_total = ?15, formulas_supported = ?16, \
             formulas_partial = ?17, formulas_unresolved = ?18, graph_nodes = ?19, \
             graph_edges = ?20, graph_truncated = ?21, findings_total = ?22, \
             findings_critical = ?23, findings_high = ?24, findings_medium = ?25, \
             findings_low = ?26, findings_info = ?27, error_summary = NULL \
             WHERE id = ?28 AND status = 'running'",
            params![
                finished_at,
                target_status.label(),
                report.analyzer_version,
                report.rule_catalog_version,
                i64::from(report.schema_version),
                bool_to_int(report.scope.raw_formula_text_included),
                bool_to_int(report.scope.vba_source_included),
                bool_to_int(report.scope.absolute_paths_included),
                db_int_usize(totals.candidate_files)?,
                db_int_usize(totals.parsed_files)?,
                db_int_usize(totals.partial_files)?,
                db_int_usize(totals.failed_files)?,
                db_int_usize(totals.skipped_files)?,
                db_int_usize(totals.unsupported_files)?,
                db_int_usize(totals.formulas_total)?,
                db_int_usize(totals.formulas_supported)?,
                db_int_usize(totals.formulas_partial)?,
                db_int_usize(totals.formulas_unresolved)?,
                db_int_usize(totals.graph_nodes)?,
                db_int_usize(totals.graph_edges)?,
                bool_to_int(totals.graph_truncated),
                db_int_usize(totals.findings_total)?,
                db_int_usize(totals.findings_by_severity.critical)?,
                db_int_usize(totals.findings_by_severity.high)?,
                db_int_usize(totals.findings_by_severity.medium)?,
                db_int_usize(totals.findings_by_severity.low)?,
                db_int_usize(totals.findings_by_severity.info)?,
                scan_id,
            ],
        )?;

        insert_scope_formats(&transaction, scan_id, report)?;
        insert_discovery(&transaction, scan_id, report)?;
        let file_ids = insert_files(&transaction, scan_id, report)?;
        insert_graph(&transaction, scan_id, report)?;
        insert_findings(&transaction, scan_id, report, &file_ids)?;
        insert_scan_coverage(&transaction, scan_id, report)?;
        transaction.execute(
            "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
            params![finished_at, project_id],
        )?;
        transaction.commit()?;

        self.get_scan_run(scan_id)?
            .ok_or(PersistenceError::InvalidStoredData(
                "scan run missing after finish",
            ))
    }

    /// Mark a running scan run as cancelled. The state change is terminal.
    pub fn mark_scan_cancelled(
        &mut self,
        scan_id: i64,
        reason: Option<&str>,
    ) -> Result<ScanRun, PersistenceError> {
        let summary = reason
            .map(sanitize_summary)
            .filter(|value| !value.is_empty());
        self.transition_terminal(scan_id, RunStatus::Cancelled, "cancel", summary.as_deref())
    }

    /// Mark a running scan run as failed with a sanitized summary.
    pub fn mark_scan_failed(
        &mut self,
        scan_id: i64,
        summary: &str,
    ) -> Result<ScanRun, PersistenceError> {
        let summary = sanitize_summary(summary);
        if summary.is_empty() {
            return Err(PersistenceError::InvalidInput(
                "failure summary must not be empty after sanitization",
            ));
        }
        self.transition_terminal(scan_id, RunStatus::Failed, "fail", Some(&summary))
    }

    fn transition_terminal(
        &mut self,
        scan_id: i64,
        target: RunStatus,
        action: &'static str,
        summary: Option<&str>,
    ) -> Result<ScanRun, PersistenceError> {
        let transaction = self.conn.transaction()?;
        let (project_id, started_at, current_status) = fetch_run_state(&transaction, scan_id)?
            .ok_or(PersistenceError::NotFound("scan run not found"))?;
        if current_status != RunStatus::Running {
            return Err(PersistenceError::InvalidTransition {
                from: current_status,
                action,
            });
        }
        let finished_at = now_unix().max(started_at);
        transaction.execute(
            "UPDATE scan_runs SET status = ?1, finished_at = ?2, error_summary = ?3 \
             WHERE id = ?4 AND status = 'running'",
            params![target.label(), finished_at, summary, scan_id],
        )?;
        transaction.execute(
            "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
            params![finished_at, project_id],
        )?;
        transaction.commit()?;

        self.get_scan_run(scan_id)?
            .ok_or(PersistenceError::InvalidStoredData(
                "scan run missing after transition",
            ))
    }

    /// Reconstruct a stored completed/partial report, or return `None` for
    /// missing, running, cancelled, or failed runs.
    pub fn load_scan_report(&self, scan_id: i64) -> Result<Option<ScanReport>, PersistenceError> {
        let Some(run) = self.get_scan_run(scan_id)? else {
            return Ok(None);
        };
        let report_status = match run.status {
            RunStatus::Completed => ScanStatus::Completed,
            RunStatus::Partial => ScanStatus::Partial,
            RunStatus::Running | RunStatus::Cancelled | RunStatus::Failed => return Ok(None),
        };
        let schema_version =
            run.report_schema_version
                .ok_or(PersistenceError::InvalidStoredData(
                    "stored scan report is missing its schema version",
                ))?;
        let totals = run.totals.ok_or(PersistenceError::InvalidStoredData(
            "stored scan report is missing aggregate totals",
        ))?;
        let analyzer_version = run.analyzer_version;
        let rule_catalog_version = run.rule_catalog_version;

        let supported_formats = self.load_scope_formats(scan_id)?;
        let (raw_flag, vba_flag, absolute_flag): (i64, i64, i64) = self.conn.query_row(
            "SELECT scope_raw_formula_text_included, scope_vba_source_included, \
             scope_absolute_paths_included FROM scan_runs WHERE id = ?1",
            params![scan_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let scope = ScanScope {
            supported_formats,
            raw_formula_text_included: int_to_bool(raw_flag, "stored scope flag is not a boolean")?,
            vba_source_included: int_to_bool(vba_flag, "stored scope flag is not a boolean")?,
            absolute_paths_included: int_to_bool(
                absolute_flag,
                "stored scope flag is not a boolean",
            )?,
        };

        let discovery = self.load_discovery(scan_id)?;
        let (files, unsupported_files) = self.load_files(scan_id)?;
        let graph = self.load_graph(scan_id, totals.graph_truncated)?;
        let findings = self.load_findings(scan_id)?;
        let coverage = self.load_scan_coverage(scan_id)?;

        Ok(Some(ScanReport {
            schema_version,
            analyzer_version,
            rule_catalog_version,
            status: report_status,
            scope,
            totals,
            discovery,
            files,
            unsupported_files,
            findings,
            graph,
            coverage,
        }))
    }

    fn load_scope_formats(&self, scan_id: i64) -> Result<Vec<String>, PersistenceError> {
        let mut statement = self.conn.prepare(
            "SELECT format FROM scan_scope_formats WHERE scan_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map(params![scan_id], |row| row.get::<_, String>(0))?;
        let mut formats = Vec::new();
        for row in rows {
            formats.push(row?);
        }
        Ok(formats)
    }

    fn load_discovery(&self, scan_id: i64) -> Result<DiscoverySummary, PersistenceError> {
        let stats_row = self
            .conn
            .query_row(
                "SELECT entries_seen, directories_seen, supported_files_encountered, \
                 candidate_files_skipped_after_limit, unsupported_spreadsheet_files, \
                 unsupported_records_omitted, other_files_ignored, symlinks_skipped, \
                 special_entries_skipped, unreadable_directories, unreadable_files, \
                 path_escape_skipped, depth_skipped_directories, non_utf8_paths \
                 FROM scan_discovery WHERE scan_id = ?1",
                params![scan_id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                        row.get::<_, i64>(8)?,
                        row.get::<_, i64>(9)?,
                        row.get::<_, i64>(10)?,
                        row.get::<_, i64>(11)?,
                        row.get::<_, i64>(12)?,
                        row.get::<_, i64>(13)?,
                    ))
                },
            )
            .optional()?
            .ok_or(PersistenceError::InvalidStoredData(
                "stored scan report is missing discovery metadata",
            ))?;

        let stats = DiscoveryStats {
            entries_seen: db_usize(stats_row.0)?,
            directories_seen: db_usize(stats_row.1)?,
            supported_files_encountered: db_usize(stats_row.2)?,
            candidate_files_skipped_after_limit: db_usize(stats_row.3)?,
            unsupported_spreadsheet_files: db_usize(stats_row.4)?,
            unsupported_records_omitted: db_usize(stats_row.5)?,
            other_files_ignored: db_usize(stats_row.6)?,
            symlinks_skipped: db_usize(stats_row.7)?,
            special_entries_skipped: db_usize(stats_row.8)?,
            unreadable_directories: db_usize(stats_row.9)?,
            unreadable_files: db_usize(stats_row.10)?,
            path_escape_skipped: db_usize(stats_row.11)?,
            depth_skipped_directories: db_usize(stats_row.12)?,
            non_utf8_paths: db_usize(stats_row.13)?,
        };

        let mut statement = self.conn.prepare(
            "SELECT kind, limit_value FROM discovery_limit_hits \
             WHERE scan_id = ?1 ORDER BY position",
        )?;
        let mut rows = statement.query(params![scan_id])?;
        let mut limit_hits = Vec::new();
        while let Some(row) = rows.next()? {
            let kind: String = row.get(0)?;
            let limit = db_usize(row.get::<_, i64>(1)?)?;
            let limit_hit = match kind.as_str() {
                "max_entries" => DiscoveryLimit::MaxEntries { limit },
                "max_files" => DiscoveryLimit::MaxFiles { limit },
                "max_depth" => DiscoveryLimit::MaxDepth { limit },
                "skip_records_truncated" => DiscoveryLimit::SkipRecordsTruncated { limit },
                _ => {
                    return Err(PersistenceError::InvalidStoredData(
                        "stored discovery limit kind is unknown",
                    ));
                }
            };
            limit_hits.push(limit_hit);
        }

        Ok(DiscoverySummary { stats, limit_hits })
    }

    fn load_files(
        &self,
        scan_id: i64,
    ) -> Result<(Vec<FileRecord>, Vec<crate::domain::UnsupportedFileRecord>), PersistenceError>
    {
        struct StoredFileRow {
            id: i64,
            relative_path: String,
            extension: Option<String>,
            detected_format: String,
            size_bytes: Option<i64>,
            modified_at_unix: Option<i64>,
            sha256: Option<String>,
            parse_status: String,
            error_code: Option<String>,
            error_message: Option<String>,
        }

        let mut stored_rows = Vec::new();
        {
            let mut statement = self.conn.prepare(
                "SELECT id, relative_path, extension, detected_format, size_bytes, \
                 modified_at_unix, sha256, parse_status, error_code, error_message \
                 FROM scanned_files WHERE scan_id = ?1 ORDER BY ordinal, id",
            )?;
            let mut rows = statement.query(params![scan_id])?;
            while let Some(row) = rows.next()? {
                stored_rows.push(StoredFileRow {
                    id: row.get(0)?,
                    relative_path: row.get(1)?,
                    extension: row.get(2)?,
                    detected_format: row.get(3)?,
                    size_bytes: row.get(4)?,
                    modified_at_unix: row.get(5)?,
                    sha256: row.get(6)?,
                    parse_status: row.get(7)?,
                    error_code: row.get(8)?,
                    error_message: row.get(9)?,
                });
            }
        }

        let mut files = Vec::new();
        let mut unsupported_files = Vec::new();
        for stored in stored_rows {
            if stored.detected_format == "unsupported" {
                if stored.parse_status != "unsupported" {
                    return Err(PersistenceError::InvalidStoredData(
                        "unsupported file row has mismatched status",
                    ));
                }
                let size_bytes = stored.size_bytes.map(db_u64).transpose()?;
                unsupported_files.push(crate::domain::UnsupportedFileRecord {
                    relative_path: stored.relative_path,
                    extension: stored.extension.unwrap_or_default(),
                    size_bytes,
                });
                continue;
            }

            let format = source_format_from_label(&stored.detected_format)?;
            let status = file_status_from_label(&stored.parse_status)?;
            if status == FileStatus::Unsupported {
                return Err(PersistenceError::InvalidStoredData(
                    "supported file row has unsupported status",
                ));
            }
            let size_bytes = db_u64(stored.size_bytes.ok_or(
                PersistenceError::InvalidStoredData("stored file is missing its size"),
            )?)?;
            let modified_at_unix = stored.modified_at_unix.map(db_u64).transpose()?;
            let error = match (stored.error_code, stored.error_message) {
                (Some(code), Some(message)) => Some(FileError { code, message }),
                (None, None) => None,
                _ => {
                    return Err(PersistenceError::InvalidStoredData(
                        "stored file error is incomplete",
                    ));
                }
            };
            let workbook = self.load_workbook(stored.id)?;
            let coverage = self.load_file_coverage(stored.id)?;
            files.push(FileRecord {
                relative_path: stored.relative_path,
                format,
                size_bytes,
                modified_at_unix,
                sha256: stored.sha256,
                status,
                error,
                workbook,
                coverage,
            });
        }
        Ok((files, unsupported_files))
    }

    fn load_workbook(
        &self,
        scanned_file_id: i64,
    ) -> Result<Option<WorkbookSummary>, PersistenceError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, formula_count, formulas_supported, formulas_partial, \
                 formulas_unresolved, defined_name_count, vba_present, vba_module_count \
                 FROM workbooks WHERE scanned_file_id = ?1",
                params![scanned_file_id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            workbook_id,
            formula_count,
            formulas_supported,
            formulas_partial,
            formulas_unresolved,
            defined_name_count,
            vba_present,
            vba_module_count,
        )) = row
        else {
            return Ok(None);
        };

        let sheet_rows = {
            let mut statement = self.conn.prepare(
                "SELECT name, kind, visibility, formula_count FROM sheets \
                 WHERE workbook_id = ?1 ORDER BY ordinal, id",
            )?;
            let mapped = statement.query_map(params![workbook_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?;
            let mut collected = Vec::new();
            for item in mapped {
                collected.push(item?);
            }
            collected
        };
        let mut sheets = Vec::with_capacity(sheet_rows.len());
        for (name, kind, visibility, formula_count) in sheet_rows {
            sheets.push(SheetSummary {
                name,
                kind: sheet_kind_from_label(&kind)?,
                visibility: sheet_visibility_from_label(&visibility)?,
                formula_count: db_usize(formula_count)?,
            });
        }

        let defined_names = load_name_list(
            &self.conn,
            "SELECT name FROM workbook_defined_names \
             WHERE workbook_id = ?1 ORDER BY ordinal, id",
            workbook_id,
        )?;

        let vba = if int_to_bool(vba_present, "stored VBA flag is not a boolean")? {
            let module_names = load_name_list(
                &self.conn,
                "SELECT name FROM workbook_vba_modules \
                 WHERE workbook_id = ?1 ORDER BY ordinal, id",
                workbook_id,
            )?;
            Some(VbaSummary {
                module_count: db_usize(vba_module_count)?,
                module_names,
            })
        } else {
            None
        };

        Ok(Some(WorkbookSummary {
            sheets,
            formula_count: db_usize(formula_count)?,
            formula_status: FormulaStatusCounts {
                supported: db_usize(formulas_supported)?,
                partial: db_usize(formulas_partial)?,
                unresolved: db_usize(formulas_unresolved)?,
            },
            defined_name_count: db_usize(defined_name_count)?,
            defined_names,
            vba,
        }))
    }

    fn load_file_coverage(
        &self,
        scanned_file_id: i64,
    ) -> Result<Vec<CoverageNote>, PersistenceError> {
        load_coverage_rows(
            &self.conn,
            "SELECT code, message, count FROM scanned_file_coverage_notes \
             WHERE scanned_file_id = ?1 ORDER BY ordinal, id",
            scanned_file_id,
        )
    }

    fn load_graph(
        &self,
        scan_id: i64,
        truncated: bool,
    ) -> Result<DependencyGraph, PersistenceError> {
        let node_rows = {
            let mut statement = self.conn.prepare(
                "SELECT node_key, kind, label FROM graph_nodes \
                 WHERE scan_id = ?1 ORDER BY id",
            )?;
            let mapped = statement.query_map(params![scan_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            let mut collected = Vec::new();
            for item in mapped {
                collected.push(item?);
            }
            collected
        };
        let mut nodes = Vec::with_capacity(node_rows.len());
        for (id, kind, label) in node_rows {
            nodes.push(GraphNode {
                id,
                kind: graph_node_kind_from_label(&kind)?,
                label,
            });
        }

        let edge_rows = {
            let mut statement = self.conn.prepare(
                "SELECT source_node_key, target_node_key, edge_kind, resolution, \
                 evidence_relative_path, evidence_sheet, evidence_cell \
                 FROM dependencies WHERE scan_id = ?1 ORDER BY id",
            )?;
            let mapped = statement.query_map(params![scan_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            })?;
            let mut collected = Vec::new();
            for item in mapped {
                collected.push(item?);
            }
            collected
        };
        let mut edges = Vec::with_capacity(edge_rows.len());
        for (source, target, kind, resolution, relative_path, sheet, cell) in edge_rows {
            edges.push(GraphEdge {
                source,
                target,
                kind: graph_edge_kind_from_label(&kind)?,
                resolution: resolution_from_label(&resolution)?,
                evidence: EdgeEvidence {
                    relative_path,
                    sheet,
                    cell,
                },
            });
        }

        Ok(DependencyGraph {
            nodes,
            edges,
            truncated,
        })
    }

    fn load_findings(&self, scan_id: i64) -> Result<Vec<Finding>, PersistenceError> {
        struct StoredFindingRow {
            id: i64,
            rule_id: String,
            rule_version: i64,
            category: String,
            severity: String,
            confidence: String,
            relative_path: Option<String>,
            location_sheet: Option<String>,
            location_cell: Option<String>,
            location_module: Option<String>,
            evidence: String,
            explanation: String,
            why_it_matters: String,
            recommendation: String,
        }

        let mut stored_rows = Vec::new();
        {
            let mut statement = self.conn.prepare(
                "SELECT id, rule_id, rule_version, category, severity, confidence, \
                 relative_path, location_sheet, location_cell, location_module, evidence, \
                 explanation, why_it_matters, recommendation \
                 FROM findings WHERE scan_id = ?1 ORDER BY id",
            )?;
            let mut rows = statement.query(params![scan_id])?;
            while let Some(row) = rows.next()? {
                stored_rows.push(StoredFindingRow {
                    id: row.get(0)?,
                    rule_id: row.get(1)?,
                    rule_version: row.get(2)?,
                    category: row.get(3)?,
                    severity: row.get(4)?,
                    confidence: row.get(5)?,
                    relative_path: row.get(6)?,
                    location_sheet: row.get(7)?,
                    location_cell: row.get(8)?,
                    location_module: row.get(9)?,
                    evidence: row.get(10)?,
                    explanation: row.get(11)?,
                    why_it_matters: row.get(12)?,
                    recommendation: row.get(13)?,
                });
            }
        }

        let mut findings = Vec::with_capacity(stored_rows.len());
        for stored in stored_rows {
            let rule_version = db_u32(stored.rule_version)?;
            if rule_version == 0 {
                return Err(PersistenceError::InvalidStoredData(
                    "stored finding rule version must be positive",
                ));
            }
            let location = if stored.location_sheet.is_some()
                || stored.location_cell.is_some()
                || stored.location_module.is_some()
            {
                Some(FindingLocation {
                    sheet: stored.location_sheet,
                    cell: stored.location_cell,
                    module: stored.location_module,
                })
            } else {
                None
            };
            let limitations = load_name_list(
                &self.conn,
                "SELECT limitation FROM finding_limitations \
                 WHERE finding_id = ?1 ORDER BY ordinal",
                stored.id,
            )?;
            let related_nodes = load_name_list(
                &self.conn,
                "SELECT node_key FROM finding_related_nodes \
                 WHERE finding_id = ?1 ORDER BY ordinal",
                stored.id,
            )?;
            findings.push(Finding {
                rule_id: stored.rule_id,
                rule_version,
                category: finding_category_from_label(&stored.category)?,
                severity: severity_from_label(&stored.severity)?,
                confidence: confidence_from_label(&stored.confidence)?,
                relative_path: stored.relative_path,
                location,
                evidence: stored.evidence,
                explanation: stored.explanation,
                why_it_matters: stored.why_it_matters,
                limitations,
                recommendation: stored.recommendation,
                related_nodes,
            });
        }
        Ok(findings)
    }

    fn load_scan_coverage(&self, scan_id: i64) -> Result<Vec<CoverageNote>, PersistenceError> {
        load_coverage_rows(
            &self.conn,
            "SELECT code, message, count FROM scan_coverage_notes \
             WHERE scan_id = ?1 ORDER BY ordinal, id",
            scan_id,
        )
    }
}

/// Apply a SQLCipher key. `PRAGMA key` cannot use bound parameters, so the
/// key text is single-quote escaped; keys are machine-generated hex in
/// practice, so the escape path is defensive only.
fn apply_key(conn: &Connection, key: &str) -> Result<(), PersistenceError> {
    let escaped = key.replace('\'', "''");
    conn.execute_batch(&format!("PRAGMA key = '{escaped}';"))?;
    Ok(())
}

/// SQLCipher keys are attached through SQL string interpolation because
/// `PRAGMA key`/`ATTACH ... KEY` cannot use bound parameters. These
/// constants keep the single-quote escaping visible and testable.
const SINGLE_QUOTE: char = '\'';
const DOUBLE_QUOTE: &str = "''";

/// Migrate a plaintext database to SQLCipher encryption in place using the
/// documented `sqlcipher_export` procedure: attach a new key-protected
/// database beside it, copy every object into it, then swap files. The
/// swap is a same-directory rename, so it is atomic on one filesystem.
fn migrate_plaintext_to_encrypted(
    plain: Connection,
    path: &Path,
    key: &str,
) -> Result<(), PersistenceError> {
    let temp = path.with_extension("sqlite3-migrating");
    let _ = std::fs::remove_file(&temp);
    let temp_text = temp.to_string_lossy().replace(SINGLE_QUOTE, DOUBLE_QUOTE);
    let key_text = key.replace(SINGLE_QUOTE, DOUBLE_QUOTE);
    // sqlcipher_export copies tables and data but not user_version, which the
    // migration runner relies on; carry it over explicitly.
    let user_version: i64 = plain.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let export = plain.execute_batch(&format!(
        "ATTACH DATABASE '{temp_text}' AS migration KEY '{key_text}'; \
         SELECT sqlcipher_export('migration'); \
         PRAGMA migration.user_version = {user_version}; \
         DETACH DATABASE migration;"
    ));
    // Windows requires SQLite's file handles to be closed before replacing
    // the original or cleaning up a failed export that is still attached.
    drop(plain);
    export
        .map_err(|_| {
            PersistenceError::Configuration(
                "could not encrypt the existing database during migration",
            )
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })?;
    std::fs::rename(&temp, path).map_err(|_| {
        PersistenceError::Configuration("could not replace the database file after encryption")
    })?;
    Ok(())
}
/// Cheap probe that fails for a wrong SQLCipher key ("file is not a
/// database") before any migration runs.
fn probe_schema(conn: &Connection) -> Result<(), PersistenceError> {
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| {
        row.get::<_, i64>(0)
    })?;
    Ok(())
}

fn configure_connection(conn: &Connection) -> Result<(), PersistenceError> {
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA trusted_schema = OFF;")?;
    let foreign_keys: i64 = conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    if foreign_keys != 1 {
        return Err(PersistenceError::Configuration(
            "foreign key enforcement is not active",
        ));
    }
    Ok(())
}

fn map_project(row: &Row<'_>) -> rusqlite::Result<Project> {
    let root_path: String = row.get(2)?;
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        root_path: PathBuf::from(root_path),
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn map_scan_run(row: &Row<'_>) -> Result<ScanRun, PersistenceError> {
    let status = RunStatus::parse(&row.get::<_, String>(4)?)?;
    let report_schema_version = row.get::<_, Option<i64>>(8)?.map(db_u32).transpose()?;

    let totals = if matches!(status, RunStatus::Completed | RunStatus::Partial) {
        Some(ScanTotals {
            candidate_files: db_usize(row.get(9)?)?,
            parsed_files: db_usize(row.get(10)?)?,
            partial_files: db_usize(row.get(11)?)?,
            failed_files: db_usize(row.get(12)?)?,
            skipped_files: db_usize(row.get(13)?)?,
            unsupported_files: db_usize(row.get(14)?)?,
            formulas_total: db_usize(row.get(15)?)?,
            formulas_supported: db_usize(row.get(16)?)?,
            formulas_partial: db_usize(row.get(17)?)?,
            formulas_unresolved: db_usize(row.get(18)?)?,
            graph_nodes: db_usize(row.get(19)?)?,
            graph_edges: db_usize(row.get(20)?)?,
            graph_truncated: int_to_bool(
                row.get(21)?,
                "stored graph truncation flag is not a boolean",
            )?,
            findings_total: db_usize(row.get(22)?)?,
            findings_by_severity: SeverityCounts {
                critical: db_usize(row.get(23)?)?,
                high: db_usize(row.get(24)?)?,
                medium: db_usize(row.get(25)?)?,
                low: db_usize(row.get(26)?)?,
                info: db_usize(row.get(27)?)?,
            },
        })
    } else {
        None
    };

    Ok(ScanRun {
        id: row.get(0)?,
        project_id: row.get(1)?,
        started_at: row.get(2)?,
        finished_at: row.get(3)?,
        status,
        app_version: row.get(5)?,
        analyzer_version: row.get(6)?,
        rule_catalog_version: row.get(7)?,
        report_schema_version,
        totals,
        error_summary: row.get(28)?,
    })
}

fn fetch_run_state(
    conn: &Connection,
    scan_id: i64,
) -> Result<Option<(i64, i64, RunStatus)>, PersistenceError> {
    let row = conn
        .query_row(
            "SELECT project_id, started_at, status FROM scan_runs WHERE id = ?1",
            params![scan_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    match row {
        Some((project_id, started_at, status)) => {
            let status = RunStatus::parse(&status)?;
            Ok(Some((project_id, started_at, status)))
        }
        None => Ok(None),
    }
}

fn insert_scope_formats(
    transaction: &Transaction<'_>,
    scan_id: i64,
    report: &ScanReport,
) -> Result<(), PersistenceError> {
    for (position, format) in report.scope.supported_formats.iter().enumerate() {
        transaction.execute(
            "INSERT INTO scan_scope_formats (scan_id, position, format) VALUES (?1, ?2, ?3)",
            params![scan_id, db_int_usize(position)?, format],
        )?;
    }
    Ok(())
}

fn insert_discovery(
    transaction: &Transaction<'_>,
    scan_id: i64,
    report: &ScanReport,
) -> Result<(), PersistenceError> {
    let stats = &report.discovery.stats;
    transaction.execute(
        "INSERT INTO scan_discovery (scan_id, entries_seen, directories_seen, \
         supported_files_encountered, candidate_files_skipped_after_limit, \
         unsupported_spreadsheet_files, unsupported_records_omitted, other_files_ignored, \
         symlinks_skipped, special_entries_skipped, unreadable_directories, unreadable_files, \
         path_escape_skipped, depth_skipped_directories, non_utf8_paths) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            scan_id,
            db_int_usize(stats.entries_seen)?,
            db_int_usize(stats.directories_seen)?,
            db_int_usize(stats.supported_files_encountered)?,
            db_int_usize(stats.candidate_files_skipped_after_limit)?,
            db_int_usize(stats.unsupported_spreadsheet_files)?,
            db_int_usize(stats.unsupported_records_omitted)?,
            db_int_usize(stats.other_files_ignored)?,
            db_int_usize(stats.symlinks_skipped)?,
            db_int_usize(stats.special_entries_skipped)?,
            db_int_usize(stats.unreadable_directories)?,
            db_int_usize(stats.unreadable_files)?,
            db_int_usize(stats.path_escape_skipped)?,
            db_int_usize(stats.depth_skipped_directories)?,
            db_int_usize(stats.non_utf8_paths)?,
        ],
    )?;

    for (position, limit_hit) in report.discovery.limit_hits.iter().enumerate() {
        let (kind, limit) = match limit_hit {
            DiscoveryLimit::MaxEntries { limit } => ("max_entries", *limit),
            DiscoveryLimit::MaxFiles { limit } => ("max_files", *limit),
            DiscoveryLimit::MaxDepth { limit } => ("max_depth", *limit),
            DiscoveryLimit::SkipRecordsTruncated { limit } => ("skip_records_truncated", *limit),
        };
        transaction.execute(
            "INSERT INTO discovery_limit_hits (scan_id, position, kind, limit_value) \
             VALUES (?1, ?2, ?3, ?4)",
            params![scan_id, db_int_usize(position)?, kind, db_int_usize(limit)?],
        )?;
    }
    Ok(())
}

fn insert_files(
    transaction: &Transaction<'_>,
    scan_id: i64,
    report: &ScanReport,
) -> Result<HashMap<String, i64>, PersistenceError> {
    let mut file_ids = HashMap::new();
    for (index, file) in report.files.iter().enumerate() {
        let extension = Path::new(&file.relative_path)
            .extension()
            .and_then(|value| value.to_str());
        transaction.execute(
            "INSERT INTO scanned_files (scan_id, ordinal, relative_path, extension, \
             detected_format, size_bytes, modified_at_unix, sha256, parse_status, \
             error_code, error_message) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                scan_id,
                db_int_usize(index)?,
                file.relative_path,
                extension,
                file.format.label(),
                db_int_u64(file.size_bytes)?,
                file.modified_at_unix.map(db_int_u64).transpose()?,
                file.sha256.as_deref(),
                file_status_label(file.status),
                file.error.as_ref().map(|error| error.code.as_str()),
                file.error.as_ref().map(|error| error.message.as_str()),
            ],
        )?;
        let scanned_file_id = transaction.last_insert_rowid();
        file_ids.insert(file.relative_path.clone(), scanned_file_id);

        if let Some(workbook) = &file.workbook {
            insert_workbook(transaction, scanned_file_id, workbook)?;
        }
        for (position, note) in file.coverage.iter().enumerate() {
            transaction.execute(
                "INSERT INTO scanned_file_coverage_notes \
                 (scanned_file_id, ordinal, code, message, count) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    scanned_file_id,
                    db_int_usize(position)?,
                    note.code,
                    note.message,
                    note.count.map(db_int_usize).transpose()?,
                ],
            )?;
        }
    }

    let unsupported_ordinal_offset = report.files.len();
    for (index, unsupported) in report.unsupported_files.iter().enumerate() {
        transaction.execute(
            "INSERT INTO scanned_files (scan_id, ordinal, relative_path, extension, \
             detected_format, size_bytes, modified_at_unix, sha256, parse_status, \
             error_code, error_message) VALUES (?1, ?2, ?3, ?4, 'unsupported', ?5, NULL, NULL, \
             'unsupported', NULL, NULL)",
            params![
                scan_id,
                db_int_usize(unsupported_ordinal_offset + index)?,
                unsupported.relative_path,
                unsupported.extension,
                unsupported.size_bytes.map(db_int_u64).transpose()?,
            ],
        )?;
        file_ids.insert(
            unsupported.relative_path.clone(),
            transaction.last_insert_rowid(),
        );
    }
    Ok(file_ids)
}

fn insert_workbook(
    transaction: &Transaction<'_>,
    scanned_file_id: i64,
    workbook: &WorkbookSummary,
) -> Result<(), PersistenceError> {
    let vba_present = workbook.vba.is_some();
    let vba_module_count = workbook
        .vba
        .as_ref()
        .map(|vba| vba.module_count)
        .unwrap_or(0);
    transaction.execute(
        "INSERT INTO workbooks (scanned_file_id, formula_count, formulas_supported, \
         formulas_partial, formulas_unresolved, defined_name_count, vba_present, \
         vba_module_count) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            scanned_file_id,
            db_int_usize(workbook.formula_count)?,
            db_int_usize(workbook.formula_status.supported)?,
            db_int_usize(workbook.formula_status.partial)?,
            db_int_usize(workbook.formula_status.unresolved)?,
            db_int_usize(workbook.defined_name_count)?,
            bool_to_int(vba_present),
            db_int_usize(vba_module_count)?,
        ],
    )?;
    let workbook_id = transaction.last_insert_rowid();

    for (position, sheet) in workbook.sheets.iter().enumerate() {
        transaction.execute(
            "INSERT INTO sheets (workbook_id, ordinal, name, kind, visibility, formula_count) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                workbook_id,
                db_int_usize(position)?,
                sheet.name,
                sheet_kind_label(sheet.kind),
                sheet_visibility_label(sheet.visibility),
                db_int_usize(sheet.formula_count)?,
            ],
        )?;
    }
    for (position, name) in workbook.defined_names.iter().enumerate() {
        transaction.execute(
            "INSERT INTO workbook_defined_names (workbook_id, ordinal, name) \
             VALUES (?1, ?2, ?3)",
            params![workbook_id, db_int_usize(position)?, name],
        )?;
    }
    if let Some(vba) = &workbook.vba {
        for (position, name) in vba.module_names.iter().enumerate() {
            transaction.execute(
                "INSERT INTO workbook_vba_modules (workbook_id, ordinal, name) \
                 VALUES (?1, ?2, ?3)",
                params![workbook_id, db_int_usize(position)?, name],
            )?;
        }
    }
    Ok(())
}

fn insert_graph(
    transaction: &Transaction<'_>,
    scan_id: i64,
    report: &ScanReport,
) -> Result<(), PersistenceError> {
    for node in &report.graph.nodes {
        transaction.execute(
            "INSERT INTO graph_nodes (scan_id, node_key, kind, label) VALUES (?1, ?2, ?3, ?4)",
            params![
                scan_id,
                node.id,
                graph_node_kind_label(node.kind),
                node.label
            ],
        )?;
    }
    for edge in &report.graph.edges {
        transaction.execute(
            "INSERT INTO dependencies (scan_id, source_node_key, target_node_key, edge_kind, \
             resolution, evidence_relative_path, evidence_sheet, evidence_cell, \
             normalization_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                scan_id,
                edge.source,
                edge.target,
                graph_edge_kind_label(edge.kind),
                resolution_label(edge.resolution),
                edge.evidence.relative_path,
                edge.evidence.sheet,
                edge.evidence.cell,
                DEPENDENCY_NORMALIZATION_VERSION,
            ],
        )?;
    }
    Ok(())
}

fn insert_findings(
    transaction: &Transaction<'_>,
    scan_id: i64,
    report: &ScanReport,
    file_ids: &HashMap<String, i64>,
) -> Result<(), PersistenceError> {
    for finding in &report.findings {
        let scanned_file_id = finding
            .relative_path
            .as_ref()
            .and_then(|path| file_ids.get(path))
            .copied();
        let (location_sheet, location_cell, location_module) = match &finding.location {
            Some(location) => (
                location.sheet.as_deref(),
                location.cell.as_deref(),
                location.module.as_deref(),
            ),
            None => (None, None, None),
        };
        transaction.execute(
            "INSERT INTO findings (scan_id, scanned_file_id, rule_id, rule_version, category, \
             severity, confidence, relative_path, location_sheet, location_cell, \
             location_module, evidence, explanation, why_it_matters, recommendation) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                scan_id,
                scanned_file_id,
                finding.rule_id,
                i64::from(finding.rule_version),
                finding_category_label(finding.category),
                severity_label(finding.severity),
                confidence_label(finding.confidence),
                finding.relative_path.as_deref(),
                location_sheet,
                location_cell,
                location_module,
                finding.evidence,
                finding.explanation,
                finding.why_it_matters,
                finding.recommendation,
            ],
        )?;
        let finding_id = transaction.last_insert_rowid();
        for (position, limitation) in finding.limitations.iter().enumerate() {
            transaction.execute(
                "INSERT INTO finding_limitations (finding_id, ordinal, limitation) \
                 VALUES (?1, ?2, ?3)",
                params![finding_id, db_int_usize(position)?, limitation],
            )?;
        }
        for (position, node_key) in finding.related_nodes.iter().enumerate() {
            transaction.execute(
                "INSERT INTO finding_related_nodes (finding_id, ordinal, node_key) \
                 VALUES (?1, ?2, ?3)",
                params![finding_id, db_int_usize(position)?, node_key],
            )?;
        }
    }
    Ok(())
}

fn insert_scan_coverage(
    transaction: &Transaction<'_>,
    scan_id: i64,
    report: &ScanReport,
) -> Result<(), PersistenceError> {
    for (position, note) in report.coverage.iter().enumerate() {
        transaction.execute(
            "INSERT INTO scan_coverage_notes (scan_id, ordinal, code, message, count) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                scan_id,
                db_int_usize(position)?,
                note.code,
                note.message,
                note.count.map(db_int_usize).transpose()?,
            ],
        )?;
    }
    Ok(())
}

fn load_name_list(conn: &Connection, sql: &str, id: i64) -> Result<Vec<String>, PersistenceError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params![id], |row| row.get::<_, String>(0))?;
    let mut values = Vec::new();
    for row in rows {
        values.push(row?);
    }
    Ok(values)
}

fn load_coverage_rows(
    conn: &Connection,
    sql: &str,
    id: i64,
) -> Result<Vec<CoverageNote>, PersistenceError> {
    let mut statement = conn.prepare(sql)?;
    let mapped = statement.query_map(params![id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<i64>>(2)?,
        ))
    })?;
    let mut notes = Vec::new();
    for row in mapped {
        let (code, message, count) = row?;
        notes.push(CoverageNote {
            code,
            message,
            count: count.map(db_usize).transpose()?,
        });
    }
    Ok(notes)
}

fn validate_limit(limit: u32) -> Result<i64, PersistenceError> {
    if limit == 0 || limit > MAX_LIST_LIMIT {
        return Err(PersistenceError::InvalidInput(
            "list limit must be between 1 and 1000",
        ));
    }
    Ok(i64::from(limit))
}

fn validate_version(value: &str) -> Result<(), PersistenceError> {
    if value.trim().is_empty()
        || value.chars().count() > MAX_VERSION_CHARS
        || value.chars().any(char::is_control)
    {
        return Err(PersistenceError::InvalidInput(
            "version field must be 1-128 characters without control characters",
        ));
    }
    Ok(())
}

fn sanitize_summary(text: &str) -> String {
    sanitize_reason(text.trim()).trim().to_string()
}

fn now_unix() -> i64 {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    i64::try_from(seconds).unwrap_or(i64::MAX)
}

fn db_int_usize(value: usize) -> Result<i64, PersistenceError> {
    i64::try_from(value)
        .map_err(|_| PersistenceError::InvalidInput("numeric value exceeds database range"))
}

fn db_int_u64(value: u64) -> Result<i64, PersistenceError> {
    i64::try_from(value)
        .map_err(|_| PersistenceError::InvalidInput("numeric value exceeds database range"))
}

fn db_usize(value: i64) -> Result<usize, PersistenceError> {
    usize::try_from(value)
        .map_err(|_| PersistenceError::InvalidStoredData("stored numeric value is out of range"))
}

fn db_u64(value: i64) -> Result<u64, PersistenceError> {
    u64::try_from(value)
        .map_err(|_| PersistenceError::InvalidStoredData("stored numeric value is out of range"))
}

fn db_u32(value: i64) -> Result<u32, PersistenceError> {
    u32::try_from(value)
        .map_err(|_| PersistenceError::InvalidStoredData("stored numeric value is out of range"))
}

fn bool_to_int(value: bool) -> i64 {
    if value { 1 } else { 0 }
}

fn int_to_bool(value: i64, message: &'static str) -> Result<bool, PersistenceError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(PersistenceError::InvalidStoredData(message)),
    }
}

fn file_status_label(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Parsed => "parsed",
        FileStatus::Partial => "partial",
        FileStatus::Unsupported => "unsupported",
        FileStatus::Failed => "failed",
        FileStatus::Skipped => "skipped",
    }
}

fn file_status_from_label(label: &str) -> Result<FileStatus, PersistenceError> {
    match label {
        "parsed" => Ok(FileStatus::Parsed),
        "partial" => Ok(FileStatus::Partial),
        "unsupported" => Ok(FileStatus::Unsupported),
        "failed" => Ok(FileStatus::Failed),
        "skipped" => Ok(FileStatus::Skipped),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored file status is unknown",
        )),
    }
}

fn source_format_from_label(label: &str) -> Result<SourceFormat, PersistenceError> {
    match label {
        "xlsx" => Ok(SourceFormat::Xlsx),
        "xlsm" => Ok(SourceFormat::Xlsm),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored workbook format is unknown",
        )),
    }
}

fn sheet_kind_label(kind: SheetKind) -> &'static str {
    match kind {
        SheetKind::WorkSheet => "work_sheet",
        SheetKind::ChartSheet => "chart_sheet",
        SheetKind::MacroSheet => "macro_sheet",
        SheetKind::DialogSheet => "dialog_sheet",
        SheetKind::Vba => "vba",
    }
}

fn sheet_kind_from_label(label: &str) -> Result<SheetKind, PersistenceError> {
    match label {
        "work_sheet" => Ok(SheetKind::WorkSheet),
        "chart_sheet" => Ok(SheetKind::ChartSheet),
        "macro_sheet" => Ok(SheetKind::MacroSheet),
        "dialog_sheet" => Ok(SheetKind::DialogSheet),
        "vba" => Ok(SheetKind::Vba),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored sheet kind is unknown",
        )),
    }
}

fn sheet_visibility_label(visibility: SheetVisibility) -> &'static str {
    match visibility {
        SheetVisibility::Visible => "visible",
        SheetVisibility::Hidden => "hidden",
        SheetVisibility::VeryHidden => "very_hidden",
    }
}

fn sheet_visibility_from_label(label: &str) -> Result<SheetVisibility, PersistenceError> {
    match label {
        "visible" => Ok(SheetVisibility::Visible),
        "hidden" => Ok(SheetVisibility::Hidden),
        "very_hidden" => Ok(SheetVisibility::VeryHidden),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored sheet visibility is unknown",
        )),
    }
}

fn graph_node_kind_label(kind: GraphNodeKind) -> &'static str {
    match kind {
        GraphNodeKind::Workbook => "workbook",
        GraphNodeKind::Sheet => "sheet",
        GraphNodeKind::Cell => "cell",
        GraphNodeKind::Range => "range",
        GraphNodeKind::Range3D => "range3_d",
        GraphNodeKind::DefinedName => "defined_name",
        GraphNodeKind::ExternalWorkbook => "external_workbook",
        GraphNodeKind::Table => "table",
        GraphNodeKind::Unresolved => "unresolved",
    }
}

fn graph_node_kind_from_label(label: &str) -> Result<GraphNodeKind, PersistenceError> {
    match label {
        "workbook" => Ok(GraphNodeKind::Workbook),
        "sheet" => Ok(GraphNodeKind::Sheet),
        "cell" => Ok(GraphNodeKind::Cell),
        "range" => Ok(GraphNodeKind::Range),
        "range3_d" => Ok(GraphNodeKind::Range3D),
        "defined_name" => Ok(GraphNodeKind::DefinedName),
        "external_workbook" => Ok(GraphNodeKind::ExternalWorkbook),
        "table" => Ok(GraphNodeKind::Table),
        "unresolved" => Ok(GraphNodeKind::Unresolved),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored graph node kind is unknown",
        )),
    }
}

fn graph_edge_kind_label(kind: GraphEdgeKind) -> &'static str {
    match kind {
        GraphEdgeKind::ContainsSheet => "contains_sheet",
        GraphEdgeKind::FormulaReference => "formula_reference",
    }
}

fn graph_edge_kind_from_label(label: &str) -> Result<GraphEdgeKind, PersistenceError> {
    match label {
        "contains_sheet" => Ok(GraphEdgeKind::ContainsSheet),
        "formula_reference" => Ok(GraphEdgeKind::FormulaReference),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored graph edge kind is unknown",
        )),
    }
}

fn resolution_label(resolution: Resolution) -> &'static str {
    match resolution {
        Resolution::Resolved => "resolved",
        Resolution::Unresolved => "unresolved",
        Resolution::Ambiguous => "ambiguous",
    }
}

fn resolution_from_label(label: &str) -> Result<Resolution, PersistenceError> {
    match label {
        "resolved" => Ok(Resolution::Resolved),
        "unresolved" => Ok(Resolution::Unresolved),
        "ambiguous" => Ok(Resolution::Ambiguous),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored edge resolution is unknown",
        )),
    }
}

fn finding_category_label(category: FindingCategory) -> &'static str {
    match category {
        FindingCategory::File => "file",
        FindingCategory::Sheet => "sheet",
        FindingCategory::Formula => "formula",
        FindingCategory::Link => "link",
        FindingCategory::Vba => "vba",
        FindingCategory::Analysis => "analysis",
    }
}

fn finding_category_from_label(label: &str) -> Result<FindingCategory, PersistenceError> {
    match label {
        "file" => Ok(FindingCategory::File),
        "sheet" => Ok(FindingCategory::Sheet),
        "formula" => Ok(FindingCategory::Formula),
        "link" => Ok(FindingCategory::Link),
        "vba" => Ok(FindingCategory::Vba),
        "analysis" => Ok(FindingCategory::Analysis),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored finding category is unknown",
        )),
    }
}

fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical => "critical",
        Severity::High => "high",
        Severity::Medium => "medium",
        Severity::Low => "low",
        Severity::Info => "info",
    }
}

fn severity_from_label(label: &str) -> Result<Severity, PersistenceError> {
    match label {
        "critical" => Ok(Severity::Critical),
        "high" => Ok(Severity::High),
        "medium" => Ok(Severity::Medium),
        "low" => Ok(Severity::Low),
        "info" => Ok(Severity::Info),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored finding severity is unknown",
        )),
    }
}

fn confidence_label(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::Confirmed => "confirmed",
        Confidence::High => "high",
        Confidence::Medium => "medium",
        Confidence::Low => "low",
    }
}

fn confidence_from_label(label: &str) -> Result<Confidence, PersistenceError> {
    match label {
        "confirmed" => Ok(Confidence::Confirmed),
        "high" => Ok(Confidence::High),
        "medium" => Ok(Confidence::Medium),
        "low" => Ok(Confidence::Low),
        _ => Err(PersistenceError::InvalidStoredData(
            "stored finding confidence is unknown",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_enables_foreign_keys_and_migrates_to_current_version() {
        let database = Database::open_in_memory().expect("open in-memory database");
        assert_eq!(
            database.schema_version().expect("read schema version"),
            SCHEMA_VERSION
        );
        let foreign_keys: i64 = database
            .conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("read foreign_keys pragma");
        assert_eq!(foreign_keys, 1);
        let trusted_schema: i64 = database
            .conn
            .query_row("PRAGMA trusted_schema", [], |row| row.get(0))
            .expect("read trusted_schema pragma");
        assert_eq!(trusted_schema, 0);
    }
}
