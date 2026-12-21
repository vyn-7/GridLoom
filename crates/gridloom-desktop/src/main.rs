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
use gridloom_core::edit::WorkbookGrid;
use gridloom_core::persistence::RunStatus;
use gridloom_core::workbook::SourceFormat;

use format::{
    SCAN_STAGES, SEVERITIES, file_status_label, format_bytes, format_count_usize, format_number,
    format_timestamp, scan_stage_index, scan_stage_label, scan_status_label, severity_label,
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
/// Custom titlebar fill: one step lighter than the library rail so the
/// window chrome reads as its own layer (flat, no gradient).
const TITLEBAR: egui::Color32 = egui::Color32::from_rgb(0x0E, 0x13, 0x1A);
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
    Error,
}

struct Toast {
    message: String,
    tone: Tone,
    born: Instant,
    exiting: Option<Instant>,
}

/// Top-level screen: the workspace of the open project, Settings, or the
/// workbook editor. The project library is always visible, so it is not
/// a screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Workspace,
    Settings,
    Editor,
}

/// Sections inside one project. The segmented control renders exactly these,
/// and only while a project is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Overview,
    Workbooks,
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
    ChevronLeft,
    Minus,
    Square,
    RestoreSquares,
    Save,
    Pencil,
    Wrench,
}

const SECTIONS: [(Section, Glyph, &str); 2] = [
    (Section::Overview, Glyph::Overview, "Overview"),
    (Section::Workbooks, Glyph::Workbooks, "Workbooks"),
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
        Glyph::ChevronLeft => {
            painter.line_segment([p(3.2, -5.0), p(-3.2, 0.0)], s);
            painter.line_segment([p(-3.2, 0.0), p(3.2, 5.0)], s);
        }
        Glyph::Minus => {
            painter.line_segment([p(-5.0, 0.0), p(5.0, 0.0)], s);
        }
        Glyph::Square => {
            let r = egui::Rect::from_center_size(c, egui::vec2(9.0 * u, 9.0 * u));
            painter.rect_stroke(r, 1.2 * u, s, egui::StrokeKind::Middle);
        }
        Glyph::RestoreSquares => {
            let back = egui::Rect::from_center_size(p(-1.6, -1.6), egui::vec2(8.0 * u, 8.0 * u));
            let front = egui::Rect::from_center_size(p(1.6, 1.6), egui::vec2(8.0 * u, 8.0 * u));
            painter.rect_stroke(back, 1.2 * u, s, egui::StrokeKind::Middle);
            painter.rect_filled(front, 1.2 * u, bg);
            painter.rect_stroke(front, 1.2 * u, s, egui::StrokeKind::Middle);
        }
        Glyph::Save => {
            let body = egui::Rect::from_center_size(c, egui::vec2(10.5 * u, 12.0 * u));
            painter.rect_stroke(body, 1.4 * u, s, egui::StrokeKind::Middle);
            let shutter = egui::Rect::from_center_size(p(0.0, -3.8), egui::vec2(6.0 * u, 4.2 * u));
            painter.rect_filled(shutter, 0.8 * u, color);
            let label = egui::Rect::from_center_size(p(0.0, 3.4), egui::vec2(6.4 * u, 3.6 * u));
            painter.rect_stroke(label, 1.0 * u, s, egui::StrokeKind::Middle);
        }
        Glyph::Pencil => {
            painter.line_segment([p(-4.6, 5.2), p(2.2, -1.6)], stroke(2.4 * u, color));
            painter.line_segment([p(2.2, -1.6), p(4.8, -4.2)], stroke(2.4 * u, color));
            painter.line_segment([p(4.8, -4.2), p(6.2, -2.8)], s);
            painter.line_segment([p(6.2, -2.8), p(3.6, -0.2)], s);
            let tip = vec![p(-6.2, 6.2), p(-4.6, 5.2), p(-2.8, 3.6)];
            painter.add(egui::Shape::convex_polygon(tip, color, egui::Stroke::NONE));
        }
        Glyph::Wrench => {
            painter.line_segment([p(-4.8, 5.4), p(1.8, -1.2)], stroke(2.4 * u, color));
            let pts = arc_points(p(3.4, -2.8), 2.7 * u, 150.0, 430.0);
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], stroke(2.2 * u, color));
            }
            let jaw = p(3.4, -2.8) + egui::vec2(2.7 * u * 0.87, -2.7 * u * 0.5);
            painter.line_segment([*pts.last().expect("arc end"), jaw], stroke(2.2 * u, color));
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

/// IBM Plex Sans is the UI voice (weights carry emphasis) and IBM Plex Mono
/// covers paths, ids, and numbers. Both are SIL OFL licensed; see
/// `assets/fonts/OFL.txt`. The families below extend egui's RichText strong
/// with real semibold/bold/italic faces instead of one-weight text.
fn font_proportional(size: f32) -> egui::FontId {
    egui::FontId::proportional(size)
}

fn font_strong(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("strong".into()))
}

fn font_bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

fn font_italic(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("italic".into()))
}

fn font_mono(size: f32) -> egui::FontId {
    egui::FontId::monospace(size)
}

fn apply_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        defs.font_data
            .insert(name.to_owned(), egui::FontData::from_static(bytes).into());
    };
    add(
        "plex-sans",
        include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf"),
    );
    add(
        "plex-sans-medium",
        include_bytes!("../../../assets/fonts/IBMPlexSans-Medium.ttf"),
    );
    add(
        "plex-sans-semibold",
        include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    );
    add(
        "plex-sans-bold",
        include_bytes!("../../../assets/fonts/IBMPlexSans-Bold.ttf"),
    );
    add(
        "plex-sans-italic",
        include_bytes!("../../../assets/fonts/IBMPlexSans-Italic.ttf"),
    );
    add(
        "plex-mono",
        include_bytes!("../../../assets/fonts/IBMPlexMono-Regular.ttf"),
    );
    add(
        "plex-mono-semibold",
        include_bytes!("../../../assets/fonts/IBMPlexMono-SemiBold.ttf"),
    );
    let fallback_prop = defs
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut proportional = vec!["plex-sans".to_owned()];
    proportional.extend(fallback_prop);
    defs.families
        .insert(egui::FontFamily::Proportional, proportional);
    defs.families.insert(
        egui::FontFamily::Name("strong".into()),
        vec!["plex-sans-semibold".to_owned(), "plex-sans".to_owned()],
    );
    defs.families.insert(
        egui::FontFamily::Name("bold".into()),
        vec![
            "plex-sans-bold".to_owned(),
            "plex-sans-semibold".to_owned(),
            "plex-sans".to_owned(),
        ],
    );
    defs.families.insert(
        egui::FontFamily::Name("italic".into()),
        vec!["plex-sans-italic".to_owned(), "plex-sans".to_owned()],
    );
    defs.families.insert(
        egui::FontFamily::Name("mono-strong".into()),
        vec!["plex-mono-semibold".to_owned(), "plex-mono".to_owned()],
    );
    let fallback_mono = defs
        .families
        .get(&egui::FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let mut monospace = vec!["plex-mono".to_owned()];
    monospace.extend(fallback_mono);
    defs.families.insert(egui::FontFamily::Monospace, monospace);
    ctx.set_fonts(defs);
}

/// The bounding cell range of an anchor plus an optional far corner.
/// None when there is no anchor; a single cell when the corners match.
fn range_rect(
    anchor: Option<(usize, usize)>,
    end: Option<(usize, usize)>,
) -> Option<std::ops::RangeInclusive<(usize, usize)>> {
    let (r0, c0) = anchor?;
    let (r1, c1) = end.unwrap_or((r0, c0));
    Some((r0.min(r1), c0.min(c1))..=(r0.max(r1), c0.max(c1)))
}

/// A fresh empty sheet for the editor's add-sheet action.
fn egui_grid_sheet(name: &str) -> gridloom_core::edit::SheetGrid {
    gridloom_core::edit::SheetGrid {
        name: name.to_string(),
        rows: (0..8)
            .map(|_| vec![gridloom_core::edit::GridValue::Empty; 12])
            .collect(),
    }
}

/// Hand a file to the operating system's default spreadsheet application.
/// The handler is spawned directly (no shell string), and the app does not
/// wait on it: what the OS does with the file afterwards is the user's own
/// action, outside the app's boundary.
fn open_with_default_app(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path);
        c
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg(path);
        c
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut c = std::process::Command::new("explorer");
        c.arg(path);
        c
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    return Err("This platform has no default-app handler wired up.".to_string());
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    match command.spawn() {
        Ok(_) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// The default window size: a fixed 1024x700, capped to fit well inside the
/// actual desktop even when the display scale makes logical points larger
/// than physical pixels. The app always opens meaningfully smaller than the
/// screen and un-maximizing restores exactly this.
fn compact_window_size(ctx: &egui::Context) -> egui::Vec2 {
    let monitor = ctx.input(|i| {
        i.viewport()
            .monitor_size
            .unwrap_or(egui::vec2(1366.0, 768.0))
    });
    egui::vec2(
        (monitor.x - 140.0).clamp(880.0, 1024.0),
        (monitor.y - 60.0).clamp(600.0, 700.0),
    )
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
    // Placeholder text sits between body copy and the background: muted but
    // clearly readable as placeholder, not faded into the panel.
    v.weak_text_color = Some(TEXT_DIM);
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

struct WbRow {
    path: String,
    format: String,
    status: &'static str,
    status_color: egui::Color32,
    sheets: String,
    formulas: String,
    size: String,
    editable: bool,
}

/// Display-ready workbook facts for the detail panel, copied out of the
/// report so the panel does not borrow the report Arc while mutating state.
struct WorkbookDetailData {
    relative_path: String,
    status_label: &'static str,
    status_color: egui::Color32,
    format_label: String,
    size_bytes: Option<u64>,
    modified_unix: Option<i64>,
    error: Option<(String, String)>,
    sheets: Vec<(String, String, usize)>,
    defined_names: usize,
    vba_modules: Option<usize>,
    coverage: Vec<String>,
    editable: bool,
    repairable: bool,
}

/// State of the copy-only workbook editor for one opened file.
#[derive(Clone)]
struct EditorState {
    project_id: i64,
    relative_path: String,
    file_name: String,
    is_xlsm: bool,
    grid: WorkbookGrid,
    sheet: usize,
    selected: Option<(usize, usize)>,
    formula_buffer: String,
    formula_focus: bool,
    show_formulas: bool,
    dirty: bool,
    saved_copy_name: Option<String>,
    /// In-cell edit: the cell being typed into directly.
    cell_edit: Option<(usize, usize)>,
    /// Range selection: the far corner when the user extends the selection.
    range_end: Option<(usize, usize)>,
    cell_edit_buffer: String,
    cell_edit_focus_pending: bool,
    /// Sheet rename in progress: the tab index and its edit buffer.
    renaming_sheet: Option<usize>,
    rename_buffer: String,
    /// Sheet pending removal confirmation (only asked when it has rows).
    remove_sheet_confirm: Option<usize>,
    /// Undo/redo: grid snapshots taken before each mutation.
    undo_stack: Vec<WorkbookGrid>,
    redo_stack: Vec<WorkbookGrid>,
    /// Find in sheet: open state, query, matches, and a pending jump.
    find_open: bool,
    find_buffer: String,
    find_matches: Vec<(usize, usize)>,
    find_focus_pending: bool,
    find_scroll_pending: bool,
}

impl EditorState {
    /// Snapshot the grid before a mutation so Ctrl+Z can restore it.
    fn begin_mutation(&mut self) {
        self.undo_stack.push(self.grid.clone());
        if self.undo_stack.len() > 50 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Ctrl+Z: restore the last snapshot.
    fn undo(&mut self) {
        if let Some(previous) = self.undo_stack.pop() {
            self.redo_stack.push(self.grid.clone());
            self.grid = previous;
            self.sheet = self.sheet.min(self.grid.sheets.len().saturating_sub(1));
            self.selected = None;
            self.range_end = None;
            self.cell_edit = None;
            self.dirty = true;
        }
    }

    /// Ctrl+Y: reapply the last undone state.
    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.grid.clone());
            self.grid = next;
            self.sheet = self.sheet.min(self.grid.sheets.len().saturating_sub(1));
            self.selected = None;
            self.range_end = None;
            self.cell_edit = None;
            self.dirty = true;
        }
    }

    /// Recompute matches for the query over the current sheet and jump to
    /// the next one after the selection, wrapping. Matching covers both the
    /// displayed value and a formula's source text, case-insensitive.
    fn find_jump_next(&mut self) {
        let query = self.find_buffer.trim().to_lowercase();
        if query.is_empty() {
            self.find_matches.clear();
            return;
        }
        let sheet = &self.grid.sheets[self.sheet.min(self.grid.sheets.len().saturating_sub(1))];
        let mut matches: Vec<(usize, usize)> = Vec::new();
        for (r, row) in sheet.rows.iter().enumerate() {
            for (c, value) in row.iter().enumerate() {
                let haystack = match value {
                    gridloom_core::edit::GridValue::Formula { src, .. } => {
                        format!("{} {}", value.value_text(), src)
                    }
                    other => other.value_text(),
                }
                .to_lowercase();
                if haystack.contains(&query) {
                    matches.push((r, c));
                }
            }
        }
        self.find_matches = matches;
        if self.find_matches.is_empty() {
            return;
        }
        let after = self
            .find_matches
            .iter()
            .position(|(mr, mc)| match self.selected {
                Some((sr, sc)) => (*mr, *mc) > (sr, sc),
                None => false,
            })
            .unwrap_or(0);
        let (r, c) = self.find_matches[after];
        self.selected = Some((r, c));
        self.cell_edit = None;
        self.formula_buffer = self.grid.sheets[self.sheet].cell(r, c).edit_text();
        self.find_scroll_pending = true;
    }
}

#[derive(Clone)]
enum OverwriteConfirm {
    SaveCopy {
        dest: std::path::PathBuf,
        project_id: i64,
        relative_path: String,
        grid: WorkbookGrid,
    },
    RepairCopy {
        dest: std::path::PathBuf,
        relative_path: String,
    },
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
    detail_born: Option<Instant>,
    toasts: Vec<Toast>,
    wb_filter: String,
    show_about: bool,
    show_help: bool,
    view_changed: Instant,
    titlebar_maximized: bool,
    /// Window managers sometimes ignore the pre-map inner size for borderless
    /// windows; the first frame re-asserts the compact default.
    startup_size_sent: bool,
    /// Outer position to restore to after leaving our own maximize, since
    /// window managers ignore maximize hints for borderless windows.
    pre_maximize_pos: Option<egui::Pos2>,
    /// Folder chosen for a batch repair of every damaged workbook.
    batch_repair_folder: Option<std::path::PathBuf>,
    /// Damaged relative paths queued for that batch repair.
    batch_repair_paths: Vec<String>,
    /// Workbook pending a user-confirmed open in the system default app.
    open_external_confirm: Option<(i64, String)>,
    /// Centered result dialog for scan outcomes: title, body, action label.
    result_dialog: Option<(String, String, Option<&'static str>)>,
    selected_workbook: Option<String>,
    editor: Option<EditorState>,
    overwrite_confirm: Option<OverwriteConfirm>,
    discard_editor_confirm: bool,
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
            detail_born: None,
            toasts: Vec::new(),
            wb_filter: String::new(),
            show_about: false,
            show_help: false,
            view_changed: Instant::now(),
            titlebar_maximized: false,
            startup_size_sent: false,
            pre_maximize_pos: None,
            batch_repair_folder: None,
            batch_repair_paths: Vec::new(),
            open_external_confirm: None,
            result_dialog: None,
            selected_workbook: None,
            editor: None,
            overwrite_confirm: None,
            discard_editor_confirm: false,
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
                    match finished.status {
                        RunStatus::Completed => {
                            self.result_dialog = Some((
                                "Scan finished".to_string(),
                                format!(
                                    "{} workbooks read, none of them modified. The Overview now shows what was found; click any workbook to see its issues in place.",
                                    format_count_usize(finished.files_completed)
                                ),
                                Some("Open the Overview"),
                            ));
                        }
                        RunStatus::Partial => {
                            self.result_dialog = Some((
                                "Scan finished with gaps".to_string(),
                                format!(
                                    "{} of {} workbooks read. The rest could not be fully inspected - usually damage or a format this scanner does not read. Counts cover only what was read. Open Workbooks to see which file, and repair it if it is damaged.",
                                    format_count_usize(finished.files_completed),
                                    format_count_usize(finished.files_seen)
                                ),
                                Some("Show the workbooks"),
                            ));
                        }
                        RunStatus::Cancelled => {
                            self.result_dialog = Some((
                                "Scan stopped".to_string(),
                                "The scan stopped before finishing. Source files were not touched. Run it again whenever you are ready."
                                    .to_string(),
                                None,
                            ));
                        }
                        RunStatus::Failed => {
                            self.result_dialog = Some((
                                "Scan failed".to_string(),
                                format!(
                                    "{} Nothing was modified. Check that the folder still exists and is readable, then run the scan again.",
                                    finished.error_summary.unwrap_or_else(|| {
                                        "No further detail is available.".to_string()
                                    })
                                ),
                                None,
                            ));
                        }
                        RunStatus::Running => {}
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
        if !self.startup_size_sent {
            self.startup_size_sent = true;
            if !self.titlebar_maximized {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(compact_window_size(ctx)));
            }
        }
        self.drain_events();

        // Batch repair: the workbooks header queued a folder; rebuild every
        // damaged workbook there without touching the originals.
        if let Some(folder) = self.batch_repair_folder.take() {
            let paths = std::mem::take(&mut self.batch_repair_paths);
            if let Some(project) = self.selected.clone() {
                let mut repaired = 0usize;
                let mut failed = 0usize;
                for relative_path in &paths {
                    let base = copy_file_name(relative_path, "- repaired");
                    let stem = base.trim_end_matches(".xlsx").to_string();
                    let mut candidate = folder.join(&base);
                    let mut n = 2;
                    while candidate.exists() {
                        candidate = folder.join(format!("{stem} - {n}.xlsx"));
                        n += 1;
                    }
                    match self.state.repair_workbook_copy(
                        project.id,
                        relative_path,
                        &candidate,
                        false,
                    ) {
                        Ok(_) => repaired += 1,
                        Err(_) => failed += 1,
                    }
                }
                let mut parts = vec![format!(
                    "{} of {} repaired copies saved",
                    format_count_usize(repaired),
                    format_count_usize(paths.len())
                )];
                if failed > 0 {
                    parts.push(format!(
                        "{} could not be rebuilt",
                        format_count_usize(failed)
                    ));
                }
                parts.push("originals stay untouched".to_string());
                let tone = if repaired > 0 { Tone::Ok } else { Tone::Error };
                self.push_toast(parts.join("; "), tone);
            }
        }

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
            || self.show_create_form
            || self.overwrite_confirm.is_some()
            || self.discard_editor_confirm;
        if !typing && !dialog_open && self.screen == Screen::Workspace && self.selected.is_some() {
            let key_section = ctx.input(|i| {
                for (index, (section, _, _)) in SECTIONS.iter().enumerate() {
                    let key = match index {
                        0 => egui::Key::Num1,
                        _ => egui::Key::Num2,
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

        egui::TopBottomPanel::top("titlebar")
            .exact_height(38.0)
            .frame(egui::Frame::new().fill(TITLEBAR))
            .show(ctx, |ui| self.draw_titlebar(ui));

        // Resizable library: drag its right edge. Defaults narrower than
        // before so evidence gets more room; the range keeps every row
        // usable at the minimum and caps how much width it can take.
        egui::SidePanel::left("library")
            .default_width(192.0)
            .width_range(168.0..=280.0)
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
                    .inner_margin(egui::Margin::symmetric(24, 20)),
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
                    Screen::Editor => self.draw_editor(ui),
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
        self.draw_remove_sheet_modal(ctx);
        self.draw_open_external_modal(ctx);
        self.draw_result_dialog(ctx);
        self.draw_about_modal(ctx);
        self.draw_help_modal(ctx);
        self.draw_overwrite_modal(ctx);
        self.draw_discard_modal(ctx);
        self.draw_toasts(ctx);
    }
}

fn now() -> Instant {
    Instant::now()
}

/// Column letter label for grid headers: A .. Z, AA .. .
fn column_letter(index: usize) -> String {
    let mut n = index + 1;
    let mut out = Vec::new();
    while n > 0 {
        let rem = (n - 1) % 26;
        out.push((b'A' + rem as u8) as char);
        n = (n - 1) / 26;
    }
    out.iter().rev().collect()
}

/// Destination file name for editor copies: same stem plus a suffix, always
/// a .xlsx extension because copies carry values and formulas only.
fn copy_file_name(relative_path: &str, suffix: &str) -> String {
    let name = relative_path.rsplit('/').next().unwrap_or(relative_path);
    let stem = name
        .strip_suffix(".xlsm")
        .or_else(|| name.strip_suffix(".xlsx"))
        .unwrap_or(name);
    format!("{stem}{suffix}.xlsx")
}

fn build_workbook_detail(report: &ScanReport, path: &str) -> Option<WorkbookDetailData> {
    for file in &report.files {
        if file.relative_path != path {
            continue;
        }
        let editable = matches!(file.format, SourceFormat::Xlsx | SourceFormat::Xlsm);
        let status_label = file_status_label(file.status);
        let status_color = file_status_color(file.status);
        let error = file
            .error
            .as_ref()
            .map(|e| (e.code.clone(), e.message.clone()));
        let mut sheets: Vec<(String, String, usize)> = Vec::new();
        let mut defined_names = 0usize;
        let mut vba_modules: Option<usize> = None;
        if let Some(workbook) = file.workbook.as_ref() {
            defined_names = workbook.defined_names.len();
            vba_modules = workbook.vba.as_ref().map(|v| v.module_count);
            for sheet in &workbook.sheets {
                let vis = match sheet.visibility {
                    gridloom_core::workbook::SheetVisibility::Visible => "visible",
                    gridloom_core::workbook::SheetVisibility::Hidden => "hidden",
                    gridloom_core::workbook::SheetVisibility::VeryHidden => "very hidden",
                };
                sheets.push((sheet.name.clone(), vis.to_string(), sheet.formula_count));
            }
        }
        let coverage: Vec<String> = file
            .coverage
            .iter()
            .map(|note| {
                // Plain sentences only: the rule code and the project-wide
                // file count belong to the report, not to this file's card.
                let mut text = note.message.trim().to_string();
                if let Some(stripped) = text.strip_suffix('.') {
                    text = stripped.to_string();
                }
                text
            })
            .collect();
        let repairable =
            editable && !matches!(file.status, FileStatus::Parsed | FileStatus::Skipped);
        return Some(WorkbookDetailData {
            relative_path: file.relative_path.clone(),
            status_label,
            status_color,
            format_label: source_format_label(file.format).to_string(),
            size_bytes: Some(file.size_bytes),
            modified_unix: file.modified_at_unix.map(|v| v as i64),
            error,
            sheets,
            defined_names,
            vba_modules,
            coverage,
            editable,
            repairable,
        });
    }
    for unsupported in &report.unsupported_files {
        if unsupported.relative_path == path {
            let status_label = file_status_label(FileStatus::Unsupported);
            let status_color = file_status_color(FileStatus::Unsupported);
            return Some(WorkbookDetailData {
                relative_path: unsupported.relative_path.clone(),
                status_label,
                status_color,
                format_label: if unsupported.extension.is_empty() {
                    "unknown".to_string()
                } else {
                    unsupported.extension.to_uppercase()
                },
                size_bytes: unsupported.size_bytes,
                modified_unix: None,
                error: None,
                sheets: Vec::new(),
                defined_names: 0,
                vba_modules: None,
                coverage: Vec::new(),
                editable: false,
                repairable: false,
            });
        }
    }
    None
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
    let font = egui::FontId::proportional(12.0);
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

/// One window-control button in the custom titlebar (34x30, hover fill,
/// danger fill for close). Compact on purpose: three controls plus the inset
/// stay well inside the window edge.
fn titlebar_button_at(ui: &mut egui::Ui, rect: egui::Rect, glyph: Glyph, danger: bool) -> bool {
    let response = ui.allocate_rect(rect, egui::Sense::click());
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.10);
    let press_t = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.06,
    );
    let t = hover_t.max(press_t);
    let painter = ui.painter();
    if t > 0.01 {
        // Round controls: the hover and press state is a filled circle.
        let fill = if danger {
            mix(egui::Color32::TRANSPARENT, DANGER, t)
        } else {
            mix(egui::Color32::TRANSPARENT, BG_RAISED, t)
        };
        painter.circle_filled(rect.center(), 13.0, fill);
    }
    let color = if danger && t > 0.4 {
        egui::Color32::WHITE
    } else {
        mix(TEXT_DIM, TEXT, t)
    };
    draw_icon(painter, rect.shrink(7.0), glyph, color, TITLEBAR);
    if response.has_focus() {
        painter.circle_stroke(rect.center(), 13.5, stroke(2.0, FOCUS));
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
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
/// The little × at a sheet tab's right edge. First click arms the pending
/// field; clicking again (or removing an empty sheet) returns true and the
/// caller removes the sheet. Painted only when armed or hovered.
fn small_close(ui: &mut egui::Ui, armed: bool, row_count: usize) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::click());
    let painter = ui.painter();
    if armed || response.hovered() {
        painter.rect_filled(rect, 4, if armed { DANGER_BG } else { BG_RAISED });
        draw_icon(
            painter,
            rect.shrink(4.0),
            Glyph::X,
            if armed { DANGER_TEXT } else { TEXT_DIM },
            RAIL,
        );
    }
    response
        .on_hover_text(if armed {
            "Click again to remove this sheet"
        } else {
            "Remove sheet"
        })
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
        && (armed || row_count == 0)
}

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
    let font = egui::FontId::proportional(11.0);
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

fn status_dot(ui: &mut egui::Ui, color: egui::Color32, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(radius * 2.0 + 8.0, radius * 2.0 + 8.0),
        egui::Sense::hover(),
    );
    ui.painter().circle_filled(rect.center(), radius, color);
}

fn metric(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(egui::RichText::new(label).small().color(TEXT_DIM));
    ui.label(egui::RichText::new(value).size(11.5).color(TEXT));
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
    let font = font_strong(10.5);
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

    /// Borderless-window titlebar: brand, current context, a drag region,
    /// and window controls, all in the app theme.
    fn draw_titlebar(&mut self, ui: &mut egui::Ui) {
        // Absolute placement inside the band: flow layout inside panels
        // clipped the controls, so every element gets an explicit rect.
        let band = ui.max_rect();
        let painter = ui.painter();
        painter.rect_filled(band, 0, TITLEBAR);
        painter.line_segment(
            [
                egui::pos2(band.left(), band.bottom()),
                egui::pos2(band.right(), band.bottom()),
            ],
            stroke(1.0, STROKE),
        );

        let cy = band.center().y;
        let mark = egui::Rect::from_center_size(
            egui::pos2(band.left() + 18.0, cy),
            egui::vec2(20.0, 20.0),
        );
        draw_workbook_mark(painter, mark);
        let brand = font_bold(12.5);
        let grid_g = painter.layout_no_wrap("Grid".to_string(), brand.clone(), ACCENT_INK);
        let loom_g = painter.layout_no_wrap("Loom".to_string(), brand.clone(), RAIL_TEXT);
        let brand_x = mark.right() + 6.0;
        painter.galley(
            egui::pos2(brand_x, cy - grid_g.size().y / 2.0),
            grid_g.clone(),
            ACCENT_INK,
        );
        painter.galley(
            egui::pos2(brand_x + grid_g.size().x, cy - loom_g.size().y / 2.0),
            loom_g.clone(),
            RAIL_TEXT,
        );

        // Window controls: three 26px circles, 4px apart, 8px from the right
        // edge - the same inset family as the vertical padding.
        let controls_right = band.right() - 8.0;
        let drag_rect = egui::Rect::from_min_max(
            egui::pos2(band.left(), band.top()),
            egui::pos2(controls_right - 3.0 * 26.0 - 2.0 * 4.0, band.bottom()),
        );
        let drag_resp = ui.allocate_rect(drag_rect, egui::Sense::click_and_drag());
        if drag_resp.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag_resp.double_clicked() {
            self.toggle_maximize(ui);
        }
        let specs = [
            (Glyph::X, true),
            (
                if self.titlebar_maximized {
                    Glyph::RestoreSquares
                } else {
                    Glyph::Square
                },
                false,
            ),
            (Glyph::Minus, false),
        ];
        for (index, (glyph, danger)) in specs.iter().enumerate() {
            let cx = controls_right - 13.0 - index as f32 * 30.0;
            let rect = egui::Rect::from_center_size(egui::pos2(cx, cy), egui::vec2(26.0, 26.0));
            if titlebar_button_at(ui, rect, *glyph, *danger) {
                match *glyph {
                    Glyph::Minus => {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    Glyph::X => {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    _ => self.toggle_maximize(ui),
                }
            }
        }
    }

    /// Window managers ignore maximize hints for borderless windows, so the
    /// app drives the geometry itself: maximize fills the monitor, restore
    /// comes back to the compact default at the previous position, never
    /// bigger than the desktop.
    fn toggle_maximize(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();

        if self.titlebar_maximized {
            // Clear the WM maximize state first: InnerSize is ignored while
            // the window manager still considers the window maximized.
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(compact_window_size(ctx)));
            if let Some(pos) = self.pre_maximize_pos {
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            }
            self.titlebar_maximized = false;
        } else {
            let viewport = ctx.input(|i| i.viewport().clone());
            self.pre_maximize_pos = viewport.outer_rect.map(|r| r.min);
            // The window manager's own maximize respects the desktop panel
            // (workarea); a manual fill would slide the app under it.
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            self.titlebar_maximized = true;
        }
    }

    fn draw_library(&mut self, ui: &mut egui::Ui) {
        // The brand lives in the titlebar now; the library starts with its
        // one primary action so more projects stay above the fold.
        ui.add_space(2.0);
        let full_w = ui.available_width();
        if button_icon(ui, "New project", Btn::Primary, Glyph::Plus, full_w).clicked() {
            self.open_create_form();
        }
        ui.add_space(12.0);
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
            .size(10.0)
            .color(TEXT_SOFT),
        );
        ui.add_space(6.0);

        // The footer below measures 4 + 12 + three 32px rows + spacing:
        // reserve 132 so About is never clipped, at any window height.
        let list_h = (ui.available_height() - 132.0).max(120.0);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .max_height(list_h)
            .id_salt("library-projects")
            .show(ui, |ui| {
                if total == 0 {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new("No projects yet. Add a folder to get started.")
                            .size(11.0)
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
                        .size(11.0)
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
                    ui.add_space(8.0);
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
        let font = egui::FontId::proportional(12.0);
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
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 56.0), egui::Sense::hover());
        // Explicit id: the conditional delete button below must not shift the
        // auto-id sequence, or hover and selection states swap between rows.
        let response = ui.interact(
            rect,
            egui::Id::new(("project-row", project.id)),
            egui::Sense::click(),
        );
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
        if is_open || response.hovered() {
            let del_rect = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 17.0, rect.center().y),
                egui::vec2(26.0, 26.0),
            );
            let dresp = ui.interact(
                del_rect,
                egui::Id::new(("project-del", project.id)),
                egui::Sense::click(),
            );
            delete_rect = dresp.rect;
            delete_hover = dresp.hovered() || dresp.has_focus();
            delete_focus = dresp.has_focus();
            delete_clicked = dresp.clicked();
            delete_resp = Some(dresp);
        }
        // Row hover ignores pixels owned by the delete control: one pointer,
        // one hover state, no stacked highlights.
        let row_hover = response.hovered() && !delete_hover;
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("hover"), row_hover, 0.12);
        let painter = ui.painter();
        let fill = mix(
            mix(RAIL, RAIL_HOVER, hover_t.max(press_t * 0.6)),
            ACCENT_SOFT,
            sel_t,
        );
        if hover_t > 0.01 || sel_t > 0.01 || press_t > 0.01 {
            // Full row width: the panel margin already keeps the highlight
            // off the window edge, and an inset here reads as the content
            // shifting whenever the row highlights. Press feedback is color
            // only - a shrinking fill looks like the row jumps.
            painter.rect_filled(rect, 8, fill);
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
            font_strong(11.5),
            RAIL_TEXT,
            avail_text,
        );
        painter.galley(egui::pos2(text_x, rect.top() + 7.0), name_g, RAIL_TEXT);
        let path_g = elided(
            painter,
            &project.root_path,
            egui::FontId::monospace(9.5),
            TEXT_SOFT,
            avail_text,
        );
        painter.galley(egui::pos2(text_x, rect.top() + 24.0), path_g, TEXT_SOFT);

        let meta = if scanning {
            "Scanning".to_string()
        } else {
            project_meta(project)
        };
        let meta_color = if scanning { RUNNING } else { TEXT_DIM };
        let meta_g = elided(
            painter,
            &meta,
            egui::FontId::proportional(9.5),
            meta_color,
            avail_text,
        );
        painter.galley(egui::pos2(text_x, rect.top() + 40.0), meta_g, meta_color);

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
        let response = response.on_hover_text(format!("{}\n{}", project.name, project.root_path));
        if response.clicked() {
            let id = project.id;
            if self.screen != Screen::Workspace || !is_open {
                self.open_project(id);
            }
        }
    }

    // Workspace shell -----------------------------------------------------------

    fn draw_editor(&mut self, ui: &mut egui::Ui) {
        let Some(state) = self.editor.clone() else {
            self.screen = Screen::Workspace;
            return;
        };

        // Toolbar: back, file identity, dirty state, sheet tabs, save.
        ui.horizontal(|ui| {
            if button_icon(ui, "Back", Btn::Secondary, Glyph::ChevronLeft, 0.0).clicked() {
                if state.dirty {
                    self.discard_editor_confirm = true;
                } else {
                    self.editor = None;
                    self.screen = Screen::Workspace;
                }
            }
            ui.label(
                egui::RichText::new(&state.file_name)
                    .strong()
                    .size(13.0)
                    .color(TEXT),
            );
            if state.dirty {
                status_dot(ui, WARNING_TEXT, 4.0);
                ui.label(egui::RichText::new("edited").size(10.0).color(WARNING_TEXT));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(saved) = &state.saved_copy_name {
                    ui.label(
                        egui::RichText::new(format!("Copy saved: {}", saved))
                            .size(10.0)
                            .color(ACCENT_INK),
                    );
                }
                if button_icon(
                    ui,
                    "Save a copy",
                    if state.dirty {
                        Btn::Primary
                    } else {
                        Btn::Secondary
                    },
                    Glyph::Save,
                    0.0,
                )
                .clicked()
                {
                    let default_name = copy_file_name(&state.relative_path, "- copy");
                    if let Some(dest) = rfd::FileDialog::new()
                        .set_file_name(&default_name)
                        .save_file()
                    {
                        if dest.exists() {
                            self.overwrite_confirm = Some(OverwriteConfirm::SaveCopy {
                                dest,
                                project_id: state.project_id,
                                relative_path: state.relative_path.clone(),
                                grid: state.grid.clone(),
                            });
                        } else {
                            self.perform_save_copy(
                                state.project_id,
                                &state.relative_path,
                                &state.grid,
                                dest,
                                false,
                            );
                            if let Some(editor) = self.editor.as_mut() {
                                editor.dirty = false;
                                editor.saved_copy_name =
                                    Some(copy_file_name(&state.relative_path, "- copy"));
                            }
                        }
                    }
                }
            });
        });
        // Find in sheet: query box, match count, Enter cycles matches.
        if state.find_open {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(
                        &mut self.editor.as_mut().expect("editor").find_buffer,
                    )
                    .desired_width(220.0)
                    .hint_text("Find in sheet"),
                );
                if state.find_focus_pending {
                    response.request_focus();
                    if let Some(editor) = self.editor.as_mut() {
                        editor.find_focus_pending = false;
                    }
                }
                let query = state.find_buffer.trim().to_lowercase();
                if query.is_empty() {
                    ui.label(
                        egui::RichText::new("Type to search the current sheet")
                            .size(10.0)
                            .color(TEXT_SOFT),
                    );
                } else {
                    let matches = state.find_matches.len();
                    let current = state
                        .find_matches
                        .iter()
                        .position(|m| Some(*m) == state.selected)
                        .map(|p| p + 1)
                        .unwrap_or(0);
                    ui.label(
                        egui::RichText::new(if matches == 0 {
                            "No matches on this sheet".to_string()
                        } else if current > 0 {
                            format!("match {current} of {matches}")
                        } else {
                            format!("{matches} matches")
                        })
                        .size(10.0)
                        .color(TEXT_DIM),
                    );
                    if ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && let Some(editor) = self.editor.as_mut()
                    {
                        editor.find_jump_next();
                    }
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape))
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.find_open = false;
                    editor.find_buffer.clear();
                    editor.find_matches.clear();
                }
            });
        }

        ui.label(
            egui::RichText::new(if state.is_xlsm {
                "This workbook is macro-enabled (.xlsm). Copies are saved as .xlsx and carry values and formulas only; macros, styles, and charts are not carried over. The source file is never modified."
            } else {
                "Copies keep values and formulas; styles, charts, images, and macros are not carried over. The source file is never modified."
            })
            .italics()
            .size(10.0)
            .color(TEXT_SOFT),
        );
        ui.add_space(6.0);

        // Sheet tabs plus the formulas/values view switch.
        ui.horizontal(|ui| {
            for (index, sheet) in state.grid.sheets.iter().enumerate() {
                let selected = state.sheet == index;
                if state.renaming_sheet == Some(index) {
                    // Inline rename: the tab becomes a text field.
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.editor.as_mut().expect("editor").rename_buffer)
                            .desired_width(90.0)
                            .font(egui::FontId::proportional(11.0)),
                    );
                    let commit = response.lost_focus()
                        || ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    if commit || cancel {
                        let name = state.rename_buffer.trim().to_string();
                        let duplicate = state
                            .grid
                            .sheets
                            .iter()
                            .enumerate()
                            .any(|(i, s)| i != index && s.name == name);
                        let message = if name.is_empty() {
                            Some("The sheet name cannot be empty.")
                        } else if duplicate {
                            Some("A sheet with that name already exists.")
                        } else {
                            None
                        };
                        if let Some(message) = commit.then_some(()).and(message) {
                            self.push_toast(message, Tone::Error);
                        }
                        if let Some(editor) = self.editor.as_mut() {
                            if commit && message.is_none() {
                                editor.begin_mutation();
                                editor.grid.sheets[index].name = name;
                                editor.dirty = true;
                            }
                            editor.renaming_sheet = None;
                        }
                    }
                    continue;
                }
                let tab_response = chip(ui, &sheet.name, 0, selected, None);
                if tab_response.double_clicked()
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.renaming_sheet = Some(index);
                    editor.rename_buffer = sheet.name.clone();
                }
                if tab_response.clicked()
                    && let Some(editor) = self.editor.as_mut() {
                        editor.sheet = index;
                        editor.selected = None;
                        editor.formula_buffer.clear();
                        editor.cell_edit = None;
                    }
                // Remove control on the active tab only; at least one sheet
                // must remain in the copy.
                if selected && state.grid.sheets.len() > 1 {
                    let armed = state.remove_sheet_confirm == Some(index);
                    if small_close(ui, armed, sheet.rows.len()) {
                        if let Some(editor) = self.editor.as_mut() {
                            editor.remove_sheet_confirm = None;
                            if armed || sheet.rows.is_empty() {
                                editor.begin_mutation();
                                editor.grid.sheets.remove(index);
                                editor.sheet = index.saturating_sub(1);
                                editor.selected = None;
                                editor.cell_edit = None;
                                editor.dirty = true;
                            } else {
                                editor.remove_sheet_confirm = Some(index);
                            }
                        }
                        continue;
                    }
                } else if let Some(editor) = self.editor.as_mut() {
                    editor.remove_sheet_confirm = None;
                }
            }
            if button_icon(ui, "Add sheet", Btn::Quiet, Glyph::Plus, 0.0).clicked()
                && let Some(editor) = self.editor.as_mut()
            {
                let mut n = editor.grid.sheets.len() + 1;
                let mut name = format!("Sheet{n}");
                let taken: Vec<String> =
                    editor.grid.sheets.iter().map(|s| s.name.clone()).collect();
                while taken.contains(&name) {
                    n += 1;
                    name = format!("Sheet{n}");
                }
                editor.begin_mutation();
                editor.grid.sheets.push(egui_grid_sheet(&name));
                editor.sheet = editor.grid.sheets.len() - 1;
                editor.selected = None;
                editor.cell_edit = None;
                editor.dirty = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button_icon(ui, "Find", Btn::Quiet, Glyph::Search, 0.0).clicked()
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.find_open = !editor.find_open;
                    editor.find_focus_pending = editor.find_open;
                }
                let label = if state.show_formulas {
                    "Showing formulas"
                } else {
                    "Showing values"
                };
                if chip(ui, label, 0, state.show_formulas, None).clicked()
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.show_formulas = !editor.show_formulas;
                }
            });
            if state.grid.truncated {
                ui.label(
                    egui::RichText::new(
                        "Large range: only the first rows and columns are in this grid, and copies keep only this range.",
                    )
                    .size(10.0)
                    .color(WARNING_TEXT),
                );
            }
        });
        ui.add_space(6.0);

        // Formula bar: selected address + edit buffer.
        ui.horizontal(|ui| {
            let address = state
                .selected
                .map(|(r, c)| format!("{}{}", column_letter(c), r + 1))
                .unwrap_or_else(|| "\u{2013}".to_string());
            ui.label(
                egui::RichText::new("fx")
                    .font(font_italic(11.0))
                    .color(TEXT_SOFT),
            );
            egui::Frame::new()
                .fill(BG_SUNK)
                .stroke(stroke(1.0, STROKE_STRONG))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(&address)
                            .font(font_mono(12.0))
                            .color(ACCENT_INK),
                    );
                });
            let buffer_response = {
                let Some(editor) = self.editor.as_mut() else {
                    return;
                };
                ui.add(
                    egui::TextEdit::singleline(&mut editor.formula_buffer)
                        .desired_width(ui.available_width() - 8.0)
                        .hint_text("Select a cell, edit here, press Enter to apply"),
                )
            };
            let committed = buffer_response.lost_focus()
                || (buffer_response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if committed
                && let (Some((r, c)), Some(editor)) = (state.selected, self.editor.as_mut())
            {
                let current = editor.grid.sheets[editor.sheet].cell(r, c).edit_text();
                if editor.formula_buffer.trim() != current.trim() {
                    editor.begin_mutation();
                    let value =
                        gridloom_core::edit::GridValue::parse_edit_text(&editor.formula_buffer);
                    let sheet = &mut editor.grid.sheets[editor.sheet];
                    sheet.ensure(r, c);
                    sheet.rows[r][c] = value;
                    editor.dirty = true;
                    editor.selected = Some((r, c));
                    editor.formula_buffer = editor.grid.sheets[editor.sheet].cell(r, c).edit_text();
                    // Excel returns focus to the grid after Enter, so undo,
                    // redo, and navigation keys work right away.
                    buffer_response.surrender_focus();
                }
            }
            let _ = buffer_response;
        });
        ui.add_space(8.0);

        let editor_show_formulas = state.show_formulas;
        // Cells matching the find query, highlighted while find is open.
        let find_set: std::collections::HashSet<(usize, usize)> = if state.find_open {
            state.find_matches.iter().copied().collect()
        } else {
            std::collections::HashSet::new()
        };
        let find_active = state.find_open && !state.find_buffer.trim().is_empty();
        let mut find_scroll_done = false;
        if state.cell_edit.is_none()
            && let Some(editor) = self.editor.as_mut()
        {
            editor.cell_edit_focus_pending = false;
        }

        // Undo/redo while no text field holds focus.
        let text_focus = ui.memory(|m| m.focused().is_some());
        if !text_focus {
            let z_action = ui.input(|i| {
                if i.modifiers.ctrl && i.key_pressed(egui::Key::Z) {
                    Some(i.modifiers.shift)
                } else {
                    None
                }
            });
            if let Some(shift) = z_action
                && let Some(editor) = self.editor.as_mut()
            {
                if shift {
                    editor.redo();
                } else {
                    editor.undo();
                }
            }
        }
        if !text_focus
            && ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Y))
            && let Some(editor) = self.editor.as_mut()
        {
            editor.redo();
        }

        // Keyboard grid navigation, Excel-style: arrows move the selection,
        // Enter commits and steps down, Escape discards the buffer. Only
        // while no text field holds focus.
        if !text_focus && let Some((r, c)) = state.selected {
            let move_sel = ui.input(|i| {
                if i.key_pressed(egui::Key::ArrowDown) {
                    Some((r + 1, c))
                } else if i.key_pressed(egui::Key::ArrowUp) {
                    Some((r.saturating_sub(1), c))
                } else if i.key_pressed(egui::Key::ArrowRight) {
                    Some((r, c + 1))
                } else if i.key_pressed(egui::Key::ArrowLeft) {
                    Some((r, c.saturating_sub(1)))
                } else {
                    None
                }
            });
            if let Some((nr, nc)) = move_sel
                && let Some(editor) = self.editor.as_mut()
            {
                let sheet_len = editor.grid.sheets[editor.sheet].rows.len();
                editor.selected = Some((nr.min(sheet_len.saturating_sub(1)), nc.min(63)));
                editor.formula_buffer = editor.grid.sheets[editor.sheet]
                    .cell(editor.selected.unwrap().0, editor.selected.unwrap().1)
                    .edit_text();
            }
        }
        if !text_focus
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && let Some((r, c)) = state.selected
            && let Some(editor) = self.editor.as_mut()
        {
            editor.begin_mutation();
            let value = gridloom_core::edit::GridValue::parse_edit_text(&editor.formula_buffer);
            let sheet = &mut editor.grid.sheets[editor.sheet];
            sheet.ensure(r, c);
            sheet.rows[r][c] = value;
            editor.dirty = true;
            let next_row = (r + 1).min(sheet.rows.len().saturating_sub(1));
            editor.selected = Some((next_row, c));
            editor.formula_buffer = sheet.cell(next_row, c).edit_text();
        }
        if !text_focus
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
            && let Some(editor) = self.editor.as_mut()
            && let Some((r, c)) = editor.selected
        {
            editor.formula_buffer = editor.grid.sheets[editor.sheet].cell(r, c).edit_text();
        }

        // Grid. Sheets always show a full worksheet canvas: a minimum extent
        // of empty cells around the data, the way a spreadsheet reads.
        const MIN_ROWS: usize = 40;
        const MIN_COLS: usize = 16;
        let sheet = &state.grid.sheets[state.sheet.min(state.grid.sheets.len().saturating_sub(1))];
        let rows = sheet.rows.len().max(MIN_ROWS);
        let cols = sheet
            .rows
            .iter()
            .map(|r| r.len())
            .max()
            .unwrap_or(0)
            .max(1)
            .max(MIN_COLS);
        let cell_h = 22.0;
        // Column widths follow their content: readable without a resize
        // handle, clamped so one long cell cannot swallow the sheet.
        let widths: Vec<f32> = (0..cols)
            .map(|c| {
                let longest = (0..sheet.rows.len())
                    .filter_map(|r| sheet.rows.get(r).and_then(|row| row.get(c)))
                    .map(|v| {
                        if matches!(v, gridloom_core::edit::GridValue::Empty) {
                            0
                        } else {
                            v.value_text().len()
                        }
                    })
                    .max()
                    .unwrap_or(0);
                (longest as f32 * 6.2 + 22.0).clamp(64.0, 220.0)
            })
            .collect();
        let selected = state.selected;
        egui::ScrollArea::both()
            .auto_shrink(false)
            .id_salt("editor-grid")
            .show(ui, |ui| {
                let header_h = 20.0;
                let row_w = 40.0;
                // Column headers: the selected cell's column lights up.
                let sel_col = selected.map(|(_, c)| c);
                ui.horizontal(|ui| {
                    ui.allocate_exact_size(egui::vec2(row_w, header_h), egui::Sense::hover());
                    for (c, width) in widths.iter().enumerate() {
                        let label = column_letter(c);
                        let active = sel_col == Some(c);
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(*width, header_h),
                            egui::Sense::hover(),
                        );
                        if active {
                            ui.painter().rect_filled(rect, 4, ACCENT_SOFT);
                        }
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(10.0),
                            if active { ACCENT_INK } else { TEXT_SOFT },
                        );
                    }
                });
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .id_salt("editor-grid-rows")
                    .show_rows(ui, cell_h, rows, |ui, range| {
                        for r in range {
                            ui.horizontal(|ui| {
                                let (head_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(row_w, cell_h),
                                    egui::Sense::hover(),
                                );
                                let row_active = selected.map(|(sr, _)| sr) == Some(r);
                                ui.painter().rect_filled(head_rect, 0, BG_SUNK);
                                if row_active {
                                    ui.painter().rect_filled(head_rect, 0, ACCENT_SOFT);
                                }
                                ui.painter().text(
                                    head_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    format!("{}", r + 1),
                                    egui::FontId::proportional(10.0),
                                    if row_active { ACCENT_INK } else { TEXT_SOFT },
                                );
                                for c in 0..cols {
                                    // Drag extends a range; click sets the
                                    // anchor; shift-click extends it.
                                    let (rect, response) = ui.allocate_exact_size(
                                        egui::vec2(widths[c], cell_h),
                                        egui::Sense::click_and_drag(),
                                    );
                                    let in_range = range_rect(selected, state.range_end)
                                        .map(|bounds| bounds.contains(&(r, c)))
                                        .unwrap_or(false);
                                    let is_match = find_active && find_set.contains(&(r, c));
                                    let is_jump = find_active
                                        && state.find_scroll_pending
                                        && state.selected == Some((r, c));
                                    let painter = ui.painter();
                                    let is_sel = selected == Some((r, c));
                                    // The worksheet canvas: fill + hairline so
                                    // the grid reads as a grid even when the
                                    // cells are empty.
                                    painter.rect_filled(rect, 0, BG_CARD);
                                    painter.rect_stroke(
                                        rect,
                                        0,
                                        stroke(0.5, STROKE),
                                        egui::StrokeKind::Inside,
                                    );
                                    if in_range && !is_sel {
                                        painter.rect_filled(
                                            rect,
                                            0,
                                            ACCENT_SOFT.gamma_multiply(0.5),
                                        );
                                    }
                                    if is_match && !is_sel {
                                        // Match highlight: a quiet amber veil
                                        // distinct from the selection.
                                        painter.rect_filled(
                                            rect,
                                            0,
                                            egui::Color32::from_rgb(0x3A, 0x33, 0x1B),
                                        );
                                    }
                                    if is_sel {
                                        painter.rect_filled(rect, 3, ACCENT_SOFT);
                                        painter.rect_stroke(
                                            rect,
                                            3,
                                            stroke(1.5, ACCENT_INK),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else if response.hovered() {
                                        painter.rect_filled(rect, 0, BG_RAISED);
                                    }
                                    if response.dragged()
                                        && let Some(editor) = self.editor.as_mut()
                                    {
                                        editor.range_end = Some((r, c));
                                    }
                                    let value = sheet.cell(r, c);
                                    // In-cell editing: the double-clicked cell
                                    // becomes a text field over its rect.
                                    if state.cell_edit == Some((r, c)) {
                                        let mut buffer = state.cell_edit_buffer.clone();
                                        let edit_response = ui.put(
                                            rect,
                                            egui::TextEdit::singleline(&mut buffer)
                                                .desired_width(rect.width())
                                                .font(egui::FontId::monospace(11.0)),
                                        );
                                        if state.cell_edit_focus_pending {
                                            edit_response.request_focus();
                                        }
                                        let committed = edit_response.lost_focus()
                                            || ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                            if let Some(editor) = self.editor.as_mut() {
                                                editor.cell_edit = None;
                                                editor.cell_edit_focus_pending = false;
                                            }
                                        } else if committed
                                            && let Some(editor) = self.editor.as_mut()
                                        {
                                            let parsed =
                                                gridloom_core::edit::GridValue::parse_edit_text(
                                                    &buffer,
                                                );
                                            editor.begin_mutation();
                                            let sheet_mut = &mut editor.grid.sheets[editor.sheet];
                                            sheet_mut.ensure(r, c);
                                            sheet_mut.rows[r][c] = parsed;
                                            editor.dirty = true;
                                            let next_row =
                                                (r + 1).min(sheet_mut.rows.len().saturating_sub(1));
                                            editor.selected = Some((next_row, c));
                                            editor.formula_buffer =
                                                sheet_mut.cell(next_row, c).edit_text();
                                            editor.cell_edit = None;
                                            editor.cell_edit_focus_pending = false;
                                            edit_response.surrender_focus();
                                        } else if let Some(editor) = self.editor.as_mut() {
                                            editor.cell_edit_buffer = buffer;
                                            editor.cell_edit_focus_pending = false;
                                        }
                                        return;
                                    }
                                    let is_formula = value.is_formula();
                                    // Values view (default): the file's cached
                                    // result; formulas view: the raw formula.
                                    let text = if editor_show_formulas {
                                        match value {
                                            gridloom_core::edit::GridValue::Empty => String::new(),
                                            other => other.display_text(),
                                        }
                                    } else {
                                        match value {
                                            gridloom_core::edit::GridValue::Empty => String::new(),
                                            other => other.value_text(),
                                        }
                                    };
                                    let text_color = if is_formula {
                                        if editor_show_formulas
                                            || matches!(
                                                value,
                                                gridloom_core::edit::GridValue::Formula {
                                                    cached: None,
                                                    ..
                                                }
                                            )
                                        {
                                            ACCENT_INK
                                        } else {
                                            TEXT
                                        }
                                    } else {
                                        TEXT
                                    };
                                    if !text.is_empty() {
                                        painter.text(
                                            egui::pos2(rect.right() - 6.0, rect.center().y),
                                            egui::Align2::RIGHT_CENTER,
                                            text,
                                            egui::FontId::proportional(11.0),
                                            text_color,
                                        );
                                    }
                                    if is_jump {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                        find_scroll_done = true;
                                    }
                                    if response.double_clicked()
                                        && let Some(editor) = self.editor.as_mut()
                                    {
                                        editor.selected = Some((r, c));
                                        editor.cell_edit = Some((r, c));
                                        editor.cell_edit_buffer = sheet.cell(r, c).edit_text();
                                        editor.cell_edit_focus_pending = true;
                                        editor.formula_buffer = sheet.cell(r, c).edit_text();
                                    } else if response.clicked()
                                        && let Some(editor) = self.editor.as_mut()
                                    {
                                        editor.selected = Some((r, c));
                                        editor.cell_edit = None;
                                        editor.formula_buffer = sheet.cell(r, c).edit_text();
                                        editor.formula_focus = true;
                                    }
                                }
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(head_rect.left(), head_rect.bottom()),
                                        egui::pos2(head_rect.right(), head_rect.bottom()),
                                    ],
                                    stroke(1.0, STROKE),
                                );
                            });
                        }
                    });
            });
        if find_scroll_done && let Some(editor) = self.editor.as_mut() {
            editor.find_scroll_pending = false;
        }

        // Status bar: the selection address and live range statistics, the
        // way a spreadsheet answers "what am I looking at".
        let stats_range = range_rect(state.selected, state.range_end);
        let mut line = String::new();
        if let Some(bounds) = &stats_range {
            let (r0, c0) = *bounds.start();
            let (r1, c1) = *bounds.end();
            line.push_str(&format!(
                "{}{}:{}{}",
                column_letter(c0),
                r0 + 1,
                column_letter(c1),
                r1 + 1
            ));
            let sheet_stats =
                &state.grid.sheets[state.sheet.min(state.grid.sheets.len().saturating_sub(1))];
            let mut sum = 0.0f64;
            let mut count = 0usize;
            let mut numbers = 0usize;
            for r in r0..=r1.min(sheet_stats.rows.len().saturating_sub(1)) {
                for c in c0..=c1 {
                    let Some(row) = sheet_stats.rows.get(r) else {
                        continue;
                    };
                    let Some(value) = row.get(c) else {
                        continue;
                    };
                    count += 1;
                    let number = match value {
                        gridloom_core::edit::GridValue::Number(n) => Some(*n),
                        gridloom_core::edit::GridValue::Formula {
                            cached: Some(gridloom_core::edit::CachedValue::Number(n)),
                            ..
                        } => Some(*n),
                        _ => None,
                    };
                    if let Some(n) = number {
                        sum += n;
                        numbers += 1;
                    }
                }
            }
            if numbers > 0 {
                line.push_str(&format!(
                    "  \u{00b7}  Sum {}  \u{00b7}  Avg {}  \u{00b7}  Numeric {}",
                    format_number(sum),
                    format_number(sum / numbers as f64),
                    format_count_usize(numbers)
                ));
            } else if count > 0 {
                line.push_str(&format!(
                    "  \u{00b7}  {} cell{}",
                    format_count_usize(count),
                    if count == 1 { "" } else { "s" }
                ));
            }
        } else {
            line.push_str("Select a cell - drag or Shift-click for a range");
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(line)
                    .font(font_mono(10.0))
                    .color(TEXT_DIM),
            );
        });
    }

    fn draw_overwrite_modal(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.overwrite_confirm.clone() else {
            return;
        };
        #[derive(PartialEq)]
        enum Action {
            None,
            Cancel,
            Replace,
        }
        let mut action = Action::None;
        let response = egui::Modal::new(egui::Id::new("overwrite-modal"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new("Replace this file?")
                        .strong()
                        .size(13.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                let dest = match &confirm {
                    OverwriteConfirm::SaveCopy { dest, .. } => dest.display().to_string(),
                    OverwriteConfirm::RepairCopy { dest, .. } => dest.display().to_string(),
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{} already exists. Replacing it overwrites the copy; the source workbook stays untouched.",
                        dest
                    ))
                    .size(11.0)
                    .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Replace copy", Btn::Primary).clicked() {
                        action = Action::Replace;
                    }
                    ui.add_space(8.0);
                    if button(ui, "Cancel", Btn::Secondary).clicked() {
                        action = Action::Cancel;
                    }
                });
            });
        if action == Action::Replace {
            match &confirm {
                OverwriteConfirm::SaveCopy {
                    dest,
                    project_id,
                    relative_path,
                    grid,
                } => {
                    self.perform_save_copy(*project_id, relative_path, grid, dest.clone(), true);
                    if let Some(editor) = self.editor.as_mut() {
                        editor.dirty = false;
                        editor.saved_copy_name = Some(copy_file_name(relative_path, "- copy"));
                    }
                }
                OverwriteConfirm::RepairCopy {
                    dest,
                    relative_path,
                } => {
                    if let Some(project) = self.selected.clone() {
                        self.perform_repair_copy(project.id, relative_path, dest.clone(), true);
                    }
                }
            }
        }
        if action != Action::None || response.should_close() {
            self.overwrite_confirm = None;
        }
    }

    fn draw_discard_modal(&mut self, ctx: &egui::Context) {
        if !self.discard_editor_confirm {
            return;
        }
        #[derive(PartialEq)]
        enum Action {
            None,
            Keep,
            Discard,
        }
        let mut action = Action::None;
        let response = egui::Modal::new(egui::Id::new("discard-editor-modal"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new("Discard unsaved edits?")
                        .strong()
                        .size(13.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Your cell edits in this session are not saved anywhere. They are lost when you leave the editor. The source workbook was never modified.",
                    )
                    .size(11.0)
                    .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Discard edits", Btn::Danger).clicked() {
                        action = Action::Discard;
                    }
                    ui.add_space(8.0);
                    if button(ui, "Keep editing", Btn::Secondary).clicked() {
                        action = Action::Keep;
                    }
                });
            });
        if action == Action::Discard {
            self.editor = None;
            self.discard_editor_confirm = false;
            self.screen = Screen::Workspace;
        }
        if action != Action::None || response.should_close() {
            self.discard_editor_confirm = false;
        }
    }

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
                ui.label(egui::RichText::new(detail).size(11.0).color(TEXT_DIM));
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
                elided_label(ui, &project.name, font_bold(18.0), TEXT, title_max);
                ui.add_space(2.0);
                let path_max = (ui.available_width() - 360.0).max(160.0);
                elided_label(ui, &project.root_path, font_mono(9.5), TEXT_SOFT, path_max);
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
                                        .size(10.5)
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
        }
    }

    /// Project sections live here, inside the project, never in a global bar.
    fn segmented(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(BG_SUNK)
            .stroke(stroke(1.0, STROKE))
            .corner_radius(9)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
                    for (section, glyph, label) in SECTIONS {
                        let selected = self.section == section;
                        // Measure with the strong face so the selected label
                        // (painted semibold) always fits its segment.
                        let font = font_strong(12.5);
                        let base_color = if selected { TEXT } else { TEXT_DIM };
                        let text_g =
                            ui.painter()
                                .layout_no_wrap(label.to_owned(), font.clone(), base_color);
                        let w = 16.0 + 7.0 + text_g.size().x + 24.0;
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
                        let paint_font = if selected {
                            font.clone()
                        } else {
                            font_proportional(12.5)
                        };
                        let text_g =
                            ui.painter()
                                .layout_no_wrap(label.to_owned(), paint_font, color);
                        ui.painter().galley(
                            egui::pos2(r.left() + 30.0, iy - text_g.size().y / 2.0),
                            text_g,
                            color,
                        );
                        let clicked = response.clicked();
                        let shortcut = match section {
                            Section::Overview => "1",
                            Section::Workbooks => "2",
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
                    .font(font_bold(22.0))
                    .color(TEXT),
            );
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "GridLoom reads Excel structure and reports what it finds. Your files are never executed, changed, or uploaded.",
                    )
                    .font(font_italic(13.0))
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
                        .size(10.5)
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
                egui::FontId::proportional(12.0),
                TEXT,
            );
            painter.text(
                egui::pos2(cx, rect.top() + 78.0),
                egui::Align2::CENTER_TOP,
                *caption,
                egui::FontId::proportional(10.5),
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
                        ui.label(egui::RichText::new(error).size(11.0).color(DANGER_TEXT));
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
                        ui.label(egui::RichText::new(title).strong().size(12.0).color(tone));
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(egui::RichText::new(body).size(11.0).color(TEXT_DIM))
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
                    .font(font_bold(16.0))
                    .color(TEXT),
            );
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Run a scan to read this folder's structure. Your files stay untouched.",
                    )
                    .font(font_italic(12.5))
                    .color(TEXT_DIM),
                )
                .wrap_mode(egui::TextWrapMode::Wrap),
            );
            ui.add_space(20.0);
            if button_icon(ui, "Run first scan", Btn::Primary, Glyph::Play, 180.0).clicked() {
                self.start_scan();
            }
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
                        .size(13.0)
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
                egui::FontId::proportional(11.0)
            } else {
                egui::FontId::proportional(10.5)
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
        let avail = ui.available_width();
        ui.add_space(16.0);

        let counts = &report.totals.findings_by_severity;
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

        let sev_action = Some(("Open workbooks", Section::Workbooks));
        if avail >= 980.0 {
            let inner = avail - 32.0 * 2.0 - 16.0;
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
                ui.add_space(16.0);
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
            ui.add_space(16.0);
            self.bar_card(
                ui,
                avail - 32.0,
                "File outcomes",
                &file_entries,
                Some(("Open workbooks", Section::Workbooks)),
                "No workbooks were found in this folder.",
            );
        }
        ui.add_space(16.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(limits_sentence(&self.state.app_info()))
                    .size(10.0)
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
                ui.label(egui::RichText::new(title).strong().size(12.0).color(TEXT));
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
                ui.label(egui::RichText::new(empty_text).size(10.5).color(TEXT_DIM));
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                    for (color, count, label) in entries {
                        status_dot(ui, *color, 4.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {}",
                                label,
                                format_count_usize(*count)
                            ))
                            .size(10.5)
                            .color(if *count == 0 {
                                TEXT_SOFT
                            } else {
                                TEXT_DIM
                            }),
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
                                    .size(12.0)
                                    .color(DANGER_TEXT),
                            );
                            ui.add_space(2.0);
                            ui.label(egui::RichText::new(error).size(11.0).color(TEXT_DIM));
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
                                .size(12.0)
                                .color(TEXT),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(
                                    "Run a scan to build the evidence for this project.",
                                )
                                .size(11.0)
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
        let project_id = self.selected.as_ref().map(|p| p.id);
        // The section scrolls as one page: table plus the expanded detail
        // never fall off the bottom of the window, whatever the height.
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .id_salt("workbooks-scroll")
            .show(ui, |ui| {
                self.draw_workbooks_inner(ui, &report, project_id);
            });
    }

    fn draw_workbooks_inner(
        &mut self,
        ui: &mut egui::Ui,
        report: &gridloom_core::domain::ScanReport,
        project_id: Option<i64>,
    ) {
        let mut rows: Vec<WbRow> = report
            .files
            .iter()
            .map(|file| {
                let workbook = file.workbook.as_ref();
                WbRow {
                    editable: matches!(file.status, FileStatus::Parsed | FileStatus::Partial)
                        && matches!(
                            file.format,
                            gridloom_core::workbook::SourceFormat::Xlsx
                                | gridloom_core::workbook::SourceFormat::Xlsm
                        ),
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
                editable: false,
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
        let shown: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| filter.is_empty() || row.path.to_lowercase().contains(&filter))
            .map(|(index, _)| index)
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
                // One-step recovery, outside the table so it can never
                // disturb the header or row layout.
                let damaged: Vec<String> = self
                    .report
                    .as_ref()
                    .map(|report| {
                        report
                            .files
                            .iter()
                            .filter(|f| {
                                !matches!(f.status, FileStatus::Parsed | FileStatus::Skipped)
                            })
                            .filter(|f| {
                                let ext = f
                                    .relative_path
                                    .rsplit('.')
                                    .next()
                                    .unwrap_or_default()
                                    .to_lowercase();
                                ext == "xlsx" || ext == "xlsm"
                            })
                            .map(|f| f.relative_path.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                if !damaged.is_empty()
                    && self.selected.is_some()
                    && button(
                        ui,
                        format!("Repair {} damaged files", format_count_usize(damaged.len()))
                            .as_str(),
                        Btn::Primary,
                    )
                    .clicked()
                    && let Some(folder) = rfd::FileDialog::new()
                        .set_title("Choose a folder for the repaired copies")
                        .pick_folder()
                {
                    self.batch_repair_folder = Some(folder);
                    self.batch_repair_paths = damaged.clone();
                }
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
            // With a detail panel open the table yields half its height so
            // the selected workbook's card stays on screen.
            let max_h = if self.selected_workbook.is_some() {
                (ui.available_height() * 0.5).max(140.0)
            } else {
                (ui.available_height() - 4.0).max(120.0)
            };
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .max_height(max_h)
                .id_salt("workbooks-rows")
                .show_rows(ui, 30.0, shown.len(), |ui, range| {
                    for index in range {
                        let row = &rows[shown[index]];
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
                        let hover_t = ui.ctx().animate_bool_with_time(
                            response.id.with(("wb-hover", row.path.as_str())),
                            response.hovered(),
                            0.10,
                        );
                        let selected_wb =
                            self.selected_workbook.as_deref() == Some(row.path.as_str());
                        let painter = ui.painter();
                        if selected_wb {
                            painter.rect_filled(
                                rect.expand2(egui::vec2(0.0, -1.0)),
                                5,
                                ACCENT_SOFT,
                            );
                            painter.rect_filled(
                                egui::Rect::from_min_size(
                                    egui::pos2(rect.left(), rect.top()),
                                    egui::vec2(3.0, rect.height()),
                                ),
                                2,
                                ACCENT,
                            );
                        } else if hover_t > 0.01 {
                            painter.rect_filled(
                                rect.expand2(egui::vec2(0.0, -1.0)),
                                5,
                                mix(egui::Color32::TRANSPARENT, BG_RAISED, hover_t),
                            );
                        }
                        let cy = rect.center().y;
                        let font = egui::FontId::proportional(11.5);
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
                        let response = response.on_hover_text(format!(
                            "{}\nDouble-click to open in the editor",
                            row.path
                        ));
                        if response.double_clicked()
                            && row.editable
                            && let Some(id) = project_id
                        {
                            self.selected_workbook = Some(row.path.clone());
                            self.open_selected_workbook_editor(id, &row.path.clone());
                        } else if response.clicked() {
                            let same = self.selected_workbook.as_deref() == Some(row.path.as_str());
                            self.selected_workbook =
                                if same { None } else { Some(row.path.clone()) };
                        }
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
                        .size(11.0)
                        .color(TEXT_DIM),
                    );
                    if !filter.is_empty() && button(ui, "Clear filter", Btn::Quiet).clicked() {
                        self.wb_filter.clear();
                    }
                });
                ui.add_space(10.0);
            }
        });
        if self.selected_workbook.is_some()
            && let Some(report) = self.report.clone()
        {
            self.draw_workbook_detail(ui, &report);
        }
    }

    fn open_selected_workbook_editor(&mut self, project_id: i64, relative_path: &str) {
        match self.state.open_workbook_grid(project_id, relative_path) {
            Ok(grid) => {
                eprintln!(
                    "EDITOR OPEN {} sheets={} rows0={} cols0={}",
                    relative_path,
                    grid.sheets.len(),
                    grid.sheets.first().map(|s| s.rows.len()).unwrap_or(0),
                    grid.sheets
                        .first()
                        .and_then(|s| s.rows.first())
                        .map(|r| r.len())
                        .unwrap_or(0)
                );
                let file_name = relative_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(relative_path)
                    .to_string();
                self.editor = Some(EditorState {
                    project_id,
                    relative_path: relative_path.to_string(),
                    file_name,
                    is_xlsm: relative_path.to_lowercase().ends_with(".xlsm"),
                    grid,
                    sheet: 0,
                    selected: None,
                    formula_buffer: String::new(),
                    formula_focus: false,
                    show_formulas: false,
                    dirty: false,
                    saved_copy_name: None,
                    cell_edit: None,
                    range_end: None,
                    cell_edit_buffer: String::new(),
                    cell_edit_focus_pending: false,
                    renaming_sheet: None,
                    rename_buffer: String::new(),
                    remove_sheet_confirm: None,
                    undo_stack: Vec::new(),
                    redo_stack: Vec::new(),
                    find_open: false,
                    find_buffer: String::new(),
                    find_matches: Vec::new(),
                    find_focus_pending: false,
                    find_scroll_pending: false,
                });
                self.screen = Screen::Editor;
            }
            Err(error) => self.push_toast(error.message, Tone::Error),
        }
    }

    /// Hand an existing workbook file to the operating system's default
    /// spreadsheet application. The user initiates it, the OS handles it,
    /// and the app spawns the handler directly with no shell in between.
    /// Returns Err(message) when the file cannot be resolved or launched.
    fn open_external_file(&mut self, project_id: i64, relative_path: &str) -> Result<(), String> {
        let path = self
            .state
            .workbook_path(project_id, relative_path)
            .map_err(|error| error.message)?;
        let result = open_with_default_app(&path);
        match result {
            Ok(()) => {
                self.push_toast(
                    format!("Opened {} in the default spreadsheet app.", relative_path),
                    Tone::Ok,
                );
                Ok(())
            }
            Err(message) => Err(format!(
                "Could not open {} with the default app: {}",
                relative_path, message
            )),
        }
    }

    fn draw_remove_sheet_modal(&mut self, ctx: &egui::Context) {
        let Some(index) = self.editor.as_ref().and_then(|e| e.remove_sheet_confirm) else {
            return;
        };
        let rows = self
            .editor
            .as_ref()
            .and_then(|e| e.grid.sheets.get(index))
            .map(|s| s.rows.len())
            .unwrap_or(0);
        let name = self
            .editor
            .as_ref()
            .and_then(|e| e.grid.sheets.get(index))
            .map(|s| s.name.clone())
            .unwrap_or_default();
        #[derive(PartialEq)]
        enum Action {
            None,
            Cancel,
            Remove,
        }
        let mut action = Action::None;
        let response = egui::Modal::new(egui::Id::new("remove-sheet-modal"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new(format!("Remove sheet {}?", name))
                        .strong()
                        .size(13.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{} of data on this sheet are removed from the working copy. The source file is never touched, and nothing is final until you save a copy.",
                        format_count_usize(rows)
                    ))
                    .size(11.0)
                    .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Remove sheet", Btn::Primary).clicked() {
                        action = Action::Remove;
                    }
                    ui.add_space(8.0);
                    if button(ui, "Cancel", Btn::Secondary).clicked() {
                        action = Action::Cancel;
                    }
                });
            });
        if action == Action::Remove
            && let Some(editor) = self.editor.as_mut()
        {
            editor.remove_sheet_confirm = None;
            editor.begin_mutation();
            editor.grid.sheets.remove(index);
            editor.sheet = index.saturating_sub(1);
            editor.selected = None;
            editor.cell_edit = None;
            editor.dirty = true;
        }
        if (action != Action::None || response.should_close())
            && let Some(editor) = self.editor.as_mut()
        {
            editor.remove_sheet_confirm = None;
        }
    }

    fn draw_open_external_modal(&mut self, ctx: &egui::Context) {
        let Some((project_id, path)) = self.open_external_confirm.clone() else {
            return;
        };
        #[derive(PartialEq)]
        enum Action {
            None,
            Cancel,
            Open,
        }
        let mut action = Action::None;
        let response = egui::Modal::new(egui::Id::new("open-external-modal"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    egui::RichText::new("Open this file in your spreadsheet app?")
                        .strong()
                        .size(13.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{} is damaged or contains macros. Your spreadsheet app may run its macros or try to recover it, and if you save there, the source file changes. GridLoom never does that itself. Continue?",
                        path
                    ))
                    .size(11.0)
                    .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Open anyway", Btn::Primary).clicked() {
                        action = Action::Open;
                    }
                    ui.add_space(8.0);
                    if button(ui, "Cancel", Btn::Secondary).clicked() {
                        action = Action::Cancel;
                    }
                });
            });
        if action == Action::Open
            && let Err(message) = self.open_external_file(project_id, &path)
        {
            self.push_toast(message, Tone::Error);
        }
        if action != Action::None || response.should_close() {
            self.open_external_confirm = None;
        }
    }

    fn save_workbook_copy_flow(&mut self, project_id: i64, relative_path: &str) {
        // Load the grid first so a copy reflects the file as it is now.
        let grid = match self.state.open_workbook_grid(project_id, relative_path) {
            Ok(grid) => grid,
            Err(error) => {
                self.push_toast(error.message, Tone::Error);
                return;
            }
        };
        let default_name = copy_file_name(relative_path, "- copy");
        let Some(dest) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };
        let exists = dest.exists();
        if exists {
            self.overwrite_confirm = Some(OverwriteConfirm::SaveCopy {
                dest,
                project_id,
                relative_path: relative_path.to_string(),
                grid,
            });
        } else {
            self.perform_save_copy(project_id, relative_path, &grid, dest, false);
        }
    }

    fn perform_save_copy(
        &mut self,
        project_id: i64,
        relative_path: &str,
        grid: &WorkbookGrid,
        dest: std::path::PathBuf,
        overwrite: bool,
    ) {
        match self
            .state
            .save_workbook_copy(project_id, relative_path, grid, &dest, overwrite)
        {
            Ok(saved) => self.push_toast(format!("Copy saved to {}", saved.display()), Tone::Ok),
            Err(error) => self.push_toast(error.message, Tone::Error),
        }
    }

    fn repair_workbook_copy_flow(&mut self, project_id: i64, relative_path: &str) {
        let default_name = copy_file_name(relative_path, "- repaired");
        let Some(dest) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };
        if dest.exists() {
            self.overwrite_confirm = Some(OverwriteConfirm::RepairCopy {
                dest,
                relative_path: relative_path.to_string(),
            });
        } else {
            self.perform_repair_copy(project_id, relative_path, dest, false);
        }
    }

    fn perform_repair_copy(
        &mut self,
        project_id: i64,
        relative_path: &str,
        dest: std::path::PathBuf,
        overwrite: bool,
    ) {
        match self
            .state
            .repair_workbook_copy(project_id, relative_path, &dest, overwrite)
        {
            Ok(report) => {
                let mut parts = vec![format!(
                    "{} entries copied",
                    format_count_usize(report.entries_copied)
                )];
                if report.entries_skipped > 0 {
                    parts.push(format!(
                        "{} unrecoverable",
                        format_count_usize(report.entries_skipped)
                    ));
                }
                if report.removed_calc_chain {
                    parts.push("stale calcChain removed".to_string());
                }
                parts.push(format!(
                    "{} sheets open in the copy",
                    format_count_usize(report.sheets_recovered)
                ));
                self.push_toast(format!("Repair saved: {}.", parts.join(", ")), Tone::Ok);
            }
            Err(error) => self.push_toast(error.message, Tone::Error),
        }
    }

    fn draw_workbook_detail(&mut self, ui: &mut egui::Ui, report: &ScanReport) {
        let Some(path) = self.selected_workbook.clone() else {
            return;
        };
        let Some(project) = self.selected.clone() else {
            return;
        };
        let detail = build_workbook_detail(report, &path);
        let Some(detail) = detail else {
            self.selected_workbook = None;
            return;
        };
        ui.add_space(10.0);
        card(ui, egui::Margin::same(14), |ui| {
            ui.set_width(ui.available_width());

            // Header: name, then one quiet fact line. The state pill carries
            // the tone; the facts stay out of its way.
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(
                            detail
                                .relative_path
                                .rsplit('/')
                                .next()
                                .unwrap_or(&detail.relative_path),
                        )
                        .strong()
                        .size(14.0)
                        .color(TEXT),
                    );
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        // State pill: soft tone fill, tone text.
                        let pill_fill = detail.status_color.gamma_multiply(0.18);
                        let pill = egui::Frame::new()
                            .fill(pill_fill)
                            .corner_radius(7)
                            .inner_margin(egui::Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(detail.status_label)
                                        .strong()
                                        .size(10.5)
                                        .color(detail.status_color),
                                );
                            });
                        let _ = pill;
                        ui.label(
                            egui::RichText::new(detail.format_label)
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                        ui.label(
                            egui::RichText::new(format_bytes(detail.size_bytes))
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                        if let Some(modified) =
                            detail.modified_unix.map(|v| format_timestamp(Some(v)))
                        {
                            ui.label(
                                egui::RichText::new(format!("modified {}", modified))
                                    .size(10.5)
                                    .color(TEXT_DIM),
                            );
                        }
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if button(ui, "Close", Btn::Quiet).clicked() {
                        self.selected_workbook = None;
                    }
                });
            });

            // Actions live here, above the fold, where the eye lands first.
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                if detail.editable {
                    if button_icon(ui, "Open in editor", Btn::Primary, Glyph::Pencil, 0.0).clicked()
                    {
                        self.open_selected_workbook_editor(project.id, &path);
                    }
                    if button_icon(ui, "Save a copy", Btn::Secondary, Glyph::Save, 0.0).clicked() {
                        self.save_workbook_copy_flow(project.id, &path);
                    }
                }
                if detail.repairable
                    && button_icon(ui, "Repair a copy", Btn::Secondary, Glyph::Wrench, 0.0)
                        .clicked()
                {
                    self.repair_workbook_copy_flow(project.id, &path);
                }
                if button_icon(ui, "Open with…", Btn::Secondary, Glyph::Folder, 0.0).clicked() {
                    let has_macros = detail.vba_modules.unwrap_or(0) > 0;
                    if detail.repairable || has_macros {
                        self.open_external_confirm = Some((project.id, path.clone()));
                    } else if let Err(message) = self.open_external_file(project.id, &path) {
                        self.push_toast(message, Tone::Error);
                    }
                }
            });

            if let Some((title, message)) = &detail.error {
                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(DANGER_BG)
                    .stroke(stroke(1.0, DANGER))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(title)
                                .strong()
                                .size(11.5)
                                .color(DANGER_TEXT),
                        );
                        ui.label(egui::RichText::new(message).size(11.0).color(TEXT_DIM));
                    });
            }

            // Issues: the part the user came for. Count in the header, one
            // compact block per finding - severity, where, what, so what.
            let file_findings: Vec<&gridloom_core::domain::Finding> = report
                .findings
                .iter()
                .filter(|f| f.relative_path.as_deref() == Some(path.as_str()))
                .collect();
            ui.add_space(14.0);
            let issue_count = file_findings.len();
            let worst = file_findings
                .iter()
                .map(|f| f.severity)
                .max_by_key(|s| match s {
                    gridloom_core::domain::Severity::Critical => 5,
                    gridloom_core::domain::Severity::High => 4,
                    gridloom_core::domain::Severity::Medium => 3,
                    gridloom_core::domain::Severity::Low => 2,
                    gridloom_core::domain::Severity::Info => 1,
                });
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Issues")
                        .strong()
                        .size(11.5)
                        .color(TEXT),
                );
                ui.label(
                    egui::RichText::new(if issue_count == 0 {
                        "none".to_string()
                    } else {
                        format_count_usize(issue_count)
                    })
                    .strong()
                    .size(11.5)
                    .color(match (issue_count, worst) {
                        (0, _) => ACCENT_INK,
                        (_, Some(sev)) => severity_color(sev),
                        _ => TEXT,
                    }),
                );
            });
            ui.add_space(6.0);
            if file_findings.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "Nothing was flagged in this workbook. That is not proof it is safe.",
                    )
                    .size(10.5)
                    .color(TEXT_DIM),
                );
            } else {
                for finding in &file_findings {
                    let mut where_text = String::new();
                    if let Some(loc) = &finding.location {
                        if let Some(sheet) = &loc.sheet {
                            where_text.push_str(sheet);
                        }
                        if let Some(cell) = &loc.cell {
                            where_text.push_str(&format!("!{cell}"));
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        status_dot(ui, severity_color(finding.severity), 5.0);
                        ui.label(
                            egui::RichText::new(severity_label(finding.severity))
                                .strong()
                                .size(10.5)
                                .color(severity_color(finding.severity)),
                        );
                        if !where_text.is_empty() {
                            ui.label(
                                egui::RichText::new(where_text)
                                    .font(font_mono(10.0))
                                    .color(TEXT),
                            );
                        }
                    });
                    ui.label(
                        egui::RichText::new(&finding.explanation)
                            .size(11.0)
                            .color(TEXT),
                    );
                    if finding.explanation != finding.why_it_matters {
                        ui.label(
                            egui::RichText::new(&finding.why_it_matters)
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                    }
                }
            }

            // Sheets: chips with formula counts; hidden sheets say so.
            if !detail.sheets.is_empty() {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Sheets")
                            .strong()
                            .size(11.5)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format_count_usize(detail.sheets.len()))
                            .strong()
                            .size(11.5)
                            .color(ACCENT_INK),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    // One row per sheet, aligned columns: name, then facts.
                    for (name, vis, formulas) in &detail.sheets {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(name).size(11.0).color(TEXT));
                            ui.add_space(8.0);
                            if *formulas > 0 {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} formula{}",
                                        format_count_usize(*formulas),
                                        if *formulas == 1 { "" } else { "s" }
                                    ))
                                    .size(10.5)
                                    .color(TEXT_DIM),
                                );
                            } else {
                                ui.label(
                                    egui::RichText::new("no formulas")
                                        .size(10.5)
                                        .color(TEXT_SOFT),
                                );
                            }
                            if vis != "visible" {
                                ui.label(egui::RichText::new(vis).size(10.5).color(WARNING_TEXT));
                            }
                        });
                    }
                });
            }

            // Extra inventory facts fold into one quiet line.
            let mut extras: Vec<String> = Vec::new();
            if detail.defined_names > 0 {
                extras.push(format!(
                    "{} defined name{}",
                    format_count_usize(detail.defined_names),
                    if detail.defined_names == 1 { "" } else { "s" }
                ));
            }
            if let Some(modules) = detail.vba_modules.filter(|m| *m > 0) {
                extras.push(format!(
                    "{} macro module{}",
                    format_count_usize(modules),
                    if modules == 1 { "" } else { "s" }
                ));
            }
            if !extras.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(extras.join(" · "))
                        .size(10.5)
                        .color(TEXT_DIM),
                );
            }

            // Scan notes: the coverage sentences, minus the rule-code jargon.
            if !detail.coverage.is_empty() {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Scan notes")
                            .strong()
                            .size(11.5)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format_count_usize(detail.coverage.len()))
                            .strong()
                            .size(11.5)
                            .color(WARNING_TEXT),
                    );
                });
                ui.add_space(6.0);
                for line in &detail.coverage {
                    ui.horizontal(|ui| {
                        status_dot(ui, WARNING_TEXT, 4.0);
                        ui.label(egui::RichText::new(line).size(10.5).color(TEXT_DIM));
                    });
                }
            }

            // Connections: a one-line verdict first, then the file list.
            let mut links_out: Vec<&gridloom_core::domain::GraphEdge> = Vec::new();
            let mut links_in: Vec<&gridloom_core::domain::GraphEdge> = Vec::new();
            for edge in &report.graph.edges {
                if edge.source == *path {
                    links_out.push(edge);
                }
                if edge.target == *path {
                    links_in.push(edge);
                }
            }
            if !links_out.is_empty() || !links_in.is_empty() {
                let total = links_out.len() + links_in.len();
                let unresolved = links_out
                    .iter()
                    .chain(links_in.iter())
                    .filter(|e| e.resolution == gridloom_core::domain::Resolution::Unresolved)
                    .count();
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Connections")
                            .strong()
                            .size(11.5)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format_count_usize(total))
                            .strong()
                            .size(11.5)
                            .color(if unresolved > 0 {
                                DANGER_TEXT
                            } else {
                                ACCENT_INK
                            }),
                    );
                    ui.label(
                        egui::RichText::new(if unresolved > 0 {
                            format!(
                                "{} of {} point at files that were not found",
                                format_count_usize(unresolved),
                                format_count_usize(total)
                            )
                        } else {
                            "all found".to_string()
                        })
                        .size(10.5)
                        .color(if unresolved > 0 {
                            DANGER_TEXT
                        } else {
                            TEXT_DIM
                        }),
                    );
                });
                ui.add_space(6.0);
                for edge in links_out.iter().chain(links_in.iter()).take(12) {
                    let (direction, other) = if edge.source == *path {
                        ("Points at", edge.target.clone())
                    } else {
                        ("Pointed at by", edge.source.clone())
                    };
                    let state = match edge.resolution {
                        gridloom_core::domain::Resolution::Resolved => "found",
                        gridloom_core::domain::Resolution::Ambiguous => "more than one match",
                        gridloom_core::domain::Resolution::Unresolved => "NOT FOUND",
                    };
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(direction).size(10.5).color(TEXT_DIM));
                        ui.label(egui::RichText::new(other).size(10.5).color(TEXT));
                        ui.label(
                            egui::RichText::new(state)
                                .size(10.5)
                                .color(resolution_color(edge.resolution)),
                        );
                    });
                }
            }
        });
    }

    fn draw_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new("Settings")
                .font(font_bold(18.0))
                .color(TEXT),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new("Storage and privacy on this device")
                .size(11.0)
                .color(TEXT_DIM),
        );
        ui.add_space(16.0);

        let info = self.state.app_info();
        card(ui, egui::Margin::same(16), |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Storage")
                    .strong()
                    .size(12.0)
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
                ui.label(egui::RichText::new(error).size(11.0).color(DANGER_TEXT));
            }
        });
        ui.add_space(14.0);

        card(ui, egui::Margin::same(16), |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Privacy")
                    .strong()
                    .size(12.0)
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
                        egui::Label::new(egui::RichText::new(line).size(11.5).color(TEXT_DIM))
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
                        .size(15.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Choose a folder of workbooks to inspect.")
                        .size(11.5)
                        .color(TEXT_DIM),
                );
                ui.add_space(16.0);
                ui.label(egui::RichText::new("Name").size(10.5).color(TEXT_DIM));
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
                ui.label(egui::RichText::new("Folder").size(10.5).color(TEXT_DIM));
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
                                    .size(11.0)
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
                        ui.label(egui::RichText::new(error).size(11.0).color(DANGER_TEXT));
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
                            .size(14.0)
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
                        .size(11.5)
                        .color(TEXT),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(
                        "The workbook files on disk are not touched. This cannot be undone.",
                    )
                    .size(11.0)
                    .color(TEXT_DIM),
                );
                if let Some(error) = &self.delete_error {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(error).size(11.0).color(DANGER_TEXT));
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

    fn draw_result_dialog(&mut self, ctx: &egui::Context) {
        let Some((title, body, action)) = self.result_dialog.clone() else {
            return;
        };
        #[derive(PartialEq)]
        enum Action {
            None,
            Close,
            Go,
        }
        let mut picked = Action::None;
        let response = egui::Modal::new(egui::Id::new("result-dialog"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(egui::RichText::new(&title).strong().size(13.5).color(TEXT));
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&body).size(11.5).color(TEXT_DIM));
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action.is_some() && button(ui, action.unwrap(), Btn::Primary).clicked() {
                        picked = Action::Go;
                    }
                    ui.add_space(8.0);
                    if button(ui, "Close", Btn::Secondary).clicked() {
                        picked = Action::Close;
                    }
                });
            });
        match picked {
            Action::Go => {
                self.result_dialog = None;
                if self.screen == Screen::Workspace {
                    if action == Some("Show the workbooks") {
                        self.set_section(Section::Workbooks);
                    } else {
                        self.set_section(Section::Overview);
                    }
                }
            }
            Action::Close => self.result_dialog = None,
            Action::None => {}
        }
        if picked != Action::None || response.should_close() {
            self.result_dialog = None;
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
                            .size(15.0)
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!("Version {}", self.state.app_info().version))
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                    ui.add_space(10.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Local inspection of Excel workbook structure. Files are only read; nothing is executed and nothing leaves this machine.",
                            )
                            .size(11.0)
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
                        .size(15.0)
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
                            ui.label(egui::RichText::new(title).strong().size(11.5).color(TEXT));
                            ui.add_space(1.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(line).size(11.0).color(TEXT_DIM),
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
            .anchor(egui::Align2::RIGHT_TOP, [-18.0, 46.0])
            .order(egui::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                for (index, toast) in self.toasts.iter().enumerate() {
                    let (tone_color, dark_on_tone) = match toast.tone {
                        Tone::Ok => (ACCENT, false),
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
                                                egui::FontId::proportional(12.5),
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
                                            egui::FontId::proportional(12.0),
                                            TEXT,
                                        )
                                        .size()
                                        .x;
                                    ui.vertical(|ui| {
                                        ui.set_width(msg_w.clamp(72.0, 290.0));
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&toast.message)
                                                    .size(11.5)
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
        // Borderless window: the themed titlebar drawn by the app replaces
        // the OS chrome (drag, double-click maximize, window controls).
        .with_decorations(false)
        .with_inner_size([1024.0, 700.0])
        .with_min_inner_size([880.0, 600.0]);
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
            apply_fonts(&cc.egui_ctx);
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

#[cfg(test)]
mod editor_undo_tests {
    use super::*;

    #[test]
    fn undo_restores_the_grid_before_the_mutation() {
        let mut state = EditorState {
            project_id: 1,
            relative_path: "t.xlsx".into(),
            file_name: "t.xlsx".into(),
            is_xlsm: false,
            grid: WorkbookGrid {
                sheets: vec![egui_grid_sheet("Sheet1")],
                truncated: false,
            },
            sheet: 0,
            selected: None,
            formula_buffer: String::new(),
            formula_focus: false,
            show_formulas: false,
            dirty: false,
            saved_copy_name: None,
            cell_edit: None,
            range_end: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            cell_edit_buffer: String::new(),
            cell_edit_focus_pending: false,
            renaming_sheet: None,
            rename_buffer: String::new(),
            remove_sheet_confirm: None,
            find_open: false,
            find_buffer: String::new(),
            find_matches: Vec::new(),
            find_focus_pending: false,
            find_scroll_pending: false,
        };
        state.begin_mutation();
        state.grid.sheets[0].ensure(0, 0);
        state.grid.sheets[0].rows[0][0] = gridloom_core::edit::GridValue::parse_edit_text("999");
        state.undo();
        assert!(matches!(
            state.grid.sheets[0].cell(0, 0),
            gridloom_core::edit::GridValue::Empty
        ));
        assert!(state.dirty);
        state.redo();
        assert_eq!(
            state.grid.sheets[0].cell(0, 0).edit_text(),
            "999".to_string()
        );
    }

    #[test]
    fn undo_of_nothing_is_a_no_op() {
        let mut state = EditorState {
            project_id: 1,
            relative_path: "t.xlsx".into(),
            file_name: "t.xlsx".into(),
            is_xlsm: false,
            grid: WorkbookGrid {
                sheets: vec![egui_grid_sheet("Sheet1")],
                truncated: false,
            },
            sheet: 0,
            selected: None,
            formula_buffer: String::new(),
            formula_focus: false,
            show_formulas: false,
            dirty: false,
            saved_copy_name: None,
            cell_edit: None,
            range_end: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            cell_edit_buffer: String::new(),
            cell_edit_focus_pending: false,
            renaming_sheet: None,
            rename_buffer: String::new(),
            remove_sheet_confirm: None,
            find_open: false,
            find_buffer: String::new(),
            find_matches: Vec::new(),
            find_focus_pending: false,
            find_scroll_pending: false,
        };
        state.undo();
        state.redo();
        assert_eq!(state.grid.sheets.len(), 1);
    }
}
