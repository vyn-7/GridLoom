//! Native egui/eframe desktop shell for GridLoom.
//!
//! This executable owns the view model: every state transition is computed
//! here in Rust. Scan workers run on background threads in `gridloom-app` and
//! forward progress through the `EventSink` trait into the egui event loop;
//! no workbook content is ever executed, and source files are only read.
//!
//! AI assistance: see `AI_USAGE.md`.

mod format;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use gridloom_app::{AppEvent, AppState, EventSink, ProjectSummary, initialize_default};
use gridloom_core::dependencies::{DependencySummary, summarize_dependencies};
use gridloom_core::domain::{FileStatus, ScanReport, Severity};
use gridloom_core::persistence::RunStatus;

use format::{
    SCAN_STAGES, SEVERITIES, category_label, confidence_label, dependency_target_kind_label,
    file_status_label, format_bytes, format_count_usize, format_location, format_timestamp,
    resolution_label, scan_stage_index, scan_stage_label, scan_status_label, severity_description,
    severity_label, source_format_label,
};

// Theme: dark by default, one quiet accent, severity colors carry meaning.
const BG: egui::Color32 = egui::Color32::from_rgb(0x13, 0x17, 0x1c);
const BG_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(0x0d, 0x10, 0x14);
const BG_CARD: egui::Color32 = egui::Color32::from_rgb(0x1a, 0x1f, 0x26);
const BG_SUNK: egui::Color32 = egui::Color32::from_rgb(0x0f, 0x12, 0x16);
const BG_HOVER: egui::Color32 = egui::Color32::from_rgb(0x24, 0x2b, 0x33);
const STROKE: egui::Color32 = egui::Color32::from_rgb(0x2c, 0x34, 0x3e);
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xd9, 0xdf, 0xe7);
const TEXT_DIM: egui::Color32 = egui::Color32::from_rgb(0x8b, 0x95, 0xa2);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(0x53, 0xa9, 0x6e);
const AMBER: egui::Color32 = egui::Color32::from_rgb(0xd8, 0xa5, 0x2c);
const RED: egui::Color32 = egui::Color32::from_rgb(0xe5, 0x48, 0x4d);

const NAV_WIDTH: f32 = 210.0;
const TOAST_LIFETIME: Duration = Duration::from_secs(4);


fn stroke(width: f32, color: egui::Color32) -> egui::Stroke {
    egui::Stroke::new(width, color)
}

/// Mix two colors for hover/selection animation.
fn mix(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |f: fn(egui::Color32) -> u8| {
        (f(a) as f32 + (f(b) as f32 - f(a) as f32) * t).round() as u8
    };
    egui::Color32::from_rgb(ch(|c| c.r()), ch(|c| c.g()), ch(|c| c.b()))
}

fn severity_color(severity: Severity) -> egui::Color32 {
    match severity {
        Severity::Critical => RED,
        Severity::High => egui::Color32::from_rgb(0xf7, 0x68, 0x08),
        Severity::Medium => AMBER,
        Severity::Low => ACCENT,
        Severity::Info => TEXT_DIM,
    }
}

fn file_status_color(status: FileStatus) -> egui::Color32 {
    match status {
        FileStatus::Parsed => ACCENT,
        FileStatus::Partial => AMBER,
        FileStatus::Failed => RED,
        FileStatus::Skipped | FileStatus::Unsupported => TEXT_DIM,
    }
}

fn run_status_color(status: RunStatus) -> egui::Color32 {
    match status {
        RunStatus::Running => ACCENT,
        RunStatus::Completed => ACCENT,
        RunStatus::Partial => AMBER,
        RunStatus::Cancelled => TEXT_DIM,
        RunStatus::Failed => RED,
    }
}

fn resolution_color(resolution: gridloom_core::domain::Resolution) -> egui::Color32 {
    use gridloom_core::domain::Resolution;
    match resolution {
        Resolution::Resolved => ACCENT,
        Resolution::Ambiguous => AMBER,
        Resolution::Unresolved => RED,
    }
}

/// Queue scan events from worker threads and wake the egui event loop.
#[derive(Default)]
struct EventQueue {
    events: Mutex<VecDeque<AppEvent>>,
    ctx: Mutex<Option<egui::Context>>,
}

impl EventQueue {
    fn set_context(&self, ctx: egui::Context) {
        *self.ctx.lock().expect("event queue ctx mutex") = Some(ctx);
    }

    fn drain(&self) -> Vec<AppEvent> {
        self.events
            .lock()
            .expect("event queue mutex")
            .drain(..)
            .collect()
    }
}

impl EventSink for EventQueue {
    fn emit(&self, event: AppEvent) {
        self.events.lock().expect("event queue mutex").push_back(event);
        // The worker must never wait on the UI thread: just nudge the loop.
        if let Some(ctx) = self.ctx.lock().expect("event queue ctx mutex").as_ref() {
            ctx.request_repaint();
        }
    }
}

/// Progress state of the one active scan attached to this window.
#[derive(Clone)]
struct ActiveScan {
    scan_id: i64,
    project_id: i64,
    stage: String,
    files_seen: usize,
    files_completed: usize,
    current_file: Option<String>,
    cancel_requested: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Ok,
    Error,
}

struct Toast {
    message: String,
    tone: Tone,
    born: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Projects,
    Overview,
    Workbooks,
    Findings,
    Dependencies,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IconKind {
    Projects,
    Overview,
    Workbooks,
    Findings,
    Dependencies,
    Settings,
}

const NAV_ITEMS: [(View, IconKind, &str); 6] = [
    (View::Projects, IconKind::Projects, "Projects"),
    (View::Overview, IconKind::Overview, "Overview"),
    (View::Workbooks, IconKind::Workbooks, "Workbooks"),
    (View::Findings, IconKind::Findings, "Findings"),
    (View::Dependencies, IconKind::Dependencies, "Dependencies"),
    (View::Settings, IconKind::Settings, "Settings"),
];

/// Simple geometric glyphs drawn with egui painter primitives.
fn draw_icon(painter: &egui::Painter, rect: egui::Rect, kind: IconKind, color: egui::Color32) {
    let c = rect.center();
    let u = rect.width().min(rect.height()) / 16.0;
    let stroke = stroke(1.6 * u.max(0.9), color);
    match kind {
        IconKind::Projects => {
            for (dx, dy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0)] {
                let r = egui::Rect::from_center_size(
                    c + egui::vec2(dx * 3.6 * u, dy * 3.6 * u),
                    egui::vec2(5.0 * u, 5.0 * u),
                );
                painter.rect_stroke(r, 1.0 * u, stroke, egui::StrokeKind::Middle);
            }
            painter.rect_filled(
                egui::Rect::from_center_size(
                    c + egui::vec2(3.6 * u, 3.6 * u),
                    egui::vec2(5.0 * u, 5.0 * u),
                ),
                1.0 * u,
                color,
            );
        }
        IconKind::Overview => {
            painter.circle_stroke(c, 6.0 * u, stroke);
            painter.line_segment([c, c + egui::vec2(3.2 * u, -3.2 * u)], stroke);
            painter.circle_filled(c, 1.3 * u, color);
        }
        IconKind::Workbooks => {
            let r = egui::Rect::from_center_size(c, egui::vec2(10.0 * u, 12.0 * u));
            painter.rect_stroke(r, 1.5 * u, stroke, egui::StrokeKind::Middle);
            painter.line_segment(
                [egui::pos2(r.left(), c.y), egui::pos2(r.right(), c.y)],
                stroke,
            );
        }
        IconKind::Findings => {
            let top = egui::pos2(c.x, c.y - 6.0 * u);
            let left = egui::pos2(c.x - 6.5 * u, c.y + 5.0 * u);
            let right = egui::pos2(c.x + 6.5 * u, c.y + 5.0 * u);
            painter.line_segment([top, left], stroke);
            painter.line_segment([left, right], stroke);
            painter.line_segment([right, top], stroke);
            painter.circle_filled(c + egui::vec2(0.0, 1.5 * u), 1.1 * u, color);
        }
        IconKind::Dependencies => {
            let a = c + egui::vec2(0.0, -5.5 * u);
            let b = c + egui::vec2(-5.5 * u, 4.0 * u);
            let d = c + egui::vec2(5.5 * u, 4.0 * u);
            painter.line_segment([a, b], stroke);
            painter.line_segment([b, d], stroke);
            painter.line_segment([a, d], stroke);
            for node in [a, b, d] {
                painter.circle_filled(node, 1.9 * u, color);
            }
        }
        IconKind::Settings => {
            let y1 = c.y - 3.5 * u;
            let y2 = c.y + 3.5 * u;
            painter.line_segment(
                [egui::pos2(c.x - 6.5 * u, y1), egui::pos2(c.x + 6.5 * u, y1)],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(c.x - 6.5 * u, y2), egui::pos2(c.x + 6.5 * u, y2)],
                stroke,
            );
            for (x, y) in [(2.8f32, y1), (-2.8, y2)] {
                let knob = egui::pos2(c.x + x * u, y);
                painter.circle_filled(knob, 2.3 * u, BG_SIDEBAR);
                painter.circle_stroke(knob, 2.3 * u, stroke);
            }
        }
    }
}

fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG_CARD;
    v.extreme_bg_color = BG_SUNK;
    v.faint_bg_color = BG_CARD;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.3);
    v.selection.stroke = stroke(1.0, ACCENT);
    v.window_stroke = stroke(1.0, STROKE);
    v.widgets.noninteractive.bg_stroke = stroke(1.0, STROKE);
    v.widgets.noninteractive.fg_stroke = stroke(1.0, TEXT_DIM);
    v.widgets.inactive.bg_fill = BG_CARD;
    v.widgets.inactive.fg_stroke = stroke(1.0, TEXT);
    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.fg_stroke = stroke(1.0, TEXT);
    v.widgets.active.bg_fill = BG_HOVER;
    v.widgets.active.fg_stroke = stroke(1.0, ACCENT);
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.animation_time = 0.12;
    ctx.set_style(style);
}

struct GridLoomApp {
    state: Arc<AppState>,
    events: Arc<EventQueue>,
    view: View,
    projects: Vec<ProjectSummary>,
    selected: Option<ProjectSummary>,
    report: Option<Arc<ScanReport>>,
    dependency: Option<Arc<DependencySummary>>,
    report_error: Option<String>,
    active: Option<ActiveScan>,
    show_create_form: bool,
    form_name: String,
    form_root: String,
    form_error: Option<String>,
    delete_target: Option<ProjectSummary>,
    delete_error: Option<String>,
    selected_finding: Option<usize>,
    toasts: Vec<Toast>,
}

impl GridLoomApp {
    fn new(state: AppState, events: Arc<EventQueue>) -> Self {
        Self {
            state: Arc::new(state),
            events,
            view: View::Projects,
            projects: Vec::new(),
            selected: None,
            report: None,
            dependency: None,
            report_error: None,
            active: None,
            show_create_form: false,
            form_name: String::new(),
            form_root: String::new(),
            form_error: None,
            delete_target: None,
            delete_error: None,
            selected_finding: None,
            toasts: Vec::new(),
        }
    }

    fn push_toast(&mut self, message: impl Into<String>, tone: Tone) {
        self.toasts.push(Toast {
            message: message.into(),
            tone,
            born: Instant::now(),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    // View model -------------------------------------------------------------

    fn database_ready(&self) -> bool {
        self.state.app_info().database_ready
    }

    fn clear_project_data(&mut self) {
        self.selected = None;
        self.report = None;
        self.dependency = None;
        self.report_error = None;
        self.selected_finding = None;
    }

    fn is_scanning(&self, project_id: i64) -> bool {
        self.active
            .as_ref()
            .is_some_and(|scan| scan.project_id == project_id)
    }

    fn reload_report(&mut self) {
        self.report = None;
        self.dependency = None;
        self.report_error = None;
        self.selected_finding = None;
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
                self.dependency = Some(Arc::new(summarize_dependencies(&report.graph)));
                self.report = Some(Arc::new(report));
            }
            Err(error) => self.report_error = Some(error.message),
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

    fn open_project(&mut self, id: i64) {
        match self.state.get_project(id) {
            Ok(summary) => {
                self.clear_project_data();
                self.selected = Some(summary);
                self.reload_report();
                self.view = View::Overview;
                self.close_create_form();
            }
            Err(error) => self.push_toast(error.message, Tone::Error),
        }
    }

    fn close_create_form(&mut self) {
        self.show_create_form = false;
        self.form_name = String::new();
        self.form_root = String::new();
        self.form_error = None;
    }

    fn submit_create(&mut self) {
        let name = self.form_name.trim().to_string();
        let root = self.form_root.trim().to_string();
        if name.is_empty() {
            self.form_error = Some("Enter a project name.".to_string());
            return;
        }
        if root.is_empty() {
            self.form_error = Some("Choose a workbook folder for this project.".to_string());
            return;
        }
        match self.state.create_project(&name, &root) {
            Ok(summary) => {
                if let Err(message) = self.refresh_projects() {
                    self.push_toast(message, Tone::Error);
                }
                let id = summary.id;
                self.open_project(id);
                self.push_toast("Project created", Tone::Ok);
            }
            Err(error) => self.form_error = Some(error.message),
        }
    }

    fn start_scan(&mut self) {
        let Some(project) = self.selected.clone() else {
            return;
        };
        match self
            .state
            .start_scan(project.id, self.events.clone() as Arc<dyn EventSink>)
        {
            Ok(started) => {
                self.active = Some(ActiveScan {
                    scan_id: started.scan_id,
                    project_id: project.id,
                    stage: "discovering_files".to_string(),
                    files_seen: 0,
                    files_completed: 0,
                    current_file: None,
                    cancel_requested: false,
                });
                self.refresh_selected();
            }
            Err(error) => self.push_toast(error.message, Tone::Error),
        }
    }

    fn cancel_scan(&mut self) {
        let Some(scan_id) = self.active.as_ref().map(|active| active.scan_id) else {
            return;
        };
        match self.state.cancel_scan(scan_id) {
            Ok(true) => {
                if let Some(active) = self.active.as_mut() {
                    active.cancel_requested = true;
                }
            }
            // The scan already finished; the finish event will settle the state.
            Ok(false) => {}
            Err(error) => self.push_toast(error.message, Tone::Error),
        }
    }

    fn confirm_delete(&mut self) {
        let Some(project) = self.delete_target.clone() else {
            return;
        };
        match self.state.delete_project(project.id) {
            Ok(()) => {
                self.clear_project_data();
                if let Err(message) = self.refresh_projects() {
                    self.push_toast(message, Tone::Error);
                }
                self.delete_target = None;
                self.delete_error = None;
                self.view = View::Projects;
                self.push_toast("Project deleted", Tone::Ok);
            }
            Err(error) => self.delete_error = Some(error.message),
        }
    }

    fn drain_events(&mut self) {
        for event in self.events.drain() {
            match event {
                AppEvent::ScanProgress(progress) => {
                    let Some(active) = self.active.as_mut() else {
                        continue;
                    };
                    if active.scan_id != progress.scan_id {
                        // Out-of-order event from a scan that already ended.
                        continue;
                    }
                    active.stage = progress.stage.to_string();
                    active.files_seen = progress.files_seen;
                    active.files_completed = progress.files_completed;
                    active.current_file = progress.current_relative_path;
                }
                AppEvent::ScanFinished(finished) => {
                    if self
                        .active
                        .as_ref()
                        .is_some_and(|active| active.scan_id == finished.scan_id)
                    {
                        self.active = None;
                    }
                    let toast = match finished.status {
                        RunStatus::Completed => Some(format!(
                            "Scan completed: {} workbooks",
                            format_count_usize(finished.files_completed)
                        )),
                        RunStatus::Partial => Some(format!(
                            "Scan finished with partial results: {} of {} workbooks",
                            format_count_usize(finished.files_completed),
                            format_count_usize(finished.files_seen)
                        )),
                        RunStatus::Cancelled => Some("Scan cancelled".to_string()),
                        RunStatus::Failed => Some(format!(
                            "Scan failed: {}",
                            finished
                                .error_summary
                                .unwrap_or_else(|| "no further detail".to_string())
                        )),
                        RunStatus::Running => None,
                    };
                    if let Some(message) = toast {
                        self.push_toast(
                            message,
                            if finished.status == RunStatus::Failed {
                                Tone::Error
                            } else {
                                Tone::Ok
                            },
                        );
                    }
                    if self
                        .selected
                        .as_ref()
                        .is_some_and(|p| p.id == finished.project_id)
                    {
                        self.refresh_selected();
                        self.reload_report();
                    }
                    if let Err(message) = self.refresh_projects() {
                        self.push_toast(message, Tone::Error);
                    }
                }
            }
        }
    }
}

impl eframe::App for GridLoomApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();

        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(NAV_WIDTH)
            .frame(
                egui::Frame::new()
                    .fill(BG_SIDEBAR)
                    .stroke(stroke(1.0, STROKE))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| self.draw_sidebar(ui));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| match self.view {
                View::Projects => self.draw_projects(ui),
                View::Overview => self.draw_overview(ui, ctx),
                View::Workbooks => self.draw_workbooks(ui),
                View::Findings => self.draw_findings(ui),
                View::Dependencies => self.draw_dependencies(ui),
                View::Settings => self.draw_settings(ui),
            });

        self.draw_delete_modal(ctx);
        self.draw_toasts(ctx);

        // Keep animating/toasting until the next deadline without busy redraw.
        if let Some(remaining) = self
            .toasts
            .iter()
            .map(|toast| TOAST_LIFETIME.saturating_sub(now().duration_since(toast.born)))
            .min()
        {
            ctx.request_repaint_after(remaining);
        }
    }
}

fn now() -> Instant {
    Instant::now()
}

impl GridLoomApp {
    // Sidebar ----------------------------------------------------------------

    fn draw_sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Grid")
                    .strong()
                    .size(19.0)
                    .color(TEXT),
            );
            ui.label(
                egui::RichText::new("Loom")
                    .strong()
                    .size(19.0)
                    .color(ACCENT),
            );
        });
        ui.add_space(14.0);

        for (view, icon, label) in NAV_ITEMS {
            let selected = self.view == view;
            if self.nav_button(ui, icon, label, selected) {
                self.view = view;
            }
            ui.add_space(2.0);
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.add_space(6.0);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "GridLoom {}",
                    self.state.app_info().version
                ))
                .small()
                .color(TEXT_DIM),
            );
        });
    }

    /// Animated sidebar entry: hover and selection ease over ~150ms.
    fn nav_button(&mut self, ui: &mut egui::Ui, icon: IconKind, label: &str, selected: bool) -> bool {
        let id = ui.id().with(("nav", label));
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
        let hover = response.hovered() || response.has_focus();
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(id.with("hover"), hover, 0.10);
        let sel_t = ui
            .ctx()
            .animate_bool_with_time(id.with("sel"), selected, 0.15);

        if hover_t > 0.01 || sel_t > 0.01 {
            let target = if selected { BG_HOVER } else { BG_CARD };
            let bg = mix(BG_SIDEBAR, target, hover_t.max(sel_t));
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(6), bg);
        }
        if sel_t > 0.01 {
            let height = (rect.height() - 12.0) * sel_t;
            let bar = egui::Rect::from_min_size(
                egui::pos2(rect.left(), rect.center().y - height / 2.0),
                egui::vec2(3.0, height),
            );
            ui.painter().rect_filled(bar, 2, ACCENT);
        }

        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 24.0, rect.center().y),
            egui::vec2(18.0, 18.0),
        );
        let icon_color = mix(TEXT_DIM, if selected { ACCENT } else { TEXT }, sel_t.max(hover_t * 0.5));
        draw_icon(ui.painter(), icon_rect, icon, icon_color);
        ui.painter().text(
            egui::pos2(rect.left() + 42.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0),
            mix(TEXT_DIM, TEXT, sel_t.max(hover_t * 0.6)),
        );
        response.clicked()
    }

    // Projects ---------------------------------------------------------------

    fn draw_projects(&mut self, ui: &mut egui::Ui) {
        if self.show_create_form {
            self.draw_create_form(ui);
            ui.add_space(12.0);
        }

        if self.projects.is_empty() && !self.show_create_form {
            self.draw_hero(ui);
            return;
        }

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Projects").heading().color(TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Add project").clicked() {
                    self.show_create_form = true;
                    self.form_name = String::new();
                    self.form_root = String::new();
                    self.form_error = None;
                }
            });
        });
        ui.add_space(4.0);

        if self.projects.is_empty() {
            ui.label(
                egui::RichText::new("No projects yet. Add one to start scanning.")
                    .color(TEXT_DIM),
            );
            return;
        }

        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let ids: Vec<i64> = self.projects.iter().map(|p| p.id).collect();
                for id in ids {
                    let project = match self.projects.iter().find(|p| p.id == id) {
                        Some(project) => project.clone(),
                        None => continue,
                    };
                    self.project_row(ui, &project);
                    ui.add_space(6.0);
                }
            });
    }

    fn project_row(&mut self, ui: &mut egui::Ui, project: &ProjectSummary) {
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&project.name).strong().size(15.0));
                        ui.label(
                            egui::RichText::new(&project.root_path)
                                .small()
                                .color(TEXT_DIM),
                        );
                        ui.add_space(2.0);
                        ui.label(egui::RichText::new(project_meta(project)).small().color(
                            if self.is_scanning(project.id) {
                                ACCENT
                            } else {
                                TEXT_DIM
                            },
                        ));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Delete").clicked() {
                            self.delete_target = Some(project.clone());
                            self.delete_error = None;
                        }
                        if ui.button("Open").clicked() {
                            let id = project.id;
                            self.open_project(id);
                        }
                    });
                });
            });
    }

    fn draw_create_form(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, ACCENT.gamma_multiply(0.5)))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Create a project").strong());
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Project names and folder paths are stored only in the local database.",
                    )
                    .small()
                    .color(TEXT_DIM),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Name").color(TEXT_DIM));
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.form_name)
                            .desired_width(320.0)
                            .hint_text("For example, Q3 budget workbooks"),
                    );
                    if response.changed() {
                        self.form_error = None;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Folder").color(TEXT_DIM));
                    if self.form_root.is_empty() {
                        ui.label(
                            egui::RichText::new("No folder chosen")
                                .color(TEXT_DIM)
                                .small(),
                        );
                    } else {
                        ui.label(egui::RichText::new(&self.form_root).small());
                    }
                    if ui.button("Choose folder…").clicked()
                        && let Some(folder) =
                            rfd::FileDialog::new()
                                .set_title("Choose the workbook folder")
                                .pick_folder()
                    {
                        self.form_root = folder.to_string_lossy().into_owned();
                        self.form_error = None;
                    }
                });
                if let Some(error) = &self.form_error {
                    ui.label(egui::RichText::new(error).color(RED));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(
                            egui::RichText::new("Create project").color(BG_SUNK),
                        ).fill(ACCENT))
                        .clicked()
                    {
                        self.submit_create();
                    }
                    if ui.button("Cancel").clicked() {
                        self.close_create_form();
                    }
                });
            });
    }

    fn draw_hero(&mut self, ui: &mut egui::Ui) {
        // Fixed-width blocks inside vertical_centered keep two-tone rows
        // centered as a group (a bare horizontal row would hug the left edge).
        let centered_row = |ui: &mut egui::Ui, width: f32, add: &dyn Fn(&mut egui::Ui)| {
            ui.allocate_ui_with_layout(
                egui::vec2(width, 46.0),
                egui::Layout::left_to_right(egui::Align::Center),
                add,
            );
        };
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.16);
            centered_row(ui, 260.0, &|ui| {
                ui.label(egui::RichText::new("Grid").strong().size(42.0).color(TEXT));
                ui.label(egui::RichText::new("Loom").strong().size(42.0).color(ACCENT));
            });
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("A local, private reviewer for Excel workbook structure.")
                    .size(15.0)
                    .color(TEXT_DIM),
            );
            ui.add_space(28.0);
            for (index, step) in [
                "Pick a folder of .xlsx/.xlsm workbooks.",
                "Run a scan — files are only read, never changed.",
                "Review findings, dependencies, and coverage.",
            ]
            .into_iter()
            .enumerate()
            {
                centered_row(ui, 440.0, &|ui| {
                    let dot = egui::RichText::new(format!("{} ", index + 1))
                        .strong()
                        .color(ACCENT);
                    ui.label(dot);
                    ui.label(egui::RichText::new(step).color(TEXT));
                });
                ui.add_space(6.0);
            }
            ui.add_space(24.0);
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("Add your first project").size(15.0).color(BG_SUNK),
                    )
                    .fill(ACCENT)
                    .min_size(egui::vec2(220.0, 36.0)),
                )
                .clicked()
            {
                self.show_create_form = true;
                self.form_name = String::new();
                self.form_root = String::new();
                self.form_error = None;
            }
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("Scans run locally. Nothing is uploaded.")
                    .small()
                    .color(TEXT_DIM),
            );
        });
    }

    // Overview ---------------------------------------------------------------

    fn draw_overview(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(project) = self.selected.clone() else {
            ui.label(egui::RichText::new("No project selected").heading().color(TEXT));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Open or create a project, run a scan, then return here.")
                    .color(TEXT_DIM),
            );
            ui.add_space(12.0);
            if ui.button("Go to projects").clicked() {
                self.view = View::Projects;
            }
            return;
        };

        let scanning = self.is_scanning(project.id);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(&project.name).heading().color(TEXT));
                ui.label(
                    egui::RichText::new(&project.root_path)
                        .small()
                        .color(TEXT_DIM),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let scan_label = if scanning {
                    "Scanning…"
                } else if project.latest_run.is_some() {
                    "Scan again"
                } else {
                    "Run scan"
                };
                let scan_button = ui.add_enabled(
                    !scanning && self.database_ready(),
                    egui::Button::new(scan_label).fill(ACCENT),
                );
                if scan_button.clicked() {
                    self.start_scan();
                }
                if ui.button("Refresh").clicked() {
                    self.refresh_selected();
                    self.reload_report();
                    if let Err(message) = self.refresh_projects() {
                        self.push_toast(message, Tone::Error);
                    }
                }
            });
        });
        ui.add_space(8.0);

        if scanning {
            if let Some(active) = self.active.clone() {
                self.draw_active_scan(ui, ctx, &active);
            }
            return;
        }

        let Some(run) = project.latest_run.as_ref() else {
            ui.label(egui::RichText::new("No scans yet").strong());
            ui.add_space(4.0);
            ui.label(egui::RichText::new(limits_sentence(&self.state.app_info())).color(TEXT_DIM));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Starting a scan reads supported workbook structure only. It does not execute macros or formulas and does not modify source files.",
                )
                .color(TEXT_DIM),
            );
            return;
        };

        ui.horizontal(|ui| {
            let badge = egui::RichText::new(scan_status_label(run.status))
                .color(run_status_color(run.status));
            ui.label(badge);
            ui.label(
                egui::RichText::new(format!(
                    "· run #{} · {}",
                    run.id,
                    format_timestamp(run.finished_at.or(Some(run.started_at)))
                ))
                .small()
                .color(TEXT_DIM),
            );
        });
        ui.add_space(8.0);

        match run.status {
            RunStatus::Running => {
                ui.label(
                    egui::RichText::new(
                        "A scan for this project is running in another session. Refresh when it finishes.",
                    )
                    .color(TEXT_DIM),
                );
            }
            RunStatus::Cancelled | RunStatus::Failed => {
                let cancelled = run.status == RunStatus::Cancelled;
                ui.label(
                    egui::RichText::new(if cancelled { "Scan cancelled" } else { "Scan failed" })
                        .strong(),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        run.error_summary
                            .clone()
                            .unwrap_or_else(|| "No further detail is available.".to_string()),
                    )
                    .color(if cancelled { TEXT_DIM } else { RED }),
                );
                ui.label(
                    egui::RichText::new(
                        "Source workbooks were not modified. Start a new scan when you are ready.",
                    )
                    .small()
                    .color(TEXT_DIM),
                );
            }
            RunStatus::Completed | RunStatus::Partial => {
                let partial = run.status == RunStatus::Partial;
                if partial {
                    egui::Frame::new()
                        .fill(AMBER.gamma_multiply(0.12))
                        .stroke(stroke(1.0, AMBER.gamma_multiply(0.6)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("Partial scan results").color(AMBER));
                            ui.label(
                                egui::RichText::new(
                                    "Some workbooks or records could not be fully inspected. The counts below describe only what was actually scanned.",
                                )
                                .small()
                                .color(TEXT_DIM),
                            );
                        });
                    ui.add_space(8.0);
                }

                let report = self.report.clone();
                let error = self.report_error.clone();
                match report {
                    Some(report) => self.draw_report_body(ui, ctx, &report),
                    None => {
                        if let Some(error) = error {
                            ui.label(egui::RichText::new("Could not load the stored report").strong());
                            ui.label(egui::RichText::new(error).color(RED));
                            if ui.button("Retry").clicked() {
                                self.reload_report();
                            }
                        } else {
                            ui.label(
                                egui::RichText::new("The latest scan has not stored a report yet.")
                                    .color(TEXT_DIM),
                            );
                        }
                    }
                }
            }
        }
    }

    fn draw_active_scan(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, active: &ActiveScan) {
        let determinate = active.stage != "discovering_files" && active.files_seen > 0;
        let target = if determinate {
            (active.files_completed as f32 / active.files_seen as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Progress eases toward the latest count so updates feel smooth.
        let ratio = ctx.animate_value_with_time(egui::Id::new("scan-progress"), target, 0.2);

        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(scan_stage_label(&active.stage))
                            .strong()
                            .color(TEXT),
                    );
                    if !determinate {
                        ui.spinner();
                    }
                });
                ui.add_space(4.0);
                let bar = egui::ProgressBar::new(ratio).desired_height(6.0);
                ui.add(bar);
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(if determinate {
                        format!(
                            "Inspected {} of {} workbooks.",
                            format_count_usize(active.files_completed),
                            format_count_usize(active.files_seen)
                        )
                    } else {
                        "Walking the selected folder within the configured limits.".to_string()
                    })
                    .color(TEXT_DIM),
                );
                if let Some(file) = &active.current_file {
                    ui.label(
                        egui::RichText::new(file)
                            .small()
                            .color(TEXT_DIM)
                            .monospace(),
                    );
                }
                ui.add_space(6.0);
                let current = scan_stage_index(&active.stage).unwrap_or(0);
                for (index, stage) in SCAN_STAGES.iter().enumerate() {
                    let (color, state) = if index < current {
                        (ACCENT, "Done")
                    } else if index == current {
                        (TEXT, "In progress")
                    } else {
                        (TEXT_DIM, "Waiting")
                    };
                    ui.horizontal(|ui| {
                        ui.painter()
                            .circle_filled(egui::pos2(ui.cursor().left() + 4.0, ui.cursor().top() + 8.0), 3.0, color);
                        ui.label(egui::RichText::new(stage.label).color(color).small());
                        ui.label(egui::RichText::new(state).small().color(TEXT_DIM));
                    });
                }
                ui.add_space(8.0);
                let cancel = ui.add_enabled(
                    !active.cancel_requested,
                    egui::Button::new(if active.cancel_requested {
                        "Cancellation requested"
                    } else {
                        "Cancel scan"
                    }),
                );
                if cancel.clicked() {
                    self.cancel_scan();
                }
            });
    }

    fn draw_report_body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, report: &ScanReport) {
        let totals = &report.totals;
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Scan totals").strong());
                ui.add_space(2.0);
                egui::Grid::new("overview-totals")
                    .num_columns(2)
                    .spacing([24.0, 4.0])
                    .show(ui, |ui| {
                        metric(ui, "Workbooks in scope", &format_count_usize(totals.candidate_files));
                        metric(
                            ui,
                            "Parsed · partial · failed",
                            &format!(
                                "{} · {} · {}",
                                format_count_usize(totals.parsed_files),
                                format_count_usize(totals.partial_files),
                                format_count_usize(totals.failed_files)
                            ),
                        );
                        metric(
                            ui,
                            "Findings",
                            &format_count_usize(totals.findings_total),
                        );
                        metric(
                            ui,
                            "Formulas parsed",
                            &format!(
                                "{} ({} partial · {} unresolved)",
                                format_count_usize(totals.formulas_total),
                                format_count_usize(totals.formulas_partial),
                                format_count_usize(totals.formulas_unresolved)
                            ),
                        );
                        metric(
                            ui,
                            "Dependency graph",
                            &format!(
                                "{} nodes · {} edges{}",
                                format_count_usize(totals.graph_nodes),
                                format_count_usize(totals.graph_edges),
                                if totals.graph_truncated { " (truncated)" } else { "" }
                            ),
                        );
                    });
            });
        ui.add_space(10.0);

        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Findings by severity").strong());
                ui.add_space(4.0);
                let counts = &totals.findings_by_severity;
                let total: usize = counts.critical
                    + counts.high
                    + counts.medium
                    + counts.low
                    + counts.info;
                let run_id = self
                    .selected
                    .as_ref()
                    .and_then(|p| p.latest_run.as_ref())
                    .map(|run| run.id)
                    .unwrap_or(0);
                for (index, severity) in SEVERITIES.iter().enumerate() {
                    let count = match severity {
                        Severity::Critical => counts.critical,
                        Severity::High => counts.high,
                        Severity::Medium => counts.medium,
                        Severity::Low => counts.low,
                        Severity::Info => counts.info,
                    };
                    let share = if total > 0 {
                        count as f32 / total as f32
                    } else {
                        0.0
                    };
                    // Bars ease in per report so the shape is readable.
                    let anim = ctx.animate_value_with_time(
                        egui::Id::new(("sev-bar", run_id, index)),
                        share,
                        0.25,
                    );
                    ui.horizontal(|ui| {
                        ui.painter().circle_filled(
                            egui::pos2(ui.cursor().left() + 4.0, ui.cursor().top() + 9.0),
                            4.0,
                            severity_color(*severity),
                        );
                        ui.label(
                            egui::RichText::new(severity_label(*severity))
                                .size(13.0)
                                .color(TEXT),
                        );
                        let bar_rect = ui.allocate_exact_size(
                            egui::vec2(ui.available_width() - 48.0, 12.0),
                            egui::Sense::hover(),
                        ).0;
                        ui.painter().rect_filled(
                            bar_rect,
                            3,
                            BG_SUNK,
                        );
                        if anim > 0.001 {
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    bar_rect.left_top(),
                                    egui::vec2(bar_rect.width() * anim, bar_rect.height()),
                                ),
                                3,
                                severity_color(*severity),
                            );
                        }
                        ui.label(
                            egui::RichText::new(format_count_usize(count))
                                .size(13.0)
                                .color(if count > 0 { TEXT } else { TEXT_DIM }),
                        );
                    });
                    if count > 0 {
                        ui.label(
                            egui::RichText::new(severity_description(*severity))
                                .small()
                                .color(TEXT_DIM),
                        );
                    }
                }
                if total == 0 {
                    ui.label(
                        egui::RichText::new(
                            "No findings were recorded. A missing finding is not proof of safety.",
                        )
                        .small()
                        .color(TEXT_DIM),
                    );
                }
            });
        ui.add_space(10.0);

        // Next actions -------------------------------------------------------
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if totals.findings_total > 0 {
                    ui.label(egui::RichText::new("Review the recorded findings").strong());
                    ui.label(
                        egui::RichText::new(format!(
                            "{} findings were recorded for this scan. Each one includes evidence, limitations, and a suggested follow-up.",
                            format_count_usize(totals.findings_total)
                        ))
                        .color(TEXT_DIM),
                    );
                    if ui.button("Open findings").clicked() {
                        self.view = View::Findings;
                    }
                } else {
                    ui.label(egui::RichText::new("Explore the workbook inventory").strong());
                    ui.label(
                        egui::RichText::new(
                            "No findings were recorded. Review the workbooks you depend on.",
                        )
                        .color(TEXT_DIM),
                    );
                    if ui.button("Open workbooks").clicked() {
                        self.view = View::Workbooks;
                    }
                }
            });
    }

    // Shared gate for the three data views ------------------------------------

    /// Returns true when the stored report is available for rendering.
    fn report_gate(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(project) = self.selected.clone() else {
            ui.label(egui::RichText::new("No project selected").heading().color(TEXT));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Open or create a project, run a scan, then return here.")
                    .color(TEXT_DIM),
            );
            ui.add_space(12.0);
            if ui.button("Go to projects").clicked() {
                self.view = View::Projects;
            }
            return false;
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&project.name).strong().color(TEXT_DIM));
            ui.label(egui::RichText::new("·").color(TEXT_DIM));
            match (&self.report, &self.report_error) {
                (Some(_), _) => {}
                (None, Some(_)) => {
                    ui.label(egui::RichText::new("Stored report could not be loaded").color(RED));
                }
                (None, None) => {
                    ui.label(
                        egui::RichText::new(if project.latest_run.is_some() {
                            "The latest scan has not stored a report yet."
                        } else {
                            "This project has no scan results yet."
                        })
                        .color(TEXT_DIM),
                    );
                }
            }
        });
        match (&self.report, &self.report_error) {
            (Some(_), _) => true,
            (None, Some(error)) => {
                ui.label(egui::RichText::new(error).color(RED));
                if ui.button("Retry").clicked() {
                    self.reload_report();
                }
                false
            }
            (None, None) => {
                ui.add_space(4.0);
                if ui.button("Go to overview").clicked() {
                    self.view = View::Overview;
                }
                false
            }
        }
    }

    // Workbooks ---------------------------------------------------------------

    fn draw_workbooks(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Workbook inventory").heading().color(TEXT));
        ui.add_space(6.0);
        if !self.report_gate(ui) {
            return;
        }
        let Some(report) = self.report.clone() else {
            return;
        };

        struct WbRow {
            path: String,
            format: String,
            status: &'static str,
            status_color: egui::Color32,
            sheets: String,
            formulas: String,
            size: String,
        }
        let mut rows: Vec<WbRow> = report
            .files
            .iter()
            .map(|file| {
                let workbook = file.workbook.as_ref();
                WbRow {
                    path: file.relative_path.clone(),
                    format: source_format_label(file.format).to_string(),
                    status: file_status_label(file.status),
                    status_color: file_status_color(file.status),
                    sheets: workbook
                        .map(|w| format_count_usize(w.sheets.len()))
                        .unwrap_or_else(|| "-".to_string()),
                    formulas: workbook
                        .map(|w| format_count_usize(w.formula_count))
                        .unwrap_or_else(|| "-".to_string()),
                    size: format_bytes(Some(file.size_bytes)),
                }
            })
            .collect();
        for unsupported in &report.unsupported_files {
            rows.push(WbRow {
                path: unsupported.relative_path.clone(),
                format: if unsupported.extension.is_empty() {
                    "unknown".to_string()
                } else {
                    unsupported.extension.to_uppercase()
                },
                status: file_status_label(FileStatus::Unsupported),
                status_color: file_status_color(FileStatus::Unsupported),
                sheets: "-".to_string(),
                formulas: "-".to_string(),
                size: format_bytes(unsupported.size_bytes),
            });
        }
        rows.sort_by(|a, b| a.path.cmp(&b.path));

        ui.label(
            egui::RichText::new(format!(
                "{} workbooks recorded",
                format_count_usize(rows.len())
            ))
            .small()
            .color(TEXT_DIM),
        );
        ui.add_space(4.0);

        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let width = ui.available_width();
                let (path_w, other_w) = (width - 330.0, 76.0);
                table_header(
                    ui,
                    &[
                        ("Path", path_w),
                        ("Format", 60.0),
                        ("Status", 130.0),
                        ("Sheets", other_w),
                        ("Formulas", other_w),
                        ("Size", other_w),
                    ],
                );
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .id_salt("workbooks-rows")
                    .show_rows(ui, 24.0, rows.len(), |ui, range| {
                        for index in range {
                            let row = &rows[index];
                            ui.horizontal(|ui| {
                                cell(ui, row.path.clone(), path_w, TEXT);
                                cell(ui, row.format.clone(), 60.0, TEXT_DIM);
                                cell(ui, row.status.to_string(), 130.0, row.status_color);
                                cell(ui, row.sheets.clone(), other_w, TEXT);
                                cell(ui, row.formulas.clone(), other_w, TEXT);
                                cell(ui, row.size.clone(), other_w, TEXT);
                            });
                            ui.separator();
                        }
                    });
            });
    }

    // Findings ---------------------------------------------------------------

    fn draw_findings(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Findings").heading().color(TEXT));
        ui.add_space(6.0);
        if !self.report_gate(ui) {
            return;
        }
        let Some(report) = self.report.clone() else {
            return;
        };

        ui.label(
            egui::RichText::new(format!(
                "{} findings recorded",
                format_count_usize(report.findings.len())
            ))
            .small()
            .color(TEXT_DIM),
        );
        if report.findings.is_empty() {
            ui.label(
                egui::RichText::new("No findings were recorded for this scan.").color(TEXT_DIM),
            );
            return;
        }
        ui.add_space(4.0);

        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let width = ui.available_width();
                let (loc_w, rest_w) = (230.0, width - 480.0);
                table_header(
                    ui,
                    &[
                        ("Severity", 90.0),
                        ("Rule", 140.0),
                        ("Category", 110.0),
                        ("Location", loc_w),
                        ("Explanation", rest_w),
                    ],
                );
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .id_salt("findings-rows")
                    .show_rows(ui, 24.0, report.findings.len(), |ui, range| {
                        for index in range {
                            let finding = &report.findings[index];
                            let selected = self.selected_finding == Some(index);
                            let row = ui.allocate_rect(
                                egui::Rect::from_min_size(
                                    ui.cursor().left_top(),
                                    egui::vec2(width - 20.0, 22.0),
                                ),
                                egui::Sense::click(),
                            );
                            let rect = row.rect;
                            let bg = if selected {
                                BG_HOVER
                            } else if row.hovered() {
                                BG_CARD
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            if bg != egui::Color32::TRANSPARENT {
                                ui.painter().rect_filled(rect, 4, bg);
                            }
                            ui.painter().circle_filled(
                                egui::pos2(rect.left() + 8.0, rect.center().y),
                                4.0,
                                severity_color(finding.severity),
                            );
                            let painter = ui.painter();
                            painter.text(
                                egui::pos2(rect.left() + 20.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                severity_label(finding.severity),
                                egui::FontId::proportional(13.0),
                                severity_color(finding.severity),
                            );
                            painter.text(
                                egui::pos2(rect.left() + 110.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                &finding.rule_id,
                                egui::FontId::proportional(13.0),
                                TEXT,
                            );
                            painter.text(
                                egui::pos2(rect.left() + 250.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                category_label(finding.category),
                                egui::FontId::proportional(13.0),
                                TEXT_DIM,
                            );
                            painter.text(
                                egui::pos2(rect.left() + 360.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                format_location(finding.location.as_ref()),
                                egui::FontId::proportional(13.0),
                                TEXT_DIM,
                            );
                            painter.text(
                                egui::pos2(rect.left() + 590.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                &finding.explanation,
                                egui::FontId::proportional(13.0),
                                TEXT,
                            );
                            ui.advance_cursor_after_rect(rect);
                            if row.clicked() {
                                self.selected_finding = if selected { None } else { Some(index) };
                            }
                            ui.separator();
                        }
                    });
            });

        if let Some(index) = self.selected_finding
            && let Some(finding) = report.findings.get(index)
        {
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(BG_CARD)
                    .stroke(stroke(1.0, ACCENT.gamma_multiply(0.5)))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&finding.rule_id).strong().color(TEXT),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} · {} · {}",
                                    severity_label(finding.severity),
                                    category_label(finding.category),
                                    confidence_label(finding.confidence)
                                ))
                                .small()
                                .color(TEXT_DIM),
                            );
                        });
                        ui.label(
                            egui::RichText::new(format_location(finding.location.as_ref()))
                                .small()
                                .color(TEXT_DIM),
                        );
                        detail_line(ui, "Evidence", &finding.evidence);
                        detail_line(ui, "Explanation", &finding.explanation);
                        detail_line(ui, "Why it matters", &finding.why_it_matters);
                        detail_line(ui, "Recommendation", &finding.recommendation);
                        if !finding.limitations.is_empty() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Limitations: {}",
                                    finding.limitations.join("; ")
                                ))
                                .small()
                                .color(TEXT_DIM),
                            );
                        }
                    });
            }
    }

    // Dependencies -------------------------------------------------------------

    fn draw_dependencies(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Dependencies").heading().color(TEXT));
        ui.add_space(6.0);
        if !self.report_gate(ui) {
            return;
        }
        let Some(summary) = self.dependency.clone() else {
            ui.label(
                egui::RichText::new("No dependency table is available for this report.")
                    .color(TEXT_DIM),
            );
            return;
        };

        ui.label(
            egui::RichText::new(format!(
                "{} rows · {} formula-reference edges{}{}",
                format_count_usize(summary.rows.len()),
                format_count_usize(summary.formula_edges_total),
                if summary.truncated { " · table truncated" } else { "" },
                if summary.graph_truncated { " · graph truncated" } else { "" },
            ))
            .small()
            .color(TEXT_DIM),
        );
        ui.add_space(4.0);

        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let width = ui.available_width();
                let target_w = (width - 420.0).max(120.0);
                table_header(
                    ui,
                    &[
                        ("Source workbook", 170.0),
                        ("Source sheet", 110.0),
                        ("Target kind", 110.0),
                        ("Target", target_w),
                        ("Resolution", 90.0),
                        ("Refs", 50.0),
                    ],
                );
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .id_salt("dependencies-rows")
                    .show_rows(ui, 24.0, summary.rows.len(), |ui, range| {
                        for index in range {
                            let row = &summary.rows[index];
                            ui.horizontal(|ui| {
                                cell(ui, row.source_workbook.clone(), 170.0, TEXT);
                                cell(
                                    ui,
                                    row.source_sheet.clone().unwrap_or_else(|| "-".to_string()),
                                    110.0,
                                    TEXT_DIM,
                                );
                                cell(
                                    ui,
                                    dependency_target_kind_label(row.target_kind).to_string(),
                                    110.0,
                                    TEXT_DIM,
                                );
                                cell(ui, row.target_label.clone(), target_w, TEXT);
                                cell(
                                    ui,
                                    resolution_label(row.resolution).to_string(),
                                    90.0,
                                    resolution_color(row.resolution),
                                );
                                cell(
                                    ui,
                                    format_count_usize(row.reference_count),
                                    50.0,
                                    TEXT,
                                );
                            });
                            ui.separator();
                        }
                    });
            });
    }

    // Settings ---------------------------------------------------------------

    fn draw_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Settings").heading().color(TEXT));
        ui.add_space(8.0);

        let info = self.state.app_info();
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Storage").strong());
                ui.add_space(2.0);
                egui::Grid::new("settings-storage")
                    .num_columns(2)
                    .spacing([24.0, 4.0])
                    .show(ui, |ui| {
                        metric(ui, "App version", info.version);
                        metric(ui, "Database", &info.database_path);
                        metric(
                            ui,
                            "Status",
                            if info.database_ready {
                                "Ready (encrypted, local only)"
                            } else {
                                info.database_error.as_deref().unwrap_or("Unavailable")
                            },
                        );
                        metric(
                            ui,
                            "Database size",
                            &format_bytes(info.database_size_bytes),
                        );
                    });
                if let Some(error) = &info.database_error {
                    ui.label(egui::RichText::new(error).color(RED));
                }
            });
        ui.add_space(10.0);

        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Privacy").strong());
                ui.add_space(2.0);
                for line in [
                    "Scans read workbook structure only: raw formula text, VBA source code, cell values, and absolute paths are never stored or displayed.",
                    "Project names, folder paths, and scan results are stored only in the local encrypted database on this machine.",
                    "GridLoom makes no network connections. Nothing leaves this machine.",
                ] {
                    ui.label(egui::RichText::new(line).small().color(TEXT_DIM));
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(limits_sentence(&info))
                        .small()
                        .color(TEXT_DIM),
                );
            });
        ui.add_space(10.0);

        egui::Frame::new()
            .fill(RED.gamma_multiply(0.08))
            .stroke(stroke(1.0, RED.gamma_multiply(0.6)))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Danger zone").strong().color(RED));
                ui.add_space(2.0);
                match &self.selected {
                    Some(project) => {
                        ui.label(
                            egui::RichText::new(format!(
                                "Delete “{}” and its stored scan history. Workbook files on disk are not touched.",
                                project.name
                            ))
                            .small()
                            .color(TEXT_DIM),
                        );
                        ui.add_space(4.0);
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new("Delete project…").color(TEXT))
                                    .fill(RED.gamma_multiply(0.25)),
                            )
                            .clicked()
                        {
                            self.delete_target = Some(project.clone());
                            self.delete_error = None;
                        }
                    }
                    None => {
                        ui.label(
                            egui::RichText::new("Open a project to delete it here.")
                                .small()
                                .color(TEXT_DIM),
                        );
                    }
                }
            });
    }

    // Modals + toasts -----------------------------------------------------------

    fn draw_delete_modal(&mut self, ctx: &egui::Context) {
        let Some(target) = self.delete_target.clone() else {
            return;
        };
        #[derive(PartialEq)]
        enum Action {
            None,
            Cancel,
            Confirm,
        }
        let mut action = Action::None;
        let response = egui::Modal::new(egui::Id::new("delete-project-modal"))
            .backdrop_color(egui::Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(egui::RichText::new("Delete project").heading().color(TEXT));
                ui.add_space(4.0);
                ui.label(format!(
                    "Delete “{}” and its stored scan history?",
                    target.name
                ));
                ui.label(
                    egui::RichText::new(
                        "The workbook files on disk are not touched. This cannot be undone.",
                    )
                    .small()
                    .color(TEXT_DIM),
                );
                if let Some(error) = &self.delete_error {
                    ui.label(egui::RichText::new(error).color(RED));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        action = Action::Cancel;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Delete project").color(TEXT),
                            )
                            .fill(RED),
                        )
                        .clicked()
                    {
                        action = Action::Confirm;
                    }
                });
            });
        if action == Action::Confirm {
            self.confirm_delete();
        }
        if action != Action::None || response.should_close() {
            self.delete_target = None;
            self.delete_error = None;
        }
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        let now = now();
        self.toasts
            .retain(|toast| now.duration_since(toast.born) < TOAST_LIFETIME);
        if self.toasts.is_empty() {
            return;
        }
        let mut dismissed: Option<usize> = None;
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::CENTER_TOP, [0.0, 12.0])
            .order(egui::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                for (index, toast) in self.toasts.iter().enumerate() {
                    let tone_color = match toast.tone {
                        Tone::Ok => ACCENT,
                        Tone::Error => RED,
                    };
                    let response = egui::Frame::new()
                        .fill(BG_CARD)
                        .stroke(stroke(1.0, tone_color.gamma_multiply(0.7)))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.painter().circle_filled(
                                    ui.cursor().left_top() + egui::vec2(6.0, 10.0),
                                    4.0,
                                    tone_color,
                                );
                                ui.label(egui::RichText::new(&toast.message).color(TEXT));
                            })
                        })
                        .response
                        .interact(egui::Sense::click());
                    if response.clicked() {
                        dismissed = Some(index);
                    }
                    ui.add_space(6.0);
                }
            });
        if let Some(index) = dismissed {
            self.toasts.remove(index);
        }
    }
}

// Small drawing helpers ------------------------------------------------------

fn metric(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(egui::RichText::new(label).color(TEXT_DIM).small());
    ui.label(egui::RichText::new(value).color(TEXT));
    ui.end_row();
}

fn detail_line(ui: &mut egui::Ui, label: &str, text: &str) {
    if !text.is_empty() {
        ui.horizontal_top(|ui| {
            ui.label(
                egui::RichText::new(format!("{label}:"))
                    .small()
                    .color(TEXT_DIM),
            );
            ui.label(egui::RichText::new(text).small());
        });
    }
}

fn table_header(ui: &mut egui::Ui, columns: &[(&str, f32)]) {
    ui.horizontal(|ui| {
        for &(label, width) in columns {
            if width <= 0.0 {
                continue;
            }
            ui.add_sized(
                [width, 16.0],
                egui::Label::new(egui::RichText::new(label).small().color(TEXT_DIM)),
            );
        }
    });
    ui.separator();
}

fn cell(ui: &mut egui::Ui, text: String, width: f32, color: egui::Color32) {
    ui.add_sized(
        [width, 18.0],
        egui::Label::new(egui::RichText::new(text).size(13.0).color(color)).truncate(),
    );
}

fn project_meta(project: &ProjectSummary) -> String {
    match project.latest_run.as_ref() {
        Some(run) => {
            let totals = run.totals.as_ref();
            format!(
                "{} · {} · {} workbooks · {} findings",
                scan_status_label(run.status),
                format_timestamp(run.finished_at.or(Some(run.started_at))),
                totals
                    .map(|totals| format_count_usize(totals.candidate_files))
                    .unwrap_or_else(|| "-".to_string()),
                totals
                    .map(|totals| format_count_usize(totals.findings_total))
                    .unwrap_or_else(|| "-".to_string()),
            )
        }
        None => "Not scanned yet".to_string(),
    }
}

fn limits_sentence(info: &gridloom_app::AppInfo) -> String {
    let limits = &info.limits;
    format!(
        "Scans read at most {} workbooks ({} per file), walk {} folder levels and {} directory entries, and cap the dependency graph at {} edges.",
        format_count_usize(limits.max_files),
        format_bytes(Some(limits.max_file_bytes)),
        format_count_usize(limits.max_depth),
        format_count_usize(limits.max_entries),
        format_count_usize(limits.max_graph_edges),
    )
}

fn main() -> eframe::Result<()> {
    let events = Arc::new(EventQueue::default());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("GridLoom")
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([860.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "GridLoom",
        options,
        {
            let events = events.clone();
            Box::new(move |cc| {
                apply_theme(&cc.egui_ctx);
                events.set_context(cc.egui_ctx.clone());
                let mut app = GridLoomApp::new(initialize_default(), events);
                if app.database_ready()
                    && let Err(message) = app.refresh_projects()
                {
                    app.push_toast(message, Tone::Error);
                }
                Ok(Box::new(app))
            })
        },
    )
}
