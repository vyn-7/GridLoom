//! Native egui/eframe desktop shell for GridLoom.
//!
//! This executable owns the view model: every state transition is computed
//! here in Rust. Scan workers run on background threads in `gridloom-app` and
//! forward progress through the `EventSink` trait into the egui event loop;
//! no workbook content is ever executed, and source files are only read.
//!
//! Visual system: DESIGN.md. Dark ink workspace, one workbook-green accent
//! carried by the app mark.
//!
//! AI assistance: see `AI_USAGE.md`.

mod format;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use gridloom_app::{AppEvent, AppState, EventSink, ProjectSummary, initialize_default};
use gridloom_core::dependencies::{DependencySummary, summarize_dependencies};
use gridloom_core::domain::{FileStatus, Resolution, ScanReport, Severity};
use gridloom_core::persistence::RunStatus;

use format::{
    SCAN_STAGES, SEVERITIES, category_label, confidence_label, dependency_target_kind_label,
    file_status_label, format_bytes, format_count_usize, format_location, format_timestamp,
    resolution_label, scan_stage_index, scan_stage_label, scan_status_label, severity_label,
    source_format_label,
};

// DESIGN.md tokens: dark ink workspace, workbook green accent (fixed dark default).
const BG: egui::Color32 = egui::Color32::from_rgb(0x10, 0x14, 0x1A);
const BG_CARD: egui::Color32 = egui::Color32::from_rgb(0x16, 0x1C, 0x24);
const BG_SUNK: egui::Color32 = egui::Color32::from_rgb(0x0B, 0x0E, 0x13);
const BG_HOVER: egui::Color32 = egui::Color32::from_rgb(0x1B, 0x22, 0x2C);
const STROKE: egui::Color32 = egui::Color32::from_rgb(0x2A, 0x33, 0x40);
const STROKE_STRONG: egui::Color32 = egui::Color32::from_rgb(0x3B, 0x46, 0x55);
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xE6, 0xEC, 0xF3);
const TEXT_DIM: egui::Color32 = egui::Color32::from_rgb(0x8F, 0xA3, 0xB8);
const TEXT_SOFT: egui::Color32 = egui::Color32::from_rgb(0x7C, 0x8E, 0xA2);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(0x2E, 0x7D, 0x4F);
const ACCENT_HOVER: egui::Color32 = egui::Color32::from_rgb(0x26, 0x6A, 0x43);
const ACCENT_SOFT: egui::Color32 = egui::Color32::from_rgb(0x1B, 0x2B, 0x20);
const ACCENT_BORDER: egui::Color32 = egui::Color32::from_rgb(0x2E, 0x55, 0x38);
const ACCENT_INK: egui::Color32 = egui::Color32::from_rgb(0x7C, 0xCF, 0x9B);
const RAIL: egui::Color32 = egui::Color32::from_rgb(0x0C, 0x0F, 0x14);
const RAIL_RAISED: egui::Color32 = egui::Color32::from_rgb(0x15, 0x1A, 0x22);
const RAIL_ACTIVE: egui::Color32 = egui::Color32::from_rgb(0x1F, 0x62, 0x3D);
const RAIL_TEXT: egui::Color32 = egui::Color32::from_rgb(0xED, 0xF2, 0xF7);
const RAIL_MUTED: egui::Color32 = egui::Color32::from_rgb(0x8F, 0xA3, 0xB8);
const DANGER: egui::Color32 = egui::Color32::from_rgb(0xC7, 0x38, 0x40);
const DANGER_TEXT: egui::Color32 = egui::Color32::from_rgb(0xFF, 0xB3, 0xB6);
const DANGER_BG: egui::Color32 = egui::Color32::from_rgb(0x2B, 0x14, 0x16);
const WARNING_TEXT: egui::Color32 = egui::Color32::from_rgb(0xFF, 0xE0, 0x8B);
const WARNING_BG: egui::Color32 = egui::Color32::from_rgb(0x2B, 0x22, 0x0E);
const FOCUS: egui::Color32 = egui::Color32::from_rgb(0x6F, 0xBF, 0xE0);
// Scrim matches DESIGN.md: #0E1622 at 190 alpha over the dark workspace.
const fn modal_scrim() -> egui::Color32 {
    egui::Color32::from_rgba_premultiplied(0x0E, 0x16, 0x22, 190)
}

const TOAST_LIFETIME: Duration = Duration::from_secs(4);
const BTN_H: f32 = 28.0;
const LOADING_MIN: Duration = Duration::from_millis(1800);

fn stroke(width: f32, color: egui::Color32) -> egui::Stroke {
    egui::Stroke::new(width, color)
}

/// Mix two colors for hover/selection animation, alpha included, so buttons
/// with a transparent base fade from the page background instead of black.
fn mix(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch =
        |f: fn(egui::Color32) -> u8| (f(a) as f32 + (f(b) as f32 - f(a) as f32) * t).round() as u8;
    egui::Color32::from_rgba_unmultiplied(
        ch(|c| c.r()),
        ch(|c| c.g()),
        ch(|c| c.b()),
        ch(|c| c.a()),
    )
}

fn severity_color(severity: Severity) -> egui::Color32 {
    match severity {
        Severity::Critical => egui::Color32::from_rgb(0xF2, 0x66, 0x6B),
        Severity::High => egui::Color32::from_rgb(0xF7, 0x8D, 0x3A),
        Severity::Medium => egui::Color32::from_rgb(0xE3, 0xB3, 0x4D),
        Severity::Low => egui::Color32::from_rgb(0x7E, 0xB3, 0xE8),
        Severity::Info => TEXT_DIM,
    }
}

fn file_status_color(status: FileStatus) -> egui::Color32 {
    match status {
        FileStatus::Parsed => ACCENT_INK,
        FileStatus::Partial => egui::Color32::from_rgb(0xE3, 0xB3, 0x4D),
        FileStatus::Failed => egui::Color32::from_rgb(0xF2, 0x66, 0x6B),
        FileStatus::Skipped | FileStatus::Unsupported => TEXT_SOFT,
    }
}

fn run_status_color(status: RunStatus) -> egui::Color32 {
    match status {
        RunStatus::Running => egui::Color32::from_rgb(0x7E, 0xB3, 0xE8),
        RunStatus::Completed => ACCENT_INK,
        RunStatus::Partial => egui::Color32::from_rgb(0xE3, 0xB3, 0x4D),
        RunStatus::Cancelled => TEXT_SOFT,
        RunStatus::Failed => egui::Color32::from_rgb(0xF2, 0x66, 0x6B),
    }
}

fn resolution_color(resolution: Resolution) -> egui::Color32 {
    match resolution {
        Resolution::Resolved => ACCENT_INK,
        Resolution::Ambiguous => egui::Color32::from_rgb(0xE3, 0xB3, 0x4D),
        Resolution::Unresolved => egui::Color32::from_rgb(0xF2, 0x66, 0x6B),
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
        self.events
            .lock()
            .expect("event queue mutex")
            .push_back(event);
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
    Workbooks,
    Findings,
    Dependencies,
    Settings,
}

/// Tabs in top-bar order. The Overview is deliberately not a tab: it opens
/// with its project, which keeps the flow linear (open a project, see it).
const NAV_ITEMS: [(View, IconKind, &str); 5] = [
    (View::Projects, IconKind::Projects, "Projects"),
    (View::Workbooks, IconKind::Workbooks, "Workbooks"),
    (View::Findings, IconKind::Findings, "Findings"),
    (View::Dependencies, IconKind::Dependencies, "Dependencies"),
    (View::Settings, IconKind::Settings, "Settings"),
];

/// Simple geometric glyphs drawn with egui painter primitives.
fn draw_icon(painter: &egui::Painter, rect: egui::Rect, kind: IconKind, color: egui::Color32) {
    let c = rect.center();
    let u = rect.width().min(rect.height()) / 16.0;
    let stroke = stroke(1.4 * u.max(0.9), color);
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
                painter.circle_filled(knob, 2.3 * u, BG_SUNK);
                painter.circle_stroke(knob, 2.3 * u, stroke);
            }
        }
    }
}

/// The workbook-file mark from `assets/icon.svg`, drawn at any size.
fn draw_workbook_mark(painter: &egui::Painter, rect: egui::Rect) {
    let u = rect.width().min(rect.height());
    let green = egui::Color32::from_rgb(0x21, 0x73, 0x46);
    let fold = egui::Color32::from_rgb(0xA9, 0xD3, 0xBB);
    let tint = egui::Color32::from_rgb(0xEA, 0xF4, 0xEE);
    painter.rect_filled(rect, u * 0.19, green);
    let sheet = egui::Rect::from_min_max(
        rect.left_top() + egui::vec2(u * 0.225, u * 0.158),
        rect.left_top() + egui::vec2(u * 0.775, u * 0.842),
    );
    painter.rect_filled(sheet, u * 0.0375, egui::Color32::WHITE);
    let f = u * 0.1333;
    let tri = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2, fill: egui::Color32| {
        painter.add(egui::Shape::convex_polygon(
            vec![a, b, c],
            fill,
            egui::Stroke::NONE,
        ));
    };
    tri(
        sheet.right_top(),
        egui::pos2(sheet.right(), sheet.top() + f),
        egui::pos2(sheet.right() - f, sheet.top()),
        green,
    );
    tri(
        egui::pos2(sheet.right() - f, sheet.top()),
        egui::pos2(sheet.right() - f, sheet.top() + f),
        egui::pos2(sheet.right(), sheet.top() + f),
        fold,
    );
    let t_x0 = rect.left() + u * 0.279;
    let t_x1 = rect.left() + u * 0.6375;
    let t_y0 = rect.top() + u * 0.2375;
    let head_h = u * 0.0833;
    let row_h = u * 0.1083;
    let rows = 4usize;
    let bottom = t_y0 + head_h + row_h * rows as f32;
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(t_x0, t_y0), egui::pos2(t_x1, t_y0 + head_h)),
        egui::CornerRadius::ZERO,
        green,
    );
    for i in (1..rows).step_by(2) {
        let y = t_y0 + head_h + row_h * i as f32;
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(t_x0, y), egui::pos2(t_x1, y + row_h)),
            egui::CornerRadius::ZERO,
            tint,
        );
    }
    let gw = (u * 0.0146).max(1.0);
    for x in [0.398 * u + rect.left(), 0.5167 * u + rect.left()] {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x - gw / 2.0, t_y0),
                egui::pos2(x + gw / 2.0, bottom),
            ),
            egui::CornerRadius::ZERO,
            green,
        );
    }
    for i in 0..=rows {
        let y = t_y0 + head_h + row_h * i as f32;
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(t_x0, y - gw / 2.0),
                egui::pos2(t_x1, y + gw / 2.0),
            ),
            egui::CornerRadius::ZERO,
            green,
        );
    }
}

fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = BG;
    v.window_fill = BG_CARD;
    v.extreme_bg_color = BG_SUNK;
    v.faint_bg_color = BG_SUNK;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    v.selection.stroke = stroke(1.0, ACCENT_INK);
    v.window_stroke = stroke(1.0, STROKE);
    v.widgets.noninteractive.bg_stroke = stroke(1.0, STROKE);
    v.widgets.noninteractive.fg_stroke = stroke(1.0, TEXT_DIM);
    v.widgets.inactive.bg_fill = BG_CARD;
    // TextEdit glyphs paint with this stroke: keep it a visible ink color.
    v.widgets.inactive.fg_stroke = stroke(1.0, TEXT);
    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.fg_stroke = stroke(1.0, TEXT);
    v.widgets.active.bg_fill = BG_HOVER;
    v.widgets.active.fg_stroke = stroke(1.0, TEXT);
    v.widgets.open.bg_fill = ACCENT_SOFT;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 4.0);
    style.animation_time = 0.12;
    ctx.set_style(style);
}

fn app_icon() -> Option<egui::IconData> {
    let png = include_bytes!("../../../assets/icon.png");
    let img = image::load_from_memory(png).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        width: w,
        height: h,
        rgba: img.into_raw(),
    })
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
    wb_filter: String,
    finding_filter: Option<Severity>,
    finding_search: String,
    dep_filter: Option<Resolution>,
    loading_started: Option<Instant>,
    show_about: bool,
    guide_page: Option<usize>,
    flow_started: Instant,
    tour_until: Option<Instant>,
    welcome_done: bool,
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
            wb_filter: String::new(),
            finding_filter: None,
            finding_search: String::new(),
            dep_filter: None,
            loading_started: Some(Instant::now()),
            show_about: false,
            guide_page: None,
            flow_started: Instant::now(),
            tour_until: None,
            welcome_done: false,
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

    fn open_create_form(&mut self) {
        self.show_create_form = true;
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
                if self.guide_page == Some(1) {
                    self.guide_page = Some(2);
                }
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

        // Number keys switch views; Escape closes dialogs (Modal handles it).
        // Guards run before ctx.input because input() takes a write lock:
        // nesting ctx.memory inside it deadlocks.
        let typing = ctx.memory(|m| m.focused().is_some());
        let dialog_open =
            self.delete_target.is_some() || self.show_about || self.guide_page.is_some();
        let key_view = if typing || dialog_open {
            None
        } else {
            ctx.input(|i| {
                let visible: Vec<View> = NAV_ITEMS
                    .into_iter()
                    .filter(|(view, _, _)| {
                        matches!(view, View::Projects | View::Settings) || self.selected.is_some()
                    })
                    .map(|(view, _, _)| view)
                    .collect();
                for (index, view) in visible.iter().enumerate() {
                    let key = match index {
                        0 => egui::Key::Num1,
                        1 => egui::Key::Num2,
                        2 => egui::Key::Num3,
                        3 => egui::Key::Num4,
                        _ => egui::Key::Num5,
                    };
                    if i.key_pressed(key) {
                        return Some(*view);
                    }
                }
                None
            })
        };
        if let Some(view) = key_view {
            self.view = view;
        }

        if let Some(started) = self.loading_started {
            let elapsed = now().duration_since(started);
            if elapsed >= LOADING_MIN {
                // Dismiss now: fall through and draw the real UI this frame, so
                // the loop keeps painting instead of sleeping on a stale screen.
                self.loading_started = None;
            } else {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(BG)
                            .inner_margin(egui::Margin::same(16)),
                    )
                    .show(ctx, |ui| self.draw_loading(ui, elapsed));
                ctx.request_repaint_after(Duration::from_millis(16));
                self.draw_delete_modal(ctx);
                self.draw_toasts(ctx);
                return;
            }
        }

        if !self.welcome_done && self.projects.is_empty() {
            self.draw_welcome(ctx);
            self.draw_delete_modal(ctx);
            self.draw_about_modal(ctx);
            self.draw_guide_card(ctx);
            self.draw_toasts(ctx);
            return;
        }

        egui::TopBottomPanel::top("topbar")
            .exact_height(46.0)
            .frame(
                egui::Frame::new()
                    .fill(RAIL)
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| self.draw_topbar(ui));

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
        self.draw_about_modal(ctx);
        self.draw_guide_card(ctx);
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
    // Top command bar ---------------------------------------------------------

    /// Horizontal command bar: brand, view tabs, Guide and About. Replaces the
    /// former left rail so content gets the full window width.
    fn draw_topbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(2.0);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            draw_workbook_mark(ui.painter(), rect);
            ui.label(
                egui::RichText::new("GridLoom")
                    .strong()
                    .size(14.0)
                    .color(RAIL_TEXT),
            );
            // Hairline separator between the brand and the tabs.
            let sep_top = ui.cursor().top() + 6.0;
            ui.painter().line_segment(
                [
                    egui::pos2(ui.cursor().left() + 6.0, sep_top),
                    egui::pos2(ui.cursor().left() + 6.0, sep_top + 22.0),
                ],
                stroke(1.0, STROKE),
            );
            ui.add_space(18.0);

            let findings_count = self
                .report
                .as_ref()
                .map(|report| report.totals.findings_total);
            let workbooks_count = self
                .report
                .as_ref()
                .map(|report| report.files.len() + report.unsupported_files.len());
            let mut projects_tab = egui::Rect::NOTHING;
            let mut findings_tab = egui::Rect::NOTHING;
            for (view, icon, label) in NAV_ITEMS.into_iter() {
                let count = match view {
                    View::Findings => findings_count,
                    View::Workbooks => workbooks_count,
                    _ => None,
                };
                let blocked = matches!(
                    view,
                    View::Overview | View::Workbooks | View::Findings | View::Dependencies
                ) && self.selected.is_none();
                let (clicked, tab_rect) = self.nav_tab(
                    ui,
                    icon,
                    label,
                    self.view == view,
                    count.filter(|c| *c > 0),
                    blocked,
                );
                if view == View::Projects {
                    projects_tab = tab_rect;
                }
                if view == View::Findings {
                    findings_tab = tab_rect;
                }
                if clicked {
                    self.view = view;
                    if self.guide_page == Some(0) && view == View::Projects {
                        self.guide_page = Some(1);
                    } else if self.guide_page == Some(3) && view == View::Findings {
                        self.guide_page = None;
                    }
                }
                ui.add_space(2.0);
            }
            let guide = self.guide_page;
            let elapsed = now().duration_since(self.flow_started).as_secs_f32();
            if guide == Some(0) {
                pulse_ring(ui, projects_tab, "Projects tab", elapsed);
            } else if guide == Some(3) {
                pulse_ring(ui, findings_tab, "Findings tab", elapsed);
            }
            // Where-to-click guidance: pulse the Projects tab while no project
            // is open, or while a guided tour step asks for it.
            let touring = self.tour_until.is_some_and(|until| now() < until);
            if self.selected.is_none() || touring {
                let elapsed = now().duration_since(self.flow_started).as_secs_f32();
                pulse_ring(ui, projects_tab, "open or create a project", elapsed);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "About", Btn::Quiet).clicked() {
                    self.show_about = true;
                }
                if button(ui, "Guide", Btn::Quiet).clicked() {
                    self.guide_page = Some(0);
                }
            });
        });
    }

    /// Animated top-bar tab: hover and selection ease over ~150ms. Blocked
    /// tabs (no project open) stay dim, ignore clicks, and explain themselves
    /// on hover so the app reads as a flow, not a free-for-all.
    fn nav_tab(
        &mut self,
        ui: &mut egui::Ui,
        icon: IconKind,
        label: &str,
        selected: bool,
        count: Option<usize>,
        blocked: bool,
    ) -> (bool, egui::Rect) {
        let id = ui.id().with(("tab", label));
        // Measure the label first so the tab sizes to icon, text, and badge.
        let text_color_base = mix(RAIL_MUTED, RAIL_TEXT, 0.0);
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(12.5),
            text_color_base,
        );
        let badge_w = if count.is_some() { 8.0 + 24.0 } else { 0.0 };
        let width = 8.0 + 16.0 + 6.0 + galley.size().x + badge_w;
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, 46.0), egui::Sense::click());
        let hover = (response.hovered() || response.has_focus()) && !blocked;
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(id.with("hover"), hover, 0.10);
        let sel_t = if blocked {
            0.0
        } else {
            ui.ctx()
                .animate_bool_with_time(id.with("sel"), selected, 0.15)
        };

        // Selected tabs get a green fill; hovered ones a raised ink. The
        // underline is the second, non-color signal.
        if hover_t > 0.01 || sel_t > 0.01 {
            let target = if selected { RAIL_ACTIVE } else { RAIL_RAISED };
            let bg = mix(RAIL, target, hover_t.max(sel_t));
            ui.painter().rect_filled(rect, 6, bg);
        }
        if selected && !blocked {
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 10.0, rect.bottom() - 2.0),
                    egui::vec2((rect.width() - 20.0) * sel_t, 2.0),
                ),
                1,
                ACCENT_INK,
            );
        }

        // Icon, text, and badge share the measured row from the top of the tab.
        let base = if blocked { TEXT_SOFT } else { RAIL_MUTED };
        let text_color = if blocked {
            mix(RAIL_TEXT, base, 0.55)
        } else {
            mix(RAIL_MUTED, RAIL_TEXT, sel_t.max(hover_t * 0.6))
        };
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(12.5),
            text_color,
        );
        let row = rect;

        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(row.left() + 8.0, rect.center().y),
            egui::vec2(16.0, 16.0),
        );
        let icon_color = if blocked {
            mix(RAIL_MUTED, TEXT_SOFT, 0.5)
        } else {
            mix(RAIL_MUTED, RAIL_TEXT, sel_t.max(hover_t * 0.5))
        };
        draw_icon(ui.painter(), icon_rect, icon, icon_color);
        ui.painter().galley(
            egui::pos2(row.left() + 22.0, rect.center().y - galley.size().y / 2.0),
            galley,
            text_color,
        );
        if let Some(count) = count.filter(|_| !blocked) {
            let text = format_count_usize(count);
            let g = ui
                .painter()
                .layout_no_wrap(text, egui::FontId::proportional(10.5), RAIL_TEXT);
            let badge = egui::Rect::from_center_size(
                egui::pos2(row.right() - 16.0, rect.center().y),
                g.size() + egui::vec2(12.0, 2.0),
            );
            ui.painter().rect_filled(badge, 7, RAIL_ACTIVE);
            ui.painter()
                .galley(badge.center() - g.size() / 2.0, g, RAIL_TEXT);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                8,
                stroke(2.0, FOCUS),
                egui::StrokeKind::Outside,
            );
        }
        let hover_text = if blocked {
            format!("Open a project first to use {}", label)
        } else {
            format!("Open {}", label)
        };
        (
            !blocked && response.on_hover_text(hover_text).clicked(),
            rect,
        )
    }
}

// Shared widgets ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Btn {
    Primary,
    Secondary,
    Quiet,
    Danger,
    QuietDanger,
}

fn button(ui: &mut egui::Ui, label: &str, kind: Btn) -> egui::Response {
    button_sized(ui, label, kind, 0.0)
}

fn button_sized(ui: &mut egui::Ui, label: &str, kind: Btn, min_width: f32) -> egui::Response {
    button_impl(ui, label, kind, min_width, true)
}

fn button_disabled(ui: &mut egui::Ui, label: &str, kind: Btn) -> egui::Response {
    button_impl(ui, label, kind, 0.0, false)
}

fn button_impl(
    ui: &mut egui::Ui,
    label: &str,
    kind: Btn,
    min_width: f32,
    enabled: bool,
) -> egui::Response {
    let color = match kind {
        Btn::Primary | Btn::Danger => egui::Color32::WHITE,
        Btn::Secondary => TEXT,
        Btn::Quiet => TEXT_DIM,
        Btn::QuietDanger => DANGER_TEXT,
    };
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), egui::FontId::proportional(12.5), color);
    let pad = egui::vec2(12.0, 5.0);
    let size = egui::vec2(
        (galley.size().x + pad.x * 2.0).max(min_width),
        BTN_H.max(galley.size().y + pad.y * 2.0),
    );
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let (base, hover, pressed) = match kind {
            Btn::Primary => (ACCENT, ACCENT_HOVER, ACCENT_HOVER),
            Btn::Secondary => (BG_CARD, BG_HOVER, BG_SUNK),
            Btn::Quiet => (egui::Color32::TRANSPARENT, BG_HOVER, BG_SUNK),
            Btn::Danger => (
                DANGER,
                egui::Color32::from_rgb(0x8A, 0x1F, 0x1F),
                egui::Color32::from_rgb(0x7A, 0x15, 0x15),
            ),
            Btn::QuietDanger => (egui::Color32::TRANSPARENT, DANGER_BG, DANGER_BG),
        };
        let hover_t = ui.ctx().animate_bool_with_time(
            response.id.with("hover"),
            response.hovered() && ui.is_enabled(),
            0.10,
        );
        let press_t = ui.ctx().animate_bool_with_time(
            response.id.with("press"),
            response.is_pointer_button_down_on() && ui.is_enabled(),
            0.06,
        );
        let fill = if ui.is_enabled() {
            mix(mix(base, hover, hover_t), pressed, press_t)
        } else {
            BG_SUNK
        };
        let text_color = if ui.is_enabled() { color } else { TEXT_SOFT };
        let painter = ui.painter();
        painter.rect_filled(rect, 6, fill);
        if !matches!(kind, Btn::Primary | Btn::Danger | Btn::Quiet) {
            painter.rect_stroke(
                rect,
                6,
                stroke(1.0, STROKE_STRONG),
                egui::StrokeKind::Inside,
            );
        }
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(12.5),
            text_color,
        );
        if response.has_focus() {
            painter.rect_stroke(
                rect.expand(2.0),
                8,
                stroke(2.0, FOCUS),
                egui::StrokeKind::Outside,
            );
        }
        response
    })
    .inner
}

/// A toggleable filter chip with a real count.
fn chip(ui: &mut egui::Ui, label: &str, count: usize, selected: bool) -> egui::Response {
    let text = if count > 0 || selected {
        format!("{label} {count}")
    } else {
        label.to_owned()
    };
    let galley = ui.painter().layout_no_wrap(
        text.clone(),
        egui::FontId::proportional(11.5),
        if selected { ACCENT_INK } else { TEXT_DIM },
    );
    let size = egui::vec2(galley.size().x + 20.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.10);
    let fill = if selected {
        ACCENT_SOFT
    } else {
        mix(BG_CARD, BG_HOVER, hover_t)
    };
    let line = if selected { ACCENT_BORDER } else { STROKE };
    let painter = ui.painter();
    painter.rect_filled(rect, 6, fill);
    painter.rect_stroke(rect, 6, stroke(1.0, line), egui::StrokeKind::Inside);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(11.5),
        if selected { ACCENT_INK } else { TEXT_DIM },
    );
    response
}

fn page_header(ui: &mut egui::Ui, title: &str, actions: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).strong().size(15.0).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
    });
    ui.add_space(6.0);
}

fn card(ui: &mut egui::Ui, margin: egui::Margin, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(stroke(1.0, STROKE))
        .corner_radius(8)
        .inner_margin(margin)
        .show(ui, add);
}

fn stat_tile(
    ui: &mut egui::Ui,
    width: f32,
    value: &str,
    sub: &str,
    label: &str,
    go: Option<View>,
) -> bool {
    let mut tile = egui::Rect::NOTHING;
    card(ui, egui::Margin::symmetric(12, 9), |ui| {
        ui.set_width(width);
        ui.label(egui::RichText::new(value).strong().size(16.0).color(TEXT));
        if !sub.is_empty() {
            ui.label(egui::RichText::new(sub).size(10.5).color(TEXT_SOFT));
        }
        ui.label(egui::RichText::new(label).size(10.5).color(TEXT_DIM));
        tile = ui.min_rect();
    });
    if go.is_none() {
        return false;
    }
    let response = ui.interact(tile, egui::Id::new(("tile", label)), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(tile, 8, egui::Color32::from_black_alpha(14));
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.clicked()
}

/// A pulsing "click here" ring around a widget, shown only while the flow
/// needs the user's attention (no project open, or an active guided step).
/// It repaints itself until it stops being drawn.
fn pulse_ring(ui: &mut egui::Ui, rect: egui::Rect, label: &str, elapsed: f32) {
    let phase = (elapsed * 2.6).sin();
    let grow = 5.0 + phase * 3.0;
    let ring = rect.expand(grow);
    let alpha = ((phase + 1.0) / 2.0).mul_add(0.55, 0.35);
    ui.painter().rect_stroke(
        ring,
        10,
        stroke(2.0, ACCENT_INK.gamma_multiply(alpha)),
        egui::StrokeKind::Outside,
    );
    // Label pill under the ring (above if it would leave the window).
    let galley = ui.painter().layout_no_wrap(
        format!("Click here · {}", label),
        egui::FontId::proportional(11.0),
        egui::Color32::WHITE,
    );
    let pill_w = galley.size().x + 20.0;
    let pill_h = galley.size().y + 10.0;
    let below = ring.bottom() + 34.0 < ui.available_height() + 30.0;
    let pill = egui::Rect::from_center_size(
        egui::pos2(
            rect.center()
                .x
                .clamp(pill_w / 2.0 + 4.0, ui.available_width() - pill_w / 2.0),
            if below {
                ring.bottom() + pill_h
            } else {
                ring.top() - pill_h
            },
        ),
        egui::vec2(pill_w, pill_h),
    );
    ui.painter().rect_filled(pill, pill_h / 2.0, ACCENT);
    ui.painter().galley(
        pill.center() - galley.size() / 2.0,
        galley,
        egui::Color32::WHITE,
    );
    ui.ctx().request_repaint_after(Duration::from_millis(33));
}

/// A status dot that properly advances the cursor, so a following label never
/// lands on top of it.
fn status_dot(ui: &mut egui::Ui, color: egui::Color32, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(radius * 2.0 + 8.0, radius * 2.0 + 8.0),
        egui::Sense::hover(),
    );
    ui.painter().circle_filled(rect.center(), radius, color);
}

fn detail_line(ui: &mut egui::Ui, label: &str, text: &str) {
    if !text.is_empty() {
        ui.horizontal_top(|ui| {
            ui.label(
                egui::RichText::new(format!("{label}:"))
                    .strong()
                    .size(11.5)
                    .color(TEXT_DIM),
            );
            ui.label(egui::RichText::new(text).size(12.0).color(TEXT));
        });
    }
}

impl GridLoomApp {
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

        page_header(ui, "Projects", |ui| {
            let resp = button(ui, "New project", Btn::Primary);
            if resp.clicked() {
                self.open_create_form();
                if self.guide_page == Some(0) {
                    self.guide_page = Some(1);
                }
            }
        });

        if self.projects.is_empty() {
            ui.label(
                egui::RichText::new("No projects yet. Add one to start scanning.").color(TEXT_DIM),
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
        card(ui, egui::Margin::symmetric(12, 10), |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let dot_color = project
                    .latest_run
                    .as_ref()
                    .map(|run| run_status_color(run.status))
                    .unwrap_or(STROKE_STRONG);
                status_dot(ui, dot_color, 4.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&project.name).strong().size(13.5));
                    ui.label(
                        egui::RichText::new(&project.root_path)
                            .small()
                            .monospace()
                            .color(TEXT_SOFT),
                    );
                    ui.label(egui::RichText::new(project_meta(project)).small().color(
                        if self.is_scanning(project.id) {
                            egui::Color32::from_rgb(0x7E, 0xB3, 0xE8)
                        } else {
                            TEXT_DIM
                        },
                    ));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Delete", Btn::QuietDanger).clicked() {
                        self.delete_target = Some(project.clone());
                        self.delete_error = None;
                    }
                    if button(ui, "Open", Btn::Secondary).clicked() {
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
            .stroke(stroke(1.0, ACCENT_BORDER))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("New project").strong().size(13.5));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Name").color(TEXT_DIM));
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.form_name)
                            .desired_width(300.0)
                            .hint_text("For example, Q3 budget workbooks"),
                    );
                    if response.changed() {
                        self.form_error = None;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Folder").color(TEXT_DIM));
                    if self.form_root.is_empty() {
                        if button(ui, "Choose folder", Btn::Secondary).clicked()
                            && let Some(folder) = rfd::FileDialog::new()
                                .set_title("Choose the workbook folder")
                                .pick_folder()
                        {
                            self.form_root = folder.to_string_lossy().into_owned();
                            self.form_error = None;
                        }
                    } else {
                        ui.label(
                            egui::RichText::new(&self.form_root)
                                .small()
                                .monospace()
                                .color(TEXT_DIM),
                        );
                        if button(ui, "Change", Btn::Quiet).clicked()
                            && let Some(folder) = rfd::FileDialog::new()
                                .set_title("Choose the workbook folder")
                                .pick_folder()
                        {
                            self.form_root = folder.to_string_lossy().into_owned();
                            self.form_error = None;
                        }
                    }
                });
                if let Some(error) = &self.form_error {
                    ui.label(egui::RichText::new(error).color(DANGER));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let create = button(ui, "Create project", Btn::Primary);
                        if self.guide_page == Some(1) {
                            let elapsed = now().duration_since(self.flow_started).as_secs_f32();
                            pulse_ring(ui, create.rect, "Create project button", elapsed);
                        }
                        if create.clicked() {
                            self.submit_create();
                        }
                        ui.add_space(8.0);
                        if button(ui, "Cancel", Btn::Quiet).clicked() {
                            self.close_create_form();
                        }
                    });
                });
            });
    }

    fn draw_hero(&mut self, ui: &mut egui::Ui) {
        let centered_row = |ui: &mut egui::Ui, width: f32, add: &dyn Fn(&mut egui::Ui)| {
            ui.allocate_ui_with_layout(
                egui::vec2(width, 36.0),
                egui::Layout::left_to_right(egui::Align::Center),
                add,
            );
        };
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.10);
            centered_row(ui, 64.0, &|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(64.0, 64.0), egui::Sense::hover());
                draw_workbook_mark(ui.painter(), rect);
            });
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("Inspect workbooks without running them.")
                    .strong()
                    .size(17.0)
                    .color(TEXT),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("A local reviewer for Excel workbook structure.")
                    .size(12.5)
                    .color(TEXT_DIM),
            );
            ui.add_space(22.0);
            for (index, step) in [
                "Choose a folder of .xlsx or .xlsm workbooks.",
                "Scan reads structure only; files are never modified.",
                "Review findings, formulas, and dependencies.",
            ]
            .into_iter()
            .enumerate()
            {
                centered_row(ui, 470.0, &|ui| {
                    let center = ui.cursor().left_top() + egui::vec2(10.0, 18.0);
                    ui.painter().circle_filled(center, 9.0, ACCENT);
                    ui.painter().text(
                        center,
                        egui::Align2::CENTER_CENTER,
                        format!("{}", index + 1),
                        egui::FontId::proportional(10.5),
                        egui::Color32::WHITE,
                    );
                    ui.add_space(26.0);
                    ui.label(egui::RichText::new(step).size(12.5).color(TEXT));
                });
                ui.add_space(4.0);
            }
            ui.add_space(20.0);
            let cta = button_sized(ui, "Add your first project", Btn::Primary, 220.0);
            pulse_ring(
                ui,
                cta.rect,
                "start here",
                now().duration_since(self.flow_started).as_secs_f32(),
            );
            if cta.clicked() {
                self.open_create_form();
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
            self.no_project_state(ui);
            return;
        };

        let scanning = self.is_scanning(project.id);
        let latest = project.latest_run.clone();
        let database_ready = self.database_ready();
        let scanning_active = scanning;
        page_header(ui, &project.name, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let scan_label = if scanning_active {
                    "Scanning"
                } else if latest.is_some() {
                    "Scan again"
                } else {
                    "Run scan"
                };
                let scan_enabled = !scanning_active && database_ready;
                let scan_button = button_impl(
                    ui,
                    scan_label,
                    if scanning_active {
                        Btn::Quiet
                    } else {
                        Btn::Primary
                    },
                    0.0,
                    scan_enabled,
                );
                if scan_enabled && scan_button.clicked() {
                    self.start_scan();
                    if self.guide_page == Some(2) {
                        self.guide_page = Some(3);
                    }
                }
                if self.guide_page == Some(2) {
                    let elapsed = now().duration_since(self.flow_started).as_secs_f32();
                    pulse_ring(ui, scan_button.rect, "Run scan button", elapsed);
                }
                ui.add_space(8.0);
                if button(ui, "Refresh", Btn::Quiet).clicked() {
                    self.refresh_selected();
                    self.reload_report();
                    if let Err(message) = self.refresh_projects() {
                        self.push_toast(message, Tone::Error);
                    }
                }
            });
        });
        ui.label(
            egui::RichText::new(&project.root_path)
                .small()
                .monospace()
                .color(TEXT_SOFT),
        );
        ui.add_space(8.0);

        if scanning {
            if let Some(active) = self.active.clone() {
                self.draw_active_scan(ui, ctx, &active);
            }
            return;
        }

        let Some(run) = latest else {
            card(ui, egui::Margin::same(12), |ui| {
                ui.label(egui::RichText::new("No scans yet").strong());
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Scans read workbook structure only and never modify your files.",
                    )
                    .small()
                    .color(TEXT_DIM),
                );
            });
            return;
        };

        ui.horizontal(|ui| {
            status_dot(ui, run_status_color(run.status), 5.0);
            ui.label(
                egui::RichText::new(scan_status_label(run.status))
                    .color(run_status_color(run.status)),
            );
            ui.label(
                egui::RichText::new(format!(
                    "run #{} · {}",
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
                egui::Frame::new()
                    .fill(if cancelled { BG_SUNK } else { DANGER_BG })
                    .stroke(stroke(1.0, if cancelled { STROKE } else { DANGER }))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(if cancelled { "Scan cancelled" } else { "Scan failed" })
                                .strong()
                                .color(if cancelled { TEXT_DIM } else { DANGER_TEXT }),
                        );
                        ui.add_space(2.0);
                        if !cancelled {
                            ui.label(
                                egui::RichText::new(
                                    run.error_summary
                                        .clone()
                                        .unwrap_or_else(|| "No further detail is available.".to_string()),
                                )
                                .small()
                                .color(DANGER_TEXT),
                            );
                        }
                        ui.label(
                            egui::RichText::new(
                                "Source workbooks were not modified. Start a new scan when you are ready.",
                            )
                            .small()
                            .color(TEXT_DIM),
                        );
                    });
            }
            RunStatus::Completed | RunStatus::Partial => {
                let partial = run.status == RunStatus::Partial;
                if partial {
                    egui::Frame::new()
                        .fill(WARNING_BG)
                        .stroke(stroke(1.0, WARNING_TEXT))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("Partial scan results").color(WARNING_TEXT),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "Some workbooks could not be fully inspected. Counts cover only what was scanned.",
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
                    Some(report) => self.draw_report_body(ui, &report),
                    None => {
                        if let Some(error) = error {
                            ui.label(
                                egui::RichText::new("Could not load the stored report").strong(),
                            );
                            ui.label(egui::RichText::new(error).color(DANGER));
                            if button(ui, "Retry", Btn::Secondary).clicked() {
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

    fn no_project_state(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new("No project selected")
                .strong()
                .color(TEXT),
        );
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new("Open or create a project, run a scan, then return here.")
                .color(TEXT_DIM),
        );
        ui.add_space(12.0);
        if button(ui, "Go to projects", Btn::Secondary).clicked() {
            self.view = View::Projects;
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

        card(ui, egui::Margin::same(14), |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(scan_stage_label(&active.stage))
                        .strong()
                        .size(13.5)
                        .color(TEXT),
                );
                if !determinate {
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if active.cancel_requested {
                        button_disabled(ui, "Cancelling", Btn::QuietDanger);
                    } else if button(ui, "Cancel scan", Btn::QuietDanger).clicked() {
                        self.cancel_scan();
                    }
                    if determinate {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} / {} workbooks",
                                format_count_usize(active.files_completed),
                                format_count_usize(active.files_seen)
                            ))
                            .small()
                            .color(TEXT_DIM),
                        );
                    }
                });
            });
            ui.add_space(6.0);
            ui.add(
                egui::ProgressBar::new(ratio)
                    .desired_height(6.0)
                    .fill(ACCENT),
            );
            if let Some(file) = &active.current_file {
                ui.label(
                    egui::RichText::new(file)
                        .small()
                        .monospace()
                        .color(TEXT_SOFT),
                );
            }
            ui.add_space(10.0);
            let current = scan_stage_index(&active.stage).unwrap_or(0);
            ui.horizontal(|ui| {
                for (index, stage) in SCAN_STAGES.iter().enumerate() {
                    if index > 0 {
                        let y = ui.cursor().center().y;
                        let x0 = ui.cursor().left();
                        ui.painter().line_segment(
                            [egui::pos2(x0, y), egui::pos2(x0 + 12.0, y)],
                            stroke(
                                2.0,
                                if index <= current {
                                    ACCENT
                                } else {
                                    STROKE_STRONG
                                },
                            ),
                        );
                        ui.add_space(16.0);
                    }
                    let cy = ui.cursor().center().y;
                    let cx = ui.cursor().left() + 5.0;
                    if index <= current {
                        ui.painter().circle_filled(egui::pos2(cx, cy), 5.0, ACCENT);
                    } else {
                        ui.painter().circle_filled(egui::pos2(cx, cy), 5.0, BG_SUNK);
                        ui.painter().circle_stroke(
                            egui::pos2(cx, cy),
                            5.0,
                            stroke(1.5, STROKE_STRONG),
                        );
                    }
                    ui.add_space(14.0);
                    let mut label = egui::RichText::new(stage.label)
                        .size(11.0)
                        .color(if index <= current { TEXT } else { TEXT_SOFT });
                    if index == current {
                        label = label.strong();
                    }
                    ui.label(label);
                }
            });
        });
    }

    fn draw_report_body(&mut self, ui: &mut egui::Ui, report: &ScanReport) {
        let totals = &report.totals;
        let gap = 8.0;
        // Card inner margins (12 left + 12 right) count toward the row width,
        // so subtract them or the fifth tile runs past the window edge.
        let tile_w = ((ui.available_width() - gap * 4.0) / 5.0 - 24.0).max(84.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if stat_tile(
                ui,
                tile_w,
                &format_count_usize(totals.candidate_files),
                "",
                "Workbooks",
                Some(View::Workbooks),
            ) {
                self.view = View::Workbooks;
            }
            let parsed_sub = if totals.partial_files + totals.failed_files > 0 {
                format!(
                    "{} partial · {} failed",
                    format_count_usize(totals.partial_files),
                    format_count_usize(totals.failed_files)
                )
            } else {
                String::new()
            };
            if stat_tile(
                ui,
                tile_w,
                &format_count_usize(totals.parsed_files),
                &parsed_sub,
                "Parsed",
                None,
            ) {
                self.view = View::Workbooks;
            }
            if stat_tile(
                ui,
                tile_w,
                &format_count_usize(totals.findings_total),
                "",
                "Findings",
                Some(View::Findings),
            ) {
                self.view = View::Findings;
            }
            let formula_sub = if totals.formulas_partial + totals.formulas_unresolved > 0 {
                format!(
                    "{} partial · {} unresolved",
                    format_count_usize(totals.formulas_partial),
                    format_count_usize(totals.formulas_unresolved)
                )
            } else {
                String::new()
            };
            if stat_tile(
                ui,
                tile_w,
                &format_count_usize(totals.formulas_total),
                &formula_sub,
                "Formulas",
                None,
            ) {
                self.view = View::Findings;
            }
            let graph_sub = format!(
                "{} nodes{}",
                format_count_usize(totals.graph_nodes),
                if totals.graph_truncated {
                    " · truncated"
                } else {
                    ""
                }
            );
            if stat_tile(
                ui,
                tile_w,
                &format_count_usize(totals.graph_edges),
                &graph_sub,
                "Graph edges",
                Some(View::Dependencies),
            ) {
                self.view = View::Dependencies;
            }
        });
        ui.add_space(10.0);
        self.draw_severity_card(ui, report);
        ui.add_space(10.0);
        self.draw_files_card(ui, report);
        ui.add_space(10.0);
        card(ui, egui::Margin::same(12), |ui| {
            ui.label(egui::RichText::new("Scan limits").strong().size(12.5));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(limits_sentence(&self.state.app_info()))
                    .small()
                    .color(TEXT_SOFT),
            );
        });
    }

    /// The one merged severity bar: segments sized by their real counts;
    /// zero-count severities are omitted, an empty scan shows a zero track.
    fn draw_severity_card(&mut self, ui: &mut egui::Ui, report: &ScanReport) {
        let totals = &report.totals;
        card(ui, egui::Margin::same(12), |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Findings by severity")
                        .strong()
                        .size(12.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if totals.findings_total > 0 {
                        if button(ui, "Open findings", Btn::Secondary).clicked() {
                            self.view = View::Findings;
                        }
                    } else if button(ui, "Open workbooks", Btn::Secondary).clicked() {
                        self.view = View::Workbooks;
                    }
                });
            });
            ui.add_space(8.0);
            let counts = &totals.findings_by_severity;
            let total: usize =
                counts.critical + counts.high + counts.medium + counts.low + counts.info;
            let bar_top = ui.cursor().top();
            let bar_height = 14.0;
            let bar_left = ui.cursor().left();
            let bar_width = ui.available_width();
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(bar_left, bar_top),
                    egui::vec2(bar_width, bar_height),
                ),
                7,
                BG_SUNK,
            );
            if total > 0 {
                let mut x = bar_left;
                for severity in SEVERITIES {
                    let count = match severity {
                        Severity::Critical => counts.critical,
                        Severity::High => counts.high,
                        Severity::Medium => counts.medium,
                        Severity::Low => counts.low,
                        Severity::Info => counts.info,
                    };
                    if count == 0 {
                        continue;
                    }
                    let seg_w = (bar_width * (count as f32 / total as f32)).max(2.0);
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(x, bar_top),
                            egui::vec2(seg_w, bar_height),
                        ),
                        7,
                        severity_color(severity),
                    );
                    x += seg_w;
                }
            } else {
                ui.painter().text(
                    egui::pos2(bar_left + 8.0, bar_top + bar_height / 2.0),
                    egui::Align2::LEFT_CENTER,
                    "0 findings",
                    egui::FontId::proportional(10.5),
                    TEXT_DIM,
                );
            }
            ui.add_space(bar_height + 10.0);
            // Adjacent legend: dot + label + count for every nonzero severity,
            // wrapped so a narrow window never pushes it out of the card.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                if total == 0 {
                    ui.label(
                        egui::RichText::new(
                            "No findings were recorded. A missing finding is not proof of safety.",
                        )
                        .size(11.0)
                        .color(TEXT_DIM),
                    );
                    return;
                }
                for severity in SEVERITIES {
                    let count = match severity {
                        Severity::Critical => counts.critical,
                        Severity::High => counts.high,
                        Severity::Medium => counts.medium,
                        Severity::Low => counts.low,
                        Severity::Info => counts.info,
                    };
                    if count == 0 {
                        continue;
                    }
                    status_dot(ui, severity_color(severity), 4.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "{} {}",
                            severity_label(severity),
                            format_count_usize(count)
                        ))
                        .size(11.0)
                        .color(TEXT_DIM),
                    );
                    ui.add_space(14.0);
                }
            });
        });
    }

    /// File-outcome strip: one merged bar of parsed / partial / failed /
    /// unsupported shares with a legend, mirroring the severity card.
    fn draw_files_card(&mut self, ui: &mut egui::Ui, report: &ScanReport) {
        let mut parsed = 0usize;
        let mut partial = 0usize;
        let mut failed = 0usize;
        let mut skipped = 0usize;
        for file in &report.files {
            match file.status {
                FileStatus::Parsed => parsed += 1,
                FileStatus::Partial => partial += 1,
                FileStatus::Failed => failed += 1,
                FileStatus::Skipped => skipped += 1,
                FileStatus::Unsupported => {}
            }
        }
        let unsupported = report.unsupported_files.len();
        let entries: [(egui::Color32, usize, &str); 5] = [
            (file_status_color(FileStatus::Parsed), parsed, "Parsed"),
            (file_status_color(FileStatus::Partial), partial, "Partial"),
            (file_status_color(FileStatus::Failed), failed, "Failed"),
            (file_status_color(FileStatus::Skipped), skipped, "Skipped"),
            (TEXT_SOFT, unsupported, "Unsupported"),
        ];
        let total: usize = entries.iter().map(|(_, count, _)| *count).sum();
        card(ui, egui::Margin::same(12), |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("File outcomes").strong().size(12.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Open workbooks", Btn::Secondary).clicked() {
                        self.view = View::Workbooks;
                    }
                });
            });
            ui.add_space(8.0);
            let bar_top = ui.cursor().top();
            let bar_height = 14.0;
            let bar_left = ui.cursor().left();
            let bar_width = ui.available_width();
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(bar_left, bar_top),
                    egui::vec2(bar_width, bar_height),
                ),
                7,
                BG_SUNK,
            );
            if total > 0 {
                let mut x = bar_left;
                for (color, count, _) in entries {
                    if count == 0 {
                        continue;
                    }
                    let seg_w = (bar_width * (count as f32 / total as f32)).max(2.0);
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(x, bar_top),
                            egui::vec2(seg_w, bar_height),
                        ),
                        7,
                        color,
                    );
                    x += seg_w;
                }
            } else {
                ui.painter().text(
                    egui::pos2(bar_left + 8.0, bar_top + bar_height / 2.0),
                    egui::Align2::LEFT_CENTER,
                    "0 workbooks",
                    egui::FontId::proportional(10.5),
                    TEXT_DIM,
                );
            }
            ui.add_space(bar_height + 10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                if total == 0 {
                    ui.label(
                        egui::RichText::new("No workbooks were found in this folder.")
                            .size(11.0)
                            .color(TEXT_DIM),
                    );
                    return;
                }
                for (color, count, label) in entries {
                    if count == 0 {
                        continue;
                    }
                    status_dot(ui, color, 4.0);
                    ui.label(
                        egui::RichText::new(format!("{} {}", label, format_count_usize(count)))
                            .size(11.0)
                            .color(TEXT_DIM),
                    );
                    ui.add_space(14.0);
                }
            });
        });
    }

    /// Returns true when the stored report is available for rendering.
    fn report_gate(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(project) = self.selected.clone() else {
            self.no_project_state(ui);
            return false;
        };
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(&project.name)
                    .strong()
                    .size(12.5)
                    .color(TEXT_DIM),
            );
            ui.label(egui::RichText::new("·").color(TEXT_SOFT));
            match (&self.report, &self.report_error) {
                (Some(_), _) => {}
                (None, Some(_)) => {
                    ui.label(
                        egui::RichText::new("Stored report could not be loaded").color(DANGER),
                    );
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
                ui.label(egui::RichText::new(error).color(DANGER));
                if button(ui, "Retry", Btn::Secondary).clicked() {
                    self.reload_report();
                }
                false
            }
            (None, None) => {
                ui.add_space(4.0);
                if button(ui, "Go to overview", Btn::Secondary).clicked() {
                    self.view = View::Overview;
                }
                false
            }
        }
    }

    // Workbooks ---------------------------------------------------------------

    fn draw_workbooks(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Workbooks", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.wb_filter)
                    .desired_width(220.0)
                    .hint_text("Filter paths"),
            );
        });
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

        let filter = self.wb_filter.trim().to_lowercase();
        let shown: Vec<&WbRow> = rows
            .iter()
            .filter(|row| filter.is_empty() || row.path.to_lowercase().contains(&filter))
            .collect();

        ui.label(
            egui::RichText::new(if filter.is_empty() {
                format!("{} workbooks", format_count_usize(rows.len()))
            } else {
                format!(
                    "{} of {} workbooks",
                    format_count_usize(shown.len()),
                    format_count_usize(rows.len())
                )
            })
            .small()
            .color(TEXT_DIM),
        );
        ui.add_space(4.0);

        card(ui, egui::Margin::symmetric(10, 8), |ui| {
            ui.set_width(ui.available_width());
            let width = ui.available_width();
            let (fmt_w, status_w, other_w) = (60.0, 120.0, 76.0);
            let path_w = width - fmt_w - status_w - other_w * 3.0 - 20.0;
            table_header(
                ui,
                width,
                &[
                    ("Path", path_w),
                    ("Format", fmt_w),
                    ("Status", status_w),
                    ("Sheets", other_w),
                    ("Formulas", other_w),
                    ("Size", other_w),
                ],
            );
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .max_height(320.0)
                .id_salt("workbooks-rows")
                .show_rows(ui, 22.0, shown.len(), |ui, range| {
                    for index in range {
                        let row = shown[index];
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(width - 20.0, 22.0),
                            egui::Sense::hover(),
                        );
                        let painter = ui.painter();
                        let cy = rect.center().y;
                        let mut x = rect.left() + 10.0;
                        painter.text(
                            egui::pos2(x, cy),
                            egui::Align2::LEFT_CENTER,
                            &row.path,
                            egui::FontId::proportional(12.0),
                            TEXT,
                        );
                        x += path_w;
                        painter.text(
                            egui::pos2(x, cy),
                            egui::Align2::LEFT_CENTER,
                            &row.format,
                            egui::FontId::proportional(12.0),
                            TEXT_DIM,
                        );
                        x += fmt_w;
                        painter.circle_filled(egui::pos2(x + 4.0, cy), 4.0, row.status_color);
                        painter.text(
                            egui::pos2(x + 14.0, cy),
                            egui::Align2::LEFT_CENTER,
                            row.status,
                            egui::FontId::proportional(12.0),
                            row.status_color,
                        );
                        x += status_w;
                        for (value, w) in [
                            (&row.sheets, other_w),
                            (&row.formulas, other_w),
                            (&row.size, other_w),
                        ] {
                            painter.text(
                                egui::pos2(x, cy),
                                egui::Align2::LEFT_CENTER,
                                value,
                                egui::FontId::proportional(12.0),
                                TEXT,
                            );
                            x += w;
                        }
                        painter.line_segment(
                            [
                                egui::pos2(rect.left(), rect.bottom()),
                                egui::pos2(rect.right(), rect.bottom()),
                            ],
                            stroke(1.0, STROKE),
                        );
                    }
                });
            if shown.is_empty() {
                ui.label(
                    egui::RichText::new("No workbooks match the filter.")
                        .small()
                        .color(TEXT_DIM),
                );
            }
        });
    }

    // Findings ---------------------------------------------------------------

    fn draw_findings(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Findings", |_ui| {});
        if !self.report_gate(ui) {
            return;
        }
        let Some(report) = self.report.clone() else {
            return;
        };

        let by_severity = &report.totals.findings_by_severity;
        ui.horizontal(|ui| {
            if chip(
                ui,
                "All",
                report.findings.len(),
                self.finding_filter.is_none(),
            )
            .clicked()
            {
                self.finding_filter = None;
                self.selected_finding = None;
            }
            for severity in SEVERITIES {
                let count = match severity {
                    Severity::Critical => by_severity.critical,
                    Severity::High => by_severity.high,
                    Severity::Medium => by_severity.medium,
                    Severity::Low => by_severity.low,
                    Severity::Info => by_severity.info,
                };
                let selected = self.finding_filter == Some(severity);
                if chip(ui, severity_label(severity), count, selected).clicked() {
                    self.finding_filter = if selected { None } else { Some(severity) };
                    self.selected_finding = None;
                }
            }
        });
        ui.add_space(4.0);
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.finding_search)
                .desired_width(280.0)
                .hint_text("Filter rule, category, or text"),
        );
        if search.changed() {
            self.selected_finding = None;
        }
        ui.add_space(4.0);

        if report.findings.is_empty() {
            ui.label(
                egui::RichText::new("No findings were recorded for this scan.").color(TEXT_DIM),
            );
            return;
        }

        let search_lower = self.finding_search.trim().to_lowercase();
        let indices: Vec<usize> = report
            .findings
            .iter()
            .enumerate()
            .filter(|(_, finding)| {
                let severity_ok = self.finding_filter.is_none_or(|f| finding.severity == f);
                let text = format!(
                    "{} {} {} {}",
                    finding.rule_id,
                    category_label(finding.category),
                    format_location(finding.location.as_ref()),
                    finding.explanation
                )
                .to_lowercase();
                severity_ok && (search_lower.is_empty() || text.contains(&search_lower))
            })
            .map(|(index, _)| index)
            .collect();

        card(ui, egui::Margin::symmetric(10, 8), |ui| {
            ui.set_width(ui.available_width());
            let width = ui.available_width();
            let (sev_w, rule_w, cat_w, loc_w) = (92.0, 150.0, 104.0, 230.0);
            let exp_w = width - sev_w - rule_w - cat_w - loc_w - 20.0;
            table_header(
                ui,
                width,
                &[
                    ("Severity", sev_w),
                    ("Rule", rule_w),
                    ("Category", cat_w),
                    ("Location", loc_w),
                    ("Explanation", exp_w),
                ],
            );
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .max_height(320.0)
                .id_salt("findings-rows")
                .show_rows(ui, 22.0, indices.len(), |ui, range| {
                    for row_index in range {
                        let index = indices[row_index];
                        let finding = &report.findings[index];
                        let selected = self.selected_finding == Some(row_index);
                        let row = ui.allocate_rect(
                            egui::Rect::from_min_size(
                                ui.cursor().left_top(),
                                egui::vec2(width - 20.0, 22.0),
                            ),
                            egui::Sense::click(),
                        );
                        let rect = row.rect;
                        let bg = if selected {
                            ACCENT_SOFT
                        } else if row.hovered() {
                            BG_HOVER
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        if bg != egui::Color32::TRANSPARENT {
                            ui.painter().rect_filled(rect, 4, bg);
                        }
                        let painter = ui.painter();
                        let cy = rect.center().y;
                        let mut x = rect.left() + 10.0;
                        painter.circle_filled(
                            egui::pos2(x + 4.0, cy),
                            4.5,
                            severity_color(finding.severity),
                        );
                        painter.text(
                            egui::pos2(x + 16.0, cy),
                            egui::Align2::LEFT_CENTER,
                            severity_label(finding.severity),
                            egui::FontId::proportional(12.0),
                            severity_color(finding.severity),
                        );
                        x += sev_w;
                        painter.text(
                            egui::pos2(x, cy),
                            egui::Align2::LEFT_CENTER,
                            &finding.rule_id,
                            egui::FontId::proportional(12.0),
                            TEXT,
                        );
                        x += rule_w;
                        painter.text(
                            egui::pos2(x, cy),
                            egui::Align2::LEFT_CENTER,
                            category_label(finding.category),
                            egui::FontId::proportional(12.0),
                            TEXT_DIM,
                        );
                        x += cat_w;
                        let loc_rect = egui::Rect::from_min_size(
                            egui::pos2(x, rect.top()),
                            egui::vec2(loc_w - 8.0, rect.height()),
                        );
                        painter.text(
                            egui::pos2(x, cy),
                            egui::Align2::LEFT_CENTER,
                            format_location(finding.location.as_ref()),
                            egui::FontId::proportional(12.0),
                            TEXT_DIM,
                        );
                        x += loc_w;
                        let painter = ui.painter_at(egui::Rect::from_min_max(
                            egui::pos2(x, rect.top()),
                            egui::pos2(rect.right(), rect.bottom()),
                        ));
                        painter.text(
                            egui::pos2(x, cy),
                            egui::Align2::LEFT_CENTER,
                            &finding.explanation,
                            egui::FontId::proportional(12.0),
                            TEXT,
                        );
                        let _ = loc_rect;
                        painter.line_segment(
                            [
                                egui::pos2(rect.left(), rect.bottom()),
                                egui::pos2(rect.right(), rect.bottom()),
                            ],
                            stroke(1.0, STROKE),
                        );
                        if row.clicked() {
                            self.selected_finding = if selected { None } else { Some(row_index) };
                        }
                    }
                });
            if indices.is_empty() {
                ui.label(
                    egui::RichText::new("No findings match the filter.")
                        .small()
                        .color(TEXT_DIM),
                );
            }
        });

        if let Some(row_index) = self.selected_finding
            && let Some(&index) = indices.get(row_index)
            && let Some(finding) = report.findings.get(index)
        {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(stroke(1.0, ACCENT_BORDER))
                .corner_radius(8)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(&finding.rule_id)
                                .strong()
                                .size(12.5)
                                .color(TEXT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if button(ui, "Close", Btn::Quiet).clicked() {
                                self.selected_finding = None;
                            }
                        });
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {} · {}",
                            severity_label(finding.severity),
                            category_label(finding.category),
                            confidence_label(finding.confidence)
                        ))
                        .small()
                        .color(severity_color(finding.severity)),
                    );
                    ui.label(
                        egui::RichText::new(format_location(finding.location.as_ref()))
                            .small()
                            .monospace()
                            .color(TEXT_SOFT),
                    );
                    ui.add_space(2.0);
                    detail_line(ui, "Evidence", &finding.evidence);
                    detail_line(ui, "Explanation", &finding.explanation);
                    detail_line(ui, "Why it matters", &finding.why_it_matters);
                    detail_line(ui, "Recommendation", &finding.recommendation);
                    if !finding.limitations.is_empty() {
                        detail_line(ui, "Limitations", &finding.limitations.join("; "));
                    }
                });
        }
    }

    // Dependencies -------------------------------------------------------------

    fn draw_dependencies(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Dependencies", |_ui| {});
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

        ui.horizontal(|ui| {
            if chip(ui, "All", summary.rows.len(), self.dep_filter.is_none()).clicked() {
                self.dep_filter = None;
            }
            for resolution in [
                Resolution::Resolved,
                Resolution::Ambiguous,
                Resolution::Unresolved,
            ] {
                let count = summary
                    .rows
                    .iter()
                    .filter(|row| row.resolution == resolution)
                    .count();
                let selected = self.dep_filter == Some(resolution);
                if chip(ui, resolution_label(resolution), count, selected).clicked() {
                    self.dep_filter = if selected { None } else { Some(resolution) };
                }
            }
        });
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!(
                "{} rows · {} formula-reference edges{}{}",
                format_count_usize(summary.rows.len()),
                format_count_usize(summary.formula_edges_total),
                if summary.truncated {
                    " · table truncated"
                } else {
                    ""
                },
                if summary.graph_truncated {
                    " · graph truncated"
                } else {
                    ""
                },
            ))
            .small()
            .color(TEXT_DIM),
        );
        ui.add_space(4.0);

        let shown: Vec<&_> = summary
            .rows
            .iter()
            .filter(|row| self.dep_filter.is_none_or(|f| row.resolution == f))
            .collect();

        card(ui, egui::Margin::symmetric(10, 8), |ui| {
            ui.set_width(ui.available_width());
            let width = ui.available_width();
            let (src_w, sheet_w, kind_w, res_w, refs_w) = (160.0, 100.0, 110.0, 100.0, 44.0);
            let target_w = width - src_w - sheet_w - kind_w - res_w - refs_w - 20.0;
            table_header(
                ui,
                width,
                &[
                    ("Source workbook", src_w),
                    ("Source sheet", sheet_w),
                    ("Target kind", kind_w),
                    ("Target", target_w),
                    ("Resolution", res_w),
                    ("Refs", refs_w),
                ],
            );
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .max_height(320.0)
                .id_salt("dependencies-rows")
                .show_rows(ui, 22.0, shown.len(), |ui, range| {
                    for index in range {
                        let row = shown[index];
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(width - 20.0, 22.0),
                            egui::Sense::hover(),
                        );
                        let painter = ui.painter();
                        let cy = rect.center().y;
                        let mut x = rect.left() + 10.0;
                        for (value, w, color) in [
                            (row.source_workbook.clone(), src_w, TEXT),
                            (
                                row.source_sheet.clone().unwrap_or_else(|| "-".to_string()),
                                sheet_w,
                                TEXT_DIM,
                            ),
                            (
                                dependency_target_kind_label(row.target_kind).to_string(),
                                kind_w,
                                TEXT_DIM,
                            ),
                            (row.target_label.clone(), target_w, TEXT),
                        ] {
                            painter.text(
                                egui::pos2(x, cy),
                                egui::Align2::LEFT_CENTER,
                                value,
                                egui::FontId::proportional(12.0),
                                color,
                            );
                            x += w;
                        }
                        painter.circle_filled(
                            egui::pos2(x + 4.0, cy),
                            4.0,
                            resolution_color(row.resolution),
                        );
                        painter.text(
                            egui::pos2(x + 14.0, cy),
                            egui::Align2::LEFT_CENTER,
                            resolution_label(row.resolution),
                            egui::FontId::proportional(12.0),
                            resolution_color(row.resolution),
                        );
                        x += res_w;
                        painter.text(
                            egui::pos2(x, cy),
                            egui::Align2::LEFT_CENTER,
                            format_count_usize(row.reference_count),
                            egui::FontId::proportional(12.0),
                            TEXT,
                        );
                        painter.line_segment(
                            [
                                egui::pos2(rect.left(), rect.bottom()),
                                egui::pos2(rect.right(), rect.bottom()),
                            ],
                            stroke(1.0, STROKE),
                        );
                    }
                });
            if shown.is_empty() {
                ui.label(
                    egui::RichText::new("No rows match the filter.")
                        .small()
                        .color(TEXT_DIM),
                );
            }
        });
    }

    // Settings ---------------------------------------------------------------

    fn draw_settings(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Settings", |_ui| {});

        let info = self.state.app_info();
        card(ui, egui::Margin::same(12), |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("Storage").strong().size(12.5));
            ui.add_space(4.0);
            egui::Grid::new("settings-storage")
                .num_columns(2)
                .spacing([24.0, 4.0])
                .show(ui, |ui| {
                    metric(ui, "Version", info.version);
                    metric(ui, "Database size", &format_bytes(info.database_size_bytes));
                    metric(
                        ui,
                        "Status",
                        if info.database_ready {
                            "Ready (encrypted, local only)"
                        } else {
                            info.database_error.as_deref().unwrap_or("Unavailable")
                        },
                    );
                    ui.label(egui::RichText::new("Database").small().color(TEXT_DIM));
                    ui.label(
                        egui::RichText::new(&info.database_path)
                            .size(12.0)
                            .monospace()
                            .color(TEXT),
                    );
                    ui.end_row();
                });
            if let Some(error) = &info.database_error {
                ui.label(egui::RichText::new(error).color(DANGER));
            }
        });
        ui.add_space(10.0);

        card(ui, egui::Margin::same(12), |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("Privacy").strong().size(12.5));
            ui.add_space(4.0);
            for line in [
                "Reads workbook structure only: raw formulas, cell values, and VBA are never stored or displayed.",
                "Project names, paths, and results stay in the local encrypted database.",
                "No network connections. Nothing leaves this machine.",
            ] {
                ui.horizontal_top(|ui| {
                    ui.painter().circle_filled(
                        egui::pos2(ui.cursor().left() + 3.0, ui.cursor().top() + 8.0),
                        2.5,
                        TEXT_SOFT,
                    );
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new(line).size(12.0).color(TEXT_DIM));
                });
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(limits_sentence(&info))
                    .small()
                    .color(TEXT_SOFT),
            );
        });
        ui.add_space(10.0);

        egui::Frame::new()
            .fill(DANGER_BG)
            .stroke(stroke(1.0, DANGER))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Danger zone")
                        .strong()
                        .size(12.5)
                        .color(DANGER_TEXT),
                );
                ui.add_space(2.0);
                match &self.selected {
                    Some(project) => {
                        ui.label(
                            egui::RichText::new(format!(
                                "Delete {} and its stored scan history. Workbook files on disk are not touched.",
                                project.name
                            ))
                            .small()
                            .color(TEXT_DIM),
                        );
                        ui.add_space(4.0);
                        if button(ui, "Delete project", Btn::Danger).clicked() {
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
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new("Delete project")
                        .strong()
                        .size(14.5)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Delete {} and its stored scan history?",
                        target.name
                    ))
                    .size(12.5),
                );
                ui.label(
                    egui::RichText::new(
                        "The workbook files on disk are not touched. This cannot be undone.",
                    )
                    .small()
                    .color(TEXT_DIM),
                );
                if let Some(error) = &self.delete_error {
                    ui.label(egui::RichText::new(error).color(DANGER));
                }
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Delete project", Btn::Danger).clicked() {
                        action = Action::Confirm;
                    }
                    ui.add_space(8.0);
                    if button(ui, "Cancel", Btn::Secondary).clicked() {
                        action = Action::Cancel;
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

    /// Startup loading view: the workbook mark fills upward as the app opens.
    fn draw_loading(&mut self, ui: &mut egui::Ui, elapsed: Duration) {
        let t = (elapsed.as_secs_f32() / 1.1).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        let total = elapsed.as_secs_f32();
        // Gentle breathing once the mark has assembled.
        let pulse = if total > 1.1 {
            ((total - 1.1) * 3.0).sin()
        } else {
            0.0
        };
        let size = 96.0 * (0.55 + 0.45 * ease) + pulse * 3.0;
        ui.vertical_centered(|ui| {
            ui.add_space(((ui.available_height() - 220.0) * 0.45).max(12.0));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
            let r = egui::Rect::from_center_size(rect.center(), egui::vec2(size, size));
            // Reveal bottom-up so the mark reads as filling in, not fading in.
            let clip = egui::Rect::from_min_max(
                egui::pos2(r.left(), r.bottom() - size * (0.06 + 0.94 * ease)),
                egui::pos2(r.right(), r.bottom()),
            );
            let p = ui.painter().with_clip_rect(clip);
            draw_workbook_mark(&p, r);
            ui.add_space(18.0);
            ui.label(
                egui::RichText::new("GridLoom")
                    .strong()
                    .size(16.0)
                    .color(TEXT),
            );
            ui.add_space(6.0);
            let dots = ".".repeat(1 + (total * 2.2) as usize % 3);
            ui.label(
                egui::RichText::new(format!("Opening your workbooks{dots}"))
                    .size(12.0)
                    .color(TEXT_DIM),
            );
            ui.add_space(10.0);
            // Thin indeterminate track under the caption.
            let bar_w = 180.0;
            let (bar, _) = ui.allocate_exact_size(egui::vec2(bar_w, 4.0), egui::Sense::hover());
            let sweep = (total * 1.4).fract();
            let seg = 0.4_f32;
            let x0 = bar.left() + (bar_w + seg * bar_w) * sweep - seg * bar_w;
            let a = x0.clamp(bar.left(), bar.right());
            let b = (x0 + seg * bar_w).clamp(bar.left(), bar.right());
            if b > a {
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(egui::pos2(a, bar.top()), egui::pos2(b, bar.bottom())),
                    2,
                    ACCENT,
                );
            }
            ui.painter()
                .rect_stroke(bar, 2, stroke(1.0, STROKE), egui::StrokeKind::Inside);
        });
    }

    fn draw_about_modal(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let mut closed = false;
        let response = egui::Modal::new(egui::Id::new("about-modal"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.vertical_centered(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                    draw_workbook_mark(ui.painter(), rect);
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("GridLoom")
                            .strong()
                            .size(15.0)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!("Version {}", self.state.app_info().version))
                            .size(11.5)
                            .color(TEXT_DIM),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(
                            "Local inspection of Excel workbook structure. Files are only read; \
                             nothing is executed and nothing leaves this machine.",
                        )
                        .size(11.5)
                        .color(TEXT_DIM),
                    );
                });
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Close", Btn::Secondary).clicked() {
                        closed = true;
                    }
                });
            });
        if closed || response.should_close() {
            self.show_about = false;
        }
    }

    /// The guided flow, drawn as a floating card instead of a modal so the
    /// real UI stays visible and each step's target pulses underneath.
    fn draw_guide_card(&mut self, ctx: &egui::Context) {
        let Some(page) = self.guide_page else {
            return;
        };
        const STEPS: [(&str, &str, [&str; 6], &str); 4] = [
            (
                "Open a project",
                "A project is a folder of workbooks you review together.",
                [
                    "Click the pulsing Projects tab.",
                    "Press the green New project button, top right.",
                    "Name it so you recognise it later.",
                    "Press Choose folder and pick .xlsx or .xlsm files.",
                    "Press Create project: its overview opens.",
                    "Scans read the folder read-only; nothing is modified.",
                ],
                "Projects tab",
            ),
            (
                "Create the project",
                "The form is open under this card.",
                [
                    "Type a project name in the Name box.",
                    "Press Choose folder and pick the folder to review.",
                    "The chosen folder appears beside the button.",
                    "Press the green Create project button.",
                    "The overview opens for the new project.",
                    "Delete a project from its row; files stay untouched.",
                ],
                "Create project button",
            ),
            (
                "Run the first scan",
                "The scan reads every workbook and builds the report.",
                [
                    "Press the green Run scan button, top right.",
                    "Watch the progress card: stage, count, current file.",
                    "Stages run in order: discover, inspect, finalize, save.",
                    "Cancel scan stops the run; finished work is kept.",
                    "A partial ribbon appears if some files cannot be read.",
                    "Press Refresh after editing workbooks to reload.",
                ],
                "Run scan button",
            ),
            (
                "Read the results",
                "Findings are structural hints, never verdicts.",
                [
                    "The overview tiles are clickable and jump to each view.",
                    "Open Findings to see every rule that matched.",
                    "Click a row for location, evidence, and advice.",
                    "Filter with the severity chips or the search box.",
                    "Dependencies shows which workbooks reference which.",
                    "A missing finding is not proof that a workbook is safe.",
                ],
                "Findings tab",
            ),
        ];
        let page = page.min(STEPS.len() - 1);
        #[derive(PartialEq)]
        enum Action {
            None,
            Prev,
            Next,
            Close,
        }
        let mut action = Action::None;
        egui::Area::new(egui::Id::new("guide-card"))
            .anchor(egui::Align2::RIGHT_TOP, [-14.0, 64.0])
            .order(egui::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                card(ui, egui::Margin::same(12), |ui| {
                    ui.set_width(380.0);
                    let (title, intro, bullets, where_to) = &STEPS[page];
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Step {} of {}", page + 1, STEPS.len()))
                                .size(10.5)
                                .color(ACCENT_INK),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if button(ui, "Close", Btn::Quiet).clicked() {
                                action = Action::Close;
                            }
                        });
                    });
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(*title).strong().size(14.0).color(TEXT));
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(*intro).size(12.0).color(TEXT_DIM));
                    ui.add_space(6.0);
                    for bullet in bullets.iter() {
                        ui.horizontal(|ui| {
                            ui.painter().circle_filled(
                                ui.cursor().left_top() + egui::vec2(4.0, 8.0),
                                2.5,
                                ACCENT_INK,
                            );
                            ui.add_space(11.0);
                            ui.label(egui::RichText::new(*bullet).size(12.0).color(TEXT));
                        });
                        ui.add_space(4.0);
                    }
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!("Where to click: {}", where_to))
                            .size(11.0)
                            .color(ACCENT_INK),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if page > 0 && button(ui, "Back", Btn::Quiet).clicked() {
                            action = Action::Prev;
                        }
                        if page + 1 >= STEPS.len() {
                            ui.add_space(8.0);
                            if button(ui, "Finish tour", Btn::Primary).clicked() {
                                action = Action::Close;
                            }
                        } else if button(ui, "Next step", Btn::Secondary).clicked() {
                            action = Action::Next;
                        }
                    });
                });
            });
        match action {
            Action::Next => self.guide_page = Some(page + 1),
            Action::Close => {
                self.guide_page = None;
                self.welcome_done = true;
            }
            Action::Prev => self.guide_page = Some(page - 1),
            Action::None => {}
        }
    }

    /// First-launch welcome: choose the guided tour or skip to the projects.
    fn draw_welcome(&mut self, ctx: &egui::Context) {
        let t = ctx.animate_value_with_time(egui::Id::new("welcome-in"), 1.0, 0.5);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.18);
                    let size = 88.0 * (0.6 + 0.4 * t);
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(size, size),
                        egui::Sense::hover(),
                    );
                    let r = egui::Rect::from_center_size(rect.center(), egui::vec2(size, size));
                    let clip = egui::Rect::from_min_max(
                        egui::pos2(r.left(), r.bottom() - size * (0.08 + 0.92 * t)),
                        egui::pos2(r.right(), r.bottom()),
                    );
                    let p = ui.painter().with_clip_rect(clip);
                    draw_workbook_mark(&p, r);
                    ui.add_space(18.0);
                    ui.label(
                        egui::RichText::new("Welcome to GridLoom")
                            .strong()
                            .size(17.0)
                            .color(TEXT),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(
                            "Review workbook folders without opening Excel. Pick a folder, scan it, read what the structure says.",
                        )
                        .size(12.5)
                        .color(TEXT_DIM),
                    );
                    ui.add_space(22.0);
                    ui.horizontal(|ui| {
                        ui.add_space((ui.available_width() - 460.0) / 2.0);
                        if button_sized(ui, "Take the guided tour", Btn::Primary, 190.0).clicked()
                        {
                            self.welcome_done = true;
                            self.guide_page = Some(0);
                        }
                        ui.add_space(12.0);
                        if button_sized(ui, "Skip to projects", Btn::Secondary, 160.0).clicked() {
                            self.welcome_done = true;
                        }
                    });
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("Scans run locally. Nothing is uploaded.")
                            .small()
                            .color(TEXT_DIM),
                    );
                });
            });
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
                        Tone::Error => DANGER,
                    };
                    let response = egui::Frame::new()
                        .fill(BG_CARD)
                        .stroke(stroke(1.0, tone_color))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .shadow(egui::Shadow::NONE)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.painter().circle_filled(
                                    ui.cursor().left_top() + egui::vec2(6.0, 10.0),
                                    4.0,
                                    tone_color,
                                );
                                ui.add_space(10.0);
                                ui.label(
                                    egui::RichText::new(&toast.message).size(12.0).color(TEXT),
                                );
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
    ui.label(egui::RichText::new(label).small().color(TEXT_DIM));
    ui.label(egui::RichText::new(value).size(12.0).color(TEXT));
    ui.end_row();
}

/// Column captions painted at the same x offsets as the rows below them.
fn table_header(ui: &mut egui::Ui, width: f32, columns: &[(&str, f32)]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width - 20.0, 20.0), egui::Sense::hover());
    let painter = ui.painter();
    let mut x = rect.left() + 10.0;
    for (label, w) in columns {
        if *w <= 0.0 {
            continue;
        }
        painter.text(
            egui::pos2(x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            *label,
            egui::FontId::proportional(10.5),
            TEXT_DIM,
        );
        x += w;
    }
    painter.line_segment(
        [
            egui::pos2(rect.left(), rect.bottom()),
            egui::pos2(rect.right(), rect.bottom()),
        ],
        stroke(1.0, STROKE_STRONG),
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
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("GridLoom")
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([860.0, 560.0]);
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native("GridLoom", options, {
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
    })
}
