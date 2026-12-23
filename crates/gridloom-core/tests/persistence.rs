//! Integration tests for SQLite migrations, repositories, state transitions,
//! privacy-scoped report persistence, restart survival, and deletion cascades.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use gridloom_core::domain::{REPORT_SCHEMA_VERSION, ScanReport, ScanStatus};
use gridloom_core::limits::ScanLimits;
use gridloom_core::persistence::{
    Database, PersistenceError, RunStatus, SCHEMA_VERSION, VersionInfo,
};
use gridloom_core::scan::scan_directory;
use gridloom_core::traverse::DiscoveryLimit;
use rusqlite::{Connection, params};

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
            "gridloom-persistence-{tag}-{}-{id}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn copy_fixture(name: &str, destination: &Path) {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).expect("create destination parent");
    }
    fs::copy(fixture_root().join(name), destination).unwrap_or_else(|error| {
        panic!("copy fixture {name} to {}: {error}", destination.display())
    });
}

fn scan_fixture_report() -> ScanReport {
    scan_directory(&fixture_root(), &ScanLimits::default()).expect("fixture scan")
}

fn scan_single_clean_fixture(temp: &TempDir) -> ScanReport {
    let folder = temp.path().join("clean-source");
    fs::create_dir_all(&folder).expect("create clean source folder");
    copy_fixture("simple.xlsx", &folder.join("simple.xlsx"));
    let report = scan_directory(&folder, &ScanLimits::default()).expect("clean scan");
    assert_eq!(report.status, ScanStatus::Completed);
    report
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn scalar_count(conn: &Connection, sql: &str, id: i64) -> i64 {
    conn.query_row(sql, params![id], |row| row.get(0))
        .unwrap_or_else(|error| panic!("query failed for {sql}: {error}"))
}

const CHILD_TABLE_COUNT_QUERIES: &[&str] = &[
    "SELECT COUNT(*) FROM scan_runs WHERE id = ?1",
    "SELECT COUNT(*) FROM scan_scope_formats WHERE scan_id = ?1",
    "SELECT COUNT(*) FROM scan_discovery WHERE scan_id = ?1",
    "SELECT COUNT(*) FROM discovery_limit_hits WHERE scan_id = ?1",
    "SELECT COUNT(*) FROM scanned_files WHERE scan_id = ?1",
    "SELECT COUNT(*) FROM workbooks WHERE scanned_file_id IN \
     (SELECT id FROM scanned_files WHERE scan_id = ?1)",
    "SELECT COUNT(*) FROM sheets WHERE workbook_id IN \
     (SELECT id FROM workbooks WHERE scanned_file_id IN \
     (SELECT id FROM scanned_files WHERE scan_id = ?1))",
    "SELECT COUNT(*) FROM workbook_defined_names WHERE workbook_id IN \
     (SELECT id FROM workbooks WHERE scanned_file_id IN \
     (SELECT id FROM scanned_files WHERE scan_id = ?1))",
    "SELECT COUNT(*) FROM workbook_vba_modules WHERE workbook_id IN \
     (SELECT id FROM workbooks WHERE scanned_file_id IN \
     (SELECT id FROM scanned_files WHERE scan_id = ?1))",
    "SELECT COUNT(*) FROM graph_nodes WHERE scan_id = ?1",
    "SELECT COUNT(*) FROM dependencies WHERE scan_id = ?1",
    "SELECT COUNT(*) FROM findings WHERE scan_id = ?1",
    "SELECT COUNT(*) FROM finding_limitations WHERE finding_id IN \
     (SELECT id FROM findings WHERE scan_id = ?1)",
    "SELECT COUNT(*) FROM finding_related_nodes WHERE finding_id IN \
     (SELECT id FROM findings WHERE scan_id = ?1)",
    "SELECT COUNT(*) FROM scan_coverage_notes WHERE scan_id = ?1",
    "SELECT COUNT(*) FROM scanned_file_coverage_notes WHERE scanned_file_id IN \
     (SELECT id FROM scanned_files WHERE scan_id = ?1)",
];

#[test]
fn migrations_apply_from_empty_and_preserve_schema_on_restart() {
    let temp = TempDir::new("migrations");
    let path = temp.path().join("gridloom.sqlite3");

    {
        let database = Database::open(&path).expect("migrate empty database file");
        assert_eq!(
            database.schema_version().expect("schema version"),
            SCHEMA_VERSION
        );
    }
    {
        let database = Database::open(&path).expect("reopen migrated database");
        assert_eq!(
            database.schema_version().expect("schema version"),
            SCHEMA_VERSION
        );
    }

    let raw_empty = temp.path().join("empty-raw.sqlite3");
    {
        let connection = Connection::open(&raw_empty).expect("create raw empty sqlite file");
        connection
            .execute_batch("CREATE TABLE unrelated (id INTEGER PRIMARY KEY);")
            .expect("create unrelated table");
    }
    {
        let database = Database::open(&raw_empty).expect("migrate pre-existing empty sqlite file");
        assert_eq!(
            database.schema_version().expect("schema version"),
            SCHEMA_VERSION
        );
    }

    let future_schema = temp.path().join("future.sqlite3");
    {
        let connection = Connection::open(&future_schema).expect("create future schema database");
        connection
            .pragma_update(None, "user_version", i64::from(SCHEMA_VERSION + 5))
            .expect("set future schema version");
    }
    match Database::open(&future_schema) {
        Err(PersistenceError::UnsupportedSchema { found, supported }) => {
            assert_eq!(found, SCHEMA_VERSION + 5);
            assert_eq!(supported, SCHEMA_VERSION);
        }
        other => panic!("expected UnsupportedSchema error, got {:?}", other.err()),
    }
}

#[test]
fn schema_contains_no_raw_workbook_content_columns() {
    let temp = TempDir::new("schema");
    let path = temp.path().join("gridloom.sqlite3");
    let _database = Database::open(&path).expect("open database");
    let connection = Connection::open(&path).expect("open raw connection");
    let mut statement = connection
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .expect("list tables");
    let tables: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .collect::<Result<_, _>>()
        .expect("collect tables");
    assert!(tables.iter().any(|name| name == "scan_runs"));
    assert!(tables.iter().any(|name| name == "findings"));

    let forbidden_columns = [
        "formula_text",
        "raw_formula",
        "formula",
        "definition",
        "defined_name_definition",
        "vba_source",
        "source_code",
        "cell_value",
        "cell_values",
        "value",
    ];
    for table in tables {
        let mut columns = connection
            .prepare("SELECT name FROM pragma_table_info(?1)")
            .expect("prepare table info");
        let column_names: Vec<String> = columns
            .query_map(params![table], |row| row.get(0))
            .expect("query table info")
            .collect::<Result<_, _>>()
            .expect("collect column names");
        for column in column_names {
            assert!(
                !forbidden_columns.contains(&column.as_str()),
                "database schema must not persist raw content column {table}.{column}"
            );
        }
    }
}

#[test]
fn interrupted_running_scan_is_recorded_as_failed_on_reopen() {
    let temp = TempDir::new("interrupted");
    let database_path = temp.path().join("gridloom.sqlite3");
    let clean_report = scan_single_clean_fixture(&temp);
    let interrupted_id;
    let completed_id;
    {
        let mut database = Database::open(&database_path).expect("open database");
        let project = database
            .create_project("Interrupted", temp.path())
            .expect("create project");
        let versions = VersionInfo::current();

        let completed_run = database
            .start_scan_run(project.id, &versions)
            .expect("start completed run");
        database
            .finish_scan_run(completed_run.id, &clean_report)
            .expect("finish completed run");
        completed_id = completed_run.id;

        let interrupted_run = database
            .start_scan_run(project.id, &versions)
            .expect("start interrupted run");
        interrupted_id = interrupted_run.id;
        assert_eq!(interrupted_run.status, RunStatus::Running);
        // Drop the database while the run is still marked running.
    }

    {
        let mut database = Database::open(&database_path).expect("reopen database");
        let recovered = database
            .get_scan_run(interrupted_id)
            .expect("get interrupted run")
            .expect("interrupted run still exists");
        assert_eq!(recovered.status, RunStatus::Failed);
        assert!(recovered.finished_at.is_some());
        let summary = recovered.error_summary.expect("interruption summary");
        assert!(summary.contains("interrupted"));
        assert!(!summary.chars().any(char::is_control));
        assert_eq!(recovered.totals, None);
        assert!(
            database
                .load_scan_report(interrupted_id)
                .expect("load interrupted report")
                .is_none()
        );
        assert!(matches!(
            database.finish_scan_run(interrupted_id, &clean_report),
            Err(PersistenceError::InvalidTransition {
                from: RunStatus::Failed,
                action: "finish"
            })
        ));

        let completed = database
            .get_scan_run(completed_id)
            .expect("get completed run")
            .expect("completed run still exists");
        assert_eq!(completed.status, RunStatus::Completed);
        assert_eq!(
            database
                .load_scan_report(completed_id)
                .expect("load completed report"),
            Some(clean_report)
        );
    }
}

#[test]
fn project_repository_validates_input_and_survives_restart() {
    let temp = TempDir::new("projects");
    let database_path = temp.path().join("gridloom.sqlite3");
    let root = temp.path().join("selected-workbooks");
    fs::create_dir_all(&root).expect("create selected root");
    let injection_name = "Alice's \"Q4\"'); DROP TABLE projects; --";

    let first_id;
    let second_id;
    {
        let mut database = Database::open(&database_path).expect("open database");

        assert!(matches!(
            database.create_project("   ", &root),
            Err(PersistenceError::InvalidInput(_))
        ));
        assert!(matches!(
            database.create_project(&"n".repeat(201), &root),
            Err(PersistenceError::InvalidInput(_))
        ));
        assert!(matches!(
            database.create_project("bad\nname", &root),
            Err(PersistenceError::InvalidInput(_))
        ));
        assert!(matches!(
            database.create_project("bad path", Path::new("relative/path")),
            Err(PersistenceError::InvalidInput(_))
        ));
        assert!(matches!(
            database.create_project("nul path", Path::new("/tmp/bad\0path")),
            Err(PersistenceError::InvalidInput(_))
        ));
        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt;
            let non_utf8 = PathBuf::from(OsString::from_vec(b"/tmp/gridloom-\xff".to_vec()));
            assert!(matches!(
                database.create_project("non utf8 path", &non_utf8),
                Err(PersistenceError::InvalidInput(_))
            ));
        }

        let first = database
            .create_project("  Budget Rescue  ", &root)
            .expect("create first project");
        assert_eq!(first.name, "Budget Rescue");
        assert_eq!(first.root_path, root);
        assert!(first.created_at > 0);
        assert_eq!(first.created_at, first.updated_at);
        first_id = first.id;

        let second = database
            .create_project(injection_name, &root)
            .expect("create second project");
        assert_eq!(second.name, injection_name);
        second_id = second.id;

        let listed = database.list_projects(10).expect("list projects");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, second_id);
        assert_eq!(listed[1].id, first_id);
        assert!(matches!(
            database.list_projects(0),
            Err(PersistenceError::InvalidInput(_))
        ));
        assert!(matches!(
            database.list_projects(1001),
            Err(PersistenceError::InvalidInput(_))
        ));
        assert_eq!(
            database
                .get_project(first_id)
                .expect("get project")
                .expect("project exists")
                .name,
            "Budget Rescue"
        );
    }

    {
        let mut database = Database::open(&database_path).expect("reopen database");
        let reopened = database
            .get_project(first_id)
            .expect("get reopened project")
            .expect("project survived restart");
        assert_eq!(reopened.name, "Budget Rescue");
        assert_eq!(reopened.root_path, root);
        assert_eq!(database.list_projects(10).expect("list projects").len(), 2);

        assert!(
            database
                .delete_project(first_id)
                .expect("delete first project")
        );
        assert!(
            !database
                .delete_project(first_id)
                .expect("delete missing project")
        );
        assert!(
            database
                .get_project(first_id)
                .expect("get deleted project")
                .is_none()
        );
        assert!(
            database
                .get_project(second_id)
                .expect("get remaining project")
                .is_some()
        );
    }
}

#[test]
fn finish_scan_run_persists_report_across_restart_and_excludes_raw_content() {
    let temp = TempDir::new("roundtrip");
    let database_path = temp.path().join("gridloom.sqlite3");
    let project_root = temp.path().join("source-root");
    fs::create_dir_all(&project_root).expect("create project root");
    let report = scan_fixture_report();
    assert_eq!(report.status, ScanStatus::Partial);

    let project_id;
    let scan_id;
    {
        let mut database = Database::open(&database_path).expect("open database");
        let project = database
            .create_project("Fixture inventory", &project_root)
            .expect("create project");
        project_id = project.id;

        let versions = VersionInfo {
            app_version: "0.9.0-test".to_string(),
            analyzer_version: report.analyzer_version.clone(),
            rule_catalog_version: report.rule_catalog_version.clone(),
        };
        let started = database
            .start_scan_run(project_id, &versions)
            .expect("start scan run");
        scan_id = started.id;
        assert_eq!(started.status, RunStatus::Running);
        assert_eq!(started.finished_at, None);
        assert_eq!(started.totals, None);
        assert_eq!(started.report_schema_version, None);
        assert_eq!(started.app_version, "0.9.0-test");

        let finished = database
            .finish_scan_run(scan_id, &report)
            .expect("finish scan run");
        assert_eq!(finished.id, scan_id);
        assert_eq!(finished.status, RunStatus::Partial);
        assert!(finished.finished_at.is_some());
        assert!(finished.finished_at.expect("finish time") >= finished.started_at);
        assert_eq!(finished.report_schema_version, Some(REPORT_SCHEMA_VERSION));
        assert_eq!(finished.totals.as_ref(), Some(&report.totals));
        assert_eq!(finished.analyzer_version, report.analyzer_version);
        assert_eq!(finished.rule_catalog_version, report.rule_catalog_version);
        assert_eq!(finished.app_version, "0.9.0-test");

        let loaded = database
            .load_scan_report(scan_id)
            .expect("load report")
            .expect("report stored");
        assert_eq!(loaded, report);

        let runs = database
            .list_scan_runs(project_id, 10)
            .expect("list scan runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0], finished);

        let project_after = database
            .get_project(project_id)
            .expect("get project")
            .expect("project exists");
        assert_eq!(
            project_after.updated_at,
            finished.finished_at.expect("finish time")
        );
    }

    let raw_database = fs::read(&database_path).expect("read raw sqlite bytes");
    assert!(
        contains_bytes(
            &raw_database,
            project_root.to_str().expect("utf8 root").as_bytes()
        ),
        "project root path should be stored for rescanning and disclosed"
    );
    for raw_value in ["A1+B1", "SUM(A1:B2)", "C1*2", "'Sheet1'!$B$1", "$A$1:$A$5"] {
        assert!(
            !contains_bytes(&raw_database, raw_value.as_bytes()),
            "raw workbook content must not be persisted: {raw_value}"
        );
    }

    {
        let database = Database::open(&database_path).expect("reopen database");
        assert_eq!(
            database
                .get_project(project_id)
                .expect("get project")
                .expect("project survived restart")
                .name,
            "Fixture inventory"
        );
        assert_eq!(
            database
                .load_scan_report(scan_id)
                .expect("load report after restart")
                .expect("report survived restart"),
            report
        );
    }
}

#[test]
fn state_transitions_keep_cancelled_failed_and_completed_runs_distinct() {
    let temp = TempDir::new("transitions");
    let database_path = temp.path().join("gridloom.sqlite3");
    let clean_report = scan_single_clean_fixture(&temp);
    let mut database = Database::open(&database_path).expect("open database");
    let project = database
        .create_project("Lifecycle", temp.path())
        .expect("create project");
    let versions = VersionInfo::current();

    let completed_run = database
        .start_scan_run(project.id, &versions)
        .expect("start completed run");
    let completed = database
        .finish_scan_run(completed_run.id, &clean_report)
        .expect("finish clean run");
    assert_eq!(completed.status, RunStatus::Completed);
    assert_eq!(
        database
            .load_scan_report(completed_run.id)
            .expect("load completed report"),
        Some(clean_report.clone())
    );

    let cancelled_run = database
        .start_scan_run(project.id, &versions)
        .expect("start cancelled run");
    let cancelled = database
        .mark_scan_cancelled(cancelled_run.id, Some("user cancelled\n\u{0007}early"))
        .expect("cancel run");
    assert_eq!(cancelled.status, RunStatus::Cancelled);
    assert!(cancelled.finished_at.is_some());
    assert_eq!(cancelled.totals, None);
    let cancel_summary = cancelled.error_summary.expect("cancel summary");
    assert!(cancel_summary.contains("user cancelled"));
    assert!(cancel_summary.contains("early"));
    assert!(!cancel_summary.chars().any(char::is_control));

    assert!(matches!(
        database.finish_scan_run(cancelled_run.id, &clean_report),
        Err(PersistenceError::InvalidTransition {
            from: RunStatus::Cancelled,
            action: "finish"
        })
    ));
    assert!(matches!(
        database.mark_scan_cancelled(cancelled_run.id, None),
        Err(PersistenceError::InvalidTransition {
            from: RunStatus::Cancelled,
            action: "cancel"
        })
    ));
    assert!(matches!(
        database.mark_scan_failed(cancelled_run.id, "late failure"),
        Err(PersistenceError::InvalidTransition {
            from: RunStatus::Cancelled,
            action: "fail"
        })
    ));
    assert!(
        database
            .load_scan_report(cancelled_run.id)
            .expect("load cancelled report")
            .is_none()
    );
    assert_eq!(
        database
            .get_scan_run(cancelled_run.id)
            .expect("get cancelled run")
            .expect("cancelled run exists")
            .status,
        RunStatus::Cancelled
    );

    let failed_run = database
        .start_scan_run(project.id, &versions)
        .expect("start failed run");
    let long_summary = format!("boom\n\u{0007}{}", "x".repeat(600));
    let failed = database
        .mark_scan_failed(failed_run.id, &long_summary)
        .expect("fail run");
    assert_eq!(failed.status, RunStatus::Failed);
    assert!(failed.finished_at.is_some());
    assert_eq!(failed.totals, None);
    let failure_summary = failed.error_summary.expect("failure summary");
    assert!(failure_summary.starts_with("boom"));
    assert!(!failure_summary.chars().any(char::is_control));
    assert!(failure_summary.chars().count() <= 301);
    assert!(matches!(
        database.finish_scan_run(failed_run.id, &clean_report),
        Err(PersistenceError::InvalidTransition {
            from: RunStatus::Failed,
            action: "finish"
        })
    ));
    assert!(
        database
            .load_scan_report(failed_run.id)
            .expect("load failed report")
            .is_none()
    );

    let blank_failure_run = database
        .start_scan_run(project.id, &versions)
        .expect("start run for blank failure");
    assert!(matches!(
        database.mark_scan_failed(blank_failure_run.id, " \n\u{0007} "),
        Err(PersistenceError::InvalidInput(_))
    ));
    assert_eq!(
        database
            .get_scan_run(blank_failure_run.id)
            .expect("get run")
            .expect("run exists")
            .status,
        RunStatus::Running
    );
    assert!(matches!(
        database.mark_scan_cancelled(999_999, None),
        Err(PersistenceError::NotFound(_))
    ));
    assert!(matches!(
        database.mark_scan_failed(999_999, "missing"),
        Err(PersistenceError::NotFound(_))
    ));
}

#[test]
fn invalid_report_or_constraint_failure_rolls_back_without_partial_data() {
    let temp = TempDir::new("rollback");
    let database_path = temp.path().join("gridloom.sqlite3");
    let report = scan_fixture_report();
    let mut database = Database::open(&database_path).expect("open database");
    let project = database
        .create_project("Rollback", temp.path())
        .expect("create project");
    let run = database
        .start_scan_run(project.id, &VersionInfo::current())
        .expect("start run");

    let mut bad_status = report.clone();
    bad_status.status = ScanStatus::Failed;
    assert!(matches!(
        database.finish_scan_run(run.id, &bad_status),
        Err(PersistenceError::InvalidReport(_))
    ));
    assert_eq!(
        database
            .get_scan_run(run.id)
            .expect("get run")
            .expect("run exists")
            .status,
        RunStatus::Running
    );
    assert!(
        database
            .load_scan_report(run.id)
            .expect("load report")
            .is_none()
    );

    let mut bad_totals = report.clone();
    bad_totals.totals.findings_total += 1;
    assert!(matches!(
        database.finish_scan_run(run.id, &bad_totals),
        Err(PersistenceError::InvalidReport(_))
    ));

    let mut broken_graph = report.clone();
    assert!(!broken_graph.graph.edges.is_empty());
    broken_graph.graph.edges[0].target = "node-that-does-not-exist".to_string();
    assert!(matches!(
        database.finish_scan_run(run.id, &broken_graph),
        Err(PersistenceError::Sqlite(_))
    ));
    assert_eq!(
        database
            .get_scan_run(run.id)
            .expect("get run")
            .expect("run exists")
            .status,
        RunStatus::Running
    );
    assert!(
        database
            .load_scan_report(run.id)
            .expect("load report")
            .is_none()
    );

    let finished = database
        .finish_scan_run(run.id, &report)
        .expect("valid finish after rollback");
    assert_eq!(finished.status, RunStatus::Partial);
    assert_eq!(
        database
            .load_scan_report(run.id)
            .expect("load final report"),
        Some(report)
    );
}

#[test]
fn deleting_project_cascades_all_stored_scan_data_and_keeps_other_projects() {
    let temp = TempDir::new("delete");
    let database_path = temp.path().join("gridloom.sqlite3");
    let clean_report = scan_single_clean_fixture(&temp);
    let mut fixture_report = scan_fixture_report();
    fixture_report
        .discovery
        .limit_hits
        .push(DiscoveryLimit::MaxEntries { limit: 5 });

    let project_a;
    let scan_a;
    let project_b;
    let scan_b;
    {
        let mut database = Database::open(&database_path).expect("open database");
        let a = database
            .create_project("Project A", temp.path())
            .expect("create project A");
        project_a = a.id;
        let b = database
            .create_project("Project B", temp.path())
            .expect("create project B");
        project_b = b.id;

        let versions = VersionInfo::current();
        let run_a = database
            .start_scan_run(project_a, &versions)
            .expect("start scan A");
        database
            .finish_scan_run(run_a.id, &fixture_report)
            .expect("finish scan A");
        scan_a = run_a.id;

        let run_b = database
            .start_scan_run(project_b, &versions)
            .expect("start scan B");
        database
            .finish_scan_run(run_b.id, &clean_report)
            .expect("finish scan B");
        scan_b = run_b.id;
    }

    {
        let connection = Connection::open(&database_path).expect("open raw connection");
        for sql in CHILD_TABLE_COUNT_QUERIES {
            let count = scalar_count(&connection, sql, scan_a);
            assert!(count > 0, "expected stored rows before deletion: {sql}");
        }
    }

    {
        let mut database = Database::open(&database_path).expect("reopen database");
        assert!(
            database
                .delete_project(project_a)
                .expect("delete project A")
        );
        assert!(
            database
                .get_project(project_a)
                .expect("get deleted project")
                .is_none()
        );
        assert!(
            database
                .get_scan_run(scan_a)
                .expect("get deleted scan")
                .is_none()
        );
        assert!(
            database
                .get_project(project_b)
                .expect("get project B")
                .is_some()
        );
        assert_eq!(
            database
                .load_scan_report(scan_b)
                .expect("load project B report"),
            Some(clean_report)
        );
    }

    {
        let connection = Connection::open(&database_path).expect("open raw connection");
        for sql in CHILD_TABLE_COUNT_QUERIES {
            assert_eq!(
                scalar_count(&connection, sql, scan_a),
                0,
                "cascade left child rows behind: {sql}"
            );
        }
        let remaining_runs: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM scan_runs WHERE project_id = ?1",
                params![project_b],
                |row| row.get(0),
            )
            .expect("count project B runs");
        assert_eq!(remaining_runs, 1);
    }
}
#[test]
fn encrypted_database_requires_its_key_and_survives_reopen() {
    let temp = TempDir::new("enc-requires-key");
    let path = temp.path().join("gridloom.sqlite3");
    let key = "6b1f2c0d9e4a5f6b7c8d9e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d";

    {
        let mut db = Database::open_with_key(&path, Some(key)).expect("create encrypted database");
        let project = db
            .create_project("Encrypted", temp.path())
            .expect("create project");
        let report = scan_single_clean_fixture(&temp);
        let versions = VersionInfo::current();
        let run = db.start_scan_run(project.id, &versions).expect("start run");
        db.finish_scan_run(run.id, &report).expect("finish run");
    }

    // Without the key the ciphertext is unreadable.
    assert!(
        Database::open(&path).is_err(),
        "plaintext open of an encrypted database must fail"
    );

    // With the key everything is intact.
    let db = Database::open_with_key(&path, Some(key)).expect("reopen with the key");
    let project = db
        .list_projects(100)
        .expect("list projects")
        .into_iter()
        .find(|project| project.name == "Encrypted")
        .expect("data survives reopen");
    assert!(!project.root_path.as_os_str().is_empty());
}

#[test]
fn legacy_plaintext_database_migrates_to_encrypted_in_place() {
    let temp = TempDir::new("enc-legacy-migration");
    let path = temp.path().join("gridloom.sqlite3");
    let key = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

    // Build a legacy plaintext database the old way.
    {
        let mut legacy = Database::open(&path).expect("create legacy plaintext database");
        let project = legacy
            .create_project("Legacy", temp.path())
            .expect("create project");
        let report = scan_single_clean_fixture(&temp);
        let versions = VersionInfo::current();
        let run = legacy
            .start_scan_run(project.id, &versions)
            .expect("start run");
        legacy.finish_scan_run(run.id, &report).expect("finish run");
    }

    // A keyed open migrates it in place and keeps the data.
    let migrated =
        Database::open_with_key(&path, Some(key)).expect("keyed open migrates the legacy database");
    assert!(!path.with_extension("sqlite3-migrating").exists());
    let project = migrated
        .list_projects(100)
        .expect("list projects")
        .into_iter()
        .find(|project| project.name == "Legacy")
        .expect("data survives migration");
    drop(migrated);

    // It is now encrypted: plaintext open fails, keyed open works.
    assert!(
        Database::open(&path).is_err(),
        "migrated database must be encrypted"
    );
    let reopened = Database::open_with_key(&path, Some(key)).expect("reopen migrated database");
    let runs = reopened
        .list_scan_runs(project.id, 10)
        .expect("scan history");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, RunStatus::Completed);
    assert!(
        reopened
            .get_project(project.id)
            .expect("get project after reopen")
            .is_some()
    );
}
