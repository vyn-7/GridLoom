//! Native egui/eframe desktop shell for GridLoom.
//!
//! This executable owns the view model: every state transition is computed
//! here in Rust. Scan workers run on background threads in `gridloom-app` and
//! forward progress through the `EventSink` trait into the egui event loop;
//! no workbook content is ever executed, and source files are only read.
//!
//! Shell shape (see DESIGN.md and PRODUCT.md): a master-detail layout. The
//! left library lists and manages every project; the workspace belongs to
//! the open project and holds its four sections in a segmented control.
//! There is no global tab bar and no click-coach tour: first-run and empty
//! states teach in context, and help is opened on demand.
//!
//! Visual system: DESIGN.md. Dark ink workspace, one workbook-green accent
//! carried by the app mark, flat panels, shadows only on floating elements.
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
const BG_RAISED: egui::Color32 = egui::Color32::from_rgb(0x1B, 0x22, 0x2C);
const BG_SUNK: egui::Color32 = egui::Color32::from_rgb(0x0B, 0x0E, 0x13);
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
const RAIL: egui::Color32 = egui::Color32::from_rgb(0x0A, 0x0D, 0x12);
const RAIL_HOVER: egui::Color32 = egui::Color32::from_rgb(0x15, 0x1C, 0x25);
const RAIL_ACTIVE: egui::Color32 = egui::Color32::from_rgb(0x1F, 0x62, 0x3D);
const RAIL_TEXT: egui::Color32 = egui::Color32::from_rgb(0xED, 0xF2, 0xF7);
const RUNNING: egui::Color32 = egui::Color32::from_rgb(0x7E, 0xB3, 0xE8);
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

fn float_shadow() -> egui::Shadow {
    egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 2,
        color: egui::Color32::from_black_alpha(110),
    }
}

const TOAST_LIFE: Duration = Duration::from_millis(4500);
const TOAST_ENTER: Duration = Duration::from_millis(280);
const TOAST_EXIT: Duration = Duration::from_millis(200);
const BTN_H: f32 = 32.0;
const TRANSITION: Duration = Duration::from_millis(220);

fn stroke(width: f32, color: egui::Color32) -> egui::Stroke {
    egui::Stroke::new(width, color)
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Mix two colors for hover/selection animation, alpha included, so transparent
/// bases fade from the page background instead of black.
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

/// Lay out `text` on one line, eliding with an ellipsis past `max_w`.
/// This is the text-fit rule from DESIGN.md, section 4: long names and paths
/// never overflow their container, and callers offer the full value on hover.
fn elided(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_w || max_w < 10.0 {
        return full;
    }
    let ellipsis = "\u{2026}";
    let ell_w = painter
        .layout_no_wrap(ellipsis.to_owned(), font.clone(), color)
        .size()
        .x;
    let budget = (max_w - ell_w).max(0.0);
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect();
        let w = painter
            .layout_no_wrap(candidate, font.clone(), color)
            .size()
            .x;
        if w <= budget {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let kept: String = chars[..lo].iter().collect();
    painter.layout_no_wrap(format!("{kept}{ellipsis}"), font, color)
}

fn severity_color(severity: Severity) -> egui::Color32 {
    match severity {
        Severity::Critical => egui::Color32::from_rgb(0xF2, 0x66, 0x6B),
        Severity::High => egui::Color32::from_rgb(0xF7, 0x8D, 0x3A),
        Severity::Medium => egui::Color32::from_rgb(0xE3, 0xB3, 0x4D),
        Severity::Low => RUNNING,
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
        RunStatus::Running => RUNNING,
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
    Warn,
    Error,
}

struct Toast {
    message: String,
    tone: Tone,
    born: Instant,
    exiting: Option<Instant>,
}

/// Top-level screen: the workspace of the open project, or Settings.
/// The project library is always visible, so it is not a screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Workspace,
    Settings,
}

/// Sections inside one project. The segmented control renders exactly these,
/// and only while a project is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Overview,
    Workbooks,
    Findings,
    Dependencies,
}

/// Line glyphs drawn with painter primitives in one consistent stroke.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Overview,
    Workbooks,
    Findings,
    Dependencies,
    Settings,
    Folder,
    Search,
    Play,
    Refresh,
    Plus,
    Trash,
    X,
    Check,
    Alert,
    Help,
    Info,
    Lock,
    ChevronRight,
}

const SECTIONS: [(Section, Glyph, &str); 4] = [
    (Section::Overview, Glyph::Overview, "Overview"),
    (Section::Workbooks, Glyph::Workbooks, "Workbooks"),
    (Section::Findings, Glyph::Findings, "Findings"),
    (Section::Dependencies, Glyph::Dependencies, "Links"),
];

fn arc_points(center: egui::Pos2, radius: f32, start_deg: f32, end_deg: f32) -> Vec<egui::Pos2> {
    let steps = 24;
    (0..=steps)
        .map(|i| {
            let a = (start_deg + (end_deg - start_deg) * i as f32 / steps as f32).to_radians();
            center + egui::vec2(a.cos() * radius, a.sin() * radius)
        })
        .collect()
}

fn draw_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    kind: Glyph,
    color: egui::Color32,
    bg: egui::Color32,
) {
    let c = rect.center();
    let u = rect.width().min(rect.height()) / 16.0;
    let s = stroke(1.4 * u.max(0.9), color);
    let p = |x: f32, y: f32| c + egui::vec2(x * u, y * u);
    match kind {
        Glyph::Overview => {
            let cells = [
                (-3.2f32, -3.2f32, true),
                (3.2, -3.2, false),
                (-3.2, 3.2, false),
                (3.2, 3.2, false),
            ];
            for (dx, dy, filled) in cells {
                let r = egui::Rect::from_center_size(p(dx, dy), egui::vec2(4.8 * u, 4.8 * u));
                if filled {
                    painter.rect_filled(r, 1.2 * u, color);
                } else {
                    painter.rect_stroke(r, 1.2 * u, s, egui::StrokeKind::Middle);
                }
            }
        }
        Glyph::Workbooks => {
            let r = egui::Rect::from_center_size(c, egui::vec2(10.0 * u, 12.0 * u));
            painter.rect_stroke(r, 1.5 * u, s, egui::StrokeKind::Middle);
            painter.line_segment([p(-5.0, -2.0), p(5.0, -2.0)], s);
            painter.line_segment([p(-5.0, 1.6), p(5.0, 1.6)], s);
            painter.line_segment([p(0.0, -2.0), p(0.0, 6.0)], s);
        }
        Glyph::Findings => {
            for (i, y) in [-4.2f32, 0.0, 4.2].into_iter().enumerate() {
                let dot = p(-5.2, y);
                painter.circle_filled(
                    dot,
                    if i == 1 { 1.5 * u } else { 1.1 * u },
                    if i == 1 {
                        egui::Color32::from_rgb(0xF2, 0x66, 0x6B)
                    } else {
                        color
                    },
                );
                painter.line_segment([p(-2.4, y), p(6.0, y)], s);
            }
        }
        Glyph::Search => {
            painter.circle_stroke(p(-1.2, -1.2), 4.6 * u, s);
            painter.line_segment([p(2.2, 2.2), p(6.2, 6.2)], s);
        }
        Glyph::Dependencies => {
            let a = p(0.0, -5.5);
            let b = p(-5.5, 4.0);
            let d = p(5.5, 4.0);
            painter.line_segment([a, b], s);
            painter.line_segment([b, d], s);
            painter.line_segment([a, d], s);
            for node in [a, b, d] {
                painter.circle_filled(node, 1.9 * u, color);
            }
        }
        Glyph::Settings => {
            let y1 = -3.5 * u;
            let y2 = 3.5 * u;
            painter.line_segment([p(-6.5, -3.5), p(6.5, -3.5)], s);
            painter.line_segment([p(-6.5, 3.5), p(6.5, 3.5)], s);
            for (x, y) in [(2.8f32, y1), (-2.8f32, y2)] {
                let knob = c + egui::vec2(x * u, y);
                painter.circle_filled(knob, 2.3 * u, bg);
                painter.circle_stroke(knob, 2.3 * u, s);
            }
        }
        Glyph::Folder => {
            let pts = [
                p(-6.0, -4.5),
                p(-1.8, -4.5),
                p(-0.4, -2.6),
                p(6.0, -2.6),
                p(6.0, 4.8),
                p(-6.0, 4.8),
            ];
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], s);
            }
            painter.line_segment([*pts.last().expect("folder pts"), pts[0]], s);
        }
        Glyph::Play => {
            let tri = vec![p(-3.4, -4.6), p(4.6, 0.0), p(-3.4, 4.6)];
            painter.add(egui::Shape::convex_polygon(tri, color, egui::Stroke::NONE));
        }
        Glyph::Refresh => {
            let pts = arc_points(c, 5.4 * u, -50.0, 225.0);
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], s);
            }
            let end = *pts.last().expect("arc pts");
            let tangent = egui::vec2(-(end - c).y, (end - c).x).normalized();
            let radial = (end - c).normalized();
            let tip = end + tangent * 2.6 * u;
            painter.line_segment([end, tip], s);
            painter.line_segment([tip, tip - radial * 3.2 * u - tangent * 0.8 * u], s);
        }
        Glyph::Plus => {
            painter.line_segment([p(-5.0, 0.0), p(5.0, 0.0)], s);
            painter.line_segment([p(0.0, -5.0), p(0.0, 5.0)], s);
        }
        Glyph::Trash => {
            painter.line_segment([p(-6.0, -4.6), p(6.0, -4.6)], s);
            painter.line_segment([p(-2.2, -4.6), p(-1.6, -6.4)], s);
            painter.line_segment([p(2.2, -4.6), p(1.6, -6.4)], s);
            painter.line_segment([p(-1.6, -6.4), p(1.6, -6.4)], s);
            let body = [p(-4.6, -4.6), p(-3.6, 5.6), p(3.6, 5.6), p(4.6, -4.6)];
            for w in body.windows(2) {
                painter.line_segment([w[0], w[1]], s);
            }
            painter.line_segment([p(-1.4, -1.6), p(-1.0, 3.2)], s);
            painter.line_segment([p(1.4, -1.6), p(1.0, 3.2)], s);
        }
        Glyph::X => {
            painter.line_segment([p(-4.4, -4.4), p(4.4, 4.4)], s);
            painter.line_segment([p(4.4, -4.4), p(-4.4, 4.4)], s);
        }
        Glyph::Check => {
            painter.line_segment([p(-5.4, 0.4), p(-1.8, 4.2)], s);
            painter.line_segment([p(-1.8, 4.2), p(5.6, -4.4)], s);
        }
        Glyph::Alert => {
            let a = p(0.0, -6.0);
            let b = p(-6.2, 4.8);
            let d = p(6.2, 4.8);
            painter.line_segment([a, b], s);
            painter.line_segment([b, d], s);
            painter.line_segment([d, a], s);
            painter.line_segment([p(0.0, -1.8), p(0.0, 1.6)], s);
            painter.circle_filled(p(0.0, 3.4), 0.9 * u, color);
        }
        Glyph::Help => {
            painter.circle_stroke(c, 6.4 * u, s);
            painter.text(
                c + egui::vec2(0.0, -0.4 * u),
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(10.0 * u.max(0.85)),
                color,
            );
        }
        Glyph::Info => {
            painter.circle_stroke(c, 6.4 * u, s);
            painter.circle_filled(p(0.0, -3.4), 1.0 * u, color);
            painter.line_segment([p(0.0, -1.2), p(0.0, 3.6)], s);
        }
        Glyph::Lock => {
            let pts = arc_points(p(0.0, -2.2), 3.2 * u, 180.0, 360.0);
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], s);
            }
            let r = egui::Rect::from_center_size(p(0.0, 2.2), egui::vec2(8.6 * u, 6.4 * u));
            painter.rect_stroke(r, 1.2 * u, s, egui::StrokeKind::Middle);
            painter.circle_filled(p(0.0, 2.2), 1.2 * u, color);
        }
        Glyph::ChevronRight => {
            painter.line_segment([p(-3.2, -5.0), p(3.2, 0.0)], s);
            painter.line_segment([p(3.2, 0.0), p(-3.2, 5.0)], s);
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

/// A drawn workbook sheet with a magnifier, used in empty states. The sheet
/// is the subject here, in the product's own vocabulary, not decoration.
fn draw_sheet_illustration(painter: &egui::Painter, rect: egui::Rect) {
    let w = rect.width();
    let h = rect.height();
    let sheet = egui::Rect::from_min_size(
        rect.left_top() + egui::vec2(w * 0.16, h * 0.05),
        egui::vec2(w * 0.6, h * 0.9),
    );
    let paper = egui::Color32::from_rgb(0xDC, 0xE5, 0xEE);
    let grid = egui::Color32::from_rgb(0x9F, 0xB2, 0xC4);
    painter.rect_filled(sheet, 6.0, paper);
    let fold = sheet.width() * 0.22;
    let tri = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2, fill: egui::Color32| {
        painter.add(egui::Shape::convex_polygon(
            vec![a, b, c],
            fill,
            egui::Stroke::NONE,
        ));
    };
    tri(
        sheet.right_top(),
        egui::pos2(sheet.right(), sheet.top() + fold),
        egui::pos2(sheet.right() - fold, sheet.top()),
        ACCENT,
    );
    tri(
        egui::pos2(sheet.right() - fold, sheet.top()),
        egui::pos2(sheet.right() - fold, sheet.top() + fold),
        egui::pos2(sheet.right(), sheet.top() + fold),
        egui::Color32::from_rgb(0x8F, 0xA8, 0xBD),
    );
    let tx0 = sheet.left() + sheet.width() * 0.1;
    let tx1 = sheet.right() - sheet.width() * 0.1;
    let ty = sheet.top() + sheet.height() * 0.14;
    let head_h = sheet.height() * 0.11;
    let row_h = sheet.height() * 0.13;
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(tx0, ty), egui::pos2(tx1, ty + head_h)),
        egui::CornerRadius::ZERO,
        ACCENT,
    );
    for i in 1..4 {
        let y = ty + head_h + row_h * i as f32;
        painter.line_segment([egui::pos2(tx0, y), egui::pos2(tx1, y)], stroke(1.2, grid));
        if i == 2 {
            painter.circle_filled(
                egui::pos2(tx0 + sheet.width() * 0.22, y - row_h / 2.0),
                3.0,
                egui::Color32::from_rgb(0xF2, 0x66, 0x6B),
            );
        }
    }
    for fx in [0.36, 0.62] {
        let x = sheet.left() + sheet.width() * fx;
        painter.line_segment(
            [egui::pos2(x, ty), egui::pos2(x, ty + head_h + row_h * 3.0)],
            stroke(1.2, grid),
        );
    }
    // Magnifier overlapping the lower right corner of the sheet.
    let mc = egui::pos2(sheet.right() - w * 0.05, sheet.bottom() - h * 0.16);
    let mr = w * 0.17;
    painter.circle_filled(
        mc,
        mr,
        egui::Color32::from_rgba_premultiplied(0x16, 0x1C, 0x24, 200),
    );
    painter.circle_stroke(mc, mr, stroke(3.5, ACCENT_INK));
    let h0 = mc + egui::vec2(mr * 0.72, mr * 0.72);
    let h1 = mc + egui::vec2(mr * 1.75, mr * 1.75);
    painter.line_segment([h0, h1], stroke(5.0, ACCENT_INK));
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
    v.widgets.hovered.bg_fill = BG_RAISED;
    v.widgets.hovered.fg_stroke = stroke(1.0, TEXT);
    v.widgets.active.bg_fill = BG_RAISED;
    v.widgets.active.fg_stroke = stroke(1.0, TEXT);
    v.widgets.open.bg_fill = ACCENT_SOFT;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 5.0);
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
    screen: Screen,
    section: Section,
    projects: Vec<ProjectSummary>,
    project_search: String,
    selected: Option<ProjectSummary>,
    report: Option<Arc<ScanReport>>,
    dependency: Option<Arc<DependencySummary>>,
    report_error: Option<String>,
    active: Option<ActiveScan>,
    show_create_form: bool,
    form_just_opened: bool,
    form_name: String,
    form_root: String,
    form_error: Option<String>,
    delete_target: Option<ProjectSummary>,
    delete_error: Option<String>,
    selected_finding: Option<usize>,
    detail_born: Option<Instant>,
    toasts: Vec<Toast>,
    wb_filter: String,
    finding_filter: Option<Severity>,
    finding_search: String,
    dep_filter: Option<Resolution>,
    show_about: bool,
    show_help: bool,
    view_changed: Instant,
}

impl GridLoomApp {
    fn new(state: AppState, events: Arc<EventQueue>) -> Self {
        Self {
            state: Arc::new(state),
            events,
            screen: Screen::Workspace,
            section: Section::Overview,
            projects: Vec::new(),
            project_search: String::new(),
            selected: None,
            report: None,
            dependency: None,
            report_error: None,
            active: None,
            show_create_form: false,
            form_just_opened: false,
            form_name: String::new(),
            form_root: String::new(),
            form_error: None,
            delete_target: None,
            delete_error: None,
            selected_finding: None,
            detail_born: None,
            toasts: Vec::new(),
            wb_filter: String::new(),
            finding_filter: None,
            finding_search: String::new(),
            dep_filter: None,
            show_about: false,
            show_help: false,
            view_changed: Instant::now(),
        }
    }

    fn touch(&mut self) {
        self.view_changed = Instant::now();
    }

    fn set_section(&mut self, section: Section) {
        if self.section != section {
            self.section = section;
            self.touch();
        }
    }

    fn push_toast(&mut self, message: impl Into<String>, tone: Tone) {
        self.toasts.push(Toast {
            message: message.into(),
            tone,
            born: Instant::now(),
            exiting: None,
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
        self.detail_born = None;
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
        self.detail_born = None;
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

    /// Open the most recently used project when the workspace has none
    /// selected. Keeps launch one step deep: library, project, overview.
    fn ensure_selection(&mut self) {
        if self.selected.is_some() || self.projects.is_empty() {
            return;
        }
        let best = self
            .projects
            .iter()
            .max_by_key(|p| (p.updated_at, p.created_at))
            .cloned();
        let Some(best) = best else {
            return;
        };
        match self.state.get_project(best.id) {
            Ok(summary) => {
                self.selected = Some(summary);
                self.reload_report();
            }
            Err(_) => {
                self.selected = Some(best);
                self.reload_report();
            }
        }
    }

    fn open_project(&mut self, id: i64) {
        match self.state.get_project(id) {
            Ok(summary) => {
                self.clear_project_data();
                self.selected = Some(summary);
                self.reload_report();
                self.screen = Screen::Workspace;
                self.section = Section::Overview;
                self.touch();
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
        self.form_just_opened = true;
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
                self.set_section(Section::Overview);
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
                let was_open = self.selected.as_ref().is_some_and(|p| p.id == project.id);
                if was_open {
                    self.clear_project_data();
                }
                if let Err(message) = self.refresh_projects() {
                    self.push_toast(message, Tone::Error);
                }
                self.delete_target = None;
                self.delete_error = None;
                if was_open && self.screen == Screen::Workspace {
                    // Land on the next most recent project, or first run.
                    self.ensure_selection();
                    self.section = Section::Overview;
                    self.touch();
                }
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
                    let (message, tone) = match finished.status {
                        RunStatus::Completed => (
                            format!(
                                "Scan completed: {} workbooks",
                                format_count_usize(finished.files_completed)
                            ),
                            Tone::Ok,
                        ),
                        RunStatus::Partial => (
                            format!(
                                "Scan finished with partial results: {} of {} workbooks",
                                format_count_usize(finished.files_completed),
                                format_count_usize(finished.files_seen)
                            ),
                            Tone::Warn,
                        ),
                        RunStatus::Cancelled => ("Scan cancelled".to_string(), Tone::Warn),
                        RunStatus::Failed => (
                            format!(
                                "Scan failed: {}",
                                finished
                                    .error_summary
                                    .unwrap_or_else(|| "no further detail".to_string())
                            ),
                            Tone::Error,
                        ),
                        RunStatus::Running => (String::new(), Tone::Ok),
                    };
                    if finished.status != RunStatus::Running {
                        self.push_toast(message, tone);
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

        if self.screen == Screen::Workspace {
            self.ensure_selection();
        }

        // Number keys switch sections inside a project. Guards run before
        // ctx.input because input() takes a write lock: nesting ctx.memory
        // inside it deadlocks.
        let typing = ctx.memory(|m| m.focused().is_some());
        let dialog_open = self.delete_target.is_some()
            || self.show_about
            || self.show_help
            || self.show_create_form;
        if !typing && !dialog_open && self.screen == Screen::Workspace && self.selected.is_some() {
            let key_section = ctx.input(|i| {
                for (index, (section, _, _)) in SECTIONS.iter().enumerate() {
                    let key = match index {
                        0 => egui::Key::Num1,
                        1 => egui::Key::Num2,
                        2 => egui::Key::Num3,
                        _ => egui::Key::Num4,
                    };
                    if i.key_pressed(key) {
                        return Some(*section);
                    }
                }
                None
            });
            if let Some(section) = key_section {
                self.set_section(section);
            }
        }

        egui::SidePanel::left("library")
            .exact_width(264.0)
            .frame(
                egui::Frame::new()
                    .fill(RAIL)
                    .stroke(stroke(1.0, STROKE))
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| self.draw_library(ui));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                // Content enters with a 220ms ease-out fade and 8px rise when
                // the screen, project, or section changes. Keyboard switches
                // beyond the selection fill get no extra entrance delay.
                let age = now().duration_since(self.view_changed);
                let t = ease_out(age.as_secs_f32() / TRANSITION.as_secs_f32());
                ui.set_opacity(t);
                ui.add_space((1.0 - t) * 8.0);
                if !self.database_ready() {
                    self.draw_db_banner(ui);
                    ui.add_space(12.0);
                }
                match self.screen {
                    Screen::Settings => {
                        egui::ScrollArea::vertical()
                            .auto_shrink(false)
                            .id_salt("settings-scroll")
                            .show(ui, |ui| self.draw_settings(ui));
                    }
                    Screen::Workspace => {
                        if self.selected.is_some() {
                            self.draw_workspace(ui);
                        } else {
                            self.draw_first_run(ui);
                        }
                    }
                }
            });

        self.draw_create_modal(ctx);
        self.draw_delete_modal(ctx);
        self.draw_about_modal(ctx);
        self.draw_help_modal(ctx);
        self.draw_toasts(ctx);
    }
}

fn now() -> Instant {
    Instant::now()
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
    button_impl(ui, label, kind, 0.0, true, None)
}

fn button_icon(
    ui: &mut egui::Ui,
    label: &str,
    kind: Btn,
    icon: Glyph,
    min_width: f32,
) -> egui::Response {
    button_impl(ui, label, kind, min_width, true, Some(icon))
}

fn button_disabled(ui: &mut egui::Ui, label: &str, kind: Btn) -> egui::Response {
    button_impl(ui, label, kind, 0.0, false, None)
}

fn button_impl(
    ui: &mut egui::Ui,
    label: &str,
    kind: Btn,
    min_width: f32,
    enabled: bool,
    icon: Option<Glyph>,
) -> egui::Response {
    let color = match kind {
        Btn::Primary | Btn::Danger => egui::Color32::WHITE,
        Btn::Secondary => TEXT,
        Btn::Quiet => TEXT_DIM,
        Btn::QuietDanger => DANGER_TEXT,
    };
    let font = egui::FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color);
    let icon_w = if icon.is_some() { 16.0 + 7.0 } else { 0.0 };
    let pad = egui::vec2(13.0, 5.0);
    let size = egui::vec2(
        (galley.size().x + icon_w + pad.x * 2.0).max(min_width),
        BTN_H.max(galley.size().y + pad.y * 2.0),
    );
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let (base, hover, pressed) = match kind {
            Btn::Primary => (ACCENT, ACCENT_HOVER, ACCENT_HOVER),
            Btn::Secondary => (BG_CARD, BG_RAISED, BG_SUNK),
            Btn::Quiet => (egui::Color32::TRANSPARENT, BG_RAISED, BG_SUNK),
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
        // Press feedback: the rect scales to 0.97 about its center while held.
        let inset = 1.2 * press_t;
        let rect = rect.shrink(inset);
        let fill = if ui.is_enabled() {
            mix(mix(base, hover, hover_t), pressed, press_t)
        } else {
            BG_SUNK
        };
        let text_color = if ui.is_enabled() { color } else { TEXT_SOFT };
        let painter = ui.painter();
        painter.rect_filled(rect, 7, fill);
        if !matches!(kind, Btn::Primary | Btn::Danger | Btn::Quiet) {
            painter.rect_stroke(
                rect,
                7,
                stroke(1.0, STROKE_STRONG),
                egui::StrokeKind::Inside,
            );
        }
        let total_w = galley.size().x + icon_w;
        let center = rect.center();
        if let Some(glyph) = icon {
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(center.x - total_w / 2.0 + 8.0, center.y),
                egui::vec2(16.0, 16.0),
            );
            draw_icon(painter, icon_rect, glyph, text_color, fill);
        }
        let text_x = center.x + if icon.is_some() { icon_w / 2.0 } else { 0.0 };
        painter.text(
            egui::pos2(text_x, center.y),
            egui::Align2::CENTER_CENTER,
            label,
            font.clone(),
            text_color,
        );
        if response.has_focus() {
            painter.rect_stroke(
                rect.expand(2.0),
                9,
                stroke(2.0, FOCUS),
                egui::StrokeKind::Outside,
            );
        }
        if ui.is_enabled() {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    })
    .inner
}

/// Small quiet square for row delete and dialog close. Always tooltip labelled.
fn icon_button(
    ui: &mut egui::Ui,
    glyph: Glyph,
    tooltip: &str,
    danger: bool,
    bg: egui::Color32,
) -> egui::Response {
    let size = egui::vec2(28.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.10);
    let press_t = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.06,
    );
    let fill = if danger {
        mix(egui::Color32::TRANSPARENT, DANGER_BG, hover_t.max(press_t))
    } else {
        mix(egui::Color32::TRANSPARENT, BG_RAISED, hover_t.max(press_t))
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect.shrink(1.2 * press_t), 7, fill);
    }
    let color = if danger && hover_t > 0.3 {
        DANGER_TEXT
    } else {
        TEXT_DIM
    };
    draw_icon(ui.painter(), rect.shrink(6.0), glyph, color, bg);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            9,
            stroke(2.0, FOCUS),
            egui::StrokeKind::Outside,
        );
    }
    response
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A toggleable filter chip with a real count and an optional status dot.
fn chip(
    ui: &mut egui::Ui,
    label: &str,
    count: usize,
    selected: bool,
    dot: Option<egui::Color32>,
) -> egui::Response {
    let text = if count > 0 || selected {
        format!("{label} {count}")
    } else {
        label.to_owned()
    };
    let font = egui::FontId::proportional(11.5);
    let color = if selected { ACCENT_INK } else { TEXT_DIM };
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), font.clone(), color);
    let dot_w = if dot.is_some() { 14.0 } else { 0.0 };
    let size = egui::vec2(galley.size().x + dot_w + 20.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.10);
    let press_t = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.06,
    );
    let fill = if selected {
        mix(ACCENT_SOFT, BG_RAISED, press_t * 0.4)
    } else {
        mix(BG_CARD, BG_RAISED, hover_t.max(press_t))
    };
    let line = if selected { ACCENT_BORDER } else { STROKE };
    let r = rect.shrink(1.2 * press_t);
    let painter = ui.painter();
    painter.rect_filled(r, 7, fill);
    painter.rect_stroke(r, 7, stroke(1.0, line), egui::StrokeKind::Inside);
    let mut tx = r.left() + 10.0;
    if let Some(dot_color) = dot {
        painter.circle_filled(egui::pos2(tx + 4.0, r.center().y), 4.0, dot_color);
        tx += 14.0;
    }
    painter.galley(
        egui::pos2(tx, r.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    if response.has_focus() {
        painter.rect_stroke(
            rect.expand(2.0),
            9,
            stroke(2.0, FOCUS),
            egui::StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn card(ui: &mut egui::Ui, margin: egui::Margin, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(stroke(1.0, STROKE))
        .corner_radius(10)
        .inner_margin(margin)
        .show(ui, |ui| {
            // Frame content inherits the parent layout; a card's content is
            // always a vertical stack regardless of where the card sits.
            ui.vertical(|ui| add(ui));
        });
}

/// One line of text elided to `max_w`, with the full value as a hover tooltip.
/// Returns the response so callers can chain cursor behaviour.
fn elided_label(
    ui: &mut egui::Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_w: f32,
) -> egui::Response {
    let galley = elided(ui.painter(), text, font, color, max_w);
    let h = galley.size().y + 2.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(galley.size().x.min(max_w), h),
        egui::Sense::hover(),
    );
    ui.painter()
        .galley(rect.left_top() + egui::vec2(0.0, 1.0), galley, color);
    if rect.width() < max_w {
        response
    } else {
        response.on_hover_text(text.to_owned())
    }
}

/// Center a column of at most `max_w` inside the available width.
fn centered(ui: &mut egui::Ui, max_w: f32, add: impl FnOnce(&mut egui::Ui)) {
    let avail = ui.available_width();
    let w = max_w.min(avail);
    let side = ((avail - w) / 2.0).max(0.0);
    let h = ui.available_height();
    ui.horizontal(|ui| {
        ui.add_space(side);
        ui.allocate_ui_with_layout(
            egui::vec2(w, h),
            egui::Layout::top_down(egui::Align::Center),
            add,
        );
    });
}

/// Quiet fact pills for empty states: real properties, no invented data.
fn fact_chips(ui: &mut egui::Ui, items: &[&str]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        for item in items {
            egui::Frame::new()
                .fill(BG_SUNK)
                .stroke(stroke(1.0, STROKE))
                .corner_radius(7)
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(*item).size(11.5).color(TEXT_DIM));
                });
        }
    });
}

fn stat_tile(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    value: &str,
    sub: &str,
    go: Option<Section>,
) -> bool {
    let mut tile = egui::Rect::NOTHING;
    card(ui, egui::Margin::symmetric(14, 12), |ui| {
        ui.set_width(width);
        ui.label(egui::RichText::new(label).size(11.5).color(TEXT_DIM));
        ui.add_space(2.0);
        ui.label(egui::RichText::new(value).strong().size(20.0).color(TEXT));
        if sub.is_empty() {
            ui.add_space(15.0);
        } else {
            ui.label(egui::RichText::new(sub).size(11.0).color(TEXT_SOFT));
        }
        tile = ui.min_rect();
    });
    let Some(target) = go else {
        return false;
    };
    let _ = target;
    let response = ui.interact(tile, egui::Id::new(("tile", label)), egui::Sense::click());
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
    if hover_t > 0.01 {
        ui.painter().rect_stroke(
            tile,
            10,
            stroke(1.0, mix(STROKE, ACCENT_BORDER, hover_t)),
            egui::StrokeKind::Inside,
        );
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(tile.right() - 14.0, tile.top() + 16.0),
            egui::vec2(14.0, 14.0),
        );
        draw_icon(
            ui.painter(),
            icon_rect,
            Glyph::ChevronRight,
            ACCENT_INK.gamma_multiply(hover_t),
            BG_CARD,
        );
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.clicked()
}

/// A status dot that properly advances the cursor.
fn status_dot(ui: &mut egui::Ui, color: egui::Color32, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(radius * 2.0 + 8.0, radius * 2.0 + 8.0),
        egui::Sense::hover(),
    );
    ui.painter().circle_filled(rect.center(), radius, color);
}

/// Label above value in the finding detail pane.
fn detail_section(ui: &mut egui::Ui, label: &str, text: &str) {
    if text.is_empty() {
        return;
    }
    ui.label(egui::RichText::new(label).size(10.5).color(TEXT_DIM));
    ui.add_space(1.0);
    ui.add(
        egui::Label::new(egui::RichText::new(text).size(12.0).color(TEXT))
            .wrap_mode(egui::TextWrapMode::Wrap),
    );
    ui.add_space(10.0);
}

fn metric(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(egui::RichText::new(label).small().color(TEXT_DIM));
    ui.label(egui::RichText::new(value).size(12.5).color(TEXT));
    ui.end_row();
}

/// Solve column widths between header and rows: fixed columns keep their
/// width, flexible columns share the rest by weight and never drop below
/// their minimum unless the window forces it. The widths always sum to
/// `total`, so text can never run past the card at any window size.
fn solve_columns(total: f32, specs: &[(f32, f32, bool)]) -> Vec<f32> {
    let fixed: f32 = specs.iter().filter(|s| s.2).map(|s| s.0).sum();
    let flex: Vec<&(f32, f32, bool)> = specs.iter().filter(|s| !s.2).collect();
    let min_sum: f32 = flex.iter().map(|s| s.0).sum();
    let weight_sum: f32 = flex.iter().map(|s| s.1).sum::<f32>().max(0.001);
    let rem = (total - fixed).max(0.0);
    let mut widths = Vec::with_capacity(specs.len());
    for (min_w, weight, is_fixed) in specs {
        if *is_fixed {
            widths.push(*min_w);
        } else if rem <= min_sum {
            let scale = if min_sum > 0.0 { rem / min_sum } else { 0.0 };
            widths.push(min_w * scale);
        } else {
            widths.push(min_w + (rem - min_sum) * weight / weight_sum);
        }
    }
    widths
}

/// Sunken header row for tables, painted at the same x offsets as the rows.
fn table_header(ui: &mut egui::Ui, total_w: f32, labels: &[&str], widths: &[f32], rights: &[bool]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total_w, 26.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6, BG_SUNK);
    let font = egui::FontId::proportional(10.5);
    let mut x = rect.left() + 10.0;
    for (i, label) in labels.iter().enumerate() {
        let w = widths[i];
        let galley = elided(painter, label, font.clone(), TEXT_DIM, (w - 12.0).max(0.0));
        if rights[i] {
            painter.galley(
                egui::pos2(
                    x + w - 6.0 - galley.size().x,
                    rect.center().y - galley.size().y / 2.0,
                ),
                galley,
                TEXT_DIM,
            );
        } else {
            painter.galley(
                egui::pos2(x, rect.center().y - galley.size().y / 2.0),
                galley,
                TEXT_DIM,
            );
        }
        x += w;
    }
}

/// Paint one table cell, elided to its column, left or right aligned.
#[allow(clippy::too_many_arguments)]
fn cell_text(
    painter: &egui::Painter,
    x: f32,
    cy: f32,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_w: f32,
    right: bool,
) {
    let galley = elided(painter, text, font, color, max_w);
    let gx = if right { x - galley.size().x } else { x };
    painter.galley(egui::pos2(gx, cy - galley.size().y / 2.0), galley, color);
}

impl GridLoomApp {
    // Library (sidebar) ---------------------------------------------------------

    fn draw_library(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
            draw_workbook_mark(ui.painter(), rect);
            ui.label(
                egui::RichText::new("GridLoom")
                    .strong()
                    .size(15.0)
                    .color(RAIL_TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(self.state.app_info().version)
                        .size(11.0)
                        .color(TEXT_SOFT),
                );
            });
        });
        ui.add_space(14.0);

        let full_w = ui.available_width();
        if button_icon(ui, "New project", Btn::Primary, Glyph::Plus, full_w).clicked() {
            self.open_create_form();
        }
        ui.add_space(10.0);
        let search_w = ui.available_width();
        ui.add(
            egui::TextEdit::singleline(&mut self.project_search)
                .desired_width(search_w)
                .hint_text("Search projects"),
        );
        ui.add_space(8.0);
        let query = self.project_search.trim().to_lowercase();
        let total = self.projects.len();
        let filtered: Vec<ProjectSummary> = self
            .projects
            .iter()
            .filter(|p| {
                query.is_empty()
                    || p.name.to_lowercase().contains(&query)
                    || p.root_path.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        ui.label(
            egui::RichText::new(if query.is_empty() {
                format!("{total} project{}", if total == 1 { "" } else { "s" })
            } else {
                format!("{} of {total} projects", filtered.len())
            })
            .size(11.0)
            .color(TEXT_SOFT),
        );
        ui.add_space(6.0);

        let list_h = (ui.available_height() - 122.0).max(120.0);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .max_height(list_h)
            .id_salt("library-projects")
            .show(ui, |ui| {
                if total == 0 {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new("No projects yet. Add a folder to get started.")
                            .size(12.0)
                            .color(TEXT_DIM),
                    );
                    return;
                }
                if filtered.is_empty() {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(format!(
                            "No projects match \u{201C}{}\u{201D}.",
                            self.project_search.trim()
                        ))
                        .size(12.0)
                        .color(TEXT_DIM),
                    );
                    ui.add_space(6.0);
                    if button(ui, "Clear search", Btn::Quiet).clicked() {
                        self.project_search.clear();
                    }
                    return;
                }
                let selected_id = self.selected.as_ref().map(|p| p.id);
                for project in &filtered {
                    self.project_row(ui, project, selected_id == Some(project.id));
                    ui.add_space(6.0);
                }
            });

        ui.add_space(4.0);
        let sep = ui.cursor().left_top();
        let sep_w = ui.available_width();
        ui.painter().line_segment(
            [sep + egui::vec2(0.0, 4.0), sep + egui::vec2(sep_w, 4.0)],
            stroke(1.0, STROKE),
        );
        ui.add_space(12.0);
        if self.side_row(
            ui,
            Glyph::Settings,
            "Settings",
            self.screen == Screen::Settings,
        ) && self.screen != Screen::Settings
        {
            self.screen = Screen::Settings;
            self.touch();
        }
        if self.side_row(ui, Glyph::Help, "How it works", false) {
            self.show_help = true;
        }
        if self.side_row(ui, Glyph::Info, "About", false) {
            self.show_about = true;
        }
    }

    fn side_row(&mut self, ui: &mut egui::Ui, glyph: Glyph, label: &str, selected: bool) -> bool {
        let width = ui.available_width();
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, 32.0), egui::Sense::click());
        let hover_t =
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
        let sel_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("sel"), selected, 0.15);
        let press_t = ui.ctx().animate_bool_with_time(
            response.id.with("press"),
            response.is_pointer_button_down_on(),
            0.06,
        );
        let bg = mix(RAIL, RAIL_HOVER, hover_t.max(press_t * 0.7));
        let bg = mix(bg, RAIL_ACTIVE, sel_t * 0.55);
        if hover_t > 0.01 || sel_t > 0.01 || press_t > 0.01 {
            ui.painter().rect_filled(rect.shrink(1.2 * press_t), 8, bg);
        }
        let color = mix(TEXT_DIM, RAIL_TEXT, sel_t.max(hover_t * 0.6));
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            egui::vec2(16.0, 16.0),
        );
        draw_icon(ui.painter(), icon_rect, glyph, color, RAIL);
        let font = egui::FontId::proportional(12.5);
        let galley = elided(
            ui.painter(),
            label,
            font.clone(),
            color,
            rect.width() - 44.0,
        );
        ui.painter().galley(
            egui::pos2(rect.left() + 42.0, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                10,
                stroke(2.0, FOCUS),
                egui::StrokeKind::Outside,
            );
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    }

    fn project_row(&mut self, ui: &mut egui::Ui, project: &ProjectSummary, is_open: bool) {
        let width = ui.available_width();
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, 58.0), egui::Sense::click());
        let hover_t =
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
        let sel_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("sel"), is_open, 0.15);
        let press_t = ui.ctx().animate_bool_with_time(
            response.id.with("press"),
            response.is_pointer_button_down_on(),
            0.06,
        );
        // Register the delete hit-area before borrowing the painter.
        let mut delete_resp: Option<egui::Response> = None;
        let mut delete_rect = egui::Rect::NOTHING;
        let mut delete_hover = false;
        let mut delete_focus = false;
        let mut delete_clicked = false;
        if hover_t > 0.05 || is_open {
            let del_rect = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 17.0, rect.center().y),
                egui::vec2(26.0, 26.0),
            );
            let dresp = ui.allocate_rect(del_rect, egui::Sense::click());
            delete_rect = dresp.rect;
            delete_hover = dresp.hovered() || dresp.has_focus();
            delete_focus = dresp.has_focus();
            delete_clicked = dresp.clicked();
            delete_resp = Some(dresp);
        }
        let painter = ui.painter();
        let fill = mix(
            mix(RAIL, RAIL_HOVER, hover_t.max(press_t * 0.6)),
            ACCENT_SOFT,
            sel_t,
        );
        if hover_t > 0.01 || sel_t > 0.01 || press_t > 0.01 {
            painter.rect_filled(rect.shrink(1.2 * press_t), 8, fill);
        }
        if sel_t > 0.01 {
            painter.rect_stroke(
                rect,
                8,
                stroke(1.0, ACCENT_BORDER.gamma_multiply(sel_t)),
                egui::StrokeKind::Inside,
            );
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.expand(2.0),
                10,
                stroke(2.0, FOCUS),
                egui::StrokeKind::Outside,
            );
        }

        let scanning = self.is_scanning(project.id);
        let dot_color = if scanning {
            RUNNING
        } else {
            project
                .latest_run
                .as_ref()
                .map(|run| run_status_color(run.status))
                .unwrap_or(STROKE_STRONG)
        };
        painter.circle_filled(
            egui::pos2(rect.left() + 14.0, rect.center().y),
            4.0,
            dot_color,
        );

        let text_x = rect.left() + 26.0;
        let del_w = 34.0;
        let avail_text = (rect.right() - text_x - del_w).max(40.0);
        let name_g = elided(
            painter,
            &project.name,
            egui::FontId::proportional(12.5),
            RAIL_TEXT,
            avail_text,
        );
        painter.galley(egui::pos2(text_x, rect.top() + 8.0), name_g, RAIL_TEXT);
        let path_g = elided(
            painter,
            &project.root_path,
            egui::FontId::monospace(10.5),
            TEXT_SOFT,
            avail_text,
        );
        painter.galley(egui::pos2(text_x, rect.top() + 25.0), path_g, TEXT_SOFT);

        let meta = if scanning {
            "Scanning".to_string()
        } else {
            project_meta(project)
        };
        let meta_color = if scanning { RUNNING } else { TEXT_DIM };
        let meta_g = elided(
            painter,
            &meta,
            egui::FontId::proportional(11.0),
            meta_color,
            avail_text,
        );
        painter.galley(egui::pos2(text_x, rect.top() + 41.0), meta_g, meta_color);

        if let Some(dresp) = delete_resp {
            if delete_hover {
                painter.rect_filled(delete_rect, 7, DANGER_BG);
            }
            draw_icon(
                painter,
                delete_rect.shrink(5.0),
                Glyph::Trash,
                if delete_hover { DANGER_TEXT } else { TEXT_DIM },
                RAIL,
            );
            if delete_focus {
                painter.rect_stroke(
                    delete_rect.expand(2.0),
                    9,
                    stroke(2.0, FOCUS),
                    egui::StrokeKind::Outside,
                );
            }
            dresp
                .on_hover_text("Delete project")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if delete_clicked {
            self.delete_target = Some(project.clone());
            self.delete_error = None;
            return;
        }
        if response.clicked() {
            let id = project.id;
            response.on_hover_text(format!("{}\n{}", project.name, project.root_path));
            if self.screen != Screen::Workspace || !is_open {
                self.open_project(id);
            }
        } else {
            response.on_hover_text(format!("{}\n{}", project.name, project.root_path));
        }
    }

    // Workspace shell -----------------------------------------------------------

    fn draw_db_banner(&mut self, ui: &mut egui::Ui) {
        let info = self.state.app_info();
        egui::Frame::new()
            .fill(DANGER_BG)
            .stroke(stroke(1.0, DANGER))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    draw_icon(ui.painter(), rect, Glyph::Alert, DANGER_TEXT, DANGER_BG);
                    ui.label(
                        egui::RichText::new("Local database unavailable")
                            .strong()
                            .color(DANGER_TEXT),
                    );
                });
                ui.add_space(2.0);
                let detail = info
                    .database_error
                    .clone()
                    .unwrap_or_else(|| "Projects cannot be loaded or saved.".to_string());
                ui.label(egui::RichText::new(detail).size(12.0).color(TEXT_DIM));
            });
    }

    fn draw_workspace(&mut self, ui: &mut egui::Ui) {
        let Some(project) = self.selected.clone() else {
            self.draw_first_run(ui);
            return;
        };
        let scanning = self.is_scanning(project.id);
        let latest = project.latest_run.clone();
        let database_ready = self.database_ready();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                let title_max = (ui.available_width() - 360.0).max(160.0);
                elided_label(
                    ui,
                    &project.name,
                    egui::FontId::proportional(18.0),
                    TEXT,
                    title_max,
                );
                ui.add_space(1.0);
                let path_max = (ui.available_width() - 360.0).max(160.0);
                elided_label(
                    ui,
                    &project.root_path,
                    egui::FontId::monospace(11.0),
                    TEXT_SOFT,
                    path_max,
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let scan_label = if scanning {
                    "Scanning"
                } else if latest.is_some() {
                    "Scan again"
                } else {
                    "Run scan"
                };
                let scan_enabled = !scanning && database_ready;
                let resp = button_impl(
                    ui,
                    scan_label,
                    if scanning { Btn::Quiet } else { Btn::Primary },
                    0.0,
                    scan_enabled,
                    Some(Glyph::Play),
                );
                if scan_enabled && resp.clicked() {
                    self.start_scan();
                }
                ui.add_space(8.0);
                if button_icon(ui, "Refresh", Btn::Secondary, Glyph::Refresh, 0.0).clicked() {
                    self.refresh_selected();
                    self.reload_report();
                    if let Err(message) = self.refresh_projects() {
                        self.push_toast(message, Tone::Error);
                    }
                }
                if let Some(run) = &latest {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(BG_SUNK)
                        .stroke(stroke(1.0, STROKE))
                        .corner_radius(7)
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                status_dot(ui, run_status_color(run.status), 4.0);
                                ui.label(
                                    egui::RichText::new(scan_status_label(run.status))
                                        .size(11.5)
                                        .color(run_status_color(run.status)),
                                );
                            });
                        });
                }
            });
        });
        ui.add_space(12.0);
        self.segmented(ui);
        ui.add_space(16.0);

        match self.section {
            Section::Overview => {
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .id_salt("overview-scroll")
                    .show(ui, |ui| self.draw_overview(ui));
            }
            Section::Workbooks => self.draw_workbooks(ui),
            Section::Findings => self.draw_findings(ui),
            Section::Dependencies => self.draw_dependencies(ui),
        }
    }

    /// Project sections live here, inside the project, never in a global bar.
    fn segmented(&mut self, ui: &mut egui::Ui) {
        let workbooks_count = self
            .report
            .as_ref()
            .map(|report| report.files.len() + report.unsupported_files.len());
        let findings_count = self.report.as_ref().map(|r| r.totals.findings_total);
        egui::Frame::new()
            .fill(BG_SUNK)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(9)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
                    for (section, glyph, label) in SECTIONS {
                        let count = match section {
                            Section::Workbooks => workbooks_count,
                            Section::Findings => findings_count,
                            _ => None,
                        };
                        let selected = self.section == section;
                        let font = egui::FontId::proportional(12.5);
                        let base_color = if selected { TEXT } else { TEXT_DIM };
                        let text_g =
                            ui.painter()
                                .layout_no_wrap(label.to_owned(), font.clone(), base_color);
                        let badge_w = match count {
                            Some(c) if c > 0 => {
                                ui.painter()
                                    .layout_no_wrap(
                                        format_count_usize(c),
                                        egui::FontId::proportional(10.5),
                                        TEXT,
                                    )
                                    .size()
                                    .x
                                    + 16.0
                            }
                            _ => 0.0,
                        };
                        let w = 16.0 + 7.0 + text_g.size().x + badge_w + 24.0;
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(w, 30.0), egui::Sense::click());
                        let hover_t = ui.ctx().animate_bool_with_time(
                            response.id.with("hover"),
                            response.hovered(),
                            0.12,
                        );
                        let sel_t = ui.ctx().animate_bool_with_time(
                            response.id.with("sel"),
                            selected,
                            0.15,
                        );
                        let press_t = ui.ctx().animate_bool_with_time(
                            response.id.with("press"),
                            response.is_pointer_button_down_on(),
                            0.06,
                        );
                        let r = rect.shrink(1.2 * press_t);
                        let fill = mix(
                            mix(BG_SUNK, BG_RAISED, hover_t.max(press_t * 0.5)),
                            BG_CARD,
                            sel_t,
                        );
                        if sel_t > 0.01 || hover_t > 0.01 {
                            ui.painter().rect_filled(r, 7, fill);
                        }
                        if sel_t > 0.01 {
                            ui.painter().rect_stroke(
                                r,
                                7,
                                stroke(1.0, mix(STROKE, ACCENT_BORDER, sel_t)),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                rect.expand(2.0),
                                9,
                                stroke(2.0, FOCUS),
                                egui::StrokeKind::Outside,
                            );
                        }
                        let color = mix(TEXT_DIM, TEXT, sel_t.max(hover_t * 0.5));
                        let iy = r.center().y;
                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(r.left() + 15.0, iy),
                            egui::vec2(16.0, 16.0),
                        );
                        draw_icon(ui.painter(), icon_rect, glyph, color, BG_SUNK);
                        let text_g =
                            ui.painter()
                                .layout_no_wrap(label.to_owned(), font.clone(), color);
                        ui.painter().galley(
                            egui::pos2(r.left() + 30.0, iy - text_g.size().y / 2.0),
                            text_g,
                            color,
                        );
                        if badge_w > 0.0 {
                            let c = count.expect("badge count");
                            let bt = format_count_usize(c);
                            let bg_font = egui::FontId::proportional(10.5);
                            let bg_color = if selected { ACCENT_INK } else { TEXT_DIM };
                            let bg_g =
                                ui.painter()
                                    .layout_no_wrap(bt.clone(), bg_font.clone(), bg_color);
                            let badge = egui::Rect::from_center_size(
                                egui::pos2(r.right() - badge_w / 2.0 - 6.0, iy),
                                bg_g.size() + egui::vec2(14.0, 3.0),
                            );
                            ui.painter().rect_filled(
                                badge,
                                7,
                                if selected { RAIL_ACTIVE } else { BG_CARD },
                            );
                            ui.painter()
                                .galley(badge.center() - bg_g.size() / 2.0, bg_g, bg_color);
                        }
                        let clicked = response.clicked();
                        let shortcut = match section {
                            Section::Overview => "1",
                            Section::Workbooks => "2",
                            Section::Findings => "3",
                            Section::Dependencies => "4",
                        };
                        response
                            .on_hover_text(format!("{label} ({shortcut})"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if clicked {
                            self.set_section(section);
                        }
                    }
                });
            });
    }

    // First run -----------------------------------------------------------------

    fn draw_first_run(&mut self, ui: &mut egui::Ui) {
        centered(ui, 560.0, |ui| {
            ui.add_space((ui.available_height() * 0.13).max(8.0));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(72.0, 72.0), egui::Sense::hover());
            draw_workbook_mark(ui.painter(), rect);
            ui.add_space(18.0);
            ui.label(
                egui::RichText::new("Inspect a folder of workbooks")
                    .strong()
                    .size(22.0)
                    .color(TEXT),
            );
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "GridLoom reads Excel structure and reports what it finds. Your files are never executed, changed, or uploaded.",
                    )
                    .size(13.0)
                    .color(TEXT_DIM),
                )
                .wrap_mode(egui::TextWrapMode::Wrap),
            );
            ui.add_space(30.0);
            self.flow_rail(ui);
            ui.add_space(30.0);
            if button_icon(
                ui,
                "Add your first project",
                Btn::Primary,
                Glyph::Plus,
                220.0,
            )
            .clicked()
            {
                self.open_create_form();
            }
            ui.add_space(10.0);
            if button_icon(ui, "How scanning works", Btn::Quiet, Glyph::Help, 0.0).clicked() {
                self.show_help = true;
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                draw_icon(ui.painter(), rect, Glyph::Lock, TEXT_DIM, BG);
                ui.label(
                    egui::RichText::new("Local only. Your files stay on this machine.")
                        .size(11.5)
                        .color(TEXT_SOFT),
                );
            });
        });
    }

    /// The product flow as one drawn rail: folder, scan, report. Icon badges
    /// on a connector line with short labels, so the model is seen, not read.
    fn flow_rail(&mut self, ui: &mut egui::Ui) {
        let steps: [(Glyph, &str, &str); 3] = [
            (Glyph::Folder, "Choose a folder", "xlsx and xlsm files"),
            (Glyph::Search, "Run a scan", "read-only, on this machine"),
            (Glyph::Findings, "Read the report", "findings and links"),
        ];
        let total_w = 520.0f32.min(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(egui::vec2(total_w, 94.0), egui::Sense::hover());
        let painter = ui.painter();
        let col_w = total_w / 3.0;
        let badge = 46.0;
        let badge_y = rect.top() + badge / 2.0;
        let centers: Vec<f32> = (0..3)
            .map(|i| rect.left() + col_w * (i as f32 + 0.5))
            .collect();
        painter.line_segment(
            [
                egui::pos2(centers[0], badge_y),
                egui::pos2(centers[2], badge_y),
            ],
            stroke(1.5, STROKE_STRONG),
        );
        for gap in 0..2 {
            let mid = (centers[gap] + centers[gap + 1]) / 2.0;
            let ch = egui::Rect::from_center_size(egui::pos2(mid, badge_y), egui::vec2(15.0, 15.0));
            draw_icon(painter, ch, Glyph::ChevronRight, TEXT_DIM, BG);
        }
        for (i, (glyph, label, caption)) in steps.iter().enumerate() {
            let cx = centers[i];
            let b = egui::Rect::from_center_size(egui::pos2(cx, badge_y), egui::vec2(badge, badge));
            painter.rect_filled(b, 12, BG_CARD);
            painter.rect_stroke(b, 12, stroke(1.0, ACCENT_BORDER), egui::StrokeKind::Inside);
            draw_icon(
                painter,
                egui::Rect::from_center_size(b.center(), egui::vec2(21.0, 21.0)),
                *glyph,
                ACCENT_INK,
                BG_CARD,
            );
            painter.text(
                egui::pos2(cx, rect.top() + 62.0),
                egui::Align2::CENTER_TOP,
                *label,
                egui::FontId::proportional(12.5),
                TEXT,
            );
            painter.text(
                egui::pos2(cx, rect.top() + 78.0),
                egui::Align2::CENTER_TOP,
                *caption,
                egui::FontId::proportional(11.0),
                TEXT_DIM,
            );
        }
    }

    // Overview ------------------------------------------------------------------

    fn draw_overview(&mut self, ui: &mut egui::Ui) {
        let Some(project) = self.selected.clone() else {
            return;
        };
        if self.is_scanning(project.id) {
            if let Some(active) = self.active.clone() {
                self.draw_active_scan(ui, &active);
            }
            return;
        }
        let Some(run) = project.latest_run.clone() else {
            self.draw_no_scans(ui, &project.name);
            return;
        };

        match run.status {
            RunStatus::Running => {
                self.state_ribbon(
                    ui,
                    Glyph::Refresh,
                    RUNNING,
                    "A scan is running in another session",
                    "Refresh when it finishes to see the results here.",
                    Some(("Refresh", Btn::Secondary)),
                );
                return;
            }
            RunStatus::Cancelled | RunStatus::Failed => {
                let cancelled = run.status == RunStatus::Cancelled;
                let title = if cancelled {
                    "Scan cancelled"
                } else {
                    "Scan failed"
                };
                let body = if cancelled {
                    "The scan stopped before finishing. Source workbooks were not modified."
                        .to_string()
                } else {
                    run.error_summary
                        .clone()
                        .unwrap_or_else(|| "No further detail is available.".to_string())
                };
                self.state_ribbon(
                    ui,
                    Glyph::Alert,
                    if cancelled { TEXT_DIM } else { DANGER_TEXT },
                    title,
                    &body,
                    Some(("Run scan again", Btn::Primary)),
                );
                return;
            }
            RunStatus::Completed | RunStatus::Partial => {}
        }

        if run.status == RunStatus::Partial {
            self.state_ribbon(
                ui,
                Glyph::Alert,
                WARNING_TEXT,
                "Partial scan results",
                "Some workbooks could not be fully inspected. Counts cover only what was scanned.",
                Some(("Open workbooks", Btn::Secondary)),
            );
            ui.add_space(14.0);
        }

        ui.horizontal(|ui| {
            status_dot(ui, run_status_color(run.status), 5.0);
            ui.label(
                egui::RichText::new(scan_status_label(run.status))
                    .color(run_status_color(run.status)),
            );
            ui.label(
                egui::RichText::new(format!(
                    "run #{} \u{00B7} {}",
                    run.id,
                    format_timestamp(run.finished_at.or(Some(run.started_at)))
                ))
                .small()
                .color(TEXT_DIM),
            );
        });
        ui.add_space(12.0);

        let report = self.report.clone();
        let error = self.report_error.clone();
        match report {
            Some(report) => self.draw_report_body(ui, &report),
            None => {
                if let Some(error) = error {
                    card(ui, egui::Margin::same(16), |ui| {
                        ui.label(
                            egui::RichText::new("Could not load the stored report")
                                .strong()
                                .color(DANGER_TEXT),
                        );
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(error).size(12.0).color(DANGER_TEXT));
                        ui.add_space(8.0);
                        if button(ui, "Retry", Btn::Secondary).clicked() {
                            self.reload_report();
                        }
                    });
                } else {
                    card(ui, egui::Margin::same(16), |ui| {
                        ui.label(
                            egui::RichText::new("The latest scan has not stored a report yet.")
                                .color(TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        if button(ui, "Refresh", Btn::Secondary).clicked() {
                            self.refresh_selected();
                            self.reload_report();
                        }
                    });
                }
            }
        }
    }

    fn state_ribbon(
        &mut self,
        ui: &mut egui::Ui,
        glyph: Glyph,
        tone: egui::Color32,
        title: &str,
        body: &str,
        action: Option<(&str, Btn)>,
    ) {
        let (fill, line) = if tone == DANGER_TEXT {
            (DANGER_BG, DANGER)
        } else if tone == WARNING_TEXT {
            (WARNING_BG, WARNING_TEXT.gamma_multiply(0.5))
        } else {
            (BG_SUNK, STROKE)
        };
        egui::Frame::new()
            .fill(fill)
            .stroke(stroke(1.0, line))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                    draw_icon(ui.painter(), rect, glyph, tone, fill);
                    ui.add_space(4.0);
                    // Keep the text column clear of the action button at
                    // narrow widths: reserve room for the widest label.
                    let text_w = ui.available_width() - if action.is_some() { 176.0 } else { 0.0 };
                    ui.vertical(|ui| {
                        ui.set_width(text_w.max(150.0));
                        ui.label(egui::RichText::new(title).strong().size(13.0).color(tone));
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(egui::RichText::new(body).size(12.0).color(TEXT_DIM))
                                .wrap_mode(egui::TextWrapMode::Wrap),
                        );
                    });
                    if let Some((label, kind)) = action {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            if button(ui, label, kind).clicked() {
                                match label {
                                    "Run scan again" => self.start_scan(),
                                    "Open workbooks" => self.set_section(Section::Workbooks),
                                    "Refresh" => {
                                        self.refresh_selected();
                                        self.reload_report();
                                        if let Err(message) = self.refresh_projects() {
                                            self.push_toast(message, Tone::Error);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        });
                    }
                });
            });
    }

    fn draw_no_scans(&mut self, ui: &mut egui::Ui, name: &str) {
        centered(ui, 540.0, |ui| {
            ui.add_space((ui.available_height() * 0.12).max(8.0));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(150.0, 118.0), egui::Sense::hover());
            draw_sheet_illustration(ui.painter(), rect);
            ui.add_space(18.0);
            ui.label(
                egui::RichText::new(format!("No scans yet for {name}"))
                    .strong()
                    .size(16.0)
                    .color(TEXT),
            );
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Run a scan to read this folder's structure. Your files stay untouched.",
                    )
                    .size(12.5)
                    .color(TEXT_DIM),
                )
                .wrap_mode(egui::TextWrapMode::Wrap),
            );
            ui.add_space(18.0);
            if button_icon(ui, "Run first scan", Btn::Primary, Glyph::Play, 180.0).clicked() {
                self.start_scan();
            }
            ui.add_space(16.0);
            fact_chips(ui, &["Read-only", "Local only", "Structure only"]);
        });
    }

    fn draw_active_scan(&mut self, ui: &mut egui::Ui, active: &ActiveScan) {
        let determinate = active.stage != "discovering_files" && active.files_seen > 0;
        let target = if determinate {
            (active.files_completed as f32 / active.files_seen as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let ratio = ui
            .ctx()
            .animate_value_with_time(egui::Id::new("scan-progress"), target, 0.22);

        card(ui, egui::Margin::same(16), |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(scan_stage_label(&active.stage))
                        .strong()
                        .size(14.0)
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
                        let pct = (active.files_completed as f32 * 100.0 / active.files_seen as f32)
                            as usize;
                        ui.label(
                            egui::RichText::new(format!(
                                "{}% \u{00B7} {} of {} workbooks",
                                pct,
                                format_count_usize(active.files_completed),
                                format_count_usize(active.files_seen)
                            ))
                            .small()
                            .color(TEXT_DIM),
                        );
                    }
                });
            });
            ui.add_space(10.0);
            ui.add(
                egui::ProgressBar::new(ratio)
                    .desired_height(8.0)
                    .fill(ACCENT),
            );
            if let Some(file) = &active.current_file {
                ui.add_space(6.0);
                elided_label(
                    ui,
                    file,
                    egui::FontId::monospace(11.0),
                    TEXT_SOFT,
                    ui.available_width(),
                );
            }
            ui.add_space(16.0);
            self.stage_rail(ui, active);
        });
        // Keep painting while the live stage pulse and spinner run.
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }

    fn stage_rail(&mut self, ui: &mut egui::Ui, active: &ActiveScan) {
        let current = scan_stage_index(&active.stage).unwrap_or(0);
        let width = ui.available_width();
        let col_w = width / SCAN_STAGES.len() as f32;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 52.0), egui::Sense::hover());
        let painter = ui.painter();
        let node_y = rect.top() + 11.0;
        let centers: Vec<f32> = (0..SCAN_STAGES.len())
            .map(|i| rect.left() + col_w * (i as f32 + 0.5))
            .collect();
        for i in 0..centers.len() - 1 {
            let done = i < current;
            painter.line_segment(
                [
                    egui::pos2(centers[i] + 11.0, node_y),
                    egui::pos2(centers[i + 1] - 11.0, node_y),
                ],
                stroke(2.0, if done { ACCENT } else { STROKE_STRONG }),
            );
        }
        let elapsed = now() - self.view_changed;
        let pulse = ((elapsed.as_secs_f32() * 2.2).sin() + 1.0) / 2.0;
        for (i, stage) in SCAN_STAGES.iter().enumerate() {
            let cx = centers[i];
            let center = egui::pos2(cx, node_y);
            if i < current {
                painter.circle_filled(center, 10.0, ACCENT);
                draw_icon(
                    painter,
                    egui::Rect::from_center_size(center, egui::vec2(12.0, 12.0)),
                    Glyph::Check,
                    egui::Color32::WHITE,
                    ACCENT,
                );
            } else if i == current {
                painter.circle_filled(
                    center,
                    10.0 + pulse * 2.5,
                    ACCENT.gamma_multiply(0.25 + pulse * 0.2),
                );
                painter.circle_filled(center, 6.0, ACCENT);
            } else {
                painter.circle_filled(center, 6.0, BG_SUNK);
                painter.circle_stroke(center, 6.0, stroke(1.5, STROKE_STRONG));
            }
            let label_color = if i <= current { TEXT } else { TEXT_SOFT };
            let font = if i == current {
                egui::FontId::proportional(11.5)
            } else {
                egui::FontId::proportional(11.0)
            };
            let g = elided(painter, stage.label, font, label_color, col_w - 12.0);
            painter.galley(
                egui::pos2(cx - g.size().x / 2.0, node_y + 16.0),
                g,
                label_color,
            );
        }
    }

    fn draw_report_body(&mut self, ui: &mut egui::Ui, report: &ScanReport) {
        let totals = &report.totals;
        let avail = ui.available_width();
        let gap = 10.0;
        let per_row = if avail >= 780.0 { 4 } else { 2 };
        let tile_outer = (avail - gap * (per_row as f32 - 1.0)) / per_row as f32;
        let tile_w = (tile_outer - 28.0).max(90.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
            if stat_tile(
                ui,
                tile_w,
                "Workbooks",
                &format_count_usize(totals.candidate_files),
                "",
                Some(Section::Workbooks),
            ) {
                self.set_section(Section::Workbooks);
            }
            if stat_tile(
                ui,
                tile_w,
                "Findings",
                &format_count_usize(totals.findings_total),
                "",
                Some(Section::Findings),
            ) {
                self.set_section(Section::Findings);
            }
            let formula_sub = if totals.formulas_partial + totals.formulas_unresolved > 0 {
                format!(
                    "{} partial \u{00B7} {} unresolved",
                    format_count_usize(totals.formulas_partial),
                    format_count_usize(totals.formulas_unresolved)
                )
            } else {
                String::new()
            };
            if stat_tile(
                ui,
                tile_w,
                "Formulas",
                &format_count_usize(totals.formulas_total),
                &formula_sub,
                Some(Section::Findings),
            ) {
                self.set_section(Section::Findings);
            }
            let parsed_sub = if totals.partial_files + totals.failed_files > 0 {
                format!(
                    "{} partial \u{00B7} {} failed",
                    format_count_usize(totals.partial_files),
                    format_count_usize(totals.failed_files)
                )
            } else {
                String::new()
            };
            if stat_tile(
                ui,
                tile_w,
                "Parsed",
                &format_count_usize(totals.parsed_files),
                &parsed_sub,
                Some(Section::Workbooks),
            ) {
                self.set_section(Section::Workbooks);
            }
        });
        ui.add_space(14.0);

        let counts = &totals.findings_by_severity;
        let sev_entries: Vec<(egui::Color32, usize, &str)> = SEVERITIES
            .iter()
            .map(|s| {
                let c = match s {
                    Severity::Critical => counts.critical,
                    Severity::High => counts.high,
                    Severity::Medium => counts.medium,
                    Severity::Low => counts.low,
                    Severity::Info => counts.info,
                };
                (severity_color(*s), c, severity_label(*s))
            })
            .collect();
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
        let file_entries: Vec<(egui::Color32, usize, &str)> = vec![
            (file_status_color(FileStatus::Parsed), parsed, "Parsed"),
            (file_status_color(FileStatus::Partial), partial, "Partial"),
            (file_status_color(FileStatus::Failed), failed, "Failed"),
            (file_status_color(FileStatus::Skipped), skipped, "Skipped"),
            (TEXT_SOFT, report.unsupported_files.len(), "Unsupported"),
        ];

        let sev_action = if totals.findings_total > 0 {
            Some(("Open findings", Section::Findings))
        } else {
            Some(("Open workbooks", Section::Workbooks))
        };
        if avail >= 980.0 {
            let inner = avail - 32.0 * 2.0 - 14.0;
            let w1 = inner * 0.57;
            let w2 = inner - w1;
            ui.horizontal_top(|ui| {
                self.bar_card(
                    ui,
                    w1,
                    "Findings by severity",
                    &sev_entries,
                    sev_action,
                    "No findings were recorded. A missing finding is not proof of safety.",
                );
                ui.add_space(14.0);
                self.bar_card(
                    ui,
                    w2,
                    "File outcomes",
                    &file_entries,
                    Some(("Open workbooks", Section::Workbooks)),
                    "No workbooks were found in this folder.",
                );
            });
        } else {
            self.bar_card(
                ui,
                avail - 32.0,
                "Findings by severity",
                &sev_entries,
                sev_action,
                "No findings were recorded. A missing finding is not proof of safety.",
            );
            ui.add_space(14.0);
            self.bar_card(
                ui,
                avail - 32.0,
                "File outcomes",
                &file_entries,
                Some(("Open workbooks", Section::Workbooks)),
                "No workbooks were found in this folder.",
            );
        }
        ui.add_space(12.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(limits_sentence(&self.state.app_info()))
                    .size(11.0)
                    .color(TEXT_SOFT),
            )
            .wrap_mode(egui::TextWrapMode::Wrap),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn bar_card(
        &mut self,
        ui: &mut egui::Ui,
        content_w: f32,
        title: &str,
        entries: &[(egui::Color32, usize, &str)],
        action: Option<(&str, Section)>,
        empty_text: &str,
    ) {
        let total: usize = entries.iter().map(|(_, c, _)| *c).sum();
        card(ui, egui::Margin::same(16), |ui| {
            ui.set_width(content_w);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(title).strong().size(13.0).color(TEXT));
                if let Some((label, target)) = action {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, label, Btn::Secondary).clicked() {
                            self.set_section(target);
                        }
                    });
                }
            });
            ui.add_space(10.0);
            let (bar, _) =
                ui.allocate_exact_size(egui::vec2(content_w, 12.0), egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(bar, 6, BG_SUNK);
            if total > 0 {
                let shown: Vec<&(egui::Color32, usize, &str)> =
                    entries.iter().filter(|(_, c, _)| *c > 0).collect();
                let gaps = 3.0 * (shown.len().saturating_sub(1) as f32);
                let span = (bar.width() - gaps).max(0.0);
                let mut x = bar.left();
                for (color, count, _) in &shown {
                    let seg_w = (span * *count as f32 / total as f32).max(2.0);
                    let seg = egui::Rect::from_min_size(
                        egui::pos2(x, bar.top()),
                        egui::vec2(seg_w.min(bar.right() - x), bar.height()),
                    );
                    painter.rect_filled(seg, 4, *color);
                    x += seg_w + 3.0;
                }
            }
            ui.add_space(10.0);
            if total == 0 {
                ui.label(egui::RichText::new(empty_text).size(11.5).color(TEXT_DIM));
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                    for (color, count, label) in entries {
                        if *count == 0 {
                            continue;
                        }
                        status_dot(ui, *color, 4.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {}",
                                label,
                                format_count_usize(*count)
                            ))
                            .size(11.5)
                            .color(TEXT_DIM),
                        );
                        ui.add_space(12.0);
                    }
                });
            }
        });
    }

    /// Gate for evidence pages: honest states with the resolving action.
    fn report_gate(&mut self, ui: &mut egui::Ui) -> bool {
        match (&self.report, &self.report_error) {
            (Some(_), _) => true,
            (None, Some(error)) => {
                let error = error.clone();
                card(ui, egui::Margin::same(16), |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_top(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                        draw_icon(ui.painter(), rect, Glyph::Alert, DANGER_TEXT, BG_CARD);
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new("Stored report could not be loaded")
                                    .strong()
                                    .size(13.0)
                                    .color(DANGER_TEXT),
                            );
                            ui.add_space(2.0);
                            ui.label(egui::RichText::new(error).size(12.0).color(TEXT_DIM));
                            ui.add_space(10.0);
                            if button(ui, "Retry", Btn::Secondary).clicked() {
                                self.reload_report();
                            }
                        });
                    });
                });
                false
            }
            (None, None) => {
                let has_run = self
                    .selected
                    .as_ref()
                    .and_then(|p| p.latest_run.as_ref())
                    .is_some();
                card(ui, egui::Margin::same(16), |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_top(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                        draw_icon(ui.painter(), rect, Glyph::Info, TEXT_DIM, BG_CARD);
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(if has_run {
                                    "Report not stored yet"
                                } else {
                                    "No scan results yet"
                                })
                                .strong()
                                .size(13.0)
                                .color(TEXT),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(
                                    "Run a scan to build the evidence for this project.",
                                )
                                .size(12.0)
                                .color(TEXT_DIM),
                            );
                            ui.add_space(10.0);
                            if button_icon(ui, "Run scan", Btn::Primary, Glyph::Play, 130.0)
                                .clicked()
                            {
                                self.start_scan();
                            }
                        });
                    });
                });
                false
            }
        }
    }

    // Workbooks -----------------------------------------------------------------

    fn draw_workbooks(&mut self, ui: &mut egui::Ui) {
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

        ui.horizontal(|ui| {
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
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let w = 260.0f32.min(ui.available_width());
                ui.add(
                    egui::TextEdit::singleline(&mut self.wb_filter)
                        .desired_width(w)
                        .hint_text("Filter by path"),
                );
            });
        });
        ui.add_space(10.0);

        card(ui, egui::Margin::symmetric(10, 8), |ui| {
            ui.set_width(ui.available_width());
            let width = ui.available_width();
            let widths = solve_columns(
                width - 20.0,
                &[
                    (120.0, 3.0, false),
                    (64.0, 0.0, true),
                    (130.0, 0.0, true),
                    (64.0, 0.0, true),
                    (76.0, 0.0, true),
                    (80.0, 0.0, true),
                ],
            );
            table_header(
                ui,
                width,
                &["Path", "Format", "Status", "Sheets", "Formulas", "Size"],
                &widths,
                &[false, false, false, true, true, true],
            );
            ui.add_space(4.0);
            let max_h = (ui.available_height() - 4.0).max(120.0);
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .max_height(max_h)
                .id_salt("workbooks-rows")
                .show_rows(ui, 30.0, shown.len(), |ui, range| {
                    for index in range {
                        let row = shown[index];
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::hover());
                        let hover_t = ui.ctx().animate_bool_with_time(
                            response.id.with(("wb-hover", row.path.as_str())),
                            response.hovered(),
                            0.10,
                        );
                        let painter = ui.painter();
                        if hover_t > 0.01 {
                            painter.rect_filled(
                                rect.expand2(egui::vec2(0.0, -1.0)),
                                5,
                                mix(egui::Color32::TRANSPARENT, BG_RAISED, hover_t),
                            );
                        }
                        let cy = rect.center().y;
                        let font = egui::FontId::proportional(12.0);
                        let mut x = rect.left() + 10.0;
                        cell_text(
                            painter,
                            x,
                            cy,
                            &row.path,
                            font.clone(),
                            TEXT,
                            widths[0] - 12.0,
                            false,
                        );
                        x += widths[0];
                        cell_text(
                            painter,
                            x,
                            cy,
                            &row.format,
                            font.clone(),
                            TEXT_DIM,
                            widths[1] - 12.0,
                            false,
                        );
                        x += widths[1];
                        painter.circle_filled(egui::pos2(x + 4.0, cy), 4.0, row.status_color);
                        cell_text(
                            painter,
                            x + 14.0,
                            cy,
                            row.status,
                            font.clone(),
                            row.status_color,
                            widths[2] - 20.0,
                            false,
                        );
                        x += widths[2];
                        for (value, w) in [
                            (&row.sheets, widths[3]),
                            (&row.formulas, widths[4]),
                            (&row.size, widths[5]),
                        ] {
                            cell_text(
                                painter,
                                x + w - 6.0,
                                cy,
                                value,
                                font.clone(),
                                TEXT,
                                w - 12.0,
                                true,
                            );
                            x += w;
                        }
                        painter.line_segment(
                            [
                                egui::pos2(rect.left() + 10.0, rect.bottom()),
                                egui::pos2(rect.right() - 10.0, rect.bottom()),
                            ],
                            stroke(1.0, STROKE),
                        );
                        response.on_hover_text(row.path.clone());
                    }
                });
            if shown.is_empty() {
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(if rows.is_empty() {
                            "No workbooks were found in this folder."
                        } else {
                            "No workbooks match the filter."
                        })
                        .size(12.0)
                        .color(TEXT_DIM),
                    );
                    if !filter.is_empty() && button(ui, "Clear filter", Btn::Quiet).clicked() {
                        self.wb_filter.clear();
                    }
                });
                ui.add_space(10.0);
            }
        });
    }

    // Findings ------------------------------------------------------------------

    fn draw_findings(&mut self, ui: &mut egui::Ui) {
        if !self.report_gate(ui) {
            return;
        }
        let Some(report) = self.report.clone() else {
            return;
        };

        let by_severity = &report.totals.findings_by_severity;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if chip(
                ui,
                "All",
                report.findings.len(),
                self.finding_filter.is_none(),
                None,
            )
            .clicked()
            {
                self.finding_filter = None;
                self.selected_finding = None;
                self.detail_born = None;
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
                if chip(
                    ui,
                    severity_label(severity),
                    count,
                    selected,
                    Some(severity_color(severity)),
                )
                .clicked()
                {
                    self.finding_filter = if selected { None } else { Some(severity) };
                    self.selected_finding = None;
                    self.detail_born = None;
                }
            }
            let w = 240.0f32.min(ui.available_width());
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.finding_search)
                    .desired_width(w)
                    .hint_text("Filter findings"),
            );
            if resp.changed() {
                self.selected_finding = None;
                self.detail_born = None;
            }
        });
        ui.add_space(12.0);

        if report.findings.is_empty() {
            card(ui, egui::Margin::same(16), |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("No findings recorded")
                        .strong()
                        .size(13.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "This scan found nothing to flag. That is not proof the workbooks are safe.",
                    )
                    .size(12.0)
                    .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                if button(ui, "Open workbooks", Btn::Secondary).clicked() {
                    self.set_section(Section::Workbooks);
                }
            });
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

        let avail = ui.available_width();
        let detail_finding = self
            .selected_finding
            .and_then(|idx| report.findings.get(idx).cloned());
        let wide_detail = avail >= 1024.0 && detail_finding.is_some();

        if wide_detail {
            let finding = detail_finding.expect("wide detail finding");
            let detail_w = 340.0;
            let table_w = avail - detail_w - 14.0;
            ui.horizontal_top(|ui| {
                let h = ui.available_height();
                ui.allocate_ui_with_layout(
                    egui::vec2(table_w, h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.draw_findings_table(ui, &report, &indices, table_w, h - 4.0);
                    },
                );
                ui.add_space(14.0);
                let h = ui.available_height();
                ui.allocate_ui_with_layout(
                    egui::vec2(detail_w, h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        // Long evidence scrolls inside its pane.
                        egui::ScrollArea::vertical()
                            .auto_shrink(false)
                            .id_salt("finding-detail-pane")
                            .show(ui, |ui| {
                                self.draw_finding_detail(ui, &finding);
                            });
                    },
                );
            });
        } else if let Some(finding) = &detail_finding {
            // Stacked layout: the page scrolls so the full detail is reachable.
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .id_salt("findings-page")
                .show(ui, |ui| {
                    self.draw_findings_table(ui, &report, &indices, avail, 300.0);
                    ui.add_space(12.0);
                    self.draw_finding_detail(ui, finding);
                });
        } else {
            let h = (ui.available_height() - 4.0).max(160.0);
            self.draw_findings_table(ui, &report, &indices, avail, h);
        }
    }

    fn draw_findings_table(
        &mut self,
        ui: &mut egui::Ui,
        report: &Arc<ScanReport>,
        indices: &[usize],
        outer_w: f32,
        height: f32,
    ) {
        card(ui, egui::Margin::symmetric(10, 8), |ui| {
            ui.set_width(outer_w - 20.0);
            let width = ui.available_width();
            let widths = solve_columns(
                width - 20.0,
                &[
                    (104.0, 0.0, true),
                    (96.0, 1.0, false),
                    (108.0, 0.0, true),
                    (120.0, 1.2, false),
                    (150.0, 2.0, false),
                ],
            );
            table_header(
                ui,
                width,
                &["Severity", "Rule", "Category", "Location", "Explanation"],
                &widths,
                &[false, false, false, false, false],
            );
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .max_height(height.max(120.0))
                .id_salt("findings-rows")
                .show_rows(ui, 30.0, indices.len(), |ui, range| {
                    for row_index in range {
                        let index = indices[row_index];
                        let finding = &report.findings[index];
                        let selected = self.selected_finding == Some(index);
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
                        let hover_t = ui.ctx().animate_bool_with_time(
                            response.id.with(("find-hover", index)),
                            response.hovered(),
                            0.10,
                        );
                        let sel_t = ui.ctx().animate_bool_with_time(
                            response.id.with(("find-sel", index)),
                            selected,
                            0.12,
                        );
                        let press_t = ui.ctx().animate_bool_with_time(
                            response.id.with(("find-press", index)),
                            response.is_pointer_button_down_on(),
                            0.06,
                        );
                        let painter = ui.painter();
                        let fill = mix(
                            mix(
                                egui::Color32::TRANSPARENT,
                                BG_RAISED,
                                hover_t.max(press_t * 0.5),
                            ),
                            ACCENT_SOFT,
                            sel_t,
                        );
                        if fill != egui::Color32::TRANSPARENT {
                            painter.rect_filled(rect.expand2(egui::vec2(0.0, -1.0)), 5, fill);
                        }
                        if response.has_focus() {
                            painter.rect_stroke(
                                rect.expand(1.0),
                                6,
                                stroke(1.5, FOCUS),
                                egui::StrokeKind::Outside,
                            );
                        }
                        let cy = rect.center().y;
                        let font = egui::FontId::proportional(12.0);
                        let mut x = rect.left() + 10.0;
                        painter.circle_filled(
                            egui::pos2(x + 4.0, cy),
                            4.5,
                            severity_color(finding.severity),
                        );
                        cell_text(
                            painter,
                            x + 15.0,
                            cy,
                            severity_label(finding.severity),
                            font.clone(),
                            severity_color(finding.severity),
                            widths[0] - 22.0,
                            false,
                        );
                        x += widths[0];
                        cell_text(
                            painter,
                            x,
                            cy,
                            &finding.rule_id,
                            font.clone(),
                            TEXT,
                            widths[1] - 12.0,
                            false,
                        );
                        x += widths[1];
                        cell_text(
                            painter,
                            x,
                            cy,
                            category_label(finding.category),
                            font.clone(),
                            TEXT_DIM,
                            widths[2] - 12.0,
                            false,
                        );
                        x += widths[2];
                        cell_text(
                            painter,
                            x,
                            cy,
                            &format_location(finding.location.as_ref()),
                            font.clone(),
                            TEXT_DIM,
                            widths[3] - 12.0,
                            false,
                        );
                        x += widths[3];
                        cell_text(
                            painter,
                            x,
                            cy,
                            &finding.explanation,
                            font,
                            TEXT,
                            widths[4] - 12.0,
                            false,
                        );
                        painter.line_segment(
                            [
                                egui::pos2(rect.left() + 10.0, rect.bottom()),
                                egui::pos2(rect.right() - 10.0, rect.bottom()),
                            ],
                            stroke(1.0, STROKE),
                        );
                        if response.clicked() {
                            if selected {
                                self.selected_finding = None;
                                self.detail_born = None;
                            } else {
                                self.selected_finding = Some(index);
                                self.detail_born = Some(now());
                            }
                        }
                    }
                });
            if indices.is_empty() {
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("No findings match the filter.")
                            .size(12.0)
                            .color(TEXT_DIM),
                    );
                    if button(ui, "Clear filter", Btn::Quiet).clicked() {
                        self.finding_filter = None;
                        self.finding_search.clear();
                        self.selected_finding = None;
                        self.detail_born = None;
                    }
                });
                ui.add_space(10.0);
            }
        });
    }

    fn draw_finding_detail(&mut self, ui: &mut egui::Ui, finding: &gridloom_core::domain::Finding) {
        let born = self.detail_born.unwrap_or_else(now);
        let t = ease_out(now().duration_since(born).as_secs_f32() / 0.18);
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(stroke(1.0, ACCENT_BORDER))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ui.set_opacity(t);
                ui.add_space((1.0 - t) * 6.0);
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(mix(BG_CARD, severity_color(finding.severity), 0.20))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(9, 4))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(severity_label(finding.severity))
                                    .strong()
                                    .size(11.0)
                                    .color(severity_color(finding.severity)),
                            );
                        });
                    ui.add_space(8.0);
                    elided_label(
                        ui,
                        &finding.rule_id,
                        egui::FontId::monospace(12.5),
                        TEXT,
                        (ui.available_width() - 40.0).max(80.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_button(ui, Glyph::X, "Close finding", false, BG_CARD).clicked() {
                            self.selected_finding = None;
                            self.detail_born = None;
                        }
                    });
                });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{} \u{00B7} {}",
                        category_label(finding.category),
                        confidence_label(finding.confidence)
                    ))
                    .small()
                    .color(TEXT_SOFT),
                );
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format_location(finding.location.as_ref()))
                            .small()
                            .monospace()
                            .color(TEXT_SOFT),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
                ui.add_space(12.0);
                detail_section(ui, "Evidence", &finding.evidence);
                detail_section(ui, "Explanation", &finding.explanation);
                detail_section(ui, "Why it matters", &finding.why_it_matters);
                detail_section(ui, "Recommendation", &finding.recommendation);
                if !finding.limitations.is_empty() {
                    detail_section(ui, "Limitations", &finding.limitations.join("; "));
                }
            });
    }

    // Dependencies --------------------------------------------------------------

    fn draw_dependencies(&mut self, ui: &mut egui::Ui) {
        if !self.report_gate(ui) {
            return;
        }
        let Some(summary) = self.dependency.clone() else {
            card(ui, egui::Margin::same(16), |ui| {
                ui.label(
                    egui::RichText::new("No dependency table is available for this report.")
                        .color(TEXT_DIM),
                );
            });
            return;
        };

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if chip(
                ui,
                "All",
                summary.rows.len(),
                self.dep_filter.is_none(),
                None,
            )
            .clicked()
            {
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
                if chip(
                    ui,
                    resolution_label(resolution),
                    count,
                    selected,
                    Some(resolution_color(resolution)),
                )
                .clicked()
                {
                    self.dep_filter = if selected { None } else { Some(resolution) };
                }
            }
        });
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!(
                "{} rows \u{00B7} {} formula-reference edges{}{}",
                format_count_usize(summary.rows.len()),
                format_count_usize(summary.formula_edges_total),
                if summary.truncated {
                    " \u{00B7} table truncated"
                } else {
                    ""
                },
                if summary.graph_truncated {
                    " \u{00B7} graph truncated"
                } else {
                    ""
                },
            ))
            .small()
            .color(TEXT_DIM),
        );
        ui.add_space(10.0);

        let shown: Vec<&gridloom_core::dependencies::DependencyRow> = summary
            .rows
            .iter()
            .filter(|row| self.dep_filter.is_none_or(|f| row.resolution == f))
            .collect();

        card(ui, egui::Margin::symmetric(10, 8), |ui| {
            ui.set_width(ui.available_width());
            let width = ui.available_width();
            let widths = solve_columns(
                width - 20.0,
                &[
                    (130.0, 1.4, false),
                    (104.0, 0.0, true),
                    (118.0, 0.0, true),
                    (160.0, 2.2, false),
                    (118.0, 0.0, true),
                    (52.0, 0.0, true),
                ],
            );
            table_header(
                ui,
                width,
                &[
                    "Source workbook",
                    "Source sheet",
                    "Target kind",
                    "Target",
                    "Resolution",
                    "Refs",
                ],
                &widths,
                &[false, false, false, false, false, true],
            );
            ui.add_space(4.0);
            let max_h = (ui.available_height() - 4.0).max(120.0);
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .max_height(max_h)
                .id_salt("dependencies-rows")
                .show_rows(ui, 30.0, shown.len(), |ui, range| {
                    for index in range {
                        let row = shown[index];
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::hover());
                        let hover_t = ui.ctx().animate_bool_with_time(
                            response.id.with(("dep-hover", index)),
                            response.hovered(),
                            0.10,
                        );
                        let painter = ui.painter();
                        if hover_t > 0.01 {
                            painter.rect_filled(
                                rect.expand2(egui::vec2(0.0, -1.0)),
                                5,
                                mix(egui::Color32::TRANSPARENT, BG_RAISED, hover_t),
                            );
                        }
                        let cy = rect.center().y;
                        let font = egui::FontId::proportional(12.0);
                        let mut x = rect.left() + 10.0;
                        cell_text(
                            painter,
                            x,
                            cy,
                            &row.source_workbook,
                            font.clone(),
                            TEXT,
                            widths[0] - 12.0,
                            false,
                        );
                        x += widths[0];
                        cell_text(
                            painter,
                            x,
                            cy,
                            row.source_sheet.as_deref().unwrap_or("-"),
                            font.clone(),
                            TEXT_DIM,
                            widths[1] - 12.0,
                            false,
                        );
                        x += widths[1];
                        cell_text(
                            painter,
                            x,
                            cy,
                            dependency_target_kind_label(row.target_kind),
                            font.clone(),
                            TEXT_DIM,
                            widths[2] - 12.0,
                            false,
                        );
                        x += widths[2];
                        cell_text(
                            painter,
                            x,
                            cy,
                            &row.target_label,
                            font.clone(),
                            TEXT,
                            widths[3] - 12.0,
                            false,
                        );
                        x += widths[3];
                        painter.circle_filled(
                            egui::pos2(x + 4.0, cy),
                            4.0,
                            resolution_color(row.resolution),
                        );
                        cell_text(
                            painter,
                            x + 14.0,
                            cy,
                            resolution_label(row.resolution),
                            font.clone(),
                            resolution_color(row.resolution),
                            widths[4] - 20.0,
                            false,
                        );
                        x += widths[4];
                        cell_text(
                            painter,
                            x + widths[5] - 6.0,
                            cy,
                            &format_count_usize(row.reference_count),
                            font,
                            TEXT,
                            widths[5] - 12.0,
                            true,
                        );
                        painter.line_segment(
                            [
                                egui::pos2(rect.left() + 10.0, rect.bottom()),
                                egui::pos2(rect.right() - 10.0, rect.bottom()),
                            ],
                            stroke(1.0, STROKE),
                        );
                        response.on_hover_text(format!(
                            "{}\n{}",
                            row.source_workbook, row.target_label
                        ));
                    }
                });
            if shown.is_empty() {
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(if summary.rows.is_empty() {
                            "No dependency rows were recorded for this scan."
                        } else {
                            "No rows match the filter."
                        })
                        .size(12.0)
                        .color(TEXT_DIM),
                    );
                    if self.dep_filter.is_some() && button(ui, "Clear filter", Btn::Quiet).clicked()
                    {
                        self.dep_filter = None;
                    }
                });
                ui.add_space(10.0);
            }
        });
    }

    // Settings ------------------------------------------------------------------

    fn draw_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new("Settings")
                .strong()
                .size(18.0)
                .color(TEXT),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new("Storage and privacy on this device")
                .size(12.0)
                .color(TEXT_DIM),
        );
        ui.add_space(16.0);

        let info = self.state.app_info();
        card(ui, egui::Margin::same(16), |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Storage")
                    .strong()
                    .size(13.0)
                    .color(TEXT),
            );
            ui.add_space(10.0);
            egui::Grid::new("settings-storage")
                .num_columns(2)
                .spacing([20.0, 8.0])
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
                    let w = (ui.available_width() - 30.0).max(120.0);
                    elided_label(
                        ui,
                        &info.database_path,
                        egui::FontId::monospace(12.0),
                        TEXT,
                        w,
                    );
                    ui.end_row();
                });
            if let Some(error) = &info.database_error {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(error).size(12.0).color(DANGER_TEXT));
            }
        });
        ui.add_space(14.0);

        card(ui, egui::Margin::same(16), |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Privacy")
                    .strong()
                    .size(13.0)
                    .color(TEXT),
            );
            ui.add_space(10.0);
            for line in [
                "Reads workbook structure only: raw formulas, cell values, and VBA are never stored or displayed.",
                "Project names, paths, and results stay in the local encrypted database.",
                "No network connections. Nothing leaves this machine.",
            ] {
                ui.horizontal_top(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                    draw_icon(ui.painter(), rect, Glyph::Check, ACCENT_INK, BG_CARD);
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(egui::RichText::new(line).size(12.5).color(TEXT_DIM))
                            .wrap_mode(egui::TextWrapMode::Wrap),
                    );
                });
                ui.add_space(4.0);
            }
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(limits_sentence(&info))
                        .small()
                        .color(TEXT_SOFT),
                )
                .wrap_mode(egui::TextWrapMode::Wrap),
            );
        });
    }

    // Dialogs -------------------------------------------------------------------

    fn draw_create_modal(&mut self, ctx: &egui::Context) {
        if !self.show_create_form {
            return;
        }
        #[derive(PartialEq)]
        enum Action {
            None,
            Cancel,
            Create,
        }
        let mut action = Action::None;
        let form_error = self.form_error.clone();
        let response = egui::Modal::new(egui::Id::new("create-project-modal"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(
                    egui::RichText::new("New project")
                        .strong()
                        .size(16.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Choose a folder of workbooks to inspect.")
                        .size(12.5)
                        .color(TEXT_DIM),
                );
                ui.add_space(16.0);
                ui.label(egui::RichText::new("Name").size(11.5).color(TEXT_DIM));
                ui.add_space(4.0);
                let name_w = ui.available_width();
                let name_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.form_name)
                        .desired_width(name_w)
                        .hint_text("For example, Q3 budget workbooks"),
                );
                if self.form_just_opened {
                    name_resp.request_focus();
                    self.form_just_opened = false;
                }
                if name_resp.changed() {
                    self.form_error = None;
                }
                if name_resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    action = Action::Create;
                }
                ui.add_space(12.0);
                ui.label(egui::RichText::new("Folder").size(11.5).color(TEXT_DIM));
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(BG_SUNK)
                    .stroke(stroke(1.0, STROKE))
                    .corner_radius(7)
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if self.form_root.is_empty() {
                            ui.label(
                                egui::RichText::new("No folder chosen")
                                    .size(12.0)
                                    .color(TEXT_SOFT),
                            );
                        } else {
                            elided_label(
                                ui,
                                &self.form_root,
                                egui::FontId::monospace(11.5),
                                TEXT,
                                ui.available_width(),
                            );
                        }
                    });
                ui.add_space(8.0);
                let choose_label = if self.form_root.is_empty() {
                    "Choose folder"
                } else {
                    "Change folder"
                };
                if button(ui, choose_label, Btn::Secondary).clicked()
                    && let Some(folder) = rfd::FileDialog::new()
                        .set_title("Choose the workbook folder")
                        .pick_folder()
                {
                    self.form_root = folder.to_string_lossy().into_owned();
                    self.form_error = None;
                }
                if let Some(error) = &form_error {
                    ui.add_space(10.0);
                    let err_t = ui.ctx().animate_value_with_time(
                        egui::Id::new("create-form-error"),
                        1.0,
                        0.18,
                    );
                    ui.set_opacity(err_t);
                    ui.horizontal_top(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        draw_icon(ui.painter(), rect, Glyph::Alert, DANGER_TEXT, BG_CARD);
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(error).size(12.0).color(DANGER_TEXT));
                    });
                }
                ui.add_space(18.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button_icon(ui, "Create project", Btn::Primary, Glyph::Plus, 0.0).clicked() {
                        action = Action::Create;
                    }
                    ui.add_space(8.0);
                    if button(ui, "Cancel", Btn::Quiet).clicked() {
                        action = Action::Cancel;
                    }
                });
            });
        match action {
            Action::Create => self.submit_create(),
            Action::Cancel => self.close_create_form(),
            Action::None => {}
        }
        if action == Action::None && response.should_close() {
            self.close_create_form();
        }
    }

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
                ui.set_width(400.0);
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 18.0, DANGER_BG);
                    draw_icon(
                        ui.painter(),
                        rect.shrink(9.0),
                        Glyph::Trash,
                        DANGER_TEXT,
                        DANGER_BG,
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Delete project")
                            .strong()
                            .size(15.0)
                            .color(TEXT),
                    );
                });
                ui.add_space(10.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "Delete {} and its stored scan history?",
                            target.name
                        ))
                        .size(12.5)
                        .color(TEXT),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(
                        "The workbook files on disk are not touched. This cannot be undone.",
                    )
                    .size(12.0)
                    .color(TEXT_DIM),
                );
                if let Some(error) = &self.delete_error {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(error).size(12.0).color(DANGER_TEXT));
                }
                ui.add_space(16.0);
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
            return;
        }
        if action == Action::Cancel || response.should_close() {
            self.delete_target = None;
            self.delete_error = None;
        }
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
                        ui.allocate_exact_size(egui::vec2(52.0, 52.0), egui::Sense::hover());
                    draw_workbook_mark(ui.painter(), rect);
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("GridLoom")
                            .strong()
                            .size(16.0)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!("Version {}", self.state.app_info().version))
                            .size(11.5)
                            .color(TEXT_DIM),
                    );
                    ui.add_space(10.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Local inspection of Excel workbook structure. Files are only read; nothing is executed and nothing leaves this machine.",
                            )
                            .size(12.0)
                            .color(TEXT_DIM),
                        )
                        .wrap_mode(egui::TextWrapMode::Wrap),
                    );
                });
                ui.add_space(14.0);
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

    fn draw_help_modal(&mut self, ctx: &egui::Context) {
        if !self.show_help {
            return;
        }
        let mut closed = false;
        let rows: [(Glyph, &str, &str); 4] = [
            (
                Glyph::Folder,
                "Add a folder",
                "A project is a folder of .xlsx and .xlsm workbooks. GridLoom only reads them.",
            ),
            (
                Glyph::Search,
                "Run a scan",
                "The scan builds an inventory, checks formulas, and maps references between sheets and files.",
            ),
            (
                Glyph::Findings,
                "Read the findings",
                "Each finding carries evidence, confidence, and limits. Select one to read it in full.",
            ),
            (
                Glyph::Dependencies,
                "Check the links",
                "Resolved, ambiguous, and unresolved references show where workbooks depend on each other.",
            ),
        ];
        let response = egui::Modal::new(egui::Id::new("help-modal"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(
                    egui::RichText::new("How scanning works")
                        .strong()
                        .size(16.0)
                        .color(TEXT),
                );
                ui.add_space(14.0);
                for (glyph, title, line) in rows {
                    ui.horizontal_top(|ui| {
                        egui::Frame::new()
                            .fill(BG_SUNK)
                            .stroke(stroke(1.0, STROKE))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(18.0, 18.0),
                                    egui::Sense::hover(),
                                );
                                draw_icon(ui.painter(), rect, glyph, ACCENT_INK, BG_SUNK);
                            });
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(egui::RichText::new(title).strong().size(12.5).color(TEXT));
                            ui.add_space(1.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(line).size(12.0).color(TEXT_DIM),
                                )
                                .wrap_mode(egui::TextWrapMode::Wrap),
                            );
                        });
                    });
                    ui.add_space(12.0);
                }
                ui.label(
                    egui::RichText::new(
                        "Scans run locally. Workbook contents are never executed or uploaded.",
                    )
                    .small()
                    .color(TEXT_SOFT),
                );
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Close", Btn::Secondary).clicked() {
                        closed = true;
                    }
                });
            });
        if closed || response.should_close() {
            self.show_help = false;
        }
    }

    // Toasts --------------------------------------------------------------------

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        let at = now();
        for toast in &mut self.toasts {
            if toast.exiting.is_none() && at.duration_since(toast.born) >= TOAST_LIFE {
                toast.exiting = Some(at);
            }
        }
        self.toasts.retain(|toast| match toast.exiting {
            Some(exit) => at.duration_since(exit) < TOAST_EXIT,
            None => at.duration_since(toast.born) < TOAST_LIFE + TOAST_EXIT,
        });
        if self.toasts.is_empty() {
            return;
        }
        let mut dismiss: Option<usize> = None;
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -18.0])
            .order(egui::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                for (index, toast) in self.toasts.iter().enumerate() {
                    let (tone_color, dark_on_tone) = match toast.tone {
                        Tone::Ok => (ACCENT, false),
                        Tone::Warn => (egui::Color32::from_rgb(0xE3, 0xB3, 0x4D), true),
                        Tone::Error => (DANGER, false),
                    };
                    let (opacity, dx) = if let Some(exit) = toast.exiting {
                        let p = at.duration_since(exit).as_secs_f32() / TOAST_EXIT.as_secs_f32();
                        (1.0 - p.clamp(0.0, 1.0), ease_out(p) * 24.0)
                    } else {
                        let age = at.duration_since(toast.born);
                        let p = ease_out(age.as_secs_f32() / TOAST_ENTER.as_secs_f32());
                        (p, (1.0 - p) * 24.0)
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(dx);
                        let frame = egui::Frame::new()
                            .fill(BG_RAISED)
                            .stroke(stroke(1.0, tone_color.gamma_multiply(opacity)))
                            .corner_radius(10)
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .shadow(float_shadow())
                            .show(ui, |ui| {
                                ui.set_opacity(opacity);
                                ui.horizontal_top(|ui| {
                                    let (disc, _) = ui.allocate_exact_size(
                                        egui::vec2(24.0, 24.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        disc.center(),
                                        12.0,
                                        tone_color.gamma_multiply(opacity),
                                    );
                                    match toast.tone {
                                        Tone::Ok => draw_icon(
                                            ui.painter(),
                                            disc.shrink(6.0),
                                            Glyph::Check,
                                            egui::Color32::WHITE.gamma_multiply(opacity),
                                            tone_color,
                                        ),
                                        _ => {
                                            let ink = if dark_on_tone {
                                                egui::Color32::from_rgb(0x2A, 0x1E, 0x04)
                                            } else {
                                                egui::Color32::WHITE
                                            };
                                            ui.painter().text(
                                                disc.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "!",
                                                egui::FontId::proportional(13.0),
                                                ink.gamma_multiply(opacity),
                                            );
                                        }
                                    }
                                    ui.add_space(8.0);
                                    // Size the message column to the text,
                                    // capped, so short toasts stay compact.
                                    let msg_w = ui
                                        .painter()
                                        .layout_no_wrap(
                                            toast.message.clone(),
                                            egui::FontId::proportional(12.5),
                                            TEXT,
                                        )
                                        .size()
                                        .x;
                                    ui.vertical(|ui| {
                                        ui.set_width(msg_w.clamp(72.0, 290.0));
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&toast.message)
                                                    .size(12.5)
                                                    .color(TEXT.gamma_multiply(opacity)),
                                            )
                                            .wrap_mode(egui::TextWrapMode::Wrap),
                                        );
                                    });
                                    ui.add_space(4.0);
                                    if icon_button(ui, Glyph::X, "Dismiss", false, BG_RAISED)
                                        .clicked()
                                    {
                                        dismiss = Some(index);
                                    }
                                });
                            });
                        // Countdown hairline: remaining life, fading with exit.
                        if toast.exiting.is_none() {
                            let remaining = TOAST_LIFE
                                .saturating_sub(at.duration_since(toast.born))
                                .as_secs_f32()
                                / TOAST_LIFE.as_secs_f32();
                            let rect = frame.response.rect;
                            let line = egui::Rect::from_min_size(
                                egui::pos2(rect.left() + 12.0, rect.bottom() - 5.0),
                                egui::vec2((rect.width() - 24.0) * remaining.clamp(0.0, 1.0), 2.0),
                            );
                            ui.painter().rect_filled(
                                line,
                                1,
                                tone_color.gamma_multiply(0.55 * opacity),
                            );
                        }
                    });
                    ui.add_space(8.0);
                }
            });
        if let Some(index) = dismiss
            && let Some(toast) = self.toasts.get_mut(index)
            && toast.exiting.is_none()
        {
            toast.exiting = Some(at);
        }
        // Keep the countdown hairline and enter/exit moving without busy redraw.
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

// Small helpers ------------------------------------------------------------------

fn project_meta(project: &ProjectSummary) -> String {
    match project.latest_run.as_ref() {
        Some(run) => {
            let totals = run.totals.as_ref();
            format!(
                "{} \u{00B7} {} findings",
                format_timestamp(run.finished_at.or(Some(run.started_at))),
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
        .with_min_inner_size([920.0, 600.0]);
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
