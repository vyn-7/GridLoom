-- GridLoom Phase 3 initial persistence schema (schema version 1).
--
-- Privacy boundary: this schema deliberately has no columns for raw formula
-- text, defined-name definitions, VBA source, or cell values. Report rows keep
-- relative workbook paths; the selected project root is stored only on the
-- projects table because rescanning needs it.
--
-- Every child table hangs off projects/scan_runs through ON DELETE CASCADE so
-- deleting a project removes all stored analysis data in one transaction.

CREATE TABLE projects (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    root_path TEXT NOT NULL CHECK (length(root_path) BETWEEN 1 AND 4096),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE scan_runs (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    status TEXT NOT NULL CHECK (status IN ('running', 'completed', 'partial', 'cancelled', 'failed')),
    app_version TEXT NOT NULL CHECK (length(app_version) BETWEEN 1 AND 128),
    analyzer_version TEXT NOT NULL CHECK (length(analyzer_version) BETWEEN 1 AND 128),
    rule_catalog_version TEXT NOT NULL CHECK (length(rule_catalog_version) BETWEEN 1 AND 128),
    report_schema_version INTEGER CHECK (report_schema_version IS NULL OR report_schema_version >= 0),
    scope_raw_formula_text_included INTEGER NOT NULL DEFAULT 0 CHECK (scope_raw_formula_text_included IN (0, 1)),
    scope_vba_source_included INTEGER NOT NULL DEFAULT 0 CHECK (scope_vba_source_included IN (0, 1)),
    scope_absolute_paths_included INTEGER NOT NULL DEFAULT 0 CHECK (scope_absolute_paths_included IN (0, 1)),
    candidate_files INTEGER NOT NULL DEFAULT 0,
    parsed_files INTEGER NOT NULL DEFAULT 0,
    partial_files INTEGER NOT NULL DEFAULT 0,
    failed_files INTEGER NOT NULL DEFAULT 0,
    skipped_files INTEGER NOT NULL DEFAULT 0,
    unsupported_files INTEGER NOT NULL DEFAULT 0,
    formulas_total INTEGER NOT NULL DEFAULT 0,
    formulas_supported INTEGER NOT NULL DEFAULT 0,
    formulas_partial INTEGER NOT NULL DEFAULT 0,
    formulas_unresolved INTEGER NOT NULL DEFAULT 0,
    graph_nodes INTEGER NOT NULL DEFAULT 0,
    graph_edges INTEGER NOT NULL DEFAULT 0,
    graph_truncated INTEGER NOT NULL DEFAULT 0 CHECK (graph_truncated IN (0, 1)),
    findings_total INTEGER NOT NULL DEFAULT 0,
    findings_critical INTEGER NOT NULL DEFAULT 0,
    findings_high INTEGER NOT NULL DEFAULT 0,
    findings_medium INTEGER NOT NULL DEFAULT 0,
    findings_low INTEGER NOT NULL DEFAULT 0,
    findings_info INTEGER NOT NULL DEFAULT 0,
    error_summary TEXT CHECK (error_summary IS NULL OR length(error_summary) <= 1024),
    CHECK (
        (status = 'running' AND finished_at IS NULL)
        OR (status <> 'running' AND finished_at IS NOT NULL)
    )
);

CREATE INDEX idx_scan_runs_project_started
    ON scan_runs (project_id, started_at DESC, id DESC);

CREATE TABLE scan_scope_formats (
    scan_id INTEGER NOT NULL REFERENCES scan_runs(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    format TEXT NOT NULL CHECK (length(format) BETWEEN 1 AND 32),
    PRIMARY KEY (scan_id, position)
);

CREATE TABLE scan_discovery (
    scan_id INTEGER PRIMARY KEY REFERENCES scan_runs(id) ON DELETE CASCADE,
    entries_seen INTEGER NOT NULL CHECK (entries_seen >= 0),
    directories_seen INTEGER NOT NULL CHECK (directories_seen >= 0),
    supported_files_encountered INTEGER NOT NULL CHECK (supported_files_encountered >= 0),
    candidate_files_skipped_after_limit INTEGER NOT NULL CHECK (candidate_files_skipped_after_limit >= 0),
    unsupported_spreadsheet_files INTEGER NOT NULL CHECK (unsupported_spreadsheet_files >= 0),
    unsupported_records_omitted INTEGER NOT NULL CHECK (unsupported_records_omitted >= 0),
    other_files_ignored INTEGER NOT NULL CHECK (other_files_ignored >= 0),
    symlinks_skipped INTEGER NOT NULL CHECK (symlinks_skipped >= 0),
    special_entries_skipped INTEGER NOT NULL CHECK (special_entries_skipped >= 0),
    unreadable_directories INTEGER NOT NULL CHECK (unreadable_directories >= 0),
    unreadable_files INTEGER NOT NULL CHECK (unreadable_files >= 0),
    path_escape_skipped INTEGER NOT NULL CHECK (path_escape_skipped >= 0),
    depth_skipped_directories INTEGER NOT NULL CHECK (depth_skipped_directories >= 0),
    non_utf8_paths INTEGER NOT NULL CHECK (non_utf8_paths >= 0)
);

CREATE TABLE discovery_limit_hits (
    scan_id INTEGER NOT NULL REFERENCES scan_runs(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    kind TEXT NOT NULL CHECK (kind IN ('max_entries', 'max_files', 'max_depth', 'skip_records_truncated')),
    limit_value INTEGER NOT NULL CHECK (limit_value >= 0),
    PRIMARY KEY (scan_id, position)
);

CREATE TABLE scanned_files (
    id INTEGER PRIMARY KEY,
    scan_id INTEGER NOT NULL REFERENCES scan_runs(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    relative_path TEXT NOT NULL CHECK (length(relative_path) BETWEEN 1 AND 4096),
    extension TEXT CHECK (extension IS NULL OR length(extension) <= 128),
    detected_format TEXT NOT NULL CHECK (detected_format IN ('xlsx', 'xlsm', 'unsupported')),
    size_bytes INTEGER CHECK (size_bytes IS NULL OR size_bytes >= 0),
    modified_at_unix INTEGER CHECK (modified_at_unix IS NULL OR modified_at_unix >= 0),
    sha256 TEXT CHECK (sha256 IS NULL OR length(sha256) = 64),
    parse_status TEXT NOT NULL CHECK (parse_status IN ('parsed', 'partial', 'unsupported', 'failed', 'skipped')),
    error_code TEXT CHECK (error_code IS NULL OR length(error_code) <= 128),
    error_message TEXT CHECK (error_message IS NULL OR length(error_message) <= 4096),
    UNIQUE (scan_id, relative_path),
    UNIQUE (scan_id, ordinal)
);

CREATE INDEX idx_scanned_files_scan
    ON scanned_files (scan_id, ordinal);

CREATE TABLE workbooks (
    id INTEGER PRIMARY KEY,
    scanned_file_id INTEGER NOT NULL UNIQUE REFERENCES scanned_files(id) ON DELETE CASCADE,
    formula_count INTEGER NOT NULL CHECK (formula_count >= 0),
    formulas_supported INTEGER NOT NULL CHECK (formulas_supported >= 0),
    formulas_partial INTEGER NOT NULL CHECK (formulas_partial >= 0),
    formulas_unresolved INTEGER NOT NULL CHECK (formulas_unresolved >= 0),
    defined_name_count INTEGER NOT NULL CHECK (defined_name_count >= 0),
    vba_present INTEGER NOT NULL CHECK (vba_present IN (0, 1)),
    vba_module_count INTEGER NOT NULL CHECK (vba_module_count >= 0),
    CHECK (formulas_supported + formulas_partial + formulas_unresolved = formula_count),
    CHECK (vba_present = 1 OR vba_module_count = 0)
);

CREATE TABLE sheets (
    id INTEGER PRIMARY KEY,
    workbook_id INTEGER NOT NULL REFERENCES workbooks(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 1024),
    kind TEXT NOT NULL CHECK (kind IN ('work_sheet', 'chart_sheet', 'macro_sheet', 'dialog_sheet', 'vba')),
    visibility TEXT NOT NULL CHECK (visibility IN ('visible', 'hidden', 'very_hidden')),
    formula_count INTEGER NOT NULL CHECK (formula_count >= 0),
    UNIQUE (workbook_id, ordinal),
    UNIQUE (workbook_id, name)
);

CREATE TABLE workbook_defined_names (
    id INTEGER PRIMARY KEY,
    workbook_id INTEGER NOT NULL REFERENCES workbooks(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 1024),
    UNIQUE (workbook_id, ordinal)
);

CREATE TABLE workbook_vba_modules (
    id INTEGER PRIMARY KEY,
    workbook_id INTEGER NOT NULL REFERENCES workbooks(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 1024),
    UNIQUE (workbook_id, ordinal)
);

CREATE TABLE graph_nodes (
    id INTEGER PRIMARY KEY,
    scan_id INTEGER NOT NULL REFERENCES scan_runs(id) ON DELETE CASCADE,
    node_key TEXT NOT NULL CHECK (length(node_key) BETWEEN 1 AND 2048),
    kind TEXT NOT NULL CHECK (kind IN ('workbook', 'sheet', 'cell', 'range', 'range3_d', 'defined_name', 'external_workbook', 'table', 'unresolved')),
    label TEXT NOT NULL CHECK (length(label) <= 8192),
    UNIQUE (scan_id, node_key)
);

CREATE INDEX idx_graph_nodes_scan
    ON graph_nodes (scan_id);

CREATE TABLE dependencies (
    id INTEGER PRIMARY KEY,
    scan_id INTEGER NOT NULL REFERENCES scan_runs(id) ON DELETE CASCADE,
    source_node_key TEXT NOT NULL,
    target_node_key TEXT NOT NULL,
    edge_kind TEXT NOT NULL CHECK (edge_kind IN ('contains_sheet', 'formula_reference')),
    resolution TEXT NOT NULL CHECK (resolution IN ('resolved', 'unresolved', 'ambiguous')),
    evidence_relative_path TEXT NOT NULL CHECK (length(evidence_relative_path) BETWEEN 1 AND 4096),
    evidence_sheet TEXT CHECK (evidence_sheet IS NULL OR length(evidence_sheet) <= 1024),
    evidence_cell TEXT CHECK (evidence_cell IS NULL OR length(evidence_cell) <= 64),
    normalization_version TEXT NOT NULL CHECK (length(normalization_version) BETWEEN 1 AND 64),
    FOREIGN KEY (scan_id, source_node_key) REFERENCES graph_nodes (scan_id, node_key) ON DELETE CASCADE,
    FOREIGN KEY (scan_id, target_node_key) REFERENCES graph_nodes (scan_id, node_key) ON DELETE CASCADE
);

CREATE INDEX idx_dependencies_scan
    ON dependencies (scan_id);

CREATE TABLE findings (
    id INTEGER PRIMARY KEY,
    scan_id INTEGER NOT NULL REFERENCES scan_runs(id) ON DELETE CASCADE,
    scanned_file_id INTEGER REFERENCES scanned_files(id) ON DELETE SET NULL,
    rule_id TEXT NOT NULL CHECK (length(rule_id) BETWEEN 1 AND 128),
    rule_version INTEGER NOT NULL CHECK (rule_version >= 1),
    category TEXT NOT NULL CHECK (category IN ('file', 'sheet', 'formula', 'link', 'vba', 'analysis')),
    severity TEXT NOT NULL CHECK (severity IN ('critical', 'high', 'medium', 'low', 'info')),
    confidence TEXT NOT NULL CHECK (confidence IN ('confirmed', 'high', 'medium', 'low')),
    relative_path TEXT CHECK (relative_path IS NULL OR length(relative_path) BETWEEN 1 AND 4096),
    location_sheet TEXT CHECK (location_sheet IS NULL OR length(location_sheet) <= 1024),
    location_cell TEXT CHECK (location_cell IS NULL OR length(location_cell) <= 64),
    location_module TEXT CHECK (location_module IS NULL OR length(location_module) <= 1024),
    evidence TEXT NOT NULL CHECK (length(evidence) <= 16384),
    explanation TEXT NOT NULL CHECK (length(explanation) <= 16384),
    why_it_matters TEXT NOT NULL CHECK (length(why_it_matters) <= 16384),
    recommendation TEXT NOT NULL CHECK (length(recommendation) <= 16384)
);

CREATE INDEX idx_findings_scan
    ON findings (scan_id);

CREATE TABLE finding_limitations (
    finding_id INTEGER NOT NULL REFERENCES findings(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    limitation TEXT NOT NULL CHECK (length(limitation) <= 4096),
    PRIMARY KEY (finding_id, ordinal)
);

CREATE TABLE finding_related_nodes (
    finding_id INTEGER NOT NULL REFERENCES findings(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    node_key TEXT NOT NULL CHECK (length(node_key) BETWEEN 1 AND 2048),
    PRIMARY KEY (finding_id, ordinal)
);

CREATE TABLE scan_coverage_notes (
    id INTEGER PRIMARY KEY,
    scan_id INTEGER NOT NULL REFERENCES scan_runs(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    code TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 128),
    message TEXT NOT NULL CHECK (length(message) <= 4096),
    count INTEGER CHECK (count IS NULL OR count >= 0),
    UNIQUE (scan_id, ordinal)
);

CREATE TABLE scanned_file_coverage_notes (
    id INTEGER PRIMARY KEY,
    scanned_file_id INTEGER NOT NULL REFERENCES scanned_files(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    code TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 128),
    message TEXT NOT NULL CHECK (length(message) <= 4096),
    count INTEGER CHECK (count IS NULL OR count >= 0),
    UNIQUE (scanned_file_id, ordinal)
);
