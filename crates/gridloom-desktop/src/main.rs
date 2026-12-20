//! Native Slint desktop shell for GridLoom.
//!
//! This executable owns the view model: every filter, sort, format, and state
//! transition is computed here in Rust and pushed into the Slint globals as
//! display-ready values. The .slint files only render those values and invoke
//! `UiActions` callbacks. Scan workers run on background threads in
//! `gridloom-app` and forward progress through the `EventSink` trait into the
//! Slint event loop; no workbook content is ever executed, and source files
//! are only read.
//!
//! AI assistance: see `docs/17_AI_USAGE_LOG.md`.

mod format;
mod graph_layout;

use std::sync::{Arc, Mutex};

use gridloom_app::{AppEvent, AppState, EventSink, ProjectSummary, initialize_default};
use gridloom_core::dependencies::{
    DependencyRow as CoreDependencyRow, DependencySummary, summarize_dependencies,
};
use gridloom_core::domain::{FileStatus, ScanReport, Severity};
use gridloom_core::persistence::RunStatus;

use graph_layout::{LaidGraph, layout_graph};

use format::{
    CATEGORIES, CONFIDENCES, FILE_STATUSES, RESOLUTIONS, SCAN_STAGES, SEVERITIES, category_label,
    confidence_label, dependency_target_kind_label, file_status_label, finding_searchable_text,
    format_bytes, format_count_usize, format_limit_hit, format_location, format_timestamp,
    resolution_key, resolution_label, scan_stage_index, scan_stage_label, scan_status_label,
    severity_description, severity_key, severity_label, severity_rank, sheet_kind_label,
    sheet_visibility_label, source_format_label,
};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

slint::include_modules!();

// Filter option labels. Index 0 always means "all" / "none selected".
const WB_FORMATS: [&str; 3] = ["All formats", "XLSX", "XLSM"];
const WB_STATUSES: [&str; 6] = [
    "All statuses",
    "Parsed",
    "Partial",
    "Failed",
    "Skipped",
    "Unsupported",
];
const WB_SORTS: [&str; 6] = ["Path", "Size", "Modified", "Sheets", "Formulas", "Status"];
const F_SEVERITIES: [&str; 6] = [
    "All severities",
    "Critical",
    "High",
    "Medium",
    "Low",
    "Info",
];
const F_CATEGORIES: [&str; 7] = [
    "All categories",
    "File",
    "Sheet",
    "Formula",
    "External link",
    "VBA",
    "Analysis coverage",
];
const F_CONFIDENCES: [&str; 5] = [
    "All confidence levels",
    "Confirmed",
    "High confidence",
    "Medium confidence",
    "Low confidence",
];
const D_KINDS: [&str; 7] = [
    "All target kinds",
    "Sheet",
    "3-D sheet range",
    "Defined name",
    "External workbook",
    "Table",
    "Unresolved",
];
const D_RESOLUTIONS: [&str; 4] = ["All resolutions", "Resolved", "Ambiguous", "Unresolved"];
const D_SORTS: [&str; 4] = ["Source workbook", "Target", "Resolution", "References"];

/// Progress state of the one active scan attached to this window.
struct ActiveScan {
    scan_id: i64,
    project_id: i64,
    stage: String,
    files_seen: usize,
    files_completed: usize,
    current_file: Option<String>,
    cancel_requested: bool,
}

#[derive(Default)]
struct WorkbookFilters {
    query: String,
    format: usize,
    status: usize,
    sort: usize,
    descending: bool,
}

#[derive(Default)]
struct FindingFilters {
    query: String,
    severity: usize,
    category: usize,
    workbook: usize,
    confidence: usize,
}

#[derive(Default)]
struct DependencyFilters {
    query: String,
    workbook: usize,
    kind: usize,
    resolution: usize,
    sort: usize,
    descending: bool,
}

/// Toolkit-independent UI state. Only touched from the Slint event loop
/// thread (callbacks and `invoke_from_event_loop` closures).
struct Vm {
    state: Arc<AppState>,
    projects: Vec<ProjectSummary>,
    selected: Option<ProjectSummary>,
    report: Option<ScanReport>,
    dependency: Option<DependencySummary>,
    /// Last stored-report load failure, if any.
    report_error: Option<String>,
    active: Option<ActiveScan>,
    selected_workbook: Option<String>,
    selected_finding: Option<usize>,
    workbooks: WorkbookFilters,
    findings: FindingFilters,
    dependencies: DependencyFilters,
    /// Generated export awaiting save from the preview dialog.
    pending_export: Option<(String, String)>, // (kind, content)
}

impl Vm {
    fn new(state: AppState) -> Self {
        Self {
            state: Arc::new(state),
            projects: Vec::new(),
            selected: None,
            report: None,
            dependency: None,
            report_error: None,
            active: None,
            selected_workbook: None,
            selected_finding: None,
            workbooks: WorkbookFilters::default(),
            findings: FindingFilters::default(),
            dependencies: DependencyFilters::default(),
            pending_export: None,
        }
    }

    fn database_ready(&self) -> bool {
        self.state.app_info().database_ready
    }

    /// Reset everything that belongs to the selected project.
    fn clear_project_data(&mut self) {
        self.selected = None;
        self.report = None;
        self.dependency = None;
        self.report_error = None;
        self.selected_workbook = None;
        self.selected_finding = None;
        self.workbooks = WorkbookFilters::default();
        self.findings = FindingFilters::default();
        self.dependencies = DependencyFilters::default();
    }

    fn is_scanning(&self, project_id: i64) -> bool {
        self.active
            .as_ref()
            .is_some_and(|scan| scan.project_id == project_id)
    }

    /// Refresh the stored report for the selected project's latest run.
    /// Loads the dependency table from the same report.
    fn reload_report(&mut self) {
        self.report = None;
        self.dependency = None;
        self.report_error = None;
        let Some(selected) = &self.selected else {
            return;
        };
        let Some(run) = selected.latest_run.as_ref() else {
            return;
        };
        if !matches!(run.status, RunStatus::Completed | RunStatus::Partial) {
            return;
        }
        match self.state.get_scan_report(run.id) {
            Ok(report) => {
                self.dependency = Some(summarize_dependencies(&report.graph));
                self.report = Some(report);
            }
            Err(error) => {
                self.report_error = Some(error.message);
            }
        }
    }

    fn refresh_selected(&mut self) {
        let Some(current) = &self.selected else {
            return;
        };
        match self.state.get_project(current.id) {
            Ok(summary) => self.selected = Some(summary),
            Err(_) => self.clear_project_data(),
        }
    }

    fn refresh_projects(&mut self) -> Result<(), String> {
        self.projects = self.state.list_projects().map_err(|error| error.message)?;
        Ok(())
    }
}

fn strings(values: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| SharedString::from(value.as_str()))
            .collect::<Vec<_>>(),
    ))
}

fn static_strings(values: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| SharedString::from(*value))
            .collect::<Vec<_>>(),
    ))
}

fn run_status_key(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Running => "running",
        RunStatus::Completed => "completed",
        RunStatus::Partial => "partial",
        RunStatus::Cancelled => "cancelled",
        RunStatus::Failed => "failed",
    }
}

fn limits_sentence(info: &gridloom_app::AppInfo) -> String {
    let limits = &info.limits;
    format!(
        "Scans read at most {} workbooks ({} per file), walk {} folder levels and {} directory \
         entries, and cap the dependency graph at {} edges.",
        format_count_usize(limits.max_files),
        format_bytes(Some(limits.max_file_bytes)),
        format_count_usize(limits.max_depth),
        format_count_usize(limits.max_entries),
        format_count_usize(limits.max_graph_edges),
    )
}

fn distinct_finding_workbooks(report: &ScanReport) -> Vec<String> {
    let mut paths: Vec<String> = report
        .findings
        .iter()
        .filter_map(|finding| finding.relative_path.clone())
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn distinct_dependency_workbooks(summary: &DependencySummary) -> Vec<String> {
    let mut paths: Vec<String> = summary
        .rows
        .iter()
        .map(|row| row.source_workbook.clone())
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn finding_key(index: usize) -> String {
    format!("f{index}")
}

/// Forward scan worker events from background threads into the Slint event
/// loop. The closure runs on the event loop thread, where the view model is
/// updated and the UI re-presented.
struct ScanSink {
    vm: Arc<Mutex<Vm>>,
    weak: Weak<AppWindow>,
}

impl EventSink for ScanSink {
    fn emit(&self, event: AppEvent) {
        let vm = self.vm.clone();
        let weak = self.weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut vm = vm.lock().expect("view model mutex");
            match event {
                AppEvent::ScanProgress(progress) => {
                    let Some(active) = vm.active.as_mut() else {
                        return;
                    };
                    if active.scan_id != progress.scan_id {
                        // Out-of-order event from a scan that already ended.
                        return;
                    }
                    active.stage = progress.stage.to_string();
                    active.files_seen = progress.files_seen;
                    active.files_completed = progress.files_completed;
                    active.current_file = progress.current_relative_path;
                    let vm_ref = &*vm;
                    present_progress(&ui, vm_ref);
                }
                AppEvent::ScanFinished(finished) => {
                    if vm
                        .active
                        .as_ref()
                        .is_some_and(|active| active.scan_id == finished.scan_id)
                    {
                        vm.active = None;
                    }
                    if vm
                        .selected
                        .as_ref()
                        .is_some_and(|p| p.id == finished.project_id)
                    {
                        vm.refresh_selected();
                        vm.reload_report();
                    }
                    if let Err(message) = vm.refresh_projects() {
                        ui.global::<AppUi>().set_notice(message.into());
                    }
                    let vm_ref = &*vm;
                    present_all(&ui, vm_ref);
                }
            }
        });
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let weak = ui.as_weak();
    let vm = Arc::new(Mutex::new(Vm::new(initialize_default())));

    let sink: Arc<dyn EventSink> = Arc::new(ScanSink {
        vm: vm.clone(),
        weak: weak.clone(),
    });

    wire_actions(&ui, vm.clone(), sink);

    {
        let mut vm = vm.lock().expect("view model mutex");
        if vm.database_ready()
            && let Err(message) = vm.refresh_projects()
        {
            ui.global::<AppUi>().set_notice(message.into());
        }
        present_all(&ui, &vm);
    }

    ui.run()
}

/// Register every `UiActions` callback. Each handler mutates the view model
/// and then re-presents the affected UI state from that single source.
fn wire_actions(ui: &AppWindow, vm: Arc<Mutex<Vm>>, sink: Arc<dyn EventSink>) {
    let weak = ui.as_weak();
    let actions = ui.global::<UiActions>();

    // Shell -----------------------------------------------------------------
    let vm_shell = vm.clone();
    actions.on_retry_shell_load(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_shell.lock().expect("view model mutex");
        vm.state = Arc::new(initialize_default());
        vm.active = None;
        vm.clear_project_data();
        if vm.database_ready()
            && let Err(message) = vm.refresh_projects()
        {
            ui.global::<AppUi>().set_notice(message.into());
        }
        present_all(&ui, &vm);
    });

    let weak = ui.as_weak();
    actions.on_dismiss_notice(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<AppUi>().set_notice("".into());
        }
    });

    let weak = ui.as_weak();
    actions.on_retry_scan_updates(move || {
        // Event delivery is direct through the Slint event loop; nothing to
        // re-subscribe. Clear any stale banner.
        if let Some(ui) = weak.upgrade() {
            ui.global::<AppUi>().set_events_error("".into());
        }
    });

    let weak = ui.as_weak();
    let vm_nav = vm.clone();
    actions.on_open_view(move |view| {
        let Some(ui) = weak.upgrade() else { return };
        let vm = vm_nav.lock().expect("view model mutex");
        if matches!(
            view.as_str(),
            "projects" | "overview" | "workbooks" | "findings" | "dependencies" | "settings"
        ) {
            ui.global::<AppUi>().set_view(view.clone());
            present_all(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_open = vm.clone();
    actions.on_open_project(move |project_id| {
        let Some(ui) = weak.upgrade() else { return };
        let id = i64::from(project_id);
        let mut vm = vm_open.lock().expect("view model mutex");
        match vm.state.get_project(id) {
            Ok(summary) => {
                vm.clear_project_data();
                vm.selected = Some(summary);
                vm.reload_report();
                let app_ui = ui.global::<AppUi>();
                app_ui.set_view("overview".into());
                app_ui.set_show_create_form(false);
                present_all(&ui, &vm);
            }
            Err(error) => {
                ui.global::<AppUi>().set_notice(error.message.into());
            }
        }
    });

    let weak = ui.as_weak();
    let vm_switch = vm.clone();
    actions.on_project_switcher_selected(move || {
        let Some(ui) = weak.upgrade() else { return };
        let index = ui.global::<AppUi>().get_project_switcher_index().max(0) as usize;
        let mut vm = vm_switch.lock().expect("view model mutex");
        let Some(project) = vm.projects.get(index) else {
            return;
        };
        let id = project.id;
        match vm.state.get_project(id) {
            Ok(summary) => {
                vm.clear_project_data();
                vm.selected = Some(summary);
                vm.reload_report();
                ui.global::<AppUi>().set_view("overview".into());
                present_all(&ui, &vm);
            }
            Err(error) => {
                ui.global::<AppUi>().set_notice(error.message.into());
            }
        }
    });

    // Projects ---------------------------------------------------------------
    let weak = ui.as_weak();
    let vm_refresh = vm.clone();
    actions.on_projects_refresh(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_refresh.lock().expect("view model mutex");
        if let Err(message) = vm.refresh_projects() {
            ui.global::<AppUi>().set_notice(message.into());
        }
        present_all(&ui, &vm);
    });

    let weak = ui.as_weak();
    actions.on_toggle_create_form(move || {
        let Some(ui) = weak.upgrade() else { return };
        let app_ui = ui.global::<AppUi>();
        let open = !app_ui.get_show_create_form();
        app_ui.set_show_create_form(open);
        if open {
            app_ui.set_form_name("".into());
            app_ui.set_form_root_path("".into());
            app_ui.set_form_error("".into());
        }
    });

    let weak = ui.as_weak();
    actions.on_form_cancel(move || {
        if let Some(ui) = weak.upgrade() {
            let app_ui = ui.global::<AppUi>();
            app_ui.set_show_create_form(false);
            app_ui.set_form_name("".into());
            app_ui.set_form_root_path("".into());
            app_ui.set_form_error("".into());
        }
    });

    let weak = ui.as_weak();
    actions.on_form_name_edited(move |_value| {
        if let Some(ui) = weak.upgrade() {
            // Live typing clears the previous submit error.
            ui.global::<AppUi>().set_form_error("".into());
        }
    });

    let weak = ui.as_weak();
    actions.on_form_pick_folder(move || {
        let Some(ui) = weak.upgrade() else { return };
        let folder = rfd::FileDialog::new()
            .set_title("Choose the workbook folder")
            .pick_folder();
        if let Some(folder) = folder {
            let text = folder.to_string_lossy().into_owned();
            ui.global::<AppUi>().set_form_root_path(text.into());
            ui.global::<AppUi>().set_form_error("".into());
        }
    });

    let weak = ui.as_weak();
    let vm_create = vm.clone();
    actions.on_form_submit(move || {
        let Some(ui) = weak.upgrade() else { return };
        let app_ui = ui.global::<AppUi>();
        let name = app_ui.get_form_name().to_string();
        let root = app_ui.get_form_root_path().to_string();
        if name.trim().is_empty() {
            app_ui.set_form_error("Enter a project name.".into());
            return;
        }
        if root.trim().is_empty() {
            app_ui.set_form_error("Choose a workbook folder for this project.".into());
            return;
        }
        app_ui.set_form_submitting(true);
        let mut vm = vm_create.lock().expect("view model mutex");
        match vm.state.create_project(&name, &root) {
            Ok(summary) => {
                if let Err(message) = vm.refresh_projects() {
                    ui.global::<AppUi>().set_notice(message.into());
                }
                vm.clear_project_data();
                vm.selected = Some(summary);
                vm.reload_report();
                let app_ui = ui.global::<AppUi>();
                app_ui.set_form_submitting(false);
                app_ui.set_show_create_form(false);
                app_ui.set_form_name("".into());
                app_ui.set_form_root_path("".into());
                app_ui.set_form_error("".into());
                app_ui.set_view("overview".into());
                present_all(&ui, &vm);
            }
            Err(error) => {
                ui.global::<AppUi>().set_form_submitting(false);
                ui.global::<AppUi>().set_form_error(error.message.into());
            }
        }
    });

    // Overview ----------------------------------------------------------------
    let weak = ui.as_weak();
    let vm_overview = vm.clone();
    actions.on_overview_refresh(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_overview.lock().expect("view model mutex");
        vm.refresh_selected();
        vm.reload_report();
        if let Err(message) = vm.refresh_projects() {
            ui.global::<AppUi>().set_notice(message.into());
        }
        present_all(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_scan = vm.clone();
    let sink_scan = sink.clone();
    actions.on_overview_start_scan(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_scan.lock().expect("view model mutex");
        let Some(project) = vm.selected.clone() else {
            return;
        };
        match vm.state.start_scan(project.id, sink_scan.clone()) {
            Ok(started) => {
                vm.active = Some(ActiveScan {
                    scan_id: started.scan_id,
                    project_id: project.id,
                    stage: "discovering_files".to_string(),
                    files_seen: 0,
                    files_completed: 0,
                    current_file: None,
                    cancel_requested: false,
                });
                vm.refresh_selected();
                present_all(&ui, &vm);
            }
            Err(error) => {
                ui.global::<AppUi>().set_notice(error.message.into());
            }
        }
    });

    let weak = ui.as_weak();
    let vm_cancel = vm.clone();
    actions.on_overview_cancel_scan(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_cancel.lock().expect("view model mutex");
        if let Some(scan_id) = vm.active.as_ref().map(|active| active.scan_id) {
            match vm.state.cancel_scan(scan_id) {
                Ok(true) => {
                    if let Some(active) = vm.active.as_mut() {
                        active.cancel_requested = true;
                    }
                }
                Ok(false) => {
                    // The scan already finished; the finish event will settle it.
                }
                Err(error) => {
                    ui.global::<AppUi>().set_notice(error.message.into());
                }
            }
        }
        present_progress(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_retry = vm.clone();
    actions.on_overview_retry_report(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_retry.lock().expect("view model mutex");
        vm.reload_report();
        present_all(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_next = vm.clone();
    actions.on_overview_next_action(move || {
        let Some(ui) = weak.upgrade() else { return };
        let vm = vm_next.lock().expect("view model mutex");
        let kind = ui.global::<AppUi>().get_next_action_kind().to_string();
        if matches!(kind.as_str(), "findings" | "workbooks" | "dependencies") {
            ui.global::<AppUi>().set_view(kind.into());
        }
        present_all(&ui, &vm);
    });

    let weak = ui.as_weak();
    actions.on_about_open(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<AppUi>().set_show_about(true);
        }
    });

    let weak = ui.as_weak();
    actions.on_about_close(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<AppUi>().set_show_about(false);
        }
    });

    // Workbooks ----------------------------------------------------------------
    let weak = ui.as_weak();
    let vm_wb = vm.clone();
    actions.on_workbook_query_changed(move |query| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_wb.lock().expect("view model mutex");
        vm.workbooks.query = query.to_string();
        vm.selected_workbook = None;
        present_workbooks(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_wb = vm.clone();
    actions.on_workbook_format_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_wb.lock().expect("view model mutex");
        if let Some(index) = WB_FORMATS.iter().position(|label| *label == value.as_str()) {
            vm.workbooks.format = index;
            vm.selected_workbook = None;
            present_workbooks(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_wb = vm.clone();
    actions.on_workbook_status_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_wb.lock().expect("view model mutex");
        if let Some(index) = WB_STATUSES
            .iter()
            .position(|label| *label == value.as_str())
        {
            vm.workbooks.status = index;
            vm.selected_workbook = None;
            present_workbooks(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_wb = vm.clone();
    actions.on_workbook_sort_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_wb.lock().expect("view model mutex");
        if let Some(index) = WB_SORTS.iter().position(|label| *label == value.as_str()) {
            vm.workbooks.sort = index;
            present_workbooks(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_wb = vm.clone();
    actions.on_workbook_sort_direction_toggle(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_wb.lock().expect("view model mutex");
        vm.workbooks.descending = !vm.workbooks.descending;
        present_workbooks(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_wb = vm.clone();
    actions.on_workbook_clear_filters(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_wb.lock().expect("view model mutex");
        vm.workbooks.query.clear();
        vm.workbooks.format = 0;
        vm.workbooks.status = 0;
        vm.selected_workbook = None;
        let app_ui = ui.global::<AppUi>();
        app_ui.set_workbook_query("".into());
        app_ui.set_workbook_format_index(0);
        app_ui.set_workbook_status_index(0);
        present_workbooks(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_wb = vm.clone();
    actions.on_workbook_row_selected(move |row_key| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_wb.lock().expect("view model mutex");
        vm.selected_workbook = Some(row_key.to_string());
        present_workbooks(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_wb = vm.clone();
    actions.on_workbook_detail_close(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_wb.lock().expect("view model mutex");
        vm.selected_workbook = None;
        present_workbooks(&ui, &vm);
    });

    // Findings -----------------------------------------------------------------
    let weak = ui.as_weak();
    let vm_f = vm.clone();
    actions.on_finding_query_changed(move |query| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_f.lock().expect("view model mutex");
        vm.findings.query = query.to_string();
        vm.selected_finding = None;
        present_findings(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_f = vm.clone();
    actions.on_finding_severity_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_f.lock().expect("view model mutex");
        if let Some(index) = F_SEVERITIES
            .iter()
            .position(|label| *label == value.as_str())
        {
            vm.findings.severity = index;
            vm.selected_finding = None;
            present_findings(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_f = vm.clone();
    actions.on_finding_category_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_f.lock().expect("view model mutex");
        if let Some(index) = F_CATEGORIES
            .iter()
            .position(|label| *label == value.as_str())
        {
            vm.findings.category = index;
            vm.selected_finding = None;
            present_findings(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_f = vm.clone();
    actions.on_finding_workbook_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_f.lock().expect("view model mutex");
        let options = finding_workbook_options(&vm);
        if let Some(index) = options.iter().position(|label| label == value.as_str()) {
            vm.findings.workbook = index.min(options.len().saturating_sub(1));
            vm.selected_finding = None;
            present_findings(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_f = vm.clone();
    actions.on_finding_confidence_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_f.lock().expect("view model mutex");
        if let Some(index) = F_CONFIDENCES
            .iter()
            .position(|label| *label == value.as_str())
        {
            vm.findings.confidence = index;
            vm.selected_finding = None;
            present_findings(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_f = vm.clone();
    actions.on_finding_clear_filters(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_f.lock().expect("view model mutex");
        vm.findings = FindingFilters::default();
        vm.selected_finding = None;
        let app_ui = ui.global::<AppUi>();
        app_ui.set_finding_query("".into());
        app_ui.set_finding_severity_index(0);
        app_ui.set_finding_category_index(0);
        app_ui.set_finding_workbook_index(0);
        app_ui.set_finding_confidence_index(0);
        present_findings(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_f = vm.clone();
    actions.on_finding_row_selected(move |row_key| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_f.lock().expect("view model mutex");
        if let Some(index) = row_key
            .as_str()
            .strip_prefix('f')
            .and_then(|value| value.parse::<usize>().ok())
        {
            vm.selected_finding = Some(index);
            present_findings(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_f = vm.clone();
    actions.on_finding_detail_close(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_f.lock().expect("view model mutex");
        vm.selected_finding = None;
        present_findings(&ui, &vm);
    });

    // Dependencies ---------------------------------------------------------------
    let weak = ui.as_weak();
    let vm_d = vm.clone();
    actions.on_dependency_query_changed(move |query| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_d.lock().expect("view model mutex");
        vm.dependencies.query = query.to_string();
        present_dependencies(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_d = vm.clone();
    actions.on_dependency_workbook_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_d.lock().expect("view model mutex");
        let options = dependency_workbook_options(&vm);
        if let Some(index) = options.iter().position(|label| label == value.as_str()) {
            vm.dependencies.workbook = index.min(options.len().saturating_sub(1));
            present_dependencies(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_d = vm.clone();
    actions.on_dependency_kind_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_d.lock().expect("view model mutex");
        if let Some(index) = D_KINDS.iter().position(|label| *label == value.as_str()) {
            vm.dependencies.kind = index;
            present_dependencies(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_d = vm.clone();
    actions.on_dependency_resolution_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_d.lock().expect("view model mutex");
        if let Some(index) = D_RESOLUTIONS
            .iter()
            .position(|label| *label == value.as_str())
        {
            vm.dependencies.resolution = index;
            present_dependencies(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_d = vm.clone();
    actions.on_dependency_sort_changed(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_d.lock().expect("view model mutex");
        if let Some(index) = D_SORTS.iter().position(|label| *label == value.as_str()) {
            vm.dependencies.sort = index;
            present_dependencies(&ui, &vm);
        }
    });

    let weak = ui.as_weak();
    let vm_d = vm.clone();
    actions.on_dependency_sort_direction_toggle(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_d.lock().expect("view model mutex");
        vm.dependencies.descending = !vm.dependencies.descending;
        present_dependencies(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_d = vm.clone();
    actions.on_dependency_clear_filters(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_d.lock().expect("view model mutex");
        vm.dependencies = DependencyFilters::default();
        let app_ui = ui.global::<AppUi>();
        app_ui.set_dependency_query("".into());
        app_ui.set_dependency_workbook_index(0);
        app_ui.set_dependency_kind_index(0);
        app_ui.set_dependency_resolution_index(0);
        present_dependencies(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_d = vm.clone();
    actions.on_dependency_retry(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_d.lock().expect("view model mutex");
        vm.reload_report();
        present_all(&ui, &vm);
    });

    let weak = ui.as_weak();
    let vm_graph = vm.clone();
    actions.on_graph_view_toggled(move || {
        let Some(ui) = weak.upgrade() else { return };
        let vm = vm_graph.lock().expect("view model mutex");
        let app_ui = ui.global::<AppUi>();
        app_ui.set_graph_visible(!app_ui.get_graph_visible());
        present_graph(&ui, &vm);
    });

    // Export ---------------------------------------------------------------
    let weak = ui.as_weak();
    let vm_export = vm.clone();
    actions.on_export_csv(move || {
        let Some(ui) = weak.upgrade() else { return };
        let vm = vm_export.lock().expect("view model mutex");
        let Some(report) = vm.report.clone() else {
            return;
        };
        let label = vm
            .selected
            .as_ref()
            .map(|project| project.name.clone())
            .unwrap_or_else(|| "project".to_string());
        drop(vm);
        let default_name = format!("{}-gridloom-findings.csv", sanitize_file_stem(&label));
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save findings CSV")
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };
        let csv = gridloom_core::export::csv_findings_export(&report, &label);
        match std::fs::write(&path, csv) {
            Ok(()) => {
                ui.global::<AppUi>()
                    .set_notice(format!("Findings CSV saved to {}", path.display()).into());
            }
            Err(_) => {
                ui.global::<AppUi>()
                    .set_notice("The CSV could not be saved to the chosen location.".into());
            }
        }
    });

    let weak = ui.as_weak();
    let vm_preview = vm.clone();
    actions.on_preview_open(move |_kind| {
        let Some(ui) = weak.upgrade() else { return };
        let mut vm = vm_preview.lock().expect("view model mutex");
        let Some(report) = vm.report.clone() else {
            return;
        };
        let label = vm
            .selected
            .as_ref()
            .map(|project| project.name.clone())
            .unwrap_or_else(|| "project".to_string());
        let content = gridloom_core::export::csv_findings_export(&report, &label);
        vm.pending_export = Some(("csv".to_string(), content.clone()));
        let app_ui = ui.global::<AppUi>();
        app_ui.set_preview_kind("csv".into());
        app_ui.set_preview_title("Findings CSV preview".into());
        app_ui.set_preview_text(content.into());
        app_ui.set_preview_visible(true);
    });

    let weak = ui.as_weak();
    actions.on_preview_close(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<AppUi>().set_preview_visible(false);
        }
    });

    let weak = ui.as_weak();
    let vm_preview = vm.clone();
    actions.on_preview_save(move || {
        let Some(ui) = weak.upgrade() else { return };
        let vm = vm_preview.lock().expect("view model mutex");
        let Some((_kind, content)) = vm.pending_export.clone() else {
            return;
        };
        drop(vm);
        let title = "Save findings CSV";
        let default_name = "gridloom-findings.csv".to_string();
        let Some(path) = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, content) {
            Ok(()) => {
                let app_ui = ui.global::<AppUi>();
                app_ui.set_preview_visible(false);
                app_ui.set_notice(format!("Saved to {}", path.display()).into());
            }
            Err(_) => {
                ui.global::<AppUi>()
                    .set_notice("The export could not be saved to the chosen location.".into());
            }
        }
    });

    // Delete project ---------------------------------------------------------------
    let weak = ui.as_weak();
    let vm_del = vm.clone();
    actions.on_delete_request(move || {
        let Some(ui) = weak.upgrade() else { return };
        let vm = vm_del.lock().expect("view model mutex");
        if let Some(project) = &vm.selected {
            let app_ui = ui.global::<AppUi>();
            app_ui.set_delete_confirm_project_name(project.name.clone().into());
            app_ui.set_delete_confirm_project_path(project.root_path.clone().into());
            app_ui.set_delete_error("".into());
            app_ui.set_delete_confirm_visible(true);
        }
    });

    let weak = ui.as_weak();
    actions.on_delete_cancel(move || {
        if let Some(ui) = weak.upgrade() {
            let app_ui = ui.global::<AppUi>();
            app_ui.set_delete_confirm_visible(false);
            app_ui.set_delete_error("".into());
        }
    });

    let weak = ui.as_weak();
    let vm_del = vm.clone();
    actions.on_delete_confirm(move || {
        let Some(ui) = weak.upgrade() else { return };
        let app_ui = ui.global::<AppUi>();
        app_ui.set_deleting(true);
        let mut vm = vm_del.lock().expect("view model mutex");
        let Some(project) = vm.selected.clone() else {
            app_ui.set_deleting(false);
            return;
        };
        match vm.state.delete_project(project.id) {
            Ok(()) => {
                vm.clear_project_data();
                if let Err(message) = vm.refresh_projects() {
                    ui.global::<AppUi>().set_notice(message.into());
                }
                let app_ui = ui.global::<AppUi>();
                app_ui.set_deleting(false);
                app_ui.set_delete_confirm_visible(false);
                app_ui.set_view("projects".into());
                present_all(&ui, &vm);
            }
            Err(error) => {
                ui.global::<AppUi>().set_deleting(false);
                ui.global::<AppUi>().set_delete_error(error.message.into());
            }
        }
    });
}

/// Reduce a project label to a conservative file-name stem: keep
/// alphanumeric, dash, underscore, and space; replace the rest with `-`.
fn sanitize_file_stem(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ' ') {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "gridloom".to_string()
    } else {
        trimmed.to_string()
    }
}

fn finding_workbook_options(vm: &Vm) -> Vec<String> {
    let mut options = vec!["All workbooks".to_string()];
    if let Some(report) = &vm.report {
        options.extend(distinct_finding_workbooks(report));
    }
    options
}

fn dependency_workbook_options(vm: &Vm) -> Vec<String> {
    let mut options = vec!["All workbooks".to_string()];
    if let Some(summary) = &vm.dependency {
        options.extend(distinct_dependency_workbooks(summary));
    }
    options
}

fn present_all(ui: &AppWindow, vm: &Vm) {
    present_shell(ui, vm);
    present_projects(ui, vm);
    present_overview(ui, vm);
    present_report_gate(ui, vm);
    present_workbooks(ui, vm);
    present_findings(ui, vm);
    present_dependencies(ui, vm);
    present_settings(ui, vm);
}

fn present_shell(ui: &AppWindow, vm: &Vm) {
    let info = vm.state.app_info();
    let app_ui = ui.global::<AppUi>();
    let version = info.version.to_string();
    app_ui.set_app_version(version.clone().into());
    app_ui.set_sidebar_version(format!("GridLoom {version}").into());
    app_ui.set_database_path(info.database_path.clone().into());
    app_ui.set_database_error(info.database_error.clone().unwrap_or_default().into());
    if info.database_ready {
        app_ui.set_shell_state("ready".into());
    } else {
        app_ui.set_shell_state("db-error".into());
    }
}

fn present_projects(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();

    let rows: Vec<ProjectRow> = vm
        .projects
        .iter()
        .map(|project| {
            let latest = project.latest_run.as_ref();
            let is_scanning = vm.is_scanning(project.id);
            let (status_key, status_label, last_scan, workbooks, findings) = match latest {
                Some(run) => {
                    let totals = run.totals.as_ref();
                    (
                        run_status_key(run.status).to_string(),
                        scan_status_label(run.status).to_string(),
                        format_timestamp(run.finished_at.or(Some(run.started_at))),
                        totals
                            .map(|totals| format_count_usize(totals.candidate_files))
                            .unwrap_or_else(|| "-".to_string()),
                        totals
                            .map(|totals| format_count_usize(totals.findings_total))
                            .unwrap_or_else(|| "-".to_string()),
                    )
                }
                None => (
                    "not-scanned".to_string(),
                    "Not scanned".to_string(),
                    "Not scanned yet".to_string(),
                    "-".to_string(),
                    "-".to_string(),
                ),
            };
            ProjectRow {
                id: i32::try_from(project.id).unwrap_or(i32::MAX),
                name: project.name.clone().into(),
                path: project.root_path.clone().into(),
                last_scan: last_scan.into(),
                status_key: status_key.into(),
                status_label: status_label.into(),
                workbooks: workbooks.into(),
                findings: findings.into(),
                is_scanning,
                open_label: if is_scanning {
                    "Open (scanning)".into()
                } else {
                    "Open".into()
                },
            }
        })
        .collect();

    let labels: Vec<String> = vm
        .projects
        .iter()
        .map(|project| project.name.clone())
        .collect();
    let switcher_index = vm
        .selected
        .as_ref()
        .and_then(|selected| {
            vm.projects
                .iter()
                .position(|project| project.id == selected.id)
        })
        .unwrap_or(0) as i32;

    app_ui.set_project_rows(ModelRc::new(VecModel::from(rows)));
    app_ui.set_has_projects(!vm.projects.is_empty());
    app_ui.set_project_switcher_labels(strings(&labels));
    app_ui.set_project_switcher_index(switcher_index);
    let selected = vm.selected.as_ref();
    app_ui.set_has_selected_project(selected.is_some());
    app_ui.set_selected_project_name(
        selected
            .map(|project| project.name.clone())
            .unwrap_or_default()
            .into(),
    );
    app_ui.set_selected_scanning(selected.is_some_and(|project| vm.is_scanning(project.id)));
    let info = vm.state.app_info();
    app_ui.set_form_limits(limits_sentence(&info).into());
    app_ui.set_project_storage_note(
        "Project names and folder paths are stored only in the local database.".into(),
    );
}

fn stage_rows(active: &ActiveScan) -> Vec<StageRow> {
    SCAN_STAGES
        .iter()
        .map(|stage| {
            let current = scan_stage_index(&active.stage).unwrap_or(0);
            let position = SCAN_STAGES
                .iter()
                .position(|entry| entry.key == stage.key)
                .unwrap_or(0);
            let (state, state_label) = if position < current {
                ("done", "Done")
            } else if position == current {
                ("active", "In progress")
            } else {
                ("pending", "Waiting")
            };
            StageRow {
                label: stage.label.to_string().into(),
                state: state.into(),
                state_label: state_label.into(),
            }
        })
        .collect()
}

fn present_progress(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();
    let Some(active) = vm.active.as_ref() else {
        return;
    };
    let determinate = active.stage != "discovering_files" && active.files_seen > 0;
    let ratio = if determinate && active.files_seen > 0 {
        (active.files_completed as f32 / active.files_seen as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let summary = match active.stage.as_str() {
        "discovering_files" => {
            "Walking the selected folder within the configured limits.".to_string()
        }
        _ => format!(
            "Inspected {} of {} workbooks.",
            format_count_usize(active.files_completed),
            format_count_usize(active.files_seen),
        ),
    };
    app_ui.set_overview_kind("active-scan".into());
    app_ui.set_scan_stage_title(scan_stage_label(&active.stage).into());
    app_ui.set_scan_determinate(determinate);
    app_ui.set_scan_progress_ratio(ratio);
    app_ui.set_scan_progress_accessible(
        format!("{}: {}", scan_stage_label(&active.stage), summary).into(),
    );
    app_ui.set_scan_progress_summary(summary.into());
    app_ui.set_scan_stage_rows(ModelRc::new(VecModel::from(stage_rows(active))));
    app_ui.set_scan_has_current_file(active.current_file.is_some());
    app_ui.set_scan_current_file(active.current_file.clone().unwrap_or_default().into());
    app_ui.set_scan_cancel_requested(active.cancel_requested);
    app_ui.set_scan_cancel_enabled(!active.cancel_requested);
    app_ui.set_scan_cancel_label(if active.cancel_requested {
        "Cancellation requested".into()
    } else {
        "Cancel scan".into()
    });
    app_ui.set_scan_saving_hint(active.stage == "saving_results");
    app_ui.set_selected_scanning(true);
}

fn present_overview(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();

    let Some(selected) = vm.selected.clone() else {
        app_ui.set_overview_kind("no-project".into());
        app_ui.set_overview_show_refresh(false);
        app_ui.set_overview_show_scan_button(false);
        return;
    };

    app_ui.set_overview_project_name(selected.name.clone().into());
    app_ui.set_overview_root_path(selected.root_path.clone().into());
    app_ui.set_overview_show_refresh(true);
    app_ui.set_overview_show_scan_button(true);

    let scanning = vm.is_scanning(selected.id);
    app_ui.set_overview_scan_enabled(!scanning && vm.database_ready());
    app_ui.set_overview_scan_label(if scanning {
        "Scanning…".into()
    } else if selected.latest_run.is_some() {
        "Scan again".into()
    } else {
        "Run scan".into()
    });

    let latest = selected.latest_run.as_ref();
    app_ui.set_latest_time_line(match latest {
        Some(run) => format!(
            "{} {}",
            if run.finished_at.is_some() {
                "Last scanned"
            } else {
                "Started"
            },
            format_timestamp(run.finished_at.or(Some(run.started_at))),
        )
        .into(),
        None => "No scans yet".into(),
    });
    if let Some(run) = latest {
        app_ui.set_latest_status_key(run_status_key(run.status).into());
        app_ui.set_latest_status_label(scan_status_label(run.status).into());
    } else {
        app_ui.set_latest_status_key("".into());
        app_ui.set_latest_status_label("".into());
    }

    if vm
        .active
        .as_ref()
        .is_some_and(|scan| scan.project_id == selected.id)
    {
        present_progress(ui, vm);
        return;
    }

    let Some(run) = latest else {
        app_ui.set_overview_kind("no-run".into());
        let info = vm.state.app_info();
        app_ui.set_no_run_limits(limits_sentence(&info).into());
        app_ui.set_overview_scan_hint(
            "Starting a scan reads supported workbook structure only. It does not execute \
             macros or formulas and does not modify source files."
                .into(),
        );
        return;
    };
    app_ui.set_overview_scan_hint("".into());

    match run.status {
        RunStatus::Running => {
            app_ui.set_overview_kind("running-unattached".into());
        }
        RunStatus::Cancelled | RunStatus::Failed => {
            let cancelled = run.status == RunStatus::Cancelled;
            app_ui.set_overview_kind(if cancelled { "cancelled" } else { "failed" }.into());
            app_ui.set_overview_message_heading(if cancelled {
                "Scan cancelled".into()
            } else {
                "Scan failed".into()
            });
            let summary = run
                .error_summary
                .clone()
                .unwrap_or_else(|| "No further detail is available.".to_string());
            app_ui.set_overview_message_body(summary.into());
            app_ui.set_overview_message_extra(
                "Source workbooks were not modified. Start a new scan when you are ready.".into(),
            );
        }
        RunStatus::Completed | RunStatus::Partial => {
            app_ui.set_overview_kind("stored-scan".into());
            let partial = run.status == RunStatus::Partial;
            app_ui.set_report_partial(partial);
            app_ui.set_report_caveat_heading(if partial {
                "Partial scan results".into()
            } else {
                "Scan completed within limits".into()
            });
            app_ui.set_report_partial_summary(if partial {
                "Some workbooks or records could not be fully inspected. The counts below \
                 describe only what was actually scanned."
                    .into()
            } else {
                "All supported workbooks in scope were inspected within the configured \
                 limits. A missing finding is not proof of safety."
                    .into()
            });
            app_ui.set_report_run_line(
                format!(
                    "Run #{} · started {} · {}",
                    run.id,
                    format_timestamp(Some(run.started_at)),
                    scan_status_label(run.status),
                )
                .into(),
            );
            match (&vm.report, &vm.report_error) {
                (Some(report), _) => {
                    app_ui.set_report_kind("ready".into());
                    present_report_body(ui, vm, report);
                }
                (None, Some(error)) => {
                    app_ui.set_report_kind("error".into());
                    app_ui.set_report_error(error.clone().into());
                }
                (None, None) => {
                    app_ui.set_report_kind("none".into());
                }
            }
        }
    }
}

/// Fill the stored-report sections shared by the overview page.
fn present_report_body(ui: &AppWindow, _vm: &Vm, report: &ScanReport) {
    let app_ui = ui.global::<AppUi>();
    let totals = &report.totals;

    let parsed = format_count_usize(totals.parsed_files);
    let partial = format_count_usize(totals.partial_files);
    let failed = format_count_usize(totals.failed_files);
    let skipped = format_count_usize(totals.skipped_files);
    let unsupported = format_count_usize(totals.unsupported_files);

    let metrics = vec![
        MetricRow {
            label: "Candidate workbooks".into(),
            value: format_count_usize(totals.candidate_files).into(),
            detail: format!(
                "{parsed} parsed · {partial} partial · {failed} failed · {skipped} skipped"
            )
            .into(),
            tone: if totals.failed_files > 0 {
                "danger".into()
            } else if totals.partial_files > 0 {
                "caution".into()
            } else {
                "".into()
            },
        },
        MetricRow {
            label: "Unsupported files".into(),
            value: unsupported.into(),
            detail: "formats outside the supported .xlsx/.xlsm scope".into(),
            tone: if totals.unsupported_files > 0 {
                "caution".into()
            } else {
                "".into()
            },
        },
        MetricRow {
            label: "Formulas parsed".into(),
            value: format_count_usize(totals.formulas_total).into(),
            detail: format!(
                "{} supported · {} partial · {} unresolved",
                format_count_usize(totals.formulas_supported),
                format_count_usize(totals.formulas_partial),
                format_count_usize(totals.formulas_unresolved),
            )
            .into(),
            tone: if totals.formulas_partial + totals.formulas_unresolved > 0 {
                "caution".into()
            } else {
                "".into()
            },
        },
        MetricRow {
            label: "Findings".into(),
            value: format_count_usize(totals.findings_total).into(),
            detail: "counts by severity are listed below".into(),
            tone: if totals.findings_by_severity.critical + totals.findings_by_severity.high > 0 {
                "danger".into()
            } else {
                "".into()
            },
        },
        MetricRow {
            label: "Dependency graph".into(),
            value: format!("{} nodes", format_count_usize(totals.graph_nodes)).into(),
            detail: format!("{} edges", format_count_usize(totals.graph_edges)).into(),
            tone: if totals.graph_truncated {
                "danger".into()
            } else {
                "".into()
            },
        },
    ];
    app_ui.set_overview_metrics(ModelRc::new(VecModel::from(metrics)));

    if totals.findings_total > 0 {
        app_ui.set_next_heading("Review the recorded findings".into());
        app_ui.set_next_body(
            format!(
                "{} findings were recorded for this scan. Each one includes evidence, \
             limitations, and a suggested follow-up.",
                format_count_usize(totals.findings_total),
            )
            .into(),
        );
        app_ui.set_next_action_label("Open findings".into());
        app_ui.set_next_action_kind("findings".into());
    } else {
        app_ui.set_next_heading("Explore the workbook inventory".into());
        app_ui.set_next_body(
            "No findings were recorded. A missing finding is not proof of safety; review the \
             coverage notes and inspect the workbooks you depend on."
                .into(),
        );
        app_ui.set_next_action_label("Open workbooks".into());
        app_ui.set_next_action_kind("workbooks".into());
    }

    let severity_rows: Vec<SeverityCountRow> = SEVERITIES
        .iter()
        .map(|&severity| {
            let count = match severity {
                Severity::Critical => totals.findings_by_severity.critical,
                Severity::High => totals.findings_by_severity.high,
                Severity::Medium => totals.findings_by_severity.medium,
                Severity::Low => totals.findings_by_severity.low,
                Severity::Info => totals.findings_by_severity.info,
            };
            SeverityCountRow {
                severity_key: severity_key(severity).into(),
                label: severity_label(severity).into(),
                count: format_count_usize(count).into(),
                description: severity_description(severity).into(),
            }
        })
        .collect();
    app_ui.set_report_severity_rows(ModelRc::new(VecModel::from(severity_rows)));

    let notes: Vec<NoteRow> = report
        .coverage
        .iter()
        .map(|note| NoteRow {
            code: note.code.clone().into(),
            message: note.message.clone().into(),
        })
        .collect();
    app_ui.set_overview_coverage_empty(notes.is_empty());
    app_ui.set_overview_coverage_notes(ModelRc::new(VecModel::from(notes)));

    let stats = &report.discovery.stats;
    app_ui.set_discovery_summary(
        format!(
            "{} directory entries seen across {} folders. {} supported workbook files \
         encountered, {} other files ignored, {} unsupported spreadsheet formats counted.",
            format_count_usize(stats.entries_seen),
            format_count_usize(stats.directories_seen),
            format_count_usize(stats.supported_files_encountered),
            format_count_usize(stats.other_files_ignored),
            format_count_usize(stats.unsupported_spreadsheet_files),
        )
        .into(),
    );

    let mut discovery_notes: Vec<NoteRow> = report
        .discovery
        .limit_hits
        .iter()
        .map(|hit| {
            let (code, message) = match hit {
                gridloom_core::traverse::DiscoveryLimit::MaxEntries { .. }
                | gridloom_core::traverse::DiscoveryLimit::MaxFiles { .. }
                | gridloom_core::traverse::DiscoveryLimit::MaxDepth { .. }
                | gridloom_core::traverse::DiscoveryLimit::SkipRecordsTruncated { .. } => {
                    ("discovery_limit".to_string(), format_limit_hit(hit))
                }
            };
            NoteRow {
                code: code.into(),
                message: message.into(),
            }
        })
        .collect();
    for (code, label, value) in [
        (
            "discovery_symlinks_skipped",
            "Symlinks skipped (never followed)",
            stats.symlinks_skipped,
        ),
        (
            "discovery_unreadable",
            "Unreadable folders or files reported",
            stats.unreadable_directories + stats.unreadable_files,
        ),
        (
            "discovery_path_escape",
            "Entries outside the selected root skipped",
            stats.path_escape_skipped,
        ),
        (
            "discovery_non_utf8",
            "Paths that were not valid UTF-8 (shown lossily)",
            stats.non_utf8_paths,
        ),
    ] {
        if value > 0 {
            discovery_notes.push(NoteRow {
                code: code.into(),
                message: format!("{}: {}", label, format_count_usize(value)).into(),
            });
        }
    }
    app_ui.set_discovery_notes_empty(discovery_notes.is_empty());
    app_ui.set_discovery_notes(ModelRc::new(VecModel::from(discovery_notes)));

    let scope_facts = vec![
        FactRow {
            label: "Supported formats".into(),
            value: report.scope.supported_formats.join(", ").into(),
        },
        FactRow {
            label: "Raw formula text".into(),
            value: "Not stored or displayed".into(),
        },
        FactRow {
            label: "VBA source".into(),
            value: "Not stored; module names only".into(),
        },
        FactRow {
            label: "Absolute paths".into(),
            value: "Not stored; relative paths shown".into(),
        },
        FactRow {
            label: "Cell values".into(),
            value: "Not stored or displayed".into(),
        },
    ];
    app_ui.set_overview_scope_facts(ModelRc::new(VecModel::from(scope_facts)));
}

/// The workbooks/findings/dependencies pages render a gate unless a stored
/// report is loaded.
fn present_report_gate(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();
    let view = app_ui.get_view().to_string();
    let selected = vm.selected.as_ref();
    let project_name = selected
        .map(|project| project.name.clone())
        .unwrap_or_default();

    app_ui.set_report_project_name(project_name.clone().into());
    app_ui.set_report_section_title(
        match view.as_str() {
            "workbooks" => "Workbook inventory",
            "findings" => "Findings",
            "dependencies" => "Dependencies",
            _ => "",
        }
        .into(),
    );

    let has_report = vm.report.is_some();
    let gate = match selected {
        None => Some((
            "No project selected".to_string(),
            "Open or create a project, run a scan, then return here.".to_string(),
            "Go to projects".to_string(),
            "projects".to_string(),
        )),
        Some(project) => match (&vm.report, &vm.report_error) {
            (Some(_), _) => None,
            (None, Some(error)) => {
                app_ui.set_report_error(error.clone().into());
                app_ui.set_report_view_state("error".into());
                None
            }
            (None, None) => {
                let scan_hint = if project.latest_run.is_some() {
                    "The latest scan has not stored a report yet. Run or finish a scan first."
                } else {
                    "This project has no scan results yet. Run a scan from the overview page."
                };
                Some((
                    "No stored report yet".to_string(),
                    scan_hint.to_string(),
                    "Go to overview".to_string(),
                    "overview".to_string(),
                ))
            }
        },
    };

    if let Some((title, message, action_label, action_view)) = gate {
        app_ui.set_report_view_state("gate".into());
        app_ui.set_report_gate_title(title.into());
        app_ui.set_report_gate_message(message.into());
        app_ui.set_report_gate_action_label(action_label.into());
        app_ui.set_report_gate_action_view(action_view.into());
    } else if has_report {
        app_ui.set_report_view_state("ready".into());
    }
}

/// One row in the workbook inventory, plus the keys needed for sorting.
struct WorkbookEntry {
    row: WorkbookRow,
    path: String,
    size: u64,
    modified: Option<u64>,
    sheets: usize,
    formulas: usize,
    status_rank: usize,
}

fn workbook_entries(vm: &Vm) -> Vec<WorkbookEntry> {
    let Some(report) = &vm.report else {
        return Vec::new();
    };
    let mut entries: Vec<WorkbookEntry> = Vec::new();

    let status_rank = |status: FileStatus| {
        FILE_STATUSES
            .iter()
            .position(|candidate| *candidate == status)
            .unwrap_or(0)
    };

    for file in &report.files {
        let workbook = file.workbook.as_ref();
        let sheets = workbook.map(|workbook| workbook.sheets.len()).unwrap_or(0);
        let formulas = workbook.map(|workbook| workbook.formula_count).unwrap_or(0);
        let vba = workbook
            .and_then(|workbook| workbook.vba.as_ref())
            .map(|vba| format!("Yes ({} modules)", format_count_usize(vba.module_count)))
            .unwrap_or_else(|| "No".to_string());
        entries.push(WorkbookEntry {
            row: WorkbookRow {
                row_key: file.relative_path.clone().into(),
                relative_path: file.relative_path.clone().into(),
                format: source_format_label(file.format).into(),
                size: format_bytes(Some(file.size_bytes)).into(),
                modified: format_timestamp(
                    file.modified_at_unix
                        .map(|value| i64::try_from(value).unwrap_or(i64::MAX)),
                )
                .into(),
                sheets: format_count_usize(sheets).into(),
                formulas: format_count_usize(formulas).into(),
                vba: vba.into(),
                status_key: match file.status {
                    FileStatus::Parsed => "parsed",
                    FileStatus::Partial => "partial",
                    FileStatus::Failed => "failed",
                    FileStatus::Skipped => "skipped",
                    FileStatus::Unsupported => "unsupported",
                }
                .into(),
                status_label: file_status_label(file.status).into(),
                last_scanned: format_timestamp(
                    vm.selected
                        .as_ref()
                        .and_then(|project| project.latest_run.as_ref())
                        .map(|run| run.finished_at.unwrap_or(run.started_at)),
                )
                .into(),
                selected: vm.selected_workbook.as_deref() == Some(file.relative_path.as_str()),
                details_label: "Details".into(),
            },
            path: file.relative_path.clone(),
            size: file.size_bytes,
            modified: file.modified_at_unix,
            sheets,
            formulas,
            status_rank: status_rank(file.status),
        });
    }

    for unsupported in &report.unsupported_files {
        let extension = if unsupported.extension.is_empty() {
            "unknown".to_string()
        } else {
            unsupported.extension.to_uppercase()
        };
        entries.push(WorkbookEntry {
            row: WorkbookRow {
                row_key: unsupported.relative_path.clone().into(),
                relative_path: unsupported.relative_path.clone().into(),
                format: extension.into(),
                size: format_bytes(unsupported.size_bytes).into(),
                modified: "-".into(),
                sheets: "-".into(),
                formulas: "-".into(),
                vba: "-".into(),
                status_key: "unsupported".into(),
                status_label: file_status_label(FileStatus::Unsupported).into(),
                last_scanned: "-".into(),
                selected: vm.selected_workbook.as_deref()
                    == Some(unsupported.relative_path.as_str()),
                details_label: "Details".into(),
            },
            path: unsupported.relative_path.clone(),
            size: unsupported.size_bytes.unwrap_or(0),
            modified: None,
            sheets: 0,
            formulas: 0,
            status_rank: status_rank(FileStatus::Unsupported),
        });
    }
    entries
}

fn present_workbooks(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();
    let filters = &vm.workbooks;

    app_ui.set_workbook_format_options(static_strings(&WB_FORMATS));
    app_ui.set_workbook_status_options(static_strings(&WB_STATUSES));
    app_ui.set_workbook_sort_options(static_strings(&WB_SORTS));
    app_ui.set_workbook_format_index(filters.format as i32);
    app_ui.set_workbook_status_index(filters.status as i32);
    app_ui.set_workbook_sort_index(filters.sort as i32);
    app_ui.set_workbook_sort_descending(filters.descending);
    app_ui.set_workbook_sort_direction_label(if filters.descending {
        "Descending".into()
    } else {
        "Ascending".into()
    });

    let all = workbook_entries(vm);
    let total = all.len();
    let query = filters.query.trim().to_lowercase();
    let mut filtered: Vec<WorkbookEntry> = all
        .into_iter()
        .filter(|entry| {
            if !query.is_empty() && !entry.path.to_lowercase().contains(&query) {
                return false;
            }
            if filters.format > 0 && WB_FORMATS[filters.format] != entry.row.format.as_str() {
                return false;
            }
            if filters.status > 0 {
                let selected = FILE_STATUSES
                    .get(filters.status - 1)
                    .map(|status| file_status_label(*status))
                    .unwrap_or("");
                if entry.row.status_label.as_str() != selected {
                    return false;
                }
            }
            true
        })
        .collect();

    let descending = filters.descending;
    filtered.sort_by(|a, b| {
        let ordering = match filters.sort {
            1 => a.size.cmp(&b.size),
            2 => a.modified.cmp(&b.modified),
            3 => a.sheets.cmp(&b.sheets),
            4 => a.formulas.cmp(&b.formulas),
            5 => a.status_rank.cmp(&b.status_rank),
            _ => a.path.cmp(&b.path),
        };
        if descending {
            ordering.reverse()
        } else {
            ordering
        }
    });

    let shown = filtered.len();
    app_ui.set_workbook_count_line(
        format!(
            "Showing {} of {} workbooks",
            format_count_usize(shown),
            format_count_usize(total),
        )
        .into(),
    );
    app_ui.set_workbook_has_filters(!query.is_empty() || filters.format > 0 || filters.status > 0);
    let empty_message = if total == 0 {
        "No workbooks were recorded for this scan."
    } else {
        "No workbooks match the current filters."
    };
    app_ui.set_workbook_filtered_empty(shown == 0);
    app_ui.set_workbook_empty_message(empty_message.into());
    let rows: Vec<WorkbookRow> = filtered.into_iter().map(|entry| entry.row).collect();
    app_ui.set_workbook_rows(ModelRc::new(VecModel::from(rows)));

    present_workbook_detail(ui, vm);
}

fn present_workbook_detail(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();
    let Some(key) = vm.selected_workbook.clone() else {
        app_ui.set_workbook_detail_visible(false);
        return;
    };
    let Some(report) = &vm.report else {
        app_ui.set_workbook_detail_visible(false);
        return;
    };

    if let Some(file) = report.files.iter().find(|file| file.relative_path == key) {
        app_ui.set_workbook_detail_visible(true);
        app_ui.set_wb_detail_kind("supported".into());
        app_ui.set_wb_detail_path(file.relative_path.clone().into());
        app_ui.set_wb_detail_status_key(
            match file.status {
                FileStatus::Parsed => "parsed",
                FileStatus::Partial => "partial",
                FileStatus::Failed => "failed",
                FileStatus::Skipped => "skipped",
                FileStatus::Unsupported => "unsupported",
            }
            .into(),
        );
        app_ui.set_wb_detail_status_label(file_status_label(file.status).into());
        app_ui.set_wb_detail_format(source_format_label(file.format).into());
        app_ui.set_wb_detail_size(format_bytes(Some(file.size_bytes)).into());
        app_ui.set_wb_detail_modified(
            format_timestamp(
                file.modified_at_unix
                    .and_then(|value| i64::try_from(value).ok()),
            )
            .into(),
        );
        app_ui.set_wb_detail_scanned(
            format_timestamp(
                vm.selected
                    .as_ref()
                    .and_then(|project| project.latest_run.as_ref())
                    .map(|run| run.finished_at.unwrap_or(run.started_at)),
            )
            .into(),
        );
        app_ui.set_wb_detail_fingerprint(
            file.sha256
                .clone()
                .unwrap_or_else(|| "Not recorded".to_string())
                .into(),
        );

        let workbook = file.workbook.as_ref();
        app_ui.set_wb_detail_has_workbook(workbook.is_some());
        let Some(workbook) = workbook else {
            app_ui.set_wb_detail_sheets_empty(true);
            return;
        };

        let sheets: Vec<SheetRow> = workbook
            .sheets
            .iter()
            .map(|sheet| SheetRow {
                name: sheet.name.clone().into(),
                kind: sheet_kind_label(sheet.kind).into(),
                visibility: sheet_visibility_label(sheet.visibility).into(),
                formulas: format_count_usize(sheet.formula_count).into(),
            })
            .collect();
        app_ui.set_wb_detail_sheets_empty(sheets.is_empty());
        app_ui.set_wb_detail_sheets(ModelRc::new(VecModel::from(sheets)));

        app_ui.set_wb_detail_formula_cells(format_count_usize(workbook.formula_count).into());
        app_ui.set_wb_detail_formula_supported(
            format_count_usize(workbook.formula_status.supported).into(),
        );
        app_ui.set_wb_detail_formula_partial(
            format_count_usize(workbook.formula_status.partial).into(),
        );
        app_ui.set_wb_detail_formula_unresolved(
            format_count_usize(workbook.formula_status.unresolved).into(),
        );
        app_ui.set_wb_detail_defined_name_count(
            format_count_usize(workbook.defined_name_count).into(),
        );
        let defined_names: Vec<SharedString> = workbook
            .defined_names
            .iter()
            .map(|name| SharedString::from(name.as_str()))
            .collect();
        app_ui.set_wb_detail_defined_names_empty(defined_names.is_empty());
        app_ui.set_wb_detail_defined_names(ModelRc::new(VecModel::from(defined_names)));

        let external_refs: Vec<ExternalRefRow> = report
            .findings
            .iter()
            .filter(|finding| {
                finding.rule_id == "LINK.EXTERNAL_REFERENCE"
                    && finding.relative_path.as_deref() == Some(file.relative_path.as_str())
            })
            .map(|finding| ExternalRefRow {
                location: format_location(finding.location.as_ref()).into(),
                evidence: finding.evidence.clone().into(),
            })
            .collect();
        app_ui.set_wb_detail_external_empty(external_refs.is_empty());
        app_ui.set_wb_detail_external_refs(ModelRc::new(VecModel::from(external_refs)));

        match &workbook.vba {
            Some(vba) => {
                app_ui.set_wb_detail_vba_present(true);
                app_ui.set_wb_detail_vba_module_count(format_count_usize(vba.module_count).into());
                let module_names: Vec<SharedString> = vba
                    .module_names
                    .iter()
                    .map(|name| SharedString::from(name.as_str()))
                    .collect();
                app_ui.set_wb_detail_vba_modules_empty(module_names.is_empty());
                app_ui.set_wb_detail_vba_module_names(ModelRc::new(VecModel::from(module_names)));
            }
            None => {
                app_ui.set_wb_detail_vba_present(false);
                app_ui.set_wb_detail_vba_module_count("0".into());
                app_ui.set_wb_detail_vba_modules_empty(true);
                app_ui.set_wb_detail_vba_module_names(ModelRc::default());
            }
        }

        let coverage: Vec<NoteRow> = file
            .coverage
            .iter()
            .map(|note| NoteRow {
                code: note.code.clone().into(),
                message: note.message.clone().into(),
            })
            .collect();
        app_ui.set_wb_detail_coverage_empty(coverage.is_empty());
        app_ui.set_wb_detail_coverage(ModelRc::new(VecModel::from(coverage)));

        match &file.error {
            Some(error) => {
                app_ui.set_wb_detail_has_parse_warning(true);
                app_ui.set_wb_detail_parse_code(error.code.clone().into());
                app_ui.set_wb_detail_parse_message(error.message.clone().into());
            }
            None => {
                app_ui.set_wb_detail_has_parse_warning(false);
                app_ui.set_wb_detail_parse_code("".into());
                app_ui.set_wb_detail_parse_message("".into());
            }
        }
        return;
    }

    if let Some(unsupported) = report
        .unsupported_files
        .iter()
        .find(|record| record.relative_path == key)
    {
        app_ui.set_workbook_detail_visible(true);
        app_ui.set_wb_detail_kind("unsupported".into());
        app_ui.set_wb_detail_path(unsupported.relative_path.clone().into());
        app_ui.set_wb_detail_status_key("unsupported".into());
        app_ui.set_wb_detail_status_label(file_status_label(FileStatus::Unsupported).into());
        app_ui.set_wb_detail_format(
            if unsupported.extension.is_empty() {
                "unknown".to_string()
            } else {
                unsupported.extension.to_uppercase()
            }
            .into(),
        );
        app_ui.set_wb_detail_size(format_bytes(unsupported.size_bytes).into());
        app_ui.set_wb_detail_modified("-".into());
        app_ui.set_wb_detail_scanned("-".into());
        app_ui.set_wb_detail_fingerprint("Not recorded".into());
        app_ui.set_wb_detail_has_workbook(false);
        return;
    }

    app_ui.set_workbook_detail_visible(false);
}

/// Findings that survive the current filters, as indexes into the full list.
fn filtered_finding_indexes(vm: &Vm) -> Vec<usize> {
    let Some(report) = &vm.report else {
        return Vec::new();
    };
    let filters = &vm.findings;
    let query = filters.query.trim().to_lowercase();
    let workbook_options = finding_workbook_options(vm);
    let selected_workbook = workbook_options.get(filters.workbook);

    report
        .findings
        .iter()
        .enumerate()
        .filter(|(_, finding)| {
            if !query.is_empty() && !finding_searchable_text(finding).contains(&query) {
                return false;
            }
            if filters.severity > 0 && finding.severity != SEVERITIES[filters.severity - 1] {
                return false;
            }
            if filters.category > 0 && finding.category != CATEGORIES[filters.category - 1] {
                return false;
            }
            if filters.confidence > 0 && finding.confidence != CONFIDENCES[filters.confidence - 1] {
                return false;
            }
            if let Some(selected) = selected_workbook
                && selected.as_str() != "All workbooks"
                && finding.relative_path.as_deref() != Some(selected.as_str())
            {
                return false;
            }
            true
        })
        .map(|(index, _)| index)
        .collect()
}

fn present_findings(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();

    app_ui.set_finding_severity_options(static_strings(&F_SEVERITIES));
    app_ui.set_finding_category_options(static_strings(&F_CATEGORIES));
    app_ui.set_finding_confidence_options(static_strings(&F_CONFIDENCES));
    let workbook_options = finding_workbook_options(vm);
    app_ui.set_finding_workbook_options(strings(&workbook_options));
    let filters = &vm.findings;
    app_ui.set_finding_severity_index(filters.severity as i32);
    app_ui.set_finding_category_index(filters.category as i32);
    app_ui.set_finding_confidence_index(filters.confidence as i32);
    app_ui.set_finding_workbook_index(filters.workbook as i32);
    app_ui.set_finding_has_filters(
        !filters.query.trim().is_empty()
            || filters.severity > 0
            || filters.category > 0
            || filters.workbook > 0
            || filters.confidence > 0,
    );

    let Some(report) = &vm.report else {
        app_ui.set_findings_none(false);
        app_ui.set_finding_rows(ModelRc::default());
        app_ui.set_finding_count_line("".into());
        app_ui.set_finding_filtered_empty(false);
        app_ui.set_finding_detail_visible(false);
        return;
    };
    let total = report.findings.len();

    let mut indexes = filtered_finding_indexes(vm);
    indexes.sort_by_key(|&index| {
        let finding = &report.findings[index];
        (
            severity_rank(finding.severity),
            finding.rule_id.clone(),
            index,
        )
    });

    let rows: Vec<FindingRow> = indexes
        .iter()
        .map(|&index| {
            let finding = &report.findings[index];
            FindingRow {
                row_key: finding_key(index).into(),
                severity_key: severity_key(finding.severity).into(),
                severity_label: severity_label(finding.severity).into(),
                rule_id: finding.rule_id.clone().into(),
                category_label: category_label(finding.category).into(),
                workbook: finding
                    .relative_path
                    .clone()
                    .unwrap_or_else(|| "(scan level)".to_string())
                    .into(),
                location: format_location(finding.location.as_ref()).into(),
                confidence_label: confidence_label(finding.confidence).into(),
                selected: vm.selected_finding == Some(index),
                workbook_muted: false,
                details_label: "Details".into(),
            }
        })
        .collect();

    app_ui.set_findings_none(total == 0);
    app_ui.set_finding_count_line(
        format!(
            "Showing {} of {} findings",
            format_count_usize(rows.len()),
            format_count_usize(total),
        )
        .into(),
    );
    app_ui.set_finding_filtered_empty(rows.is_empty() && total > 0);
    app_ui.set_finding_rows(ModelRc::new(VecModel::from(rows)));

    present_finding_detail(ui, vm);
}

fn present_finding_detail(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();
    let Some(index) = vm.selected_finding else {
        app_ui.set_finding_detail_visible(false);
        return;
    };
    let Some(report) = &vm.report else {
        app_ui.set_finding_detail_visible(false);
        return;
    };
    let Some(finding) = report.findings.get(index) else {
        app_ui.set_finding_detail_visible(false);
        return;
    };

    app_ui.set_finding_detail_visible(true);
    app_ui.set_fd_category(category_label(finding.category).into());
    app_ui.set_fd_rule_id(finding.rule_id.clone().into());
    app_ui.set_fd_severity_key(severity_key(finding.severity).into());
    app_ui.set_fd_severity_label(severity_label(finding.severity).into());
    app_ui.set_fd_confidence_label(confidence_label(finding.confidence).into());
    app_ui.set_fd_confidence_description(format::confidence_description(finding.confidence).into());
    app_ui.set_fd_rule_version(format!("Rule version {}", finding.rule_version).into());
    app_ui.set_fd_explanation(finding.explanation.clone().into());
    app_ui.set_fd_workbook(
        finding
            .relative_path
            .clone()
            .unwrap_or_else(|| "(scan level)".to_string())
            .into(),
    );
    app_ui.set_fd_location(format_location(finding.location.as_ref()).into());
    app_ui.set_fd_evidence(finding.evidence.clone().into());
    app_ui.set_fd_why(finding.why_it_matters.clone().into());
    let limitations: Vec<SharedString> = finding
        .limitations
        .iter()
        .map(|text| SharedString::from(text.as_str()))
        .collect();
    app_ui.set_fd_limitations_empty(limitations.is_empty());
    app_ui.set_fd_limitations(ModelRc::new(VecModel::from(limitations)));
    app_ui.set_fd_recommendation(finding.recommendation.clone().into());
    let related: Vec<SharedString> = finding
        .related_nodes
        .iter()
        .map(|node| SharedString::from(node.as_str()))
        .collect();
    app_ui.set_fd_related_empty(related.is_empty());
    app_ui.set_fd_related_nodes(ModelRc::new(VecModel::from(related)));
}

/// Dependency rows that survive the current filters.
fn filtered_dependency_rows(vm: &Vm) -> Vec<CoreDependencyRow> {
    let Some(summary) = &vm.dependency else {
        return Vec::new();
    };
    let filters = &vm.dependencies;
    let query = filters.query.trim().to_lowercase();
    let workbook_options = dependency_workbook_options(vm);
    let selected_workbook = workbook_options.get(filters.workbook);

    let mut rows: Vec<CoreDependencyRow> = summary
        .rows
        .iter()
        .filter(|row| {
            if let Some(selected) = selected_workbook
                && selected.as_str() != "All workbooks"
                && row.source_workbook != *selected
            {
                return false;
            }
            if filters.kind > 0
                && dependency_target_kind_label(row.target_kind) != D_KINDS[filters.kind]
            {
                return false;
            }
            if filters.resolution > 0
                && resolution_key(row.resolution) != D_RESOLUTIONS[filters.resolution]
            {
                return false;
            }
            if !query.is_empty() {
                let haystack = format!(
                    "{} {} {} {}",
                    row.source_workbook,
                    row.source_sheet.clone().unwrap_or_default(),
                    row.target_label,
                    row.sample_cells.join(" "),
                )
                .to_lowercase();
                if !haystack.contains(&query) {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    let descending = filters.descending;
    rows.sort_by(|a, b| {
        let ordering = match filters.sort {
            1 => a.target_label.cmp(&b.target_label),
            2 => resolution_key(a.resolution).cmp(resolution_key(b.resolution)),
            3 => a.reference_count.cmp(&b.reference_count),
            _ => a.source_workbook.cmp(&b.source_workbook),
        };
        if descending {
            ordering.reverse()
        } else {
            ordering
        }
    });
    rows
}

fn present_dependencies(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();
    present_graph(ui, vm);

    app_ui.set_dependency_kind_options(static_strings(&D_KINDS));
    app_ui.set_dependency_resolution_options(static_strings(&D_RESOLUTIONS));
    app_ui.set_dependency_sort_options(static_strings(&D_SORTS));
    let workbook_options = dependency_workbook_options(vm);
    app_ui.set_dependency_workbook_options(strings(&workbook_options));
    let filters = &vm.dependencies;
    app_ui.set_dependency_workbook_index(filters.workbook as i32);
    app_ui.set_dependency_kind_index(filters.kind as i32);
    app_ui.set_dependency_resolution_index(filters.resolution as i32);
    app_ui.set_dependency_sort_index(filters.sort as i32);
    app_ui.set_dependency_sort_descending(filters.descending);
    app_ui.set_dependency_sort_direction_label(if filters.descending {
        "Descending".into()
    } else {
        "Ascending".into()
    });
    app_ui.set_dependency_has_filters(
        !filters.query.trim().is_empty()
            || filters.workbook > 0
            || filters.kind > 0
            || filters.resolution > 0,
    );

    let Some(summary) = &vm.dependency else {
        app_ui.set_dependency_state("error".into());
        app_ui.set_dependency_error("The dependency table has not been loaded.".into());
        app_ui.set_dependency_rows(ModelRc::default());
        app_ui.set_dependency_has_rows(false);
        return;
    };

    app_ui.set_dependency_state("ready".into());
    let incomplete =
        summary.truncated || summary.graph_truncated || summary.unclassified_edges_skipped > 0;
    app_ui.set_dependency_incomplete(incomplete);
    app_ui.set_dependency_incomplete_message(if summary.graph_truncated {
        "The stored dependency graph reached the scan's edge limit, so this table is \
         incomplete."
            .into()
    } else if summary.truncated {
        format!(
            "The table shows only the first {} rows; further dependencies are not listed.",
            format_count_usize(summary.max_rows),
        )
        .into()
    } else {
        format!(
            "{} stored edges could not be classified and are omitted.",
            format_count_usize(summary.unclassified_edges_skipped),
        )
        .into()
    });

    let mut summary_line = format!(
        "{} dependency rows from {} stored formula references.",
        format_count_usize(summary.rows.len()),
        format_count_usize(summary.formula_edges_total),
    );
    if summary.containment_edges_skipped > 0 {
        summary_line.push_str(&format!(
            " {} sheet-containment edges were excluded.",
            format_count_usize(summary.containment_edges_skipped),
        ));
    }
    app_ui.set_dependency_summary_line(summary_line.into());

    let facts: Vec<ResolutionFactRow> = RESOLUTIONS
        .iter()
        .map(|&resolution| ResolutionFactRow {
            resolution_key: resolution_key(resolution).into(),
            label: resolution_label(resolution).into(),
            description: format::resolution_description(resolution).into(),
        })
        .collect();
    app_ui.set_dependency_resolution_facts(ModelRc::new(VecModel::from(facts)));

    let notes: Vec<NoteRow> = summary
        .coverage
        .iter()
        .map(|note| NoteRow {
            code: note.code.clone().into(),
            message: note.message.clone().into(),
        })
        .collect();
    app_ui.set_dependency_coverage_notes(ModelRc::new(VecModel::from(notes)));

    let total = summary.rows.len();
    let rows = filtered_dependency_rows(vm);
    let shown = rows.len();
    app_ui.set_dependency_has_rows(total > 0);
    app_ui.set_dependency_count_line(
        format!(
            "Showing {} of {} dependency rows",
            format_count_usize(shown),
            format_count_usize(total),
        )
        .into(),
    );
    app_ui.set_dependency_filtered_empty(shown == 0 && total > 0);

    let ui_rows: Vec<DependencyRow> = rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| DependencyRow {
            row_key: format!("d{index}").into(),
            source_workbook: row.source_workbook.into(),
            source_sheet: row
                .source_sheet
                .clone()
                .unwrap_or_else(|| "(workbook level)".to_string())
                .into(),
            target_kind: dependency_target_kind_label(row.target_kind).into(),
            target_label: row.target_label.into(),
            resolution_key: resolution_key(row.resolution).into(),
            resolution_label: resolution_label(row.resolution).into(),
            references: format_count_usize(row.reference_count).into(),
            sample_cells: if row.sample_cells.is_empty() {
                "Not sampled".into()
            } else {
                row.sample_cells.join(", ").into()
            },
            sample_cells_empty: false,
            source_sheet_empty: false,
        })
        .collect();
    app_ui.set_dependency_rows(ModelRc::new(VecModel::from(ui_rows)));
}

/// Fill the bounded graph overview from the stored report graph.
fn present_graph(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();
    if !app_ui.get_graph_visible() {
        return;
    }
    let Some(report) = &vm.report else {
        app_ui.set_graph_nodes(slint::ModelRc::default());
        app_ui.set_graph_edges(slint::ModelRc::default());
        app_ui.set_graph_note("".into());
        return;
    };
    let laid: LaidGraph = layout_graph(&report.graph);
    let nodes: Vec<GraphNodeVis> = laid
        .nodes
        .iter()
        .map(|placed| GraphNodeVis {
            key: placed.key.clone().into(),
            label: placed.label.clone().into(),
            kind: placed.kind.clone().into(),
            x: placed.x,
            y: placed.y,
        })
        .collect();
    let edges: Vec<GraphEdgeVis> = laid
        .edges
        .iter()
        .map(|placed| GraphEdgeVis {
            commands: placed.commands.clone().into(),
            resolution: placed.resolution.clone().into(),
        })
        .collect();
    app_ui.set_graph_nodes(ModelRc::new(VecModel::from(nodes)));
    app_ui.set_graph_edges(ModelRc::new(VecModel::from(edges)));
    let mut notes = Vec::new();
    if laid.nodes_truncated {
        notes.push(format!(
            "{} of {} nodes placed",
            laid.nodes.len(),
            report.graph.nodes.len()
        ));
    }
    if laid.edges_truncated {
        notes.push(format!(
            "{} of {} edges drawn",
            laid.edges.len(),
            report.graph.edges.len()
        ));
    }
    if report.graph.truncated {
        notes.push("the stored graph itself hit the scan edge limit".to_string());
    }
    app_ui.set_graph_note(if notes.is_empty() {
        "".into()
    } else {
        format!("Bounded layout: {}.", notes.join("; ")).into()
    });
}

fn present_settings(ui: &AppWindow, vm: &Vm) {
    let app_ui = ui.global::<AppUi>();
    let info = vm.state.app_info();

    app_ui.set_settings_db_path(info.database_path.clone().into());
    app_ui.set_settings_db_size(format_bytes(info.database_size_bytes).into());
    app_ui.set_settings_app_version(info.version.to_string().into());

    let limits = &info.limits;
    let facts = vec![
        FactRow {
            label: "Workbooks per scan".into(),
            value: format_count_usize(limits.max_files).into(),
        },
        FactRow {
            label: "Bytes per workbook file".into(),
            value: format_bytes(Some(limits.max_file_bytes)).into(),
        },
        FactRow {
            label: "Folder depth".into(),
            value: format_count_usize(limits.max_depth).into(),
        },
        FactRow {
            label: "Directory entries per scan".into(),
            value: format_count_usize(limits.max_entries).into(),
        },
        FactRow {
            label: "Graph edges per scan".into(),
            value: format_count_usize(limits.max_graph_edges).into(),
        },
        FactRow {
            label: "VBA project bytes verified".into(),
            value: format_bytes(Some(limits.max_vba_project_bytes)).into(),
        },
    ];
    app_ui.set_settings_limits_facts(ModelRc::new(VecModel::from(facts)));

    let selected = vm.selected.as_ref();
    app_ui.set_settings_has_project(selected.is_some());
    if let Some(project) = selected {
        app_ui.set_settings_project_name(project.name.clone().into());
        app_ui.set_settings_project_path(project.root_path.clone().into());
        app_ui.set_settings_project_latest(
            match project.latest_run.as_ref() {
                Some(run) => format!(
                    "{} ({})",
                    format_timestamp(run.finished_at.or(Some(run.started_at))),
                    scan_status_label(run.status),
                ),
                None => "Not scanned yet".to_string(),
            }
            .into(),
        );
    }
    let scanning = selected.is_some_and(|project| vm.is_scanning(project.id));
    app_ui.set_settings_has_active_scan(scanning);
    app_ui.set_settings_delete_enabled(selected.is_some() && !scanning);
}
