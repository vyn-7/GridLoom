#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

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
    Undo,
    Redo,
    Copy,
    Paste,
    Cut,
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
        Glyph::Copy => {
            // Two offset sheets: back sheet + front sheet.
            painter.rect_stroke(
                egui::Rect::from_min_size(p(-1.0, -5.0), egui::vec2(7.0, 9.0)),
                1.5,
                s,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                egui::Rect::from_min_size(p(-5.0, -2.5), egui::vec2(7.0, 9.0)),
                1.5,
                s,
                egui::StrokeKind::Inside,
            );
        }
        Glyph::Paste => {
            // Clipboard: board, clip tab, and contents lines.
            painter.rect_stroke(
                egui::Rect::from_min_size(p(-4.5, -4.5), egui::vec2(9.0, 11.0)),
                1.5,
                s,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                egui::Rect::from_min_size(p(-2.0, -6.0), egui::vec2(4.0, 3.0)),
                1.2,
                s,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([p(-2.2, 1.0), p(2.2, 1.0)], s);
            painter.line_segment([p(-2.2, 3.4), p(1.4, 3.4)], s);
        }
        Glyph::Cut => {
            // Scissors as two blades crossing with handle rings.
            painter.line_segment([p(-4.6, -4.8), p(3.4, 3.6)], s);
            painter.line_segment([p(4.6, -4.8), p(-3.4, 3.6)], s);
            painter.circle_stroke(p(-3.0, 4.6), 1.9, s);
            painter.circle_stroke(p(3.0, 4.6), 1.9, s);
        }
        Glyph::Undo => {
            let pts = arc_points(c + egui::vec2(1.5 * u, 0.0), 4.6 * u, 180.0, 400.0);
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], s);
            }
            painter.line_segment([p(-4.8, -0.6), p(-1.2, -4.4)], s);
            painter.line_segment([p(-4.8, -0.6), p(-0.8, 1.4)], s);
        }
        Glyph::Redo => {
            let pts = arc_points(c - egui::vec2(1.5 * u, 0.0), 4.6 * u, -40.0, 180.0);
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], s);
            }
            painter.line_segment([p(4.8, -0.6), p(1.2, -4.4)], s);
            painter.line_segment([p(4.8, -0.6), p(0.8, 1.4)], s);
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
/// An inclusive rectangular cell range. `RangeInclusive<(usize, usize)>`
/// was wrong here: its `contains` compares tuples lexicographically, so a
/// vertical A1:A5 range claimed every column of rows 1-4. This struct
/// tests rows and columns independently.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CellRange {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
}

impl CellRange {
    fn intersects(self, (r0, c0, r1, c1): (usize, usize, usize, usize)) -> bool {
        self.r0 <= r1 && self.r1 >= r0 && self.c0 <= c1 && self.c1 >= c0
    }

    pub fn contains(&self, cell: &(usize, usize)) -> bool {
        let (r, c) = *cell;
        self.r0 <= r && r <= self.r1 && self.c0 <= c && c <= self.c1
    }

    pub fn start(&self) -> (usize, usize) {
        (self.r0, self.c0)
    }

    pub fn end(&self) -> (usize, usize) {
        (self.r1, self.c1)
    }
}

fn range_rect(anchor: Option<(usize, usize)>, end: Option<(usize, usize)>) -> Option<CellRange> {
    let (r0, c0) = anchor?;
    let (r1, c1) = end.unwrap_or((r0, c0));
    Some(CellRange {
        r0: r0.min(r1),
        c0: c0.min(c1),
        r1: r0.max(r1),
        c1: c0.max(c1),
    })
}

/// A fresh empty sheet for the editor's add-sheet action.
fn egui_grid_sheet(name: &str) -> gridloom_core::edit::SheetGrid {
    gridloom_core::edit::SheetGrid {
        name: name.to_string(),
        rows: (0..8)
            .map(|_| vec![gridloom_core::edit::GridValue::Empty; 12])
            .collect(),
        ..gridloom_core::edit::SheetGrid::default()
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
    // Floating scroll bars: a 2px hairline that widens only under the
    // pointer, so strips never grow fat rails.
    style.spacing.scroll.floating = true;
    style.spacing.scroll.floating_width = 2.0;
    style.spacing.scroll.bar_width = 8.0;
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    // Excel-flat: crisp rectangles — no rounded widgets, menus, or windows.
    v.widgets.noninteractive.corner_radius = egui::CornerRadius::ZERO;
    v.widgets.inactive.corner_radius = egui::CornerRadius::ZERO;
    v.widgets.hovered.corner_radius = egui::CornerRadius::ZERO;
    v.widgets.active.corner_radius = egui::CornerRadius::ZERO;
    v.widgets.open.corner_radius = egui::CornerRadius::ZERO;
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

/// Ribbon tabs like Excel's: Home carries clipboard, font, alignment,
/// number, and editing groups; the others carry their Excel groups too.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RibbonTab {
    Home,
    Insert,
    Data,
    View,
}

/// Paste Special modes (Excel's Paste Special menu, desktop-local until
/// the core grows its own PasteMode).
#[derive(Clone, Copy, PartialEq, Eq)]
enum PasteSpecial {
    All,
    Values,
    Formats,
    Transpose,
}

/// Transpose a clipboard slice (values and formats together).
fn transpose_clipboard(clip: &gridloom_core::edit::Clipboard) -> gridloom_core::edit::Clipboard {
    let rows = clip.values.len();
    let cols = clip.values.first().map_or(0, |r| r.len());
    let mut values = Vec::with_capacity(cols);
    let mut formats = Vec::with_capacity(cols);
    for c in 0..cols {
        let mut vrow = Vec::with_capacity(rows);
        let mut frow = Vec::with_capacity(rows);
        for r in 0..rows {
            vrow.push(clip.values[r][c].clone());
            frow.push(
                clip.formats
                    .get(r)
                    .and_then(|row| row.get(c))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        values.push(vrow);
        formats.push(frow);
    }
    gridloom_core::edit::Clipboard { values, formats }
}

const RIBBON_TABS: [(RibbonTab, &str); 4] = [
    (RibbonTab::Home, "Home"),
    (RibbonTab::Insert, "Insert"),
    (RibbonTab::Data, "Data"),
    (RibbonTab::View, "View"),
];

/// State of the copy-only workbook editor for one opened file.
#[derive(Clone)]
struct EditorState {
    project_id: i64,
    relative_path: String,
    file_name: String,
    is_xlsm: bool,
    // Rendering and undo share immutable snapshots until the next edit.
    grid: Arc<WorkbookGrid>,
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
    undo_stack: Vec<Arc<WorkbookGrid>>,
    redo_stack: Vec<Arc<WorkbookGrid>>,
    /// Find in sheet: open state, query, matches, and a pending jump.
    find_open: bool,
    find_buffer: String,
    find_matches: Vec<(usize, usize)>,
    find_focus_pending: bool,
    find_scroll_pending: bool,
    /// Ribbon and view state, plus the internal clipboard.
    ribbon_tab: RibbonTab,
    clipboard: Option<gridloom_core::edit::Clipboard>,
    clipboard_cut: bool,
    zoom: f32,
    show_gridlines: bool,
    /// Name Box text (typed reference to jump to) and replace text.
    name_box_buffer: String,
    replace_open: bool,
    replace_buffer: String,
    /// Ctrl+S pressed outside the toolbar: consumed at the next toolbar
    /// pass so the save dialog opens through the one save path.
    pending_save: bool,
    /// Color recency for the ribbon's Color selector popups, per worksheet:
    /// (sheet index, color), newest first, deduped, capped. Fills and text
    /// colors are tracked separately.
    recent_fills: Vec<(usize, gridloom_core::edit::Rgb)>,
    recent_inks: Vec<(usize, gridloom_core::edit::Rgb)>,
}

/// The Color selector popups offer this many worksheet-recent colors.
const RECENT_COLORS_SHOWN: usize = 5;

impl EditorState {
    fn navigate(&mut self, input: &egui::InputState) {
        use egui::Key;
        use gridloom_core::edit::{GridValue, MAX_GRID_COLS, MAX_GRID_ROWS};
        let Some(anchor) = self.selected else { return };
        let Some(key) = [
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::Tab,
            Key::Enter,
            Key::PageDown,
            Key::PageUp,
            Key::Home,
            Key::End,
        ]
        .into_iter()
        .find(|&key| input.key_pressed(key)) else {
            return;
        };
        let extend = input.modifiers.shift && !matches!(key, Key::Tab | Key::Enter);
        let (row, col) = if extend {
            self.range_end.unwrap_or(anchor)
        } else {
            anchor
        };
        let sheet = self.active_sheet();
        let (top, left, bottom, right) = sheet.merge_at(row, col).unwrap_or((row, col, row, col));
        let reverse = input.modifiers.shift;
        let jump = input.modifiers.command;
        let (r, c) = match key {
            Key::Home => (if jump { 0 } else { row }, 0),
            Key::End if jump => sheet.used_range().map_or((0, 0), |(_, _, r, c)| (r, c)),
            Key::End => (row, MAX_GRID_COLS - 1),
            Key::PageUp => (row.saturating_sub(20), col),
            Key::PageDown => ((row + 20).min(MAX_GRID_ROWS - 1), col),
            _ => {
                let (mut r, mut c, dr, dc): (_, _, isize, isize) = match key {
                    Key::ArrowUp => (top, col, -1, 0),
                    Key::ArrowLeft => (row, left, 0, -1),
                    Key::Tab if reverse => (row, left, 0, -1),
                    Key::Tab | Key::ArrowRight => (row, right, 0, 1),
                    Key::Enter if reverse => (top, col, -1, 0),
                    _ => (bottom, col, 1, 0),
                };
                let to_edge = jump && !matches!(key, Key::Tab | Key::Enter);
                let mut in_run = false;
                while let (Some(nr), Some(nc)) =
                    (r.checked_add_signed(dr), c.checked_add_signed(dc))
                {
                    if nr >= MAX_GRID_ROWS || nc >= MAX_GRID_COLS {
                        break;
                    }
                    let hidden = sheet.hidden_rows.contains(&nr) || sheet.hidden_cols.contains(&nc);
                    let filled = sheet.cell(nr, nc) != &GridValue::Empty;
                    if in_run && !filled {
                        break;
                    }
                    (r, c) = (nr, nc);
                    if hidden {
                        continue;
                    }
                    if !to_edge
                        || (filled
                            && !in_run
                            && (r.abs_diff(row) + c.abs_diff(col) > 1
                                || sheet.cell(row, col) == &GridValue::Empty))
                    {
                        break;
                    }
                    in_run = filled;
                }
                if sheet.hidden_rows.contains(&r) || sheet.hidden_cols.contains(&c) {
                    return;
                }
                (r, c)
            }
        };
        if extend {
            self.range_end = Some((r, c));
        } else {
            self.select_cell(r, c);
        }
        self.find_scroll_pending = true;
    }

    fn select_cell(&mut self, row: usize, col: usize) {
        let merge = self.active_sheet().merge_at(row, col);
        let (r, c, end_r, end_c) = merge.unwrap_or((row, col, row, col));
        self.selected = Some((r, c));
        self.range_end = merge.map(|_| (end_r, end_c));
        self.formula_buffer = self.active_sheet().cell(r, c).edit_text();
        self.cell_edit = None;
        self.formula_focus = false;
    }

    /// Record a color as just used on `sheet`, newest first and deduped.
    fn remember_recent(
        slots: &mut Vec<(usize, gridloom_core::edit::Rgb)>,
        sheet: usize,
        rgb: gridloom_core::edit::Rgb,
    ) {
        slots.retain(|(s, c)| !(*s == sheet && *c == rgb));
        slots.insert(0, (sheet, rgb));
        slots.truncate(RECENT_COLORS_SHOWN * 3);
    }

    /// The worksheet's most recently used colors for one selector popup.
    fn recent_on_sheet(
        slots: &[(usize, gridloom_core::edit::Rgb)],
        sheet: usize,
    ) -> Vec<gridloom_core::edit::Rgb> {
        slots
            .iter()
            .filter(|(s, _)| *s == sheet)
            .map(|(_, c)| *c)
            .take(RECENT_COLORS_SHOWN)
            .collect()
    }

    /// Snapshot the grid before a mutation so Ctrl+Z can restore it.
    fn begin_mutation(&mut self) {
        self.record_undo(self.grid.clone());
    }

    fn record_undo(&mut self, before: Arc<WorkbookGrid>) {
        self.undo_stack.push(before);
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
        self.select_cell(r, c);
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
    ExportCsv {
        dest: std::path::PathBuf,
        content: String,
    },
}

/// (grid snapshot, sheet, bounded preview) kept between frames.
type CalcPreviewCache = (
    std::sync::Weak<WorkbookGrid>,
    usize,
    Arc<std::collections::HashMap<(usize, usize), gridloom_core::edit::CachedValue>>,
);

struct GridLoomApp {
    /// Last header click for app-level double-click detection: (time, key).
    last_header_click: Option<(f64, u64)>,
    /// Active fill-handle drag: the source selection bounds while the
    /// handle is held.
    fill_drag: Option<((usize, usize), (usize, usize))>,
    /// The cell under the pointer during a fill drag.
    fill_target: Option<(usize, usize)>,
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
    column_cache: Option<(std::sync::Weak<WorkbookGrid>, usize, Vec<f32>)>,
    /// Bounded formula preview for the sheet in `calc_cache`'s key.
    calc_cache: Option<CalcPreviewCache>,
    /// Header resize drags in progress (set on the edge, cleared on release).
    col_resize_drag: Option<usize>,
    row_resize_drag: Option<usize>,
    overwrite_confirm: Option<OverwriteConfirm>,
    discard_editor_confirm: bool,
    /// Compact-shell library drawer visibility (always open at desktop widths).
    library_open: bool,
    /// Exact CSV bytes awaiting preview confirmation before saving.
    export_preview: Option<String>,
    /// Folder fingerprints at last scan/open per project, for change detection.
    folder_baselines: std::collections::HashMap<i64, u64>,
    folder_changed: bool,
}

impl GridLoomApp {
    fn new(state: AppState, events: Arc<EventQueue>) -> Self {
        Self {
            state: Arc::new(state),
            events,
            last_header_click: None,
            fill_drag: None,
            fill_target: None,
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
            column_cache: None,
            calc_cache: None,
            col_resize_drag: None,
            row_resize_drag: None,
            overwrite_confirm: None,
            discard_editor_confirm: false,
            library_open: true,
            export_preview: None,
            folder_baselines: std::collections::HashMap::new(),
            folder_changed: false,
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

    /// Compare the open project's folder against its baseline
    /// fingerprint. First sighting sets the baseline silently.
    fn accept_folder_baseline_for(&mut self, project_id: i64) {
        let root = self
            .selected
            .as_ref()
            .filter(|p| p.id == project_id)
            .map(|p| p.root_path.clone());
        if let Some(root) = root {
            let fp = folder_fingerprint(&root);
            self.folder_baselines.insert(project_id, fp);
            self.folder_changed = false;
        }
    }

    fn check_folder_changed(&mut self) {
        let Some(project) = self.selected.clone() else {
            self.folder_changed = false;
            return;
        };
        let fp = folder_fingerprint(&project.root_path);
        match self.folder_baselines.get(&project.id) {
            None => {
                self.folder_baselines.insert(project.id, fp);
                self.folder_changed = false;
            }
            Some(baseline) => {
                self.folder_changed = *baseline != fp;
            }
        }
    }

    /// Re-baseline after a rescan or banner dismissal.
    fn accept_folder_baseline(&mut self) {
        if let Some(project) = self.selected.clone() {
            let fp = folder_fingerprint(&project.root_path);
            self.folder_baselines.insert(project.id, fp);
        }
        self.folder_changed = false;
    }

    fn refresh_selected(&mut self) {
        let Some(current) = &self.selected else {
            return;
        };
        match self.state.get_project(current.id) {
            Ok(summary) => self.selected = Some(summary),
            Err(_) => self.clear_project_data(),
        }
        self.check_folder_changed();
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
                self.check_folder_changed();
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
                    self.accept_folder_baseline_for(finished.project_id);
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
            || self.discard_editor_confirm
            || self.export_preview.is_some();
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
        let compact_shell = ctx.input(|i| i.content_rect().width()) < 760.0;
        if self.library_open {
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
        }

        // The editor's status bar as a bottom panel: reserved screen space
        // the grid scroll can never take.
        if self.screen == Screen::Editor && self.editor.is_some() {
            egui::TopBottomPanel::bottom("editor-status")
                .exact_height(26.0)
                .frame(egui::Frame::new().fill(BG))
                .show(ctx, |ui| self.draw_editor_status(ui));
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(if self.screen == Screen::Editor {
                        egui::Margin::symmetric(8, 6)
                    } else if compact_shell {
                        egui::Margin::symmetric(10, 10)
                    } else {
                        egui::Margin::symmetric(24, 20)
                    }),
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
        self.draw_open_external_modal(ctx);
        self.draw_result_dialog(ctx);
        self.draw_about_modal(ctx);
        self.draw_help_modal(ctx);
        self.draw_overwrite_modal(ctx);
        self.draw_discard_modal(ctx);
        self.draw_export_modal(ctx);
        self.draw_toasts(ctx);
    }
}

/// Native save dialog. On Android/iOS builds (which have no rfd
/// backend) this returns None until the platform picker lands with
/// mobile packaging; desktop builds are unaffected.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn save_dialog(default_name: &str) -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_file_name(default_name)
        .save_file()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn save_dialog(_default_name: &str) -> Option<std::path::PathBuf> {
    None
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn save_dialog_csv() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_title("Save findings CSV")
        .set_file_name("gridloom-findings.csv")
        .add_filter("CSV", &["csv"])
        .save_file()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn save_dialog_csv() -> Option<std::path::PathBuf> {
    None
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn pick_folder_dialog(title: &str) -> Option<std::path::PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn pick_folder_dialog(_title: &str) -> Option<std::path::PathBuf> {
    None
}

/// Bounded fingerprint of a project folder (relative path, size,
/// mtime) used only to notice changes between manual checks. No
/// background watcher: the check runs on project open and Refresh.
fn folder_fingerprint(root: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut entries: Vec<(String, u64, i64)> = Vec::new();
    let mut stack: Vec<(std::path::PathBuf, usize)> = vec![(std::path::PathBuf::from(root), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 8 || entries.len() > 10_000 {
            break;
        }
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let path = entry.path();
            if meta.is_dir() {
                stack.push((path, depth + 1));
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| path.to_string_lossy().into_owned());
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                entries.push((rel, meta.len(), mtime));
            }
            if entries.len() > 10_000 {
                break;
            }
        }
    }
    entries.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (rel, len, mtime) in &entries {
        rel.hash(&mut hasher);
        len.hash(&mut hasher);
        mtime.hash(&mut hasher);
    }
    hasher.finish()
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
/// a .xlsx extension because copies are written as plain .xlsx packages.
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
    let touch_h = if ui.ctx().input(|i| i.content_rect().width()) < 760.0 {
        40.0
    } else {
        BTN_H
    };
    let size = egui::vec2(
        (galley.size().x + icon_w + pad.x * 2.0).max(min_width),
        touch_h.max(galley.size().y + pad.y * 2.0),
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

        let drag_start = {
            let toggle_rect = egui::Rect::from_center_size(
                egui::pos2(brand_x + grid_g.size().x + loom_g.size().x + 24.0, cy),
                egui::vec2(34.0, 28.0),
            );
            let tresp = ui.allocate_rect(toggle_rect, egui::Sense::click());
            let trect = tresp.rect;
            let thover =
                ui.ctx()
                    .animate_bool_with_time(tresp.id.with("lib-toggle"), tresp.hovered(), 0.10);
            let lib_clicked = tresp.clicked();
            {
                let p2 = ui.painter();
                if thover > 0.01 {
                    p2.rect_filled(trect, 7, mix(TITLEBAR, BG_RAISED, thover));
                }
                draw_icon(
                    p2,
                    trect.shrink(6.0),
                    Glyph::Workbooks,
                    if self.library_open {
                        ACCENT_INK
                    } else {
                        TEXT_DIM
                    },
                    TITLEBAR,
                );
            }
            tresp.on_hover_text("Project library");
            if lib_clicked {
                self.library_open = !self.library_open;
            }
            toggle_rect.right()
        };

        // Window controls: three 26px circles, 4px apart, 8px from the right
        // edge - the same inset family as the vertical padding.
        let controls_right = band.right() - 8.0;
        let drag_rect = egui::Rect::from_min_max(
            egui::pos2(drag_start, band.top()),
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
        // Deletion lives in Settings for the open project, not on the rows:
        // a hover-revealed control per row fought the row's own hover state.
        let row_hover = response.hovered();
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
        let avail_text = (rect.right() - text_x - 8.0).max(40.0);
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

        let response = response.on_hover_text(format!("{}\n{}", project.name, project.root_path));
        if response.clicked() {
            let id = project.id;
            if self.screen != Screen::Workspace || !is_open {
                self.open_project(id);
            }
        }
    }

    // Workspace shell -----------------------------------------------------------
} // impl GridLoomApp (helpers below sit outside it; reopened for the ribbon)

/// Font names offered in the ribbon. The file stores the name Excel
/// should use; in-app preview falls back to Plex for faces not bundled.
const RIBBON_FONTS: [&str; 6] = [
    "Calibri",
    "Arial",
    "Verdana",
    "Georgia",
    "Times New Roman",
    "Consolas",
];

/// Fill colors offered in the ribbon (plus None for no fill).
const FILL_PALETTE: [gridloom_core::edit::Rgb; 8] = [
    (0x2E, 0x7D, 0x4F),
    (0xE3, 0xB3, 0x4D),
    (0xF2, 0x66, 0x6B),
    (0x7E, 0xB3, 0xE8),
    (0xB7, 0x9A, 0xE8),
    (0xFF, 0xE0, 0x8B),
    (0x8F, 0xA3, 0xB8),
    (0xFF, 0xFF, 0xFF),
];

/// Font colors offered in the ribbon (plus None for automatic).
const FONT_PALETTE: [gridloom_core::edit::Rgb; 8] = [
    (0xFF, 0xFF, 0xFF),
    (0xF2, 0x66, 0x6B),
    (0xF7, 0x8D, 0x3A),
    (0xE3, 0xB3, 0x4D),
    (0x7C, 0xCF, 0x9B),
    (0x7E, 0xB3, 0xE8),
    (0xB7, 0x9A, 0xE8),
    (0x8F, 0xA3, 0xB8),
];

fn rgb_to_color(rgb: gridloom_core::edit::Rgb) -> egui::Color32 {
    egui::Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

/// Relative luminance of an RGB fill (0..1), for readable automatic text.
fn fill_luminance(rgb: gridloom_core::edit::Rgb) -> f32 {
    (0.2126 * rgb.0 as f32 + 0.7152 * rgb.1 as f32 + 0.0722 * rgb.2 as f32) / 255.0
}

/// Readable cell text color. Explicit black (FF000000, which many writers
/// emit for the default font) counts as automatic so text never paints
/// black-on-dark; automatic text flips to dark ink on light fills.
fn cell_text_color(
    fmt: &gridloom_core::edit::CellFormat,
    value: &gridloom_core::edit::GridValue,
    show_formulas: bool,
) -> egui::Color32 {
    if let Some(rgb) = fmt.color
        && rgb != (0, 0, 0)
    {
        return rgb_to_color(rgb);
    }
    if let Some(fill) = fmt.fill
        && fill_luminance(fill) > 0.55
    {
        return egui::Color32::from_rgb(0x14, 0x17, 0x1C);
    }
    if value.is_formula() {
        let uncached = matches!(
            value,
            gridloom_core::edit::GridValue::Formula { cached: None, .. }
        );
        if show_formulas || uncached {
            return ACCENT_INK;
        }
    }
    TEXT
}

/// Parse a Name Box reference ("B2", "A1:D5", with optional $ signs) into
/// normalized 0-based bounds.
fn parse_a1_range(text: &str) -> Option<(usize, usize, usize, usize)> {
    fn one(part: &str) -> Option<(usize, usize)> {
        let cleaned: String = part.chars().filter(|c| *c != '$').collect();
        let split = cleaned.find(|c: char| c.is_ascii_digit())?;
        let (letters, digits) = cleaned.split_at(split);
        if letters.is_empty() || digits.is_empty() {
            return None;
        }
        let mut col = 0usize;
        for ch in letters.chars() {
            if !ch.is_ascii_alphabetic() {
                return None;
            }
            col = col * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
            if col > gridloom_core::edit::MAX_GRID_COLS {
                return None;
            }
        }
        let row: usize = digits.parse().ok()?;
        if row == 0 || row > gridloom_core::edit::MAX_GRID_ROWS || col == 0 {
            return None;
        }
        Some((row - 1, col - 1))
    }
    let text = text.trim();
    if let Some((a, b)) = text.split_once(':') {
        let (r0, c0) = one(a)?;
        let (r1, c1) = one(b)?;
        Some((r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1)))
    } else {
        one(text).map(|(r, c)| (r, c, r, c))
    }
}

/// One compact ribbon button: label probe, active fill, touch-sized on
/// narrow windows. Returns the click response.
fn ribbon_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let compact = ui.ctx().input(|i| i.content_rect().width()) < 760.0;
    let h = if compact { 32.0 } else { 26.0 };
    let font = egui::FontId::proportional(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), TEXT);
    let size = egui::vec2(galley.size().x + 12.0, h);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("rhover"),
        response.hovered() && ui.is_enabled(),
        0.10,
    );
    let base = if active {
        ACCENT_SOFT
    } else {
        egui::Color32::TRANSPARENT
    };
    let fill = mix(base, BG_RAISED, hover_t * 0.7);
    let painter = ui.painter();
    if fill != egui::Color32::TRANSPARENT {
        painter.rect_filled(rect, 6, fill);
    }
    if active {
        painter.rect_stroke(
            rect,
            6,
            stroke(1.0, ACCENT_BORDER),
            egui::StrokeKind::Inside,
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        if active {
            ACCENT_INK
        } else if ui.is_enabled() {
            TEXT
        } else {
            TEXT_SOFT
        },
    );
    if response.has_focus() {
        painter.rect_stroke(
            rect.expand(2.0),
            8,
            stroke(2.0, FOCUS),
            egui::StrokeKind::Middle,
        );
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// One icon-only ribbon button: 26x26 square, glyph centered, tooltip
/// carries the name. Icons keep the strip thin where a word would not.
fn ribbon_icon_button(
    ui: &mut egui::Ui,
    glyph: Glyph,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let h = if ui.ctx().input(|i| i.content_rect().width()) < 760.0 {
        32.0
    } else {
        26.0
    };
    let size = egui::vec2(h, h);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter();
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("rhover"), response.hovered(), 0.10);
    let base = if active {
        ACCENT_SOFT
    } else {
        egui::Color32::TRANSPARENT
    };
    let fill = mix(base, BG_RAISED, hover_t * 0.7);
    if fill != egui::Color32::TRANSPARENT {
        painter.rect_filled(rect, 6, fill);
    }
    if active {
        painter.rect_stroke(
            rect,
            6,
            stroke(1.0, ACCENT_BORDER),
            egui::StrokeKind::Inside,
        );
    }
    let ink = if active { ACCENT_INK } else { TEXT };
    draw_icon(painter, rect.shrink(5.0), glyph, ink, BG);
    if response.has_focus() {
        painter.rect_stroke(
            rect.expand(2.0),
            8,
            stroke(2.0, FOCUS),
            egui::StrokeKind::Middle,
        );
    }
    let response = response.on_hover_text(tooltip);
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Which color slot a ribbon selector edits: cell fill or text color.
#[derive(Clone, Copy, PartialEq)]
enum ColorSlot {
    Fill,
    Ink,
}

/// One compact color selector: a swatch face carrying the current color plus
/// a dropdown chevron. The face replaces whole rows of palette buttons.
fn color_selector(
    ui: &mut egui::Ui,
    slot: ColorSlot,
    current: Option<egui::Color32>,
    tooltip: &str,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(30.0, 26.0),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let painter = ui.painter();
    painter.rect_filled(rect, 5, if resp.hovered() { BG_RAISED } else { BG_CARD });
    painter.rect_stroke(
        rect,
        5,
        stroke(1.0, STROKE_STRONG),
        egui::StrokeKind::Inside,
    );
    let face = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 4.0, rect.center().y - 7.0),
        egui::vec2(16.0, 14.0),
    );
    match (slot, current) {
        (ColorSlot::Fill, Some(c)) => {
            painter.rect_filled(face, 3, c);
        }
        (ColorSlot::Fill, None) => {
            painter.rect_filled(face, 3, BG_SUNK);
            painter.line_segment(
                [
                    face.left_top() + egui::vec2(2.0, 2.0),
                    face.right_bottom() - egui::vec2(2.0, 2.0),
                ],
                stroke(1.2, DANGER_TEXT),
            );
        }

        (ColorSlot::Ink, c) => {
            // The letter stays in theme text (a literal cell color can be
            // black on this dark face); the color itself shows in the bar.
            painter.text(
                face.center() - egui::vec2(0.0, 2.0),
                egui::Align2::CENTER_CENTER,
                "A",
                egui::FontId::proportional(11.0),
                if enabled { TEXT } else { TEXT_SOFT },
            );
            let bar = egui::Rect::from_min_max(
                egui::pos2(face.left(), face.bottom() - 3.5),
                egui::pos2(face.right(), face.bottom() - 0.5),
            );
            match c {
                Some(col) => {
                    painter.rect_filled(bar, 1, col);
                }
                None => {
                    painter.rect_filled(bar, 1, BG_SUNK);
                    painter.line_segment(
                        [bar.left_top() + egui::vec2(1.0, 0.5), bar.right_bottom()],
                        stroke(1.0, DANGER_TEXT),
                    );
                }
            }
        }
    }
    // Dropdown chevron in its own gutter, never over the face.
    let cx = rect.right() - 5.5;
    let cy = rect.center().y;
    painter.line_segment(
        [egui::pos2(cx - 2.5, cy - 2.0), egui::pos2(cx, cy + 1.5)],
        stroke(1.2, TEXT_SOFT),
    );
    painter.line_segment(
        [egui::pos2(cx, cy + 1.5), egui::pos2(cx + 2.5, cy - 2.0)],
        stroke(1.2, TEXT_SOFT),
    );
    resp.on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The contents of a Color selector popup: the absence option, then the
/// worksheet's recent colors — falling back to the palette only until
/// recents exist. Returns the pick (None = remove the color).
fn color_popup(
    ui: &mut egui::Ui,
    slot: ColorSlot,
    none_selected: bool,
    recents: Vec<gridloom_core::edit::Rgb>,
) -> Option<Option<gridloom_core::edit::Rgb>> {
    let mut picked = None;
    let (none_label, palette): (&str, &[gridloom_core::edit::Rgb]) = match slot {
        ColorSlot::Fill => ("No fill", &FILL_PALETTE),
        ColorSlot::Ink => ("Automatic (theme text)", &FONT_PALETTE),
    };
    ui.horizontal(|ui| {
        if color_swatch(ui, None, none_selected, none_label) {
            picked = Some(None);
            ui.close();
        }
        ui.label(egui::RichText::new(none_label).size(10.5).color(TEXT_DIM));
    });
    ui.separator();
    let (heading, source): (&str, Vec<gridloom_core::edit::Rgb>) = if recents.is_empty() {
        ("Palette", palette.to_vec())
    } else {
        ("Recent on this worksheet", recents)
    };
    ui.label(egui::RichText::new(heading).size(9.0).color(TEXT_SOFT));
    ui.horizontal(|ui| {
        for rgb in source {
            if color_swatch(ui, Some(rgb), false, "Color") {
                picked = Some(Some(rgb));
                ui.close();
            }
        }
    });
    ui.separator();
    // Custom color: egui's HSV picker (saturation-value square plus hue
    // slider) for any color the palettes do not carry.
    let picker_id = ui.id().with("custom-color");
    let mut custom = ui.memory_mut(|m| {
        m.data
            .get_temp(picker_id)
            .unwrap_or(egui::Color32::from_rgb(0x2E, 0x7D, 0x4F))
    });
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Custom").size(10.5).color(TEXT_DIM));
        if egui::color_picker::color_edit_button_srgba(
            ui,
            &mut custom,
            egui::color_picker::Alpha::Opaque,
        )
        .changed()
        {
            ui.memory_mut(|m| m.data.insert_temp(picker_id, custom));
        }
        if ui.button("Apply").clicked() {
            picked = Some(Some((custom.r(), custom.g(), custom.b())));
            ui.close();
        }
    });
    picked
}

/// One palette swatch. None paints the "no color" diagonal marker.
fn color_swatch(
    ui: &mut egui::Ui,
    color: Option<gridloom_core::edit::Rgb>,
    selected: bool,
    tooltip: &str,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
    let painter = ui.painter();
    match color {
        Some(rgb) => {
            painter.rect_filled(rect, 5, rgb_to_color(rgb));
        }
        None => {
            painter.rect_filled(rect, 5, BG_SUNK);
            painter.line_segment(
                [
                    rect.left_top() + egui::vec2(3.0, 3.0),
                    rect.right_bottom() - egui::vec2(3.0, 3.0),
                ],
                stroke(1.2, DANGER_TEXT),
            );
        }
    }
    painter.rect_stroke(
        rect,
        5,
        stroke(
            if selected { 2.0 } else { 1.0 },
            if selected { ACCENT_INK } else { STROKE_STRONG },
        ),
        egui::StrokeKind::Inside,
    );
    if response.has_focus() {
        painter.rect_stroke(
            rect.expand(2.0),
            7,
            stroke(2.0, FOCUS),
            egui::StrokeKind::Middle,
        );
    }
    response
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

impl EditorState {
    /// Current selection bounds (r0, c0, r1, c1), clamped to the grid
    /// caps. None when nothing is selected.
    fn selection_bounds(&self) -> Option<(usize, usize, usize, usize)> {
        let bounds = range_rect(self.selected, self.range_end)?;
        let (r0, c0) = bounds.start();
        let (r1, c1) = bounds.end();
        Some((
            r0.min(gridloom_core::edit::MAX_GRID_ROWS - 1),
            c0.min(gridloom_core::edit::MAX_GRID_COLS - 1),
            r1.min(gridloom_core::edit::MAX_GRID_ROWS - 1),
            c1.min(gridloom_core::edit::MAX_GRID_COLS - 1),
        ))
    }

    /// The active sheet, clamped to the sheet list.
    fn active_sheet(&self) -> &gridloom_core::edit::SheetGrid {
        &self.grid.sheets[self.sheet.min(self.grid.sheets.len().saturating_sub(1))]
    }

    fn active_sheet_mut(&mut self) -> &mut gridloom_core::edit::SheetGrid {
        let idx = self.sheet.min(self.grid.sheets.len().saturating_sub(1));
        &mut Arc::make_mut(&mut self.grid).sheets[idx]
    }

    /// Apply a format patch derived from the anchor cell to the whole
    /// selection (Excel's toggle-from-anchor behavior), with undo.
    fn patch_selection_format(
        &mut self,
        patch: impl Fn(&gridloom_core::edit::CellFormat) -> gridloom_core::edit::CellFormat,
    ) {
        let Some((r0, c0, r1, c1)) = self.selection_bounds() else {
            return;
        };
        let anchor = self.selected.unwrap_or((r0, c0));
        let current = self.active_sheet().format_at(anchor.0, anchor.1);
        let next = patch(&current);
        self.begin_mutation();
        self.active_sheet_mut().apply_format(r0, c0, r1, c1, next);
        self.dirty = true;
    }

    /// Excel AutoSum: guess the numeric run above the selected cell (else
    /// to its left) and write =SUM(...) there. False when no run exists.
    fn autosum(&mut self) -> bool {
        let Some((r, c)) = self.selected else {
            return false;
        };
        let sheet = self.active_sheet();
        let numeric = |rr: usize, cc: usize| {
            matches!(
                sheet.cell(rr, cc),
                gridloom_core::edit::GridValue::Number(_)
                    | gridloom_core::edit::GridValue::Formula {
                        cached: Some(gridloom_core::edit::CachedValue::Number(_)),
                        ..
                    }
            )
        };
        let mut top = r;
        while top > 0 && numeric(top - 1, c) {
            top -= 1;
        }
        let formula = if top < r {
            format!("SUM({}:{})", a1_of(top, c), a1_of(r - 1, c))
        } else {
            let mut left = c;
            while left > 0 && numeric(r, left - 1) {
                left -= 1;
            }
            if left == c {
                return false;
            }
            format!("SUM({}:{})", a1_of(r, left), a1_of(r, c - 1))
        };
        self.begin_mutation();
        let sheet = self.active_sheet_mut();
        sheet.ensure(r, c);
        sheet.rows[r][c] = gridloom_core::edit::GridValue::Formula {
            src: formula,
            cached: None,
        };
        self.dirty = true;
        self.formula_buffer = self.active_sheet().cell(r, c).edit_text();
        true
    }
}

/// A1 label for 0-based (row, col) inside the desktop shell.
fn a1_of(row: usize, col: usize) -> String {
    format!("{}{}", column_letter(col), row + 1)
}

/// Height of every ribbon group's control row: one shared value so groups
/// of different widgets (icon buttons, combos, swatches) end at the same y
/// and their captions line up across the strip.
const RIBBON_ROW_H: f32 = 28.0;

/// The formula catalog behind the fx menu and the formula-bar suggestions:
/// (name, signature, one-line description). Advisory only — the editor
/// stores formula text; these cover the functions cached workbooks carry
/// most, plus the ones the scanner treats specially (INDEX, MATCH).
const FORMULA_CATALOG: &[(&str, &str, &str)] = &[
    ("SUM", "SUM(number, …)", "Adds its arguments"),
    (
        "AVERAGE",
        "AVERAGE(number, …)",
        "Arithmetic mean of the arguments",
    ),
    ("COUNT", "COUNT(value, …)", "Counts numeric values"),
    ("COUNTA", "COUNTA(value, …)", "Counts non-empty values"),
    ("MIN", "MIN(number, …)", "Smallest value"),
    ("MAX", "MAX(number, …)", "Largest value"),
    (
        "ROUND",
        "ROUND(number, digits)",
        "Rounds to the given digits",
    ),
    ("ABS", "ABS(number)", "Absolute value"),
    ("IF", "IF(test, then, else)", "Branches on a condition"),
    (
        "IFERROR",
        "IFERROR(value, fallback)",
        "Replaces errors with a fallback",
    ),
    ("CONCAT", "CONCAT(text, …)", "Joins text values"),
    ("LEFT", "LEFT(text, n)", "First n characters"),
    ("RIGHT", "RIGHT(text, n)", "Last n characters"),
    ("MID", "MID(text, start, n)", "Characters from the middle"),
    ("LEN", "LEN(text)", "Length of the text"),
    ("TEXT", "TEXT(value, format)", "Formats a value as text"),
    ("TODAY", "TODAY()", "The current date"),
    ("NOW", "NOW()", "The current date and time"),
    (
        "SUMIF",
        "SUMIF(range, test, [sum_range])",
        "Conditional sum",
    ),
    (
        "VLOOKUP",
        "VLOOKUP(key, range, col, [exact])",
        "Looks up in a table",
    ),
    ("INDEX", "INDEX(range, row, [col])", "Value at a position"),
    ("MATCH", "MATCH(key, range, [type])", "Position of a value"),
];

/// The text inserting a catalog function into the formula buffer.
fn formula_insert_text(name: &str) -> String {
    if matches!(name, "TODAY" | "NOW") {
        format!("{name}()")
    } else {
        format!("{name}(")
    }
}

/// The trailing partial function name in a formula buffer — "SU" for
/// "=SU", "LE" for "=IF(A1,LE"; empty when not mid-formula or when the
/// tail has been closed (")") or contains separators.
/// The cells a fill drag would write, plus the step direction: the
/// extension from the selection's edge toward `target`, or `None` when
/// the pointer is still inside the source.
/// What a fill drag would write: the extension cell block plus the axis
/// step direction.
pub type FillPlan = ((usize, usize, usize, usize), (i64, i64));

fn fill_extension(
    src: ((usize, usize), (usize, usize)),
    target: (usize, usize),
) -> Option<FillPlan> {
    let ((r0, c0), (r1, c1)) = src;
    let (tr, tc) = target;
    // Displacement past each edge; the dominant axis wins, vertical on
    // ties (a corner-anchored drag reads as a vertical fill, like Excel).
    let down = tr as i64 - r1 as i64;
    let right = tc as i64 - c1 as i64;
    let up = r0 as i64 - tr as i64;
    let left = c0 as i64 - tc as i64;
    match [(left, 1u8), (right, 1), (up, 0), (down, 0)]
        .into_iter()
        .filter(|(d, _)| *d >= 1)
        .max_by_key(|(d, _)| *d)
    {
        Some((_, axis)) if axis == 0 && down >= 1 => Some((
            (
                r1 + 1,
                tr.min(gridloom_core::edit::MAX_GRID_ROWS - 1),
                c0,
                c1,
            ),
            (1, 0),
        )),
        Some((_, 0)) => Some(((tr, r0.saturating_sub(1), c0, c1), (-1, 0))),
        Some((_, 1)) => Some((
            (
                r0,
                r1,
                c1 + 1,
                tc.min(gridloom_core::edit::MAX_GRID_COLS - 1),
            ),
            (0, 1),
        )),
        Some((_, _)) => Some(((r0, r1, tc, c0.saturating_sub(1)), (0, -1))),
        None => None,
    }
}

fn trailing_partial_function(buffer: &str) -> String {
    if !buffer.trim_start().starts_with('=') {
        return String::new();
    }
    let start = buffer.rfind(['(', ',', ';', '=']).map_or(0, |i| i + 1);
    let tail = &buffer[start..];
    if tail.is_empty() || !tail.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return String::new();
    }
    tail.to_string()
}

/// The innermost function whose parentheses are still open in `buffer`
/// — the argument-guide target while typing.
fn innermost_open_function(buffer: &str) -> Option<String> {
    if !buffer.trim_start().starts_with('=') {
        return None;
    }
    let bytes = buffer.as_bytes();
    let mut depth = 0i32;
    let mut last_open: Option<(usize, usize)> = None; // (name_start, paren_at)
    for (i, b) in bytes.iter().enumerate() {
        match b {
            b'(' => {
                depth += 1;
                // Walk back over the function name.
                let mut start = i;
                while start > 0 && bytes[start - 1].is_ascii_alphanumeric() {
                    start -= 1;
                }
                if start < i {
                    last_open = Some((start, i));
                }
            }
            b')' => {
                depth -= 1;
                if depth <= 0 {
                    last_open = None;
                    depth = 0;
                }
            }
            _ => {}
        }
    }
    last_open.map(|(start, paren)| buffer[start..paren].to_uppercase())
}

/// Catalog functions whose names start with the partial, best first.
fn formula_suggestions(partial: &str, max: usize) -> Vec<&'static str> {
    let p = partial.to_ascii_uppercase();
    FORMULA_CATALOG
        .iter()
        .filter(|(name, _, _)| name.starts_with(&p))
        .take(max)
        .map(|(name, _, _)| *name)
        .collect()
}

/// Accept a suggestion: replace the trailing partial with the full call.
fn accept_formula_suggestion(buffer: &mut String, name: &str) {
    let start = buffer.rfind(['(', ',', ';', '=']).map_or(0, |i| i + 1);
    buffer.truncate(start);
    buffer.push_str(&formula_insert_text(name));
}

/// One ribbon group: controls on a fixed-height row, caption beneath sized
/// to the content, separated from neighbors by a hairline.
fn ribbon_group(ui: &mut egui::Ui, caption: &str, contents: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        // The caption takes the group's CONTENT width, never the remaining
        // strip: sizing it to available_width used to stretch every group
        // toward 300px and blank out the ribbon.
        let group_top = ui.cursor().top();
        let row = ui.horizontal(|ui| {
            // Combo boxes size their closed face from interact_size; without
            // this cap they run taller than the icon buttons and the group
            // captions drift off the shared baseline.
            ui.spacing_mut().interact_size.y = 24.0;
            ui.set_min_height(RIBBON_ROW_H);
            contents(ui);
        });
        let w = (row.response.rect.width() as u16).max(1) as f32;
        // The caption is painted at ONE fixed offset from the group top, so
        // a taller widget (a combo box) can't push its caption off the
        // baseline shared by every group on the strip.
        let band_top = group_top + RIBBON_ROW_H + 1.0;
        ui.painter().text(
            egui::pos2(row.response.rect.center().x, band_top + 6.0),
            egui::Align2::CENTER_CENTER,
            caption,
            egui::FontId::proportional(8.5),
            TEXT_SOFT,
        );
        // Reserve down to the uniform group height (row height + caption
        // band) so the separators and following groups line up too.
        let used = row.response.rect.bottom() - group_top;
        ui.allocate_exact_size(
            egui::vec2(w, (RIBBON_ROW_H + 13.0 - used).max(0.0)),
            egui::Sense::hover(),
        );
    });
    ui.add_space(4.0);
    let (sep, _) = ui.allocate_exact_size(egui::vec2(1.0, 34.0), egui::Sense::hover());
    ui.painter().rect_filled(sep, 0, STROKE);
    ui.add_space(4.0);
}

struct CellEditor {
    rect: egui::Rect,
    anchor: (usize, usize),
    last_r: usize,
    font: egui::FontId,
    text_color: egui::Color32,
    align: egui::Align,
    wrap: bool,
}

impl CellEditor {
    fn show(self, ui: &mut egui::Ui, editor: &mut EditorState) {
        let (r, c) = self.anchor;
        let mut buffer = editor.cell_edit_buffer.clone();
        let h = self.align;
        // A merge can extend past the visible slice (anchor scrolled off,
        // or crossing the freeze split). Edit inside the part that is
        // actually on screen, where the user clicked, instead of placing
        // the full box above the viewport and losing the text there.
        let old_clip = ui.clip_rect();
        let visible = self.rect.intersect(old_clip);
        let rect = if visible.width() >= 8.0 && visible.height() >= 8.0 {
            visible
        } else {
            self.rect
        };
        let margin = egui::Margin {
            left: if h == egui::Align::Max { 6 } else { 4 },
            right: if h == egui::Align::Center { 4 } else { 6 },
            top: if self.wrap { 3 } else { 0 },
            bottom: 0,
        };
        let mut layout = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _: f32| {
            ui.painter().layout(
                text.as_str().to_owned(),
                self.font.clone(),
                self.text_color,
                (rect.width() - 12.0).max(1.0),
            )
        };
        let mut edit = egui::TextEdit::singleline(&mut buffer)
            .id(ui.make_persistent_id(("sheet-cell", editor.sheet, r, c)))
            .frame(false)
            .margin(margin)
            .min_size(rect.size())
            .font(self.font.clone())
            .text_color(self.text_color)
            .horizontal_align(h)
            .vertical_align(if self.wrap {
                egui::Align::Min
            } else {
                egui::Align::Center
            });
        if self.wrap {
            edit = edit.layouter(&mut layout);
        }
        ui.set_clip_rect(old_clip.intersect(rect));
        let response = ui.place(rect, edit);
        ui.set_clip_rect(old_clip);
        if editor.cell_edit_focus_pending {
            response.request_focus();
            editor.cell_edit_focus_pending = false;
        }
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            editor.cell_edit = None;
            response.surrender_focus();
        } else if response.lost_focus() || enter {
            if buffer != editor.active_sheet().cell(r, c).edit_text() {
                editor.begin_mutation();
                let sheet = editor.active_sheet_mut();
                sheet.ensure(r, c);
                sheet.rows[r][c] = gridloom_core::edit::GridValue::parse_edit_text(&buffer);
                editor.dirty = true;
            }
            if enter {
                editor.select_cell(
                    (self.last_r + 1).min(gridloom_core::edit::MAX_GRID_ROWS - 1),
                    c,
                );
            } else if editor.selected == Some(self.anchor) {
                editor.select_cell(r, c);
            }
            editor.cell_edit = None;
            response.surrender_focus();
        } else {
            editor.cell_edit_buffer = buffer;
        }
    }
}

/// Width of the header edge that resizes (the rest selects).
const HEADER_RESIZE_ZONE: f32 = 6.0;

/// Live size readout that follows the pointer during a header resize drag:
/// the new size, in the units the file stores (Excel shows the same way).
fn draw_size_readout(ctx: &egui::Context, at: egui::Pos2, label: &str) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("size-readout"),
    ));
    let galley = painter.layout_no_wrap(label.to_owned(), egui::FontId::proportional(11.0), TEXT);
    let mut rect = egui::Rect::from_min_size(
        at + egui::vec2(10.0, 14.0),
        galley.size() + egui::vec2(12.0, 8.0),
    );
    let screen = ctx.input(|i| i.content_rect());
    if rect.right() > screen.right() {
        rect = rect.translate(egui::vec2(screen.right() - rect.right(), 0.0));
    }
    if rect.bottom() > screen.bottom() {
        rect = rect.translate(egui::vec2(0.0, screen.bottom() - rect.bottom()));
    }
    painter.rect_filled(rect, 3.0, BG_RAISED);
    painter.rect_stroke(
        rect,
        3.0,
        stroke(1.0, STROKE_STRONG),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.left_top() + egui::vec2(6.0, 4.0), galley, TEXT);
}

/// Height (points) that fits row `r`: the tallest wrapped content, at
/// least one line at the row's largest font. Widths are the zoomed paint
/// widths, so the estimate matches what is on screen.
fn autofit_row_height_points(
    sheet: &gridloom_core::edit::SheetGrid,
    r: usize,
    widths: &[f32],
    zoom: f32,
) -> f32 {
    let mut needed_px = 21.0_f32;
    for (c, value) in sheet
        .rows
        .get(r)
        .into_iter()
        .flat_map(|row| row.iter().enumerate())
    {
        let (eff_r, eff_c, _, last_c) = sheet.merge_at(r, c).unwrap_or((r, c, r, c));
        if (eff_r, eff_c) != (r, c) {
            continue;
        }
        let fmt = sheet.format_at(r, c);
        let size = fmt.size.clamp(8.0, 20.0);
        let text = value.value_text();
        let lines = if fmt.wrap && !text.is_empty() {
            let span: f32 = widths
                .get(c..=last_c.min(widths.len().saturating_sub(1)))
                .map_or(0.0, |w| w.iter().sum());
            let chars_per_line = (span / (size * zoom * 0.58)).max(1.0);
            (text.chars().count() as f32 / chars_per_line)
                .ceil()
                .max(1.0)
        } else {
            1.0
        };
        needed_px = needed_px.max(lines * size * zoom * 1.35 + 6.0 * zoom);
    }
    ((needed_px / zoom.max(0.01)) * 0.75).clamp(6.0, gridloom_core::edit::MAX_ROW_HEIGHT_POINTS)
}

/// Parameters for painting one editor grid row (shared by pinned freeze
/// rows and the scrolling body so both render identically).
struct EditorRowPaint<'a> {
    offsets: &'a [f32],
    sheet: &'a gridloom_core::edit::SheetGrid,
    /// Frozen-row count: merges crossing the boundary center their text
    /// inside the anchor's pane.
    freeze_rows: usize,
    widths: &'a [f32],
    cols: usize,
    row_w: f32,
    selected: Option<(usize, usize)>,
    range_end: Option<(usize, usize)>,
    show_formulas: bool,
    show_gridlines: bool,
    find_active: bool,
    find_set: &'a std::collections::HashSet<(usize, usize)>,
    find_scroll_pending: bool,
    zoom: f32,
    /// Bounded local formula preview for this sheet (display only; saved
    /// copies keep the file's cached results and recalculate on load).
    calc: &'a std::collections::HashMap<(usize, usize), gridloom_core::edit::CachedValue>,
}

impl GridLoomApp {
    /// Excel-style ribbon: tab strip plus one scrollable group row. Every
    /// visible control works on the live grid. Formula cells show the
    /// bounded local preview (see `calc_preview`); stored formulas and
    /// their file caches stay untouched.
    fn draw_ribbon(&mut self, ui: &mut egui::Ui) {
        let Some(state) = self.editor.clone() else {
            return;
        };
        // Tab strip.
        ui.horizontal(|ui| {
            for (tab, label) in RIBBON_TABS {
                let active = state.ribbon_tab == tab;
                if ribbon_button(ui, label, active).clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.ribbon_tab = tab;
                }
            }
        });
        ui.add_space(2.0);
        let anchor_fmt = state
            .selected
            .map(|(r, c)| {
                state.grid.sheets[state.sheet.min(state.grid.sheets.len().saturating_sub(1))]
                    .format_at(r, c)
            })
            .unwrap_or_default();
        let has_sel = state.selection_bounds().is_some();
        egui::ScrollArea::horizontal()
            // [false, true]: fill the width, hug the content height. A bare
            // `false` applies to both axes and a horizontal strip would
            // balloon vertically, pushing the grid off the window.
            .auto_shrink([false, true])
            .id_salt("editor-ribbon")
            .show(ui, |ui| {
                ui.horizontal(|ui| match state.ribbon_tab {
                    RibbonTab::Home => self.draw_ribbon_home(ui, &anchor_fmt, has_sel),
                    RibbonTab::Insert => self.draw_ribbon_insert(ui, &state),
                    RibbonTab::Data => self.draw_ribbon_data(ui, &state),
                    RibbonTab::View => self.draw_ribbon_view(ui, &state),
                });
            });
    }

    fn draw_ribbon_home(
        &mut self,
        ui: &mut egui::Ui,
        anchor_fmt: &gridloom_core::edit::CellFormat,
        has_sel: bool,
    ) {
        use gridloom_core::edit::CellFormat;
        // Clipboard group: icons, not words - the meanings are universal
        // and the strip stays thin. Undo/Redo live in the toolbar only.
        ribbon_group(ui, "Clipboard", |ui| {
            if ribbon_icon_button(ui, Glyph::Cut, false, "Cut").clicked() {
                self.ribbon_copy(true);
            }
            if ribbon_icon_button(ui, Glyph::Copy, false, "Copy").clicked() {
                self.ribbon_copy(false);
            }
            if ribbon_icon_button(ui, Glyph::Paste, false, "Paste").clicked() {
                self.ribbon_paste_mode(PasteSpecial::All);
            }
        });
        // Font group: two equal-height pickers, then the toggle glyphs.
        ribbon_group(ui, "Font", |ui| {
            ui.add_enabled_ui(has_sel, |ui| {
                egui::ComboBox::from_id_salt("ribbon-font-family")
                    .selected_text(anchor_fmt.font.clone())
                    .width(104.0)
                    .show_ui(ui, |ui| {
                        for name in RIBBON_FONTS {
                            if ui.selectable_label(anchor_fmt.font == name, name).clicked()
                                && let Some(ed) = self.editor.as_mut()
                            {
                                ed.patch_selection_format(|f| CellFormat {
                                    font: name.to_string(),
                                    ..f.clone()
                                });
                            }
                        }
                    });
                let sizes = [8.0f32, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0];
                egui::ComboBox::from_id_salt("ribbon-font-size")
                    .selected_text(format_number(anchor_fmt.size as f64))
                    .width(48.0)
                    .show_ui(ui, |ui| {
                        for s in sizes {
                            if ui
                                .selectable_label(anchor_fmt.size == s, format_number(s as f64))
                                .clicked()
                                && let Some(ed) = self.editor.as_mut()
                            {
                                ed.patch_selection_format(|f| CellFormat {
                                    size: s,
                                    ..f.clone()
                                });
                            }
                        }
                    });
                if ribbon_button(ui, "B", anchor_fmt.bold).clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.patch_selection_format(|f| CellFormat {
                        bold: !f.bold,
                        ..f.clone()
                    });
                }
                if ribbon_button(ui, "I", anchor_fmt.italic).clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.patch_selection_format(|f| CellFormat {
                        italic: !f.italic,
                        ..f.clone()
                    });
                }
                if ribbon_button(ui, "U", anchor_fmt.underline).clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.patch_selection_format(|f| CellFormat {
                        underline: !f.underline,
                        ..f.clone()
                    });
                }
                if ribbon_button(
                    ui,
                    "Borders",
                    anchor_fmt.border != gridloom_core::edit::BorderStyle::None,
                )
                .clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.patch_selection_format(|f| CellFormat {
                        border: if f.border == gridloom_core::edit::BorderStyle::None {
                            gridloom_core::edit::BorderStyle::ThinAll
                        } else {
                            gridloom_core::edit::BorderStyle::None
                        },
                        ..f.clone()
                    });
                }
            });
        });
        // Color group: one selector each for fill and text; the popup lists
        // the colors most recently used on this worksheet, falling back to
        // the palette until recents exist. Two 30px selectors replace two
        // rows of swatch buttons.
        ribbon_group(ui, "Color", |ui| {
            ui.add_enabled_ui(has_sel, |ui| {
                let sheet_index = self
                    .editor
                    .as_ref()
                    .map(|ed| ed.sheet.min(ed.grid.sheets.len().saturating_sub(1)))
                    .unwrap_or(0);
                let recent_fills = self
                    .editor
                    .as_ref()
                    .map(|ed| EditorState::recent_on_sheet(&ed.recent_fills, sheet_index))
                    .unwrap_or_default();
                let recent_inks = self
                    .editor
                    .as_ref()
                    .map(|ed| EditorState::recent_on_sheet(&ed.recent_inks, sheet_index))
                    .unwrap_or_default();
                let fill_resp = color_selector(
                    ui,
                    ColorSlot::Fill,
                    anchor_fmt.fill.map(rgb_to_color),
                    "Fill color — recent colors on this worksheet",
                );
                let mut picked: Option<Option<gridloom_core::edit::Rgb>> = None;
                egui::Popup::menu(&fill_resp).show(|ui| {
                    picked = color_popup(
                        ui,
                        ColorSlot::Fill,
                        anchor_fmt.fill.is_none(),
                        recent_fills.clone(),
                    );
                });
                if let Some(p) = picked
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.patch_selection_format(|f| CellFormat {
                        fill: p,
                        ..f.clone()
                    });
                    if let Some(rgb) = p {
                        EditorState::remember_recent(&mut ed.recent_fills, ed.sheet, rgb);
                    }
                }
                let ink_resp = color_selector(
                    ui,
                    ColorSlot::Ink,
                    anchor_fmt.color.map(rgb_to_color),
                    "Font color — recent colors on this worksheet",
                );
                let mut picked: Option<Option<gridloom_core::edit::Rgb>> = None;
                egui::Popup::menu(&ink_resp).show(|ui| {
                    picked = color_popup(
                        ui,
                        ColorSlot::Ink,
                        anchor_fmt.color.is_none(),
                        recent_inks.clone(),
                    );
                });
                if let Some(p) = picked
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.patch_selection_format(|f| CellFormat {
                        color: p,
                        ..f.clone()
                    });
                    if let Some(rgb) = p {
                        EditorState::remember_recent(&mut ed.recent_inks, ed.sheet, rgb);
                    }
                }
            });
        });
        // Alignment group.
        ribbon_group(ui, "Alignment", |ui| {
            ui.add_enabled_ui(has_sel, |ui| {
                use gridloom_core::edit::AlignH;
                // One picker that expands on demand, not a row of buttons.
                let align_label = match anchor_fmt.align {
                    AlignH::General => "General",
                    AlignH::Left => "Left",
                    AlignH::Center => "Center",
                    AlignH::Right => "Right",
                };
                egui::ComboBox::from_id_salt("ribbon-align")
                    .selected_text(align_label)
                    .width(86.0)
                    .show_ui(ui, |ui| {
                        for (label, align) in [
                            ("General", AlignH::General),
                            ("Left", AlignH::Left),
                            ("Center", AlignH::Center),
                            ("Right", AlignH::Right),
                        ] {
                            if ui
                                .selectable_label(anchor_fmt.align == align, label)
                                .clicked()
                                && let Some(ed) = self.editor.as_mut()
                            {
                                ed.patch_selection_format(|f| CellFormat { align, ..f.clone() });
                            }
                        }
                        if ui.selectable_label(anchor_fmt.wrap, "Wrap text").clicked()
                            && let Some(ed) = self.editor.as_mut()
                        {
                            ed.patch_selection_format(|f| CellFormat {
                                wrap: !f.wrap,
                                ..f.clone()
                            });
                        }
                    });
            });
        });
        // Number group.
        ribbon_group(ui, "Number", |ui| {
            ui.add_enabled_ui(has_sel, |ui| {
                use gridloom_core::edit::NumFmt;
                let options: [(NumFmt, &str); 10] = [
                    (NumFmt::General, "General"),
                    (NumFmt::Number0, "0"),
                    (NumFmt::Number2, "0.00"),
                    (NumFmt::Thousands0, "#,##0"),
                    (NumFmt::Thousands2, "#,##0.00"),
                    (NumFmt::Percent0, "0%"),
                    (NumFmt::Percent2, "0.00%"),
                    (NumFmt::Currency, "Currency"),
                    (NumFmt::Date, "Short date"),
                    (NumFmt::Time, "Time"),
                ];
                egui::ComboBox::from_id_salt("ribbon-number-format")
                    .selected_text(anchor_fmt.num_fmt.label())
                    .width(110.0)
                    .show_ui(ui, |ui| {
                        for (fmt, label) in &options {
                            if ui
                                .selectable_label(&anchor_fmt.num_fmt == fmt, *label)
                                .clicked()
                                && let Some(ed) = self.editor.as_mut()
                            {
                                let fmt = fmt.clone();
                                ed.patch_selection_format(|f| CellFormat {
                                    num_fmt: fmt.clone(),
                                    ..f.clone()
                                });
                            }
                        }
                    });
                if ribbon_button(ui, "%", anchor_fmt.num_fmt == NumFmt::Percent0).clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.patch_selection_format(|f| CellFormat {
                        num_fmt: NumFmt::Percent0,
                        ..f.clone()
                    });
                }
                // Excel's $ button opens the currency list: one preset per
                // country symbol, applied as a custom number format.
                ui.menu_button("$", |ui| {
                    for (label, code) in gridloom_core::edit::currency_presets() {
                        if ui.button(*label).clicked()
                            && let Some(ed) = self.editor.as_mut()
                        {
                            ui.close();
                            ed.begin_mutation();
                            ed.patch_selection_format(|f| CellFormat {
                                num_fmt: NumFmt::Custom((*code).to_string()),
                                ..f.clone()
                            });
                        }
                    }
                });
            });
        });
        // Editing group: pickers expand, icons where one mark says it all.
        ribbon_group(ui, "Editing", |ui| {
            if ribbon_button(ui, "\u{03a3} AutoSum", false).clicked() {
                let mut msg = None;
                if let Some(ed) = self.editor.as_mut()
                    && !ed.autosum()
                {
                    msg = Some("Select a cell below numbers to AutoSum.");
                }
                if let Some(m) = msg {
                    self.push_toast(m, Tone::Error);
                }
            }
            ui.menu_button(egui::RichText::new("Fill").size(11.0), |ui| {
                if ui.button("Fill Down").clicked() {
                    ui.close();
                    self.ribbon_fill(true);
                }
                if ui.button("Fill Right").clicked() {
                    ui.close();
                    self.ribbon_fill(false);
                }
            });
            ui.menu_button(egui::RichText::new("Sort").size(11.0), |ui| {
                if ui.button("Sort A to Z").clicked() {
                    ui.close();
                    self.ribbon_sort(false);
                }
                if ui.button("Sort Z to A").clicked() {
                    ui.close();
                    self.ribbon_sort(true);
                }
            });
            if ribbon_icon_button(ui, Glyph::Search, false, "Find").clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.find_open = !ed.find_open;
                ed.find_focus_pending = ed.find_open;
                if !ed.find_open {
                    ed.replace_open = false;
                    ed.find_buffer.clear();
                    ed.find_matches.clear();
                }
            }
            if ribbon_button(ui, "Replace", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.find_open = true;
                ed.replace_open = !ed.replace_open;
                ed.find_focus_pending = ed.replace_open;
            }
        });
    }

    fn draw_ribbon_insert(&mut self, ui: &mut egui::Ui, state: &EditorState) {
        // Cells: the four word buttons fold into two menus that open on the
        // action word, the way Excel groups insert and delete.
        ribbon_group(ui, "Cells", |ui| {
            ui.menu_button(egui::RichText::new("Insert").size(11.0), |ui| {
                if ui.button("Rows above").clicked() {
                    ui.close();
                    self.ribbon_insert(true, false);
                }
                if ui.button("Columns left").clicked() {
                    ui.close();
                    self.ribbon_insert(false, false);
                }
            });
            ui.menu_button(egui::RichText::new("Delete").size(11.0), |ui| {
                if ui.button("Rows").clicked() {
                    ui.close();
                    self.ribbon_insert(true, true);
                }
                if ui.button("Columns").clicked() {
                    ui.close();
                    self.ribbon_insert(false, true);
                }
            });
        });
        ribbon_group(ui, "Sheet", |ui| {
            if ribbon_button(ui, "Duplicate", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                let clone = ed.active_sheet().clone();
                let mut name = format!("{} (copy)", clone.name);
                let taken: Vec<String> = ed.grid.sheets.iter().map(|s| s.name.clone()).collect();
                let mut n = 2;
                while taken.contains(&name) {
                    name = format!("{} (copy {n})", clone.name);
                    n += 1;
                }
                ed.begin_mutation();
                let mut dup = clone;
                dup.name = name;
                let at = ed.sheet + 1;
                Arc::make_mut(&mut ed.grid).sheets.insert(at, dup);
                ed.sheet = at;
                ed.dirty = true;
            }
            ui.menu_button(egui::RichText::new("Move").size(11.0), |ui| {
                if ui.button("Left").clicked() {
                    ui.close();
                    if let Some(ed) = self.editor.as_mut()
                        && ed.sheet > 0
                    {
                        ed.begin_mutation();
                        Arc::make_mut(&mut ed.grid)
                            .sheets
                            .swap(ed.sheet, ed.sheet - 1);
                        ed.sheet -= 1;
                        ed.dirty = true;
                    }
                }
                if ui.button("Right").clicked() {
                    ui.close();
                    if let Some(ed) = self.editor.as_mut()
                        && ed.sheet + 1 < ed.grid.sheets.len()
                    {
                        ed.begin_mutation();
                        Arc::make_mut(&mut ed.grid)
                            .sheets
                            .swap(ed.sheet, ed.sheet + 1);
                        ed.sheet += 1;
                        ed.dirty = true;
                    }
                }
            });
            let visible_count = state.grid.sheets.iter().filter(|s| !s.hidden).count();
            let active_hidden =
                state.grid.sheets[state.sheet.min(state.grid.sheets.len() - 1)].hidden;
            let hide_label = if active_hidden {
                "Show sheet"
            } else {
                "Hide sheet"
            };
            if ribbon_button(ui, hide_label, false).clicked() {
                let mut msg = None;
                if let Some(ed) = self.editor.as_mut() {
                    if ed.active_sheet().hidden {
                        ed.begin_mutation();
                        ed.active_sheet_mut().hidden = false;
                        ed.dirty = true;
                    } else if visible_count <= 1 {
                        msg = Some("At least one sheet must stay visible.");
                    } else {
                        ed.begin_mutation();
                        ed.active_sheet_mut().hidden = true;
                        ed.dirty = true;
                        // Step to the next visible sheet when hiding hides
                        // the one being edited.
                        if let Some(next) = ed
                            .grid
                            .sheets
                            .iter()
                            .position(|s| !s.hidden)
                            .filter(|&i| i != ed.sheet)
                        {
                            ed.sheet = next;
                        }
                    }
                }
                if let Some(m) = msg {
                    self.push_toast(m, Tone::Error);
                }
            }
            ui.menu_button(egui::RichText::new("Tab color").size(11.0), |ui| {
                if ui.button("Workbook green").clicked() {
                    ui.close();
                    if let Some(ed) = self.editor.as_mut() {
                        ed.begin_mutation();
                        ed.active_sheet_mut().tab_color = Some((0x2E, 0x7D, 0x4F));
                        ed.dirty = true;
                    }
                }
                if ui.button("None").clicked() {
                    ui.close();
                    if let Some(ed) = self.editor.as_mut() {
                        ed.begin_mutation();
                        ed.active_sheet_mut().tab_color = None;
                        ed.dirty = true;
                    }
                }
            });
        });
        // Functions: one fx menu with the catalog and signature hints. The
        // formula bar suggests the same catalog while typing.
        ribbon_group(ui, "Function", |ui| {
            ui.menu_button(egui::RichText::new("fx").size(12.0).strong(), |ui| {
                for (name, sig, _) in FORMULA_CATALOG {
                    ui.horizontal(|ui| {
                        if ui.button(*name).clicked() {
                            ui.close();
                            if let Some(ed) = self.editor.as_mut() {
                                ed.formula_buffer = formula_insert_text(name);
                                ed.formula_focus = true;
                            }
                        }
                        ui.label(egui::RichText::new(*sig).size(10.0).color(TEXT_DIM));
                    });
                }
            });
        });
    }

    fn draw_ribbon_data(&mut self, ui: &mut egui::Ui, state: &EditorState) {
        ribbon_group(ui, "Filter", |ui| {
            let sheet = state.active_sheet();
            let active = sheet.auto_filter.is_some();
            let filter = state.selected.and_then(|(r, c)| {
                let (r0, c0, r1, c1) = sheet
                    .auto_filter
                    .as_ref()
                    .map(|f| f.range())
                    .or_else(|| sheet.used_range())?;
                let text = sheet.cell(r, c).value_text();
                (r > r0
                    && r <= r1
                    && (c0..=c1).contains(&c)
                    && !text.is_empty()
                    && (active || !sheet.hidden_rows.iter().any(|&row| row > r0 && row <= r1)))
                .then_some((r0, c0, r1, c1, c, text))
            });
            if ui.add_enabled(filter.is_some(), egui::Button::new("By cell value"))
                .on_hover_text("Keep rows matching this cell. The first used row is the header.")
                .on_disabled_hover_text("Select a nonempty cell below the header. Unhide rows before starting a filter.")
                .clicked()
                && let Some((r0, c0, r1, c1, col, text)) = filter
                && let Some(ed) = self.editor.as_mut()
            {
                ed.begin_mutation();
                let sh = ed.active_sheet_mut();
                let f = sh.auto_filter.get_or_insert_with(|| gridloom_core::edit::AutoFilterState::new(r0, c0, r1, c1));
                f.shown.insert(col, [text].into_iter().collect());
                sh.apply_auto_filter();
                ed.dirty = true;
            }
            if ui
                .add_enabled(active, egui::Button::new("Clear filter"))
                .on_hover_text("Remove the filter and show all rows in its range.")
                .clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.begin_mutation();
                ed.active_sheet_mut().clear_auto_filter();
                ed.dirty = true;
            }
        });
        ribbon_group(ui, "Sort", |ui| {
            if ribbon_button(ui, "Sort A to Z", false).clicked() {
                self.ribbon_sort(false);
            }
            if ribbon_button(ui, "Sort Z to A", false).clicked() {
                self.ribbon_sort(true);
            }
            if ribbon_button(ui, "Remove duplicates", false).clicked() {
                let mut msg = None;
                if let Some(ed) = self.editor.as_mut() {
                    match ed.selection_bounds() {
                        Some((r0, c0, r1, c1)) => {
                            ed.begin_mutation();
                            let mut seen: std::collections::HashSet<String> =
                                std::collections::HashSet::new();
                            let sheet = ed.active_sheet_mut();
                            for r in r0..=r1 {
                                let key: Vec<String> =
                                    (c0..=c1).map(|c| sheet.cell(r, c).value_text()).collect();
                                let joined = key.join("\u{1f}");
                                if !seen.insert(joined) {
                                    sheet.clear_range(
                                        r,
                                        c0,
                                        r,
                                        c1,
                                        gridloom_core::edit::ClearMode::Contents,
                                    );
                                }
                            }
                            ed.dirty = true;
                        }
                        None => msg = Some("Select a range first."),
                    }
                }
                if let Some(m) = msg {
                    self.push_toast(m, Tone::Error);
                }
            }
        });
        ribbon_group(ui, "Text", |ui| {
            if ribbon_button(ui, "Find and Replace", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.find_open = true;
                ed.replace_open = true;
                ed.find_focus_pending = true;
            }
            if ribbon_button(ui, "Clear contents", false).clicked() {
                self.ribbon_clear(gridloom_core::edit::ClearMode::Contents);
            }
            ui.menu_button(egui::RichText::new("Text to Columns").size(11.5), |ui| {
                let mut delim: Option<char> = None;
                if ui.button("Comma").clicked() {
                    delim = Some(',');
                }
                if ui.button("Semicolon").clicked() {
                    delim = Some(';');
                }
                if ui.button("Tab").clicked() {
                    delim = Some('\t');
                }
                if ui.button("Space").clicked() {
                    delim = Some(' ');
                }
                if ui.button("Hyphen").clicked() {
                    delim = Some('-');
                }
                if let Some(d) = delim {
                    ui.close();
                    self.ribbon_text_to_columns(d);
                }
            });
        });
    }

    fn draw_ribbon_view(&mut self, ui: &mut egui::Ui, state: &EditorState) {
        ribbon_group(ui, "Show", |ui| {
            if ribbon_button(ui, "Formulas", state.show_formulas).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.show_formulas = !ed.show_formulas;
            }
            if ribbon_button(ui, "Gridlines", state.show_gridlines).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.show_gridlines = !ed.show_gridlines;
            }
        });
        ribbon_group(ui, "Zoom", |ui| {
            if ribbon_button(ui, "-", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.zoom = (ed.zoom - 0.1).clamp(0.5, 2.0);
            }
            if ribbon_button(
                ui,
                &format!("{}%", (state.zoom * 100.0).round() as i32),
                false,
            )
            .clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.zoom = 1.0;
            }
            if ribbon_button(ui, "+", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.zoom = (ed.zoom + 0.1).clamp(0.5, 2.0);
            }
        });
        ribbon_group(ui, "Freeze", |ui| {
            let frozen = state.active_sheet().freeze_rows > 0;
            if ribbon_button(ui, "Freeze panes", frozen).clicked() {
                let mut msg = None;
                if let Some(ed) = self.editor.as_mut() {
                    match ed.selected {
                        Some((r, _)) if r > 0 => {
                            ed.begin_mutation();
                            ed.active_sheet_mut().freeze_rows = r;
                            ed.dirty = true;
                        }
                        _ => msg = Some("Select the first row to keep frozen, then Freeze panes."),
                    }
                }
                if let Some(m) = msg {
                    self.push_toast(m, Tone::Error);
                }
            }
            if ribbon_button(ui, "Unfreeze", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.begin_mutation();
                ed.active_sheet_mut().freeze_rows = 0;
                ed.active_sheet_mut().freeze_cols = 0;
                ed.dirty = true;
            }
        });
        ribbon_group(ui, "Size", |ui| {
            if ribbon_button(ui, "AutoFit columns", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.begin_mutation();
                let sheet = ed.active_sheet_mut();
                let used_max = sheet
                    .rows
                    .iter()
                    .map(|r| r.len())
                    .max()
                    .unwrap_or(0)
                    .max(16);
                for c in 0..used_max {
                    let longest = (0..sheet.rows.len())
                        .filter_map(|r| sheet.rows.get(r).and_then(|row| row.get(c)))
                        .map(|v| v.value_text().len())
                        .max()
                        .unwrap_or(0);
                    let width = ((longest as f32 * 6.2 + 22.0) / 7.0).clamp(9.0, 60.0);
                    sheet.col_widths.insert(c, width);
                }
                ed.dirty = true;
            }
            if ribbon_button(ui, "Reset widths", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.begin_mutation();
                ed.active_sheet_mut().col_widths.clear();
                ed.dirty = true;
            }
            if ribbon_button(ui, "AutoFit rows", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.begin_mutation();
                let sheet = ed.active_sheet_mut();
                let cols = sheet.rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
                let widths: Vec<f32> = (0..cols)
                    .map(|c| {
                        if let Some(w) = sheet.col_widths.get(&c) {
                            return (w * 7.0 + 10.0).clamp(28.0, 600.0);
                        }
                        let longest = (0..sheet.rows.len())
                            .filter_map(|r| sheet.rows.get(r).and_then(|row| row.get(c)))
                            .map(|v| v.value_text().len())
                            .max()
                            .unwrap_or(0);
                        (longest as f32 * 6.2 + 22.0).clamp(64.0, 220.0)
                    })
                    .collect();
                let row_count = sheet.rows.len().max(1);
                for r in 0..row_count {
                    let pt = autofit_row_height_points(sheet, r, &widths, 1.0);
                    sheet.row_heights.insert(r, pt);
                }
                ed.dirty = true;
            }
            if ribbon_button(ui, "Reset heights", false).clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                ed.begin_mutation();
                ed.active_sheet_mut().row_heights.clear();
                ed.dirty = true;
            }
        });
    }

    /// Excel's fill: write the source block's continuation into the
    /// extension range. All-numeric sources (two or more) continue as a
    /// linear series; everything else repeats cyclically, with formulas
    /// shifted by relative references. Formats ride along.
    fn apply_fill(
        &mut self,
        src: ((usize, usize), (usize, usize)),
        target: (usize, usize),
        ctrl: bool,
    ) {
        let Some(((er0, er1, ec0, ec1), (dr, _dc))) = fill_extension(src, target) else {
            return;
        };
        let ((r0, c0), (r1, c1)) = src;
        let vertical = dr != 0;
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        ed.begin_mutation();
        let sheet = ed.active_sheet_mut();
        let stripe_len = if vertical { r1 - r0 + 1 } else { c1 - c0 + 1 } as i64;
        for stripe in if vertical { ec0..=ec1 } else { er0..=er1 } {
            let sources: Vec<gridloom_core::edit::GridValue> = if vertical {
                (r0..=r1).map(|r| sheet.cell(r, stripe).clone()).collect()
            } else {
                (c0..=c1).map(|c| sheet.cell(stripe, c).clone()).collect()
            };
            let all_empty = sources
                .iter()
                .all(|v| matches!(v, gridloom_core::edit::GridValue::Empty));
            let numeric_series = !all_empty
                && stripe_len >= 2
                && sources.iter().all(|v| {
                    matches!(
                        v,
                        gridloom_core::edit::GridValue::Number(_)
                            | gridloom_core::edit::GridValue::Empty
                    )
                });
            let ctrl_series = ctrl
                && stripe_len == 1
                && matches!(sources[0], gridloom_core::edit::GridValue::Number(_));
            let step = if numeric_series {
                let nums: Vec<f64> = sources
                    .iter()
                    .map(|v| match v {
                        gridloom_core::edit::GridValue::Number(n) => *n,
                        _ => 0.0,
                    })
                    .collect();
                (nums[stripe_len as usize - 1] - nums[0]) / (stripe_len - 1) as f64
            } else if ctrl_series {
                1.0
            } else {
                0.0
            };
            for cell in if vertical { er0..=er1 } else { ec0..=ec1 } {
                let p = if vertical {
                    cell as i64 - r0 as i64
                } else {
                    cell as i64 - c0 as i64
                };
                let (src_cell, value) = if numeric_series || ctrl_series {
                    let pos = p.rem_euclid(stripe_len) as usize;
                    let n = match &sources[pos] {
                        gridloom_core::edit::GridValue::Number(n) => *n,
                        _ => 0.0,
                    };
                    let shifted = n + step * (p - pos as i64) as f64;
                    let s_pos = if p >= 0 {
                        (r0 as i64 + pos as i64) as usize
                    } else {
                        r1.saturating_sub(((-p - 1) as usize) % (stripe_len as usize))
                    };
                    let (sr, sc) = if vertical {
                        (s_pos, stripe)
                    } else {
                        (stripe, s_pos)
                    };
                    (
                        Some((sr, sc)),
                        gridloom_core::edit::GridValue::Number(shifted),
                    )
                } else {
                    let i = p.rem_euclid(stripe_len) as usize;
                    let shift = p - i as i64;
                    let s_pos = if vertical {
                        ((r0 as i64 + i as i64) as usize, stripe)
                    } else {
                        (stripe, (c0 as i64 + i as i64) as usize)
                    };
                    let value = match &sources[i] {
                        gridloom_core::edit::GridValue::Formula { src, .. } => {
                            gridloom_core::edit::GridValue::Formula {
                                src: gridloom_core::edit::adjust_formula_refs(
                                    src,
                                    if vertical { shift } else { 0 },
                                    if vertical { 0 } else { shift },
                                ),
                                cached: None,
                            }
                        }
                        other => other.clone(),
                    };
                    (Some(s_pos), value)
                };
                // In vertical fills `cell` walks rows and `stripe` is the
                // column; horizontal fills swap the axes.
                let (rr, cc) = if vertical {
                    (cell, stripe)
                } else {
                    (stripe, cell)
                };
                sheet.ensure(rr, cc);
                sheet.rows[rr][cc] = value;
                let (sr, sc) = src_cell.unwrap_or((rr, cc));
                match sheet.formats.get(&(sr, sc)) {
                    Some(f) => {
                        sheet.formats.insert((rr, cc), f.clone());
                    }
                    None => {
                        sheet.formats.remove(&(rr, cc));
                    }
                }
            }
        }
        ed.dirty = true;
    }

    /// App-level double-click for headers: egui's own multi-click
    /// classification is not dependable under synthetic clocks (and the
    /// row headers live in a virtualized pass), so two clicks on the same
    /// header within 350 ms count as a double-click.
    fn header_double_clicked(&mut self, ui: &egui::Ui, key: u64, resp: &egui::Response) -> bool {
        if !resp.clicked() {
            // Only a click may update the tracker; sibling headers must
            // not clobber the previous click's key.
            return false;
        }
        let now = ui.input(|i| i.time);
        let hit = self
            .last_header_click
            .is_some_and(|(t, k)| k == key && now - t <= 0.35);
        self.last_header_click = Some((now, key));
        hit
    }

    /// Copy (or cut) the selection into the internal clipboard.
    fn ribbon_copy(&mut self, cut: bool) {
        let mut msg = None;
        if let Some(ed) = self.editor.as_mut() {
            match ed.selection_bounds() {
                Some((r0, c0, r1, c1)) => {
                    ed.clipboard = Some(ed.active_sheet().copy_range(r0, c0, r1, c1));
                    ed.clipboard_cut = cut;
                    if cut {
                        ed.begin_mutation();
                        ed.active_sheet_mut().clear_range(
                            r0,
                            c0,
                            r1,
                            c1,
                            gridloom_core::edit::ClearMode::Contents,
                        );
                        ed.dirty = true;
                    }
                }
                None => msg = Some("Select a cell first."),
            }
        }
        if let Some(m) = msg {
            self.push_toast(m, Tone::Error);
        }
    }

    /// Paste the internal clipboard at the selected cell.
    fn ribbon_paste(&mut self) {
        self.ribbon_paste_mode(PasteSpecial::All);
    }

    /// Paste Special: all, values only (formats reset), formats only
    /// (destination values preserved), or transposed.
    fn ribbon_paste_mode(&mut self, mode: PasteSpecial) {
        use gridloom_core::edit::{CellFormat, Clipboard};
        let mut msg = None;
        if let Some(ed) = self.editor.as_mut() {
            match (ed.selected, ed.clipboard.clone()) {
                (Some((r, c)), Some(clip0)) => {
                    let clip = match mode {
                        PasteSpecial::All => clip0,
                        PasteSpecial::Values => {
                            let formats = clip0
                                .values
                                .iter()
                                .map(|row| vec![CellFormat::default(); row.len()])
                                .collect();
                            Clipboard {
                                values: clip0.values.clone(),
                                formats,
                            }
                        }
                        PasteSpecial::Formats => {
                            let rows = clip0.values.len();
                            let cols = clip0.values.first().map_or(0, |x| x.len());
                            if rows == 0 || cols == 0 {
                                clip0
                            } else {
                                let cur =
                                    ed.active_sheet()
                                        .copy_range(r, c, r + rows - 1, c + cols - 1);
                                Clipboard {
                                    values: cur.values,
                                    formats: clip0.formats.clone(),
                                }
                            }
                        }
                        PasteSpecial::Transpose => transpose_clipboard(&clip0),
                    };
                    ed.begin_mutation();
                    let (_r0, _c0, r1, c1) = ed.active_sheet_mut().paste_at(r, c, &clip);
                    ed.selected = Some((r, c));
                    ed.range_end = Some((r1, c1));
                    ed.formula_buffer = ed.active_sheet().cell(r, c).edit_text();
                    ed.dirty = true;
                    if ed.clipboard_cut {
                        ed.clipboard = None;
                        ed.clipboard_cut = false;
                    }
                }
                (None, _) => msg = Some("Select a destination cell first."),
                (_, None) => msg = Some("Nothing copied yet. Use Copy first."),
            }
        }
        if let Some(m) = msg {
            self.push_toast(m, Tone::Error);
        }
    }

    /// Text to Columns: split text cells in the selection on a delimiter
    /// into adjacent columns (Excel's Data > Text to Columns, one step).
    fn ribbon_text_to_columns(&mut self, delimiter: char) {
        let mut msg = None;
        if let Some(ed) = self.editor.as_mut() {
            match ed.selection_bounds() {
                Some((r0, c0, r1, c1)) => {
                    ed.begin_mutation();
                    let sheet = ed.active_sheet_mut();
                    for r in r0..=r1 {
                        let sources: Vec<String> = (c0..=c1)
                            .map(|c| match sheet.cell(r, c) {
                                gridloom_core::edit::GridValue::Text(s) => s.clone(),
                                _ => String::new(),
                            })
                            .collect();
                        for (i, src) in sources.iter().enumerate() {
                            if src.is_empty() {
                                continue;
                            }
                            for (j, part) in src.split(delimiter).enumerate() {
                                let cc = c0 + i + j;
                                if cc >= gridloom_core::edit::MAX_GRID_COLS {
                                    break;
                                }
                                sheet.ensure(r, cc);
                                sheet.rows[r][cc] =
                                    gridloom_core::edit::GridValue::parse_edit_text(part);
                            }
                        }
                    }
                    ed.dirty = true;
                }
                None => msg = Some("Select a range first."),
            }
        }
        if let Some(m) = msg {
            self.push_toast(m, Tone::Error);
        }
    }

    fn ribbon_clear(&mut self, mode: gridloom_core::edit::ClearMode) {
        let mut msg = None;
        if let Some(ed) = self.editor.as_mut() {
            match ed.selection_bounds() {
                Some((r0, c0, r1, c1)) => {
                    ed.begin_mutation();
                    ed.active_sheet_mut().clear_range(r0, c0, r1, c1, mode);
                    ed.dirty = true;
                    if let Some((r, c)) = ed.selected {
                        ed.formula_buffer = ed.active_sheet().cell(r, c).edit_text();
                    }
                }
                None => msg = Some("Select a range first."),
            }
        }
        if let Some(m) = msg {
            self.push_toast(m, Tone::Error);
        }
    }

    fn ribbon_fill(&mut self, down: bool) {
        let mut msg = None;
        if let Some(ed) = self.editor.as_mut() {
            match ed.selection_bounds() {
                Some((r0, c0, r1, c1)) => {
                    ed.begin_mutation();
                    if down {
                        ed.active_sheet_mut().fill_down(r0, c0, r1, c1);
                    } else {
                        ed.active_sheet_mut().fill_right(r0, c0, r1, c1);
                    }
                    ed.dirty = true;
                }
                None => msg = Some("Select a range first."),
            }
        }
        if let Some(m) = msg {
            self.push_toast(m, Tone::Error);
        }
    }

    fn ribbon_sort(&mut self, descending: bool) {
        let mut msg = None;
        if let Some(ed) = self.editor.as_mut() {
            match ed.selection_bounds() {
                Some((r0, c0, r1, c1)) => {
                    let key_col = ed.selected.map_or(c0, |(_, c)| c);
                    ed.begin_mutation();
                    ed.active_sheet_mut()
                        .sort_range(r0, c0, r1, c1, key_col, descending);
                    ed.dirty = true;
                }
                None => msg = Some("Select a range first."),
            }
        }
        if let Some(m) = msg {
            self.push_toast(m, Tone::Error);
        }
    }

    /// Set the border style over the selection, keeping every other
    /// format field (Excel's Borders menu behavior).
    fn set_selection_border(&mut self, border: gridloom_core::edit::BorderStyle) {
        if let Some(ed) = self.editor.as_mut() {
            ed.patch_selection_format(|f| gridloom_core::edit::CellFormat {
                border,
                ..f.clone()
            });
        }
    }

    fn ribbon_merge(&mut self, unmerge: bool) {
        // Merging joins the values as displayed, preview included.
        let Some((grid, sheet_idx)) = self.editor.as_ref().map(|ed| (ed.grid.clone(), ed.sheet))
        else {
            return;
        };
        let preview = self.calc_preview(&grid, sheet_idx);
        let Some(ed) = self.editor.as_mut() else {
            return;
        };
        let Some((r0, c0, r1, c1)) = ed.selection_bounds() else {
            return;
        };
        let bounds = CellRange { r0, c0, r1, c1 };
        if unmerge {
            if !ed
                .active_sheet()
                .merges
                .iter()
                .any(|&m| bounds.intersects(m))
            {
                return;
            }
            ed.begin_mutation();
            ed.active_sheet_mut()
                .merges
                .retain(|&m| !bounds.intersects(m));
        } else {
            let before = ed.grid.clone();
            if let Err(message) = ed
                .active_sheet_mut()
                .merge_range_displayed(r0, c0, r1, c1, &preview)
            {
                self.push_toast(message, Tone::Error);
                return;
            }
            ed.record_undo(before);
        }
        ed.selected = Some(bounds.start());
        ed.range_end = Some(bounds.end());
        ed.formula_buffer = ed.active_sheet().cell(r0, c0).edit_text();
        ed.cell_edit = None;
        ed.dirty = true;
    }

    /// Insert or delete rows/columns at the selection (Excel inserts as
    /// many as the selection spans).
    fn ribbon_insert(&mut self, rows: bool, delete: bool) {
        let mut msg = None;
        if let Some(ed) = self.editor.as_mut() {
            match ed.selection_bounds() {
                Some((r0, c0, r1, c1)) => {
                    ed.begin_mutation();
                    let sheet = ed.active_sheet_mut();
                    if rows {
                        if delete {
                            sheet.delete_rows(r0, r1 - r0 + 1);
                        } else {
                            sheet.insert_rows(r0, r1 - r0 + 1);
                        }
                    } else if delete {
                        sheet.delete_cols(c0, c1 - c0 + 1);
                    } else {
                        sheet.insert_cols(c0, c1 - c0 + 1);
                    }
                    ed.dirty = true;
                    ed.range_end = None;
                    if let Some((r, c)) = ed.selected {
                        ed.formula_buffer = ed.active_sheet().cell(r, c).edit_text();
                    }
                }
                None => msg = Some("Select a cell first."),
            }
        }
        if let Some(m) = msg {
            self.push_toast(m, Tone::Error);
        }
    }

    /// Bounded local formula preview for one sheet, cached per grid
    /// snapshot. Editing a precedent makes a new snapshot, so the next
    /// frame recomputes; unsupported formulas simply miss the map and
    /// keep showing the file's cached result.
    fn calc_preview(
        &mut self,
        grid: &Arc<WorkbookGrid>,
        sheet: usize,
    ) -> Arc<std::collections::HashMap<(usize, usize), gridloom_core::edit::CachedValue>> {
        let key = Arc::downgrade(grid);
        if let Some((cached_key, cached_sheet, values)) = &self.calc_cache
            && *cached_sheet == sheet
            && cached_key.ptr_eq(&key)
        {
            return values.clone();
        }
        let values = Arc::new(gridloom_core::calculate::preview(grid, sheet));
        self.calc_cache = Some((key, sheet, values.clone()));
        values
    }

    /// Paint one grid row: row header, cells with fills/borders/text
    /// through each cell's format, merges (covered cells stay blank and
    /// select their top-left), in-cell editing, and selection input.
    /// Returns true when it consumed a pending find scroll jump.
    fn paint_editor_row(
        &mut self,
        ui: &mut egui::Ui,
        p: &EditorRowPaint,
        r: usize,
        overlay: &mut Option<CellEditor>,
    ) -> bool {
        let mut scrolled = false;
        let cell_h = p.offsets[r + 1] - p.offsets[r];
        ui.spacing_mut().interact_size.y = cell_h;
        let sheet = p.sheet;
        let selected = p.selected;
        ui.horizontal(|ui| {
            let (head_rect, head_resp) =
                ui.allocate_exact_size(egui::vec2(p.row_w, cell_h), egui::Sense::click_and_drag());
            let row_active =
                range_rect(p.selected, p.range_end).is_some_and(|b| (b.r0..=b.r1).contains(&r));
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
            let shift = ui.input(|i| i.modifiers.shift);
            // Resize affordance: the bottom edge of the row header. The
            // rest of the header selects the row; the edge resizes it,
            // with a resize cursor, a lit grip and a live readout.
            let pointer = ui.input(|i| i.pointer.interact_pos());
            let on_resize_edge = pointer.is_some_and(|pos| {
                pos.x >= head_rect.left()
                    && pos.x <= head_rect.right()
                    && pos.y > head_rect.bottom() - HEADER_RESIZE_ZONE
                    && pos.y <= head_rect.bottom()
            });
            // Classify by where the press started: by drag_started the
            // pointer has already moved out of the thin edge zone.
            let pressed_on_edge = ui.input(|i| i.pointer.press_origin()).is_some_and(|pos| {
                pos.x >= head_rect.left()
                    && pos.x <= head_rect.right()
                    && pos.y > head_rect.bottom() - HEADER_RESIZE_ZONE
                    && pos.y <= head_rect.bottom()
            });
            if head_resp.drag_started() && pressed_on_edge {
                self.row_resize_drag = Some(r);
                if let Some(ed) = self.editor.as_mut() {
                    ed.begin_mutation();
                }
            }
            if head_resp.drag_stopped() && self.row_resize_drag == Some(r) {
                self.row_resize_drag = None;
            }
            let resizing_this = self.row_resize_drag == Some(r);
            if on_resize_edge || resizing_this {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeRow);
            }
            {
                let painter = ui.painter();
                painter.line_segment(
                    [head_rect.left_bottom(), head_rect.right_bottom()],
                    stroke(1.0, STROKE_STRONG),
                );
                if on_resize_edge || resizing_this {
                    let y = head_rect.bottom() - 1.0;
                    painter.line_segment(
                        [
                            egui::pos2(head_rect.left(), y),
                            egui::pos2(head_rect.right(), y),
                        ],
                        stroke(2.0, ACCENT_INK),
                    );
                    let grip_y = head_rect.bottom() - 4.0;
                    painter.line_segment(
                        [
                            egui::pos2(head_rect.center().x - 5.0, grip_y),
                            egui::pos2(head_rect.center().x + 5.0, grip_y),
                        ],
                        stroke(2.0, ACCENT_INK),
                    );
                }
            }
            #[cfg(test)]
            if head_resp.clicked() || head_resp.drag_started() {
                eprintln!(
                    "DBG row: clicked={} dbl={} global_dbl={} t={:?}",
                    head_resp.clicked(),
                    head_resp.double_clicked(),
                    ui.input(|i| i
                        .pointer
                        .button_double_clicked(egui::PointerButton::Primary)),
                    ui.input(|i| i.time)
                );
            }
            let row_dbl = self.header_double_clicked(ui, 0x1000 + r as u64, &head_resp);
            if row_dbl {
                if on_resize_edge {
                    if let Some(ed) = self.editor.as_mut() {
                        ed.begin_mutation();
                        let pt = autofit_row_height_points(ed.active_sheet(), r, p.widths, p.zoom);
                        ed.active_sheet_mut().row_heights.insert(r, pt);
                        ed.dirty = true;
                    }
                } else if let Some(ed) = self.editor.as_mut() {
                    ed.begin_mutation();
                    let sh = ed.active_sheet_mut();
                    if sh.hidden_rows.contains(&r) {
                        sh.hidden_rows.remove(&r);
                    } else {
                        sh.hidden_rows.insert(r);
                    }
                    ed.dirty = true;
                }
            } else if resizing_this && head_resp.dragged() {
                let delta = head_resp.drag_delta().y;
                if delta != 0.0
                    && let Some(ed) = self.editor.as_mut()
                {
                    let cur = p.offsets[r + 1] - p.offsets[r];
                    let pt = (((cur + delta) / p.zoom) * 0.75)
                        .clamp(6.0, gridloom_core::edit::MAX_ROW_HEIGHT_POINTS);
                    ed.active_sheet_mut().row_heights.insert(r, pt);
                    ed.dirty = true;
                    if let (Some(pos), Some(pt)) =
                        (pointer, ed.active_sheet().row_heights.get(&r).copied())
                    {
                        draw_size_readout(ui.ctx(), pos, &format!("{pt:.0} pt"));
                    }
                }
            } else if head_resp.dragged() {
                if let Some(ed) = self.editor.as_mut() {
                    ed.selected = Some((r, 0));
                    ed.range_end = Some((r, p.cols.saturating_sub(1)));
                }
            } else if head_resp.clicked()
                && let Some(ed) = self.editor.as_mut()
            {
                if shift {
                    if let Some((sr, _)) = ed.selected {
                        ed.range_end = Some((r.max(sr), p.cols.saturating_sub(1)));
                        if r < sr {
                            ed.selected = Some((r, 0));
                            ed.range_end = Some((sr, p.cols.saturating_sub(1)));
                        }
                    }
                } else {
                    ed.selected = Some((r, 0));
                    ed.range_end = Some((r, p.cols.saturating_sub(1)));
                }
                ed.cell_edit = None;
                ed.formula_buffer = ed.active_sheet().cell(r, 0).edit_text();
            }
            head_resp.on_hover_text(if on_resize_edge || resizing_this {
                format!(
                    "Row {}. Drag the bottom edge to resize; double-click it to auto-fit.",
                    r + 1
                )
            } else {
                format!(
                    "Row {}. Click to select the row; double-click to hide or show it.",
                    r + 1
                )
            });
            for c in 0..p.cols {
                let merge = sheet.merge_at(r, c);
                if merge.is_some_and(|(_, left, _, _)| c != left) {
                    continue;
                }
                let (eff_r, eff_c, last_r, last_c) = merge.unwrap_or((r, c, r, c));
                let width: f32 = p.widths[c..=last_c.min(p.cols - 1)].iter().sum();
                if width < 4.0 {
                    continue;
                }
                let (rect, response) = ui
                    .allocate_exact_size(egui::vec2(width, cell_h), egui::Sense::click_and_drag());
                if response.secondary_clicked()
                    && let Some(editor) = self.editor.as_mut()
                    && !range_rect(editor.selected, editor.range_end)
                        .is_some_and(|b| b.contains(&(eff_r, eff_c)))
                {
                    editor.select_cell(eff_r, eff_c);
                }
                response.context_menu(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 3.0);
                    ui.spacing_mut().interact_size.y = 24.0;
                    let bounds = self
                        .editor
                        .as_ref()
                        .and_then(|ed| range_rect(ed.selected, ed.range_end));
                    let sel_merged =
                        bounds.is_some_and(|b| sheet.merges.iter().any(|&m| b.intersects(m)));
                    let enabled = sel_merged || bounds.is_some_and(|b| b.start() != b.end());
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(if sel_merged { "Unmerge" } else { "Merge cells" }),
                        )
                        .on_disabled_hover_text("Select two or more cells to merge.")
                        .clicked()
                    {
                        ui.close();
                        self.ribbon_merge(sel_merged);
                    }
                    ui.separator();
                    ui.menu_button("Insert", |ui| {
                        if ui.button("Rows above").clicked() {
                            ui.close();
                            self.ribbon_insert(true, false);
                        }
                        if ui.button("Columns left").clicked() {
                            ui.close();
                            self.ribbon_insert(false, false);
                        }
                    });
                    ui.menu_button("Delete", |ui| {
                        if ui.button("Rows").clicked() {
                            ui.close();
                            self.ribbon_insert(true, true);
                        }
                        if ui.button("Columns").clicked() {
                            ui.close();
                            self.ribbon_insert(false, true);
                        }
                    });
                    ui.separator();
                    // Cell formatting lives here, at the cell, like Excel's
                    // right-click Format Cells.
                    ui.menu_button("Fill color", |ui| {
                        let (none_selected, recents) = match self.editor.as_ref() {
                            Some(ed) => (
                                ed.active_sheet().format_at(r, c).fill.is_none(),
                                EditorState::recent_on_sheet(
                                    &ed.recent_fills,
                                    ed.sheet.min(ed.grid.sheets.len().saturating_sub(1)),
                                ),
                            ),
                            None => (true, Vec::new()),
                        };
                        let picked = color_popup(ui, ColorSlot::Fill, none_selected, recents);
                        if let Some(p) = picked
                            && let Some(ed) = self.editor.as_mut()
                        {
                            ed.patch_selection_format(|f| gridloom_core::edit::CellFormat {
                                fill: p,
                                ..f.clone()
                            });
                            if let Some(rgb) = p {
                                EditorState::remember_recent(
                                    &mut ed.recent_fills,
                                    ed.sheet.min(ed.grid.sheets.len().saturating_sub(1)),
                                    rgb,
                                );
                            }
                        }
                    });
                    ui.menu_button("Text color", |ui| {
                        let (none_selected, recents) = match self.editor.as_ref() {
                            Some(ed) => (
                                ed.active_sheet().format_at(r, c).color.is_none(),
                                EditorState::recent_on_sheet(
                                    &ed.recent_inks,
                                    ed.sheet.min(ed.grid.sheets.len().saturating_sub(1)),
                                ),
                            ),
                            None => (true, Vec::new()),
                        };
                        let picked = color_popup(ui, ColorSlot::Ink, none_selected, recents);
                        if let Some(p) = picked
                            && let Some(ed) = self.editor.as_mut()
                        {
                            ed.patch_selection_format(|f| gridloom_core::edit::CellFormat {
                                color: p,
                                ..f.clone()
                            });
                            if let Some(rgb) = p {
                                EditorState::remember_recent(
                                    &mut ed.recent_inks,
                                    ed.sheet.min(ed.grid.sheets.len().saturating_sub(1)),
                                    rgb,
                                );
                            }
                        }
                    });
                    ui.menu_button("Borders", |ui| {
                        if ui.button("All borders").clicked() {
                            ui.close();
                            self.set_selection_border(gridloom_core::edit::BorderStyle::ThinAll);
                        }
                        if ui.button("No borders").clicked() {
                            ui.close();
                            self.set_selection_border(gridloom_core::edit::BorderStyle::None);
                        }
                    });
                    ui.separator();
                    let can_paste = self
                        .editor
                        .as_ref()
                        .is_some_and(|ed| ed.clipboard.is_some());
                    ui.add_enabled_ui(can_paste, |ui| {
                        ui.menu_button("Paste special", |ui| {
                            for (label, mode) in [
                                ("Values", PasteSpecial::Values),
                                ("Formats", PasteSpecial::Formats),
                                ("Transpose", PasteSpecial::Transpose),
                            ] {
                                if ui.button(label).clicked() {
                                    ui.close();
                                    self.ribbon_paste_mode(mode);
                                }
                            }
                        });
                    });
                    ui.menu_button("Clear", |ui| {
                        use gridloom_core::edit::ClearMode;
                        for (label, mode) in [
                            ("Contents", ClearMode::Contents),
                            ("Formatting", ClearMode::Formats),
                            ("All", ClearMode::All),
                        ] {
                            if ui.button(label).clicked() {
                                ui.close();
                                self.ribbon_clear(mode);
                            }
                        }
                    });
                });
                let covered = r != eff_r;
                let value = sheet.cell(eff_r, eff_c);
                // Conditional formatting overlays the stored format; the
                // first matching rule wins, exactly as the writer numbers
                // them.
                let fmt = match gridloom_core::edit::cf_style_at(sheet, eff_r, eff_c, value) {
                    Some(cf) => {
                        let mut fmt = sheet.format_at(eff_r, eff_c);
                        if cf.fill.is_some() {
                            fmt.fill = cf.fill;
                        }
                        if cf.color.is_some() {
                            fmt.color = cf.color;
                        }
                        fmt.bold = cf.bold || fmt.bold;
                        fmt
                    }
                    None => sheet.format_at(eff_r, eff_c),
                };
                let dv_here = sheet.dv_rules.iter().any(|rule| {
                    let (r0, c0, r1, c1) = rule.range;
                    r >= r0 && r <= r1 && c >= c0 && c <= c1
                });
                let in_range = range_rect(selected, p.range_end)
                    .map(|bounds| bounds.contains(&(r, c)))
                    .unwrap_or(false);
                let is_match = p.find_active && p.find_set.contains(&(eff_r, eff_c));
                let is_jump = p.find_scroll_pending && selected == Some((r, c));
                // Owned handle: the in-cell editor below re-borrows `ui`
                // mutably, which a held painter borrow would forbid.
                let painter = ui.painter().clone();
                let is_sel = selected == Some((eff_r, eff_c));
                let base_fill = fmt.fill.map_or(BG_CARD, rgb_to_color);
                // Each visible row clips the same logical cell to its own strip.
                // The anchor may be above the virtualized viewport.
                let strip = rect;
                let top = rect.top() - (p.offsets[r] - p.offsets[eff_r]);
                let bottom = top + p.offsets[last_r + 1] - p.offsets[eff_r];
                let paint_rect = egui::Rect::from_min_max(
                    egui::pos2(rect.left(), top),
                    egui::pos2(rect.right(), bottom),
                );
                let cap_top = p.offsets[r] == p.offsets[eff_r];
                let cap_bottom = p.offsets[r + 1] == p.offsets[last_r + 1];
                {
                    // Fill preview: extension cells tint while dragging.
                    if let Some(src) = self.fill_drag
                        && let Some(((er0, er1, ec0, ec1), _)) =
                            fill_extension(src, self.fill_target.unwrap_or(src.1))
                        && (er0..=er1).contains(&r)
                        && (ec0..=ec1).contains(&c)
                    {
                        painter.rect_filled(strip, 0, ACCENT_SOFT.gamma_multiply(0.35));
                    }
                    painter.rect_filled(strip, 0, base_fill);
                    if p.show_gridlines && merge.is_none() {
                        painter.rect_stroke(
                            strip,
                            0,
                            stroke(0.5, STROKE),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if p.show_gridlines && merge.is_some() {
                        let grid = stroke(0.5, STROKE);
                        painter.line_segment([strip.left_top(), strip.left_bottom()], grid);
                        painter.line_segment([strip.right_top(), strip.right_bottom()], grid);
                        if cap_top {
                            painter.line_segment([strip.left_top(), strip.right_top()], grid);
                        }
                        if cap_bottom {
                            painter.line_segment([strip.left_bottom(), strip.right_bottom()], grid);
                        }
                    }
                    if fmt.border == gridloom_core::edit::BorderStyle::ThinAll {
                        let bs = stroke(1.0, STROKE_STRONG);
                        if cap_top {
                            painter.line_segment([strip.left_top(), strip.right_top()], bs);
                        }
                        if cap_bottom {
                            painter.line_segment([strip.left_bottom(), strip.right_bottom()], bs);
                        }
                        painter.line_segment([strip.left_top(), strip.left_bottom()], bs);
                        painter.line_segment([strip.right_top(), strip.right_bottom()], bs);
                    }
                    // Data-validation marker: a small dot in the corner, the
                    // quiet "this cell expects input" cue.
                    if dv_here && !covered {
                        painter.circle_filled(
                            egui::pos2(strip.left() + 4.0, strip.top() + 4.0),
                            2.0,
                            ACCENT_INK,
                        );
                    }
                    if in_range && !is_sel {
                        painter.rect_filled(strip, 0, ACCENT_SOFT.gamma_multiply(0.5));
                    }
                    if is_match && !is_sel {
                        painter.rect_filled(strip, 0, egui::Color32::from_rgb(0x3A, 0x33, 0x1B));
                    }
                    if is_sel && fmt.fill.is_none() {
                        painter.rect_filled(strip, 0, ACCENT_SOFT);
                    } else if response.hovered() && merge.is_none() {
                        painter.rect_filled(strip, 0, BG_RAISED.gamma_multiply(0.6));
                    }
                    // Excel's range outline: crisp 2px edges on the sides
                    // facing outside the selection box.
                    if let Some(bounds) = range_rect(selected, p.range_end)
                        && bounds.contains(&(r, c))
                    {
                        let (r0, c0) = bounds.start();
                        let (r1, c1) = bounds.end();
                        let edge = stroke(2.0, ACCENT_INK);
                        if r == r0 {
                            painter.line_segment([strip.left_top(), strip.right_top()], edge);
                        }
                        if r == r1 {
                            painter.line_segment([strip.left_bottom(), strip.right_bottom()], edge);
                        }
                        if c == c0 {
                            painter.line_segment([strip.left_top(), strip.left_bottom()], edge);
                        }
                        if last_c >= c1 {
                            painter.line_segment([strip.right_top(), strip.right_bottom()], edge);
                        }
                    }
                    // Excel's fill handle: a small square on the
                    // selection's bottom-right corner. Press and drag to
                    // copy or extend a series; the crosshair says so.
                    if let Some(bounds) = range_rect(selected, p.range_end)
                        && (r, c) == bounds.end()
                    {
                        let src_bounds = (bounds.start(), bounds.end());
                        // A merged corner cell's handle sits on the merge's
                        // outer corner, like Excel's.
                        let corner = paint_rect.right_bottom();
                        let handle = egui::Rect::from_min_size(
                            corner - egui::vec2(6.0, 6.0),
                            egui::vec2(6.0, 6.0),
                        );
                        let on_handle = ui
                            .input(|i| i.pointer.interact_pos())
                            .is_some_and(|pos| handle.expand(3.0).contains(pos));
                        if on_handle {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                        }
                        painter.rect_filled(
                            handle,
                            1,
                            if on_handle || self.fill_drag.is_some() {
                                ACCENT_INK
                            } else {
                                ACCENT_BORDER
                            },
                        );
                        painter.rect_stroke(handle, 1, stroke(1.0, BG), egui::StrokeKind::Inside);
                        // Arm on the press event itself: egui classifies
                        // drag_started only after movement, by which time
                        // the pointer has left the handle.
                        if ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary))
                            && on_handle
                            && let Some(ed) = self.editor.as_mut()
                        {
                            ed.cell_edit = None;
                            self.fill_drag = Some(src_bounds);
                            self.fill_target = None;
                        }
                    }
                }
                let editing_here = self
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.cell_edit == Some((eff_r, eff_c)));
                if !(eff_r < p.freeze_rows && r >= p.freeze_rows) {
                    let text_rect = if eff_r < p.freeze_rows && last_r >= p.freeze_rows {
                        let h = p.offsets[p.freeze_rows] - p.offsets[eff_r];
                        egui::Rect::from_min_size(paint_rect.min, egui::vec2(width, h))
                    } else {
                        paint_rect
                    };
                    // The bounded preview replaces the file's cached result
                    // for display only; the stored formula is untouched.
                    let preview_value = if p.show_formulas {
                        None
                    } else {
                        p.calc.get(&(eff_r, eff_c)).map(|cached| {
                            gridloom_core::edit::GridValue::Formula {
                                src: String::new(),
                                cached: Some(cached.clone()),
                            }
                        })
                    };
                    let shown = preview_value.as_ref().unwrap_or(value);
                    let text = if editing_here {
                        String::new()
                    } else if p.show_formulas {
                        value.display_text()
                    } else {
                        gridloom_core::edit::format_value_text(shown, &fmt)
                    };
                    if editing_here || !text.is_empty() {
                        let font_size = (fmt.size.clamp(8.0, 20.0) * p.zoom).max(8.0);
                        let font = if fmt.bold {
                            font_bold(font_size)
                        } else if fmt.italic {
                            font_italic(font_size)
                        } else {
                            egui::FontId::proportional(font_size)
                        };
                        let text_color = cell_text_color(&fmt, shown, p.show_formulas);
                        let span_w = width;
                        let align = match fmt.align {
                            gridloom_core::edit::AlignH::Left => 0,
                            gridloom_core::edit::AlignH::Center => 1,
                            gridloom_core::edit::AlignH::Right => 2,
                            gridloom_core::edit::AlignH::General => match shown {
                                gridloom_core::edit::GridValue::Number(_) => 2,
                                gridloom_core::edit::GridValue::Bool(_) => 1,
                                gridloom_core::edit::GridValue::Formula {
                                    cached: Some(gridloom_core::edit::CachedValue::Number(_)),
                                    ..
                                } if !p.show_formulas => 2,
                                gridloom_core::edit::GridValue::Formula {
                                    cached: Some(gridloom_core::edit::CachedValue::Bool(_)),
                                    ..
                                } if !p.show_formulas => 1,
                                _ => 0,
                            },
                        };

                        if editing_here && (r < p.freeze_rows) == (eff_r < p.freeze_rows) {
                            // Draw after the pane's fills, including rows below the anchor.
                            // Only the pane owning the anchor hosts the editor, so a
                            // merge crossing the freeze split never builds it twice.
                            *overlay = Some(CellEditor {
                                rect: text_rect,
                                anchor: (eff_r, eff_c),
                                last_r,
                                font,
                                text_color,
                                wrap: fmt.wrap,
                                align: match align {
                                    1 => egui::Align::Center,
                                    2 => egui::Align::Max,
                                    _ => egui::Align::Min,
                                },
                            });
                        } else {
                            let clipped = painter.with_clip_rect(text_rect.intersect(strip));
                            if fmt.wrap {
                                let galley = clipped.layout(
                                    text.clone(),
                                    font.clone(),
                                    text_color,
                                    span_w - 12.0,
                                );
                                let x = match align {
                                    1 => (paint_rect.center().x - galley.size().x / 2.0)
                                        .max(paint_rect.left() + 4.0),
                                    2 => (paint_rect.left() + span_w - 6.0 - galley.size().x)
                                        .max(paint_rect.left() + 4.0),
                                    _ => paint_rect.left() + 4.0,
                                };
                                clipped.galley(
                                    egui::pos2(x, paint_rect.top() + 3.0),
                                    galley,
                                    text_color,
                                );
                            } else {
                                let galley =
                                    clipped.layout_no_wrap(text.clone(), font.clone(), text_color);
                                let w = galley.size().x.min(span_w - 8.0);
                                let x = match align {
                                    1 => paint_rect.center().x - w / 2.0,
                                    2 => paint_rect.left() + span_w - 6.0 - w,
                                    _ => paint_rect.left() + 4.0,
                                };
                                let y = text_rect.center().y;
                                clipped.galley(
                                    egui::pos2(x, y - galley.size().y / 2.0),
                                    galley,
                                    text_color,
                                );
                                if fmt.underline {
                                    clipped.line_segment(
                                        [
                                            egui::pos2(x, y + font_size * 0.38),
                                            egui::pos2(x + w, y + font_size * 0.38),
                                        ],
                                        stroke(1.0, text_color),
                                    );
                                }
                                if fmt.strike {
                                    clipped.line_segment(
                                        [egui::pos2(x, y), egui::pos2(x + w, y)],
                                        stroke(1.0, text_color),
                                    );
                                }
                            }
                        }
                    }
                }
                if is_jump {
                    response.scroll_to_me(None);
                    scrolled = true;
                }
                if response.double_clicked()
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.select_cell(eff_r, eff_c);
                    editor.cell_edit = Some((eff_r, eff_c));
                    editor.cell_edit_buffer = sheet.cell(eff_r, eff_c).edit_text();
                    editor.cell_edit_focus_pending = true;
                    editor.formula_buffer = sheet.cell(eff_r, eff_c).edit_text();
                } else if response.clicked()
                    && let Some(editor) = self.editor.as_mut()
                {
                    if shift {
                        editor.range_end = Some((r, c));
                    } else {
                        editor.select_cell(eff_r, eff_c);
                    }
                    editor.cell_edit = None;
                    editor.formula_buffer = sheet.cell(eff_r, eff_c).edit_text();
                    editor.formula_focus = false;
                }
                // Pressing sets the anchor (like Excel, on press not
                // release) and holding left click while sweeping extends
                // the range; a swept release is a drag, not a click, so
                // the range survives.
                if let Some(editor) = self.editor.as_mut() {
                    if self.fill_drag.is_some() {
                        // A fill drag is live: the pointer only moves the
                        // fill target; the selection stays frozen.
                        if ui.input(|i| i.pointer.primary_down())
                            && ui.input(|i| {
                                i.pointer
                                    .interact_pos()
                                    .is_some_and(|pos| response.rect.contains(pos))
                            })
                        {
                            self.fill_target = Some((r, c));
                        }
                    } else if response.drag_started_by(egui::PointerButton::Primary)
                        && editor.cell_edit.is_none()
                    {
                        editor.select_cell(eff_r, eff_c);
                    } else if editor.selected.is_some()
                        && editor.cell_edit.is_none()
                        && ui.input(|i| {
                            i.pointer.primary_down() && i.pointer.is_decidedly_dragging()
                        })
                        && ui.input(|i| {
                            i.pointer
                                .interact_pos()
                                .is_some_and(|pos| response.rect.contains(pos))
                        })
                    {
                        editor.range_end = Some((r, c));
                    }
                }
            }
            ui.painter().line_segment(
                [head_rect.left_bottom(), head_rect.right_bottom()],
                stroke(1.0, STROKE),
            );
        });
        scrolled
    }

    fn draw_editor(&mut self, ui: &mut egui::Ui) {
        let Some(state) = self.editor.clone() else {
            self.screen = Screen::Workspace;
            return;
        };

        ui.spacing_mut().item_spacing.y = 3.0;
        // Keep the save action visible on narrow windows.
        ui.horizontal(|ui| {
            if button_icon(ui, "Back", Btn::Secondary, Glyph::ChevronLeft, 0.0).clicked() {
                if state.dirty {
                    self.discard_editor_confirm = true;
                } else {
                    self.editor = None;
                    self.library_open = true;
                    self.screen = Screen::Workspace;
                }
            }
            elided_label(
                ui,
                &state.file_name,
                font_strong(13.0),
                TEXT,
                (ui.available_width() * 0.35).clamp(70.0, 320.0),
            )
            .on_hover_text(format!(
                "{} Source file: {}",
                if state.is_xlsm {
                    "Macro-enabled workbook. Copies are saved as .xlsx and carry values, formulas, and basic formatting; macros, charts, images, conditional formatting, and data validation are not carried over. The source file is never modified."
                } else {
                    "Copies keep values, formulas, and basic formatting; charts, images, macros, conditional formatting, and data validation are not carried over. The source file is never modified."
                },
                state.relative_path
            ));
            // Quick Access undo/redo, the way Excel keeps them top-left.
            // Compact widths skip these text buttons; the ribbon's
            // Clipboard group carries Undo/Redo instead.
            let toolbar_compact = ui.available_width() < 540.0;
            if !toolbar_compact {
                let undo_resp = button_impl(
                    ui,
                    "Undo",
                    Btn::Quiet,
                    0.0,
                    !state.undo_stack.is_empty(),
                    Some(Glyph::Undo),
                );
                if undo_resp.clicked()
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.undo();
                }
                let redo_resp = button_impl(
                    ui,
                    "Redo",
                    Btn::Quiet,
                    0.0,
                    !state.redo_stack.is_empty(),
                    Some(Glyph::Redo),
                );
                if redo_resp.clicked()
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.redo();
                }
            }
            if state.dirty && !toolbar_compact {
                status_dot(ui, WARNING_TEXT, 4.0);
                ui.label(egui::RichText::new("edited").size(10.0).color(WARNING_TEXT));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save_clicked = button_icon(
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
                .clicked();
                if !state.dirty && !toolbar_compact && let Some(saved) = &state.saved_copy_name {
                    elided_label(ui, &format!("Saved {saved}"), font_strong(11.0), ACCENT_INK, ui.available_width().min(240.0));
                }
                if save_clicked || state.pending_save {
                    if let Some(editor) = self.editor.as_mut() {
                        editor.pending_save = false;
                    }
                    let default_name = copy_file_name(&state.relative_path, "- copy");
                    if let Some(dest) = save_dialog(&default_name) {
                        if dest.exists() {
                            self.overwrite_confirm = Some(OverwriteConfirm::SaveCopy {
                                dest,
                                project_id: state.project_id,
                                relative_path: state.relative_path.clone(),
                                grid: (*state.grid).clone(),
                            });
                        } else {
                            self.perform_save_copy(
                                state.project_id,
                                &state.relative_path,
                                &state.grid,
                                dest,
                                false,
                            );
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
                    editor.replace_open = false;
                }
            });
            // Replace row (Ctrl+H): text values only, never formula
            // sources, so a replace can never rewrite a formula's logic.
            if state.replace_open {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Replace with")
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                    ui.add(
                        egui::TextEdit::singleline(
                            &mut self.editor.as_mut().expect("editor").replace_buffer,
                        )
                        .desired_width(180.0)
                        .hint_text("Replacement text"),
                    );
                    let do_replace = |app: &mut GridLoomApp, all: bool| {
                        let mut count = 0usize;
                        if let Some(ed) = app.editor.as_mut() {
                            let query = ed.find_buffer.trim().to_string();
                            let replacement = ed.replace_buffer.clone();
                            if !query.is_empty() {
                                ed.begin_mutation();
                                let sheet_idx = ed.sheet.min(ed.grid.sheets.len() - 1);
                                let sheet = &mut Arc::make_mut(&mut ed.grid).sheets[sheet_idx];
                                for row in sheet.rows.iter_mut() {
                                    for value in row.iter_mut() {
                                        if let gridloom_core::edit::GridValue::Text(text) = value
                                            && text.to_lowercase().contains(&query.to_lowercase())
                                        {
                                            *text =
                                                text.replace(query.as_str(), replacement.as_str());
                                            count += 1;
                                            if !all {
                                                break;
                                            }
                                        }
                                    }
                                    if !all && count > 0 {
                                        break;
                                    }
                                }
                                if count > 0 {
                                    ed.dirty = true;
                                    ed.find_matches.clear();
                                }
                            }
                        }
                        if count > 0 {
                            app.push_toast(
                                format!(
                                    "{} cell{} updated",
                                    format_count_usize(count),
                                    if count == 1 { "" } else { "s" }
                                ),
                                Tone::Ok,
                            );
                        } else {
                            app.push_toast("No matching text cells to replace.", Tone::Error);
                        }
                    };
                    if button(ui, "Replace", Btn::Secondary).clicked() {
                        do_replace(self, false);
                    }
                    if button(ui, "Replace All", Btn::Secondary).clicked() {
                        do_replace(self, true);
                    }
                    ui.label(
                        egui::RichText::new("Text values only; formulas are never rewritten.")
                            .size(10.0)
                            .color(TEXT_SOFT),
                    );
                });
            }
        }

        self.draw_ribbon(ui);
        ui.add_space(4.0);

        // Sheet tabs: the strip scrolls, the add button and the large-range
        // notice stay outside it so neither can crowd the worksheet.
        ui.horizontal(|ui| {
        egui::ScrollArea::horizontal()
            .auto_shrink([true, true])
            .max_width(ui.available_width() - 40.0)
            .id_salt("sheet-tabs")
            .show(ui, |ui| {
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
                        // The live buffer, not the frame-start clone: the
                        // TextEdit writes into the editor directly.
                        let name = self
                            .editor
                            .as_ref()
                            .map(|e| e.rename_buffer.trim().to_string())
                            .unwrap_or_default();
                        let duplicate = self
                            .editor
                            .as_ref()
                            .map(|e| {
                                e.grid
                                    .sheets
                                    .iter()
                                    .enumerate()
                                    .any(|(i, s)| i != index && s.name == name)
                            })
                            .unwrap_or(false);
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
                                Arc::make_mut(&mut editor.grid).sheets[index].name = name;
                                editor.dirty = true;
                            }
                            editor.renaming_sheet = None;
                        }
                    }
                    continue;
                }
                // The tab owns its close mark: the X sits inside the chip's
                // right edge, so closing never adds a stray element beside
                // the tab row.
                let closable = selected && state.grid.sheets.len() > 1;
                let tab_w = {
                    let galley = ui.painter().layout_no_wrap(
                        sheet.name.clone(),
                        egui::FontId::proportional(11.0),
                        TEXT,
                    );
                    galley.size().x + 22.0 + if closable { 16.0 } else { 0.0 }
                };
                let (tab_rect, tab_response) = ui.allocate_exact_size(
                    egui::vec2(tab_w, 24.0),
                    egui::Sense::click(),
                );
                let painter = ui.painter();
                let hover_t = ui
                    .ctx()
                    .animate_bool_with_time(
                        tab_response.id.with("tabhover"),
                        tab_response.hovered(),
                        0.10,
                    );
                let tab_fill = if selected {
                    ACCENT_SOFT
                } else {
                    mix(BG_CARD, BG_RAISED, hover_t)
                };
                painter.rect_filled(tab_rect, 6, tab_fill);
                if selected {
                    painter.rect_stroke(
                        tab_rect,
                        6,
                        stroke(1.0, ACCENT_BORDER),
                        egui::StrokeKind::Inside,
                    );
                }
                painter.text(
                    egui::pos2(
                        tab_rect.left() + 11.0,
                        tab_rect.center().y,
                    ),
                    egui::Align2::LEFT_CENTER,
                    &sheet.name,
                    egui::FontId::proportional(11.0),
                    if selected { ACCENT_INK } else { TEXT },
                );
                if tab_response.double_clicked()
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.renaming_sheet = Some(index);
                    editor.rename_buffer = sheet.name.clone();
                }
                if tab_response.clicked()
                    && let Some(editor) = self.editor.as_mut() {
                        editor.sheet = index;
                        editor.select_cell(0, 0);
                        editor.find_matches.clear();
                        // Navigating away disarms a pending removal.
                        editor.remove_sheet_confirm = None;
                    }
                // Close mark inside the tab's right edge: arming turns it
                // red, a second click within it removes the sheet.
                if closable {
                    let armed = state.remove_sheet_confirm == Some(index);
                    let x_rect = egui::Rect::from_center_size(
                        egui::pos2(tab_rect.right() - 9.0, tab_rect.center().y),
                        egui::vec2(16.0, 16.0),
                    );
                    let x_resp = ui.interact(
                        x_rect,
                        tab_response.id.with("tabclose"),
                        egui::Sense::click(),
                    );
                    let x_hover = x_resp.hovered() || armed;
                    painter.rect_filled(
                        x_rect,
                        4,
                        if armed {
                            DANGER_BG
                        } else if x_hover {
                            BG_RAISED
                        } else {
                            egui::Color32::TRANSPARENT
                        },
                    );
                    draw_icon(
                        painter,
                        x_rect.shrink(3.5),
                        Glyph::X,
                        if armed { DANGER_TEXT } else { TEXT_DIM },
                        BG,
                    );
                    if x_resp.clicked() {
                        if let Some(editor) = self.editor.as_mut() {
                            if armed || sheet.rows.is_empty() {
                                editor.begin_mutation();
                                Arc::make_mut(&mut editor.grid).sheets.remove(index);
                                editor.sheet = index.saturating_sub(1);
                                editor.select_cell(0, 0);
                                editor.find_matches.clear();
                                editor.dirty = true;
                                // A stale arm would pre-arm the next sheet's close mark.
                                editor.remove_sheet_confirm = None;
                            } else {
                                editor.remove_sheet_confirm = Some(index);
                            }
                        }
                        continue;
                    }
                }
            }
        });
        // Add-sheet sits right after the tabs: the scroll hugs its content
        // and is capped at the row width, so the + never leaves the tabs.
        if button_icon(ui, "", Btn::Quiet, Glyph::Plus, 0.0)
            .on_hover_text("Add sheet")
            .clicked()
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
            Arc::make_mut(&mut editor.grid).sheets.push(egui_grid_sheet(&name));
            editor.sheet = editor.grid.sheets.len() - 1;
            editor.select_cell(0, 0);
            editor.find_matches.clear();
            editor.dirty = true;
        }
        if state.grid.truncated {
            ui.label(
                egui::RichText::new("Large range truncated")
                    .size(10.0)
                    .color(WARNING_TEXT),
            )
            .on_hover_text(
                "Only the first rows and columns are in this grid, and copies keep only this range.",
            );
        }
        });

        // Formula bar: selected address + edit buffer.
        // Set when a Tab just completed a formula suggestion (read below —
        // it must outlive this closure to suppress the grid navigation).
        let mut tab_accepted = false;
        ui.horizontal(|ui| {
            let address = state
                .selected
                .map(|(r, c)| format!("{}{}", column_letter(c), r + 1))
                .unwrap_or_else(|| "\u{2013}".to_string());
            // Name Box: type a reference (B2 or A1:D5) and Enter to go
            // there, the way Excel's Name Box works.
            let name_resp = {
                let Some(editor) = self.editor.as_mut() else {
                    return;
                };
                ui.add(
                    egui::TextEdit::singleline(&mut editor.name_box_buffer)
                        .desired_width(86.0)
                        .font(font_mono(12.0))
                        .hint_text("Name Box"),
                )
            };
            if (name_resp.has_focus() || name_resp.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                tab_accepted = true;
                if let Some(editor) = self.editor.as_mut()
                    && let Some((r0, c0, r1, c1)) = parse_a1_range(&editor.name_box_buffer)
                {
                    editor.select_cell(r0, c0);
                    if (r0, c0) != (r1, c1) {
                        editor.range_end = Some((r1, c1));
                    }
                    editor.find_scroll_pending = true;
                    name_resp.surrender_focus();
                } else {
                    self.push_toast("Enter a cell or range within A1:BL500.", Tone::Error);
                    name_resp.request_focus();
                }
            } else if !name_resp.has_focus()
                && let Some(editor) = self.editor.as_mut()
            {
                editor.name_box_buffer = address.clone();
            }
            ui.label(
                egui::RichText::new("fx")
                    .font(font_italic(13.0))
                    .color(TEXT_SOFT),
            );
            let buffer_response = {
                let Some(editor) = self.editor.as_mut() else {
                    return;
                };
                ui.add(
                    egui::TextEdit::singleline(&mut editor.formula_buffer)
                        .desired_width((ui.available_width() - 8.0).max(30.0))
                        .hint_text("Value or formula"),
                )
            };
            // Tab is read before the TextEdit: egui consumes it for focus
            // traversal when the buffer has focus.
            let tab_pressed = ui.input(|i| i.key_pressed(egui::Key::Tab));
            // Suggestion state is needed BEFORE the commit check: egui
            // finishes Tab focus traversal before this frame runs, so a Tab
            // arrives as lost_focus and must accept the suggestion instead
            // of committing the partial formula into the cell.
            let buffer_engaged = buffer_response.has_focus() || buffer_response.lost_focus();
            let partial = if buffer_engaged {
                trailing_partial_function(&state.formula_buffer)
            } else {
                String::new()
            };
            let matches = if partial.is_empty() {
                Vec::new()
            } else {
                formula_suggestions(&partial, 6)
            };
            let tab_accept = tab_pressed && buffer_engaged && !matches.is_empty();
            if tab_accept && let Some(editor) = self.editor.as_mut() {
                accept_formula_suggestion(&mut editor.formula_buffer, matches[0]);
                editor.formula_focus = true;
                tab_accepted = true;
            }
            let committed = (buffer_response.lost_focus() && !state.formula_focus && !tab_accept)
                || (buffer_response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if committed
                && let (Some((r, c)), Some(editor)) = (state.selected, self.editor.as_mut())
            {
                let current = editor.grid.sheets[editor.sheet].cell(r, c).edit_text();
                if editor.formula_buffer.trim() != current.trim() {
                    editor.begin_mutation();
                    let value =
                        gridloom_core::edit::GridValue::parse_edit_text(&editor.formula_buffer);
                    let sheet = editor.active_sheet_mut();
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
            if state.formula_focus {
                buffer_response.request_focus();
                if let Some(editor) = self.editor.as_mut() {
                    editor.formula_focus = false;
                }
            }
            // Formula suggestions: while the buffer is focused and holds a
            // trailing partial function name, list the catalog matches;
            // Tab accepts (handled above), a click accepts here.
            let open_fn = innermost_open_function(&state.formula_buffer);
            if buffer_response.has_focus() && (!matches.is_empty() || open_fn.is_some()) {
                let top_about = matches
                    .first()
                    .and_then(|top| {
                        FORMULA_CATALOG
                            .iter()
                            .find(|(n, _, _)| n == top)
                            .map(|(_, _, a)| *a)
                    })
                    .unwrap_or("");
                let mut accepted: Option<&'static str> = None;
                egui::Area::new(egui::Id::new("formula-suggestions"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(egui::pos2(
                        buffer_response.rect.left(),
                        buffer_response.rect.bottom() + 4.0,
                    ))
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_min_width(260.0);
                            // Argument guide: the function being typed,
                            // with its full signature, stays pinned first.
                            if let Some(open) = &open_fn
                                && let Some((sig, about)) = FORMULA_CATALOG
                                    .iter()
                                    .find(|(n, _, _)| n == open)
                                    .map(|(_, s, a)| (*s, *a))
                            {
                                ui.label(
                                    egui::RichText::new(format!("{open}{sig}"))
                                        .size(11.0)
                                        .strong(),
                                );
                                ui.label(egui::RichText::new(about).size(10.0).color(TEXT_DIM));
                                ui.separator();
                            }
                            for name in &matches {
                                let sig = FORMULA_CATALOG
                                    .iter()
                                    .find(|(n, _, _)| n == name)
                                    .map(|(_, s, _)| *s)
                                    .unwrap_or("");
                                ui.horizontal(|ui| {
                                    if ui
                                        .button(egui::RichText::new(*name).size(11.0).strong())
                                        .clicked()
                                    {
                                        accepted = Some(name);
                                    }
                                    ui.label(egui::RichText::new(sig).size(10.0).color(TEXT_DIM));
                                });
                            }
                            ui.separator();
                            ui.label(egui::RichText::new(top_about).size(10.0).color(TEXT_SOFT));
                        });
                    });
                if let Some(name) = accepted
                    && let Some(editor) = self.editor.as_mut()
                {
                    accept_formula_suggestion(&mut editor.formula_buffer, name);
                    editor.formula_focus = true;
                }
            }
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

        // Undo/redo while no text field holds focus. tab_accepted keeps the
        // grid navigation out of the frame where a Tab just completed a
        // formula suggestion — egui already moved focus by the time this
        // runs, so the memory check alone would still see "no text field".
        let text_focus = state.cell_edit.is_some()
            || self.overwrite_confirm.is_some()
            || self.discard_editor_confirm
            || self.show_help
            || self.show_about
            || self.show_create_form
            || self.delete_target.is_some()
            || egui::Popup::is_any_open(ui.ctx())
            || ui.memory(|m| m.focused().is_some())
            || std::mem::take(&mut tab_accepted);
        if !text_focus {
            let z_action = ui.input(|i| {
                if i.modifiers.command && i.key_pressed(egui::Key::Z) {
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
            && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Y))
            && let Some(editor) = self.editor.as_mut()
        {
            editor.redo();
        }

        // Extended Excel keyboard model while the grid owns focus:
        // clipboard, clear, select-all, format toggles, Tab commit-and-
        // move, Shift/Ctrl navigation, Home/End, and page moves.
        if !text_focus {
            let keys = ui.input(|i| {
                (
                    i.modifiers.command && i.key_pressed(egui::Key::S),
                    i.modifiers.command && i.key_pressed(egui::Key::F),
                    i.modifiers.command && i.key_pressed(egui::Key::H),
                    i.modifiers.command && i.key_pressed(egui::Key::C),
                    i.modifiers.command && i.key_pressed(egui::Key::X),
                    i.modifiers.command && i.key_pressed(egui::Key::V),
                    i.modifiers.command && i.key_pressed(egui::Key::A),
                    i.modifiers.command && i.key_pressed(egui::Key::B),
                    i.modifiers.command && i.key_pressed(egui::Key::I),
                    i.modifiers.command && i.key_pressed(egui::Key::U),
                    i.modifiers.alt && i.key_pressed(egui::Key::Equals),
                    i.key_pressed(egui::Key::Delete),
                    i.key_pressed(egui::Key::F2),
                )
            });
            let (
                ctrl_s,
                ctrl_f,
                ctrl_h,
                ctrl_c,
                ctrl_x,
                ctrl_v,
                ctrl_a,
                ctrl_b,
                ctrl_i,
                ctrl_u,
                alt_eq,
                delete_key,
                f2_key,
            ) = keys;
            if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::D)) {
                self.ribbon_fill(true);
            }
            if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::R)) {
                self.ribbon_fill(false);
            }
            if ctrl_s && let Some(ed) = self.editor.as_mut() {
                ed.pending_save = true;
            }
            if ctrl_f && let Some(ed) = self.editor.as_mut() {
                ed.find_open = !ed.find_open;
                ed.find_focus_pending = ed.find_open;
            }
            if ctrl_h && let Some(ed) = self.editor.as_mut() {
                ed.find_open = true;
                ed.replace_open = true;
                ed.find_focus_pending = true;
            }
            if ctrl_c {
                self.ribbon_copy(false);
            }
            if ctrl_x {
                self.ribbon_copy(true);
            }
            if ctrl_v {
                self.ribbon_paste();
            }
            if ctrl_a && let Some(ed) = self.editor.as_mut() {
                let sheet = ed.active_sheet();
                let rows_extent = sheet.rows.len().max(40);
                let cols_extent = sheet
                    .rows
                    .iter()
                    .map(|r| r.len())
                    .max()
                    .unwrap_or(0)
                    .max(16);
                let (r0, c0, r1, c1) =
                    sheet
                        .used_range()
                        .unwrap_or((0, 0, rows_extent - 1, cols_extent - 1));
                ed.selected = Some((r0, c0));
                ed.range_end = Some((r1, c1));
                ed.formula_buffer = ed.active_sheet().cell(r0, c0).edit_text();
            }
            if ctrl_b && let Some(ed) = self.editor.as_mut() {
                ed.patch_selection_format(|f| gridloom_core::edit::CellFormat {
                    bold: !f.bold,
                    ..f.clone()
                });
            }
            if ctrl_i && let Some(ed) = self.editor.as_mut() {
                ed.patch_selection_format(|f| gridloom_core::edit::CellFormat {
                    italic: !f.italic,
                    ..f.clone()
                });
            }
            if ctrl_u && let Some(ed) = self.editor.as_mut() {
                ed.patch_selection_format(|f| gridloom_core::edit::CellFormat {
                    underline: !f.underline,
                    ..f.clone()
                });
            }
            if alt_eq && let Some(ed) = self.editor.as_mut() {
                ed.autosum();
            }
            if delete_key {
                self.ribbon_clear(gridloom_core::edit::ClearMode::Contents);
            }
            if let Some(ed) = self.editor.as_mut() {
                let typed: String = ui.input(|i| {
                    i.events
                        .iter()
                        .filter_map(|event| match event {
                            egui::Event::Text(text)
                                if !i.modifiers.command && !text.contains(['\n', '\r', '\t']) =>
                            {
                                Some(text.as_str())
                            }
                            _ => None,
                        })
                        .collect()
                });
                if let Some((r, c)) = state.selected
                    && (f2_key || !typed.is_empty())
                {
                    ed.select_cell(r, c);
                    ed.cell_edit = ed.selected;
                    ed.cell_edit_buffer = if f2_key {
                        ed.formula_buffer.clone()
                    } else {
                        typed
                    };
                    ed.cell_edit_focus_pending = true;
                    ed.find_scroll_pending = true;
                } else {
                    ui.input(|i| ed.navigate(i));
                }
            }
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
        let extent = state.range_end.into_iter().chain(state.selected);
        let rows = sheet
            .rows
            .len()
            .max(MIN_ROWS)
            .max(sheet.row_heights.keys().map(|r| r + 1).max().unwrap_or(0))
            .max(extent.clone().map(|(r, _)| r + 1).max().unwrap_or(0))
            .max(sheet.merges.iter().map(|m| m.2 + 1).max().unwrap_or(0));
        let cols = sheet
            .rows
            .iter()
            .map(|r| r.len())
            .max()
            .unwrap_or(0)
            .max(1)
            .max(MIN_COLS)
            .max(extent.map(|(_, c)| c + 1).max().unwrap_or(0))
            .max(sheet.merges.iter().map(|m| m.3 + 1).max().unwrap_or(0))
            .max(sheet.col_widths.keys().map(|c| c + 1).max().unwrap_or(0));
        let compact_w = ui.ctx().input(|i| i.content_rect().width()) < 760.0;
        let zoom = state.zoom.clamp(0.5, 2.0);
        let scale = ui.ctx().pixels_per_point();
        let default_height = if compact_w { 30.0 } else { 22.0 };
        // Column widths: content-sized by default, explicit overrides
        // from drags/auto-fit when present, zero when hidden.
        let snapshot = Arc::downgrade(&state.grid);
        if !self
            .column_cache
            .as_ref()
            .is_some_and(|(grid, sheet_id, widths)| {
                grid.ptr_eq(&snapshot) && *sheet_id == state.sheet && widths.len() == cols
            })
        {
            let widths: Vec<f32> = (0..cols)
                .map(|c| {
                    if sheet.hidden_cols.contains(&c) {
                        return 0.0;
                    }
                    if let Some(w) = sheet.col_widths.get(&c) {
                        return (w * 7.0 + 10.0).clamp(28.0, 600.0);
                    }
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
            self.column_cache = Some((snapshot, state.sheet, widths));
        }
        let widths: Vec<_> = self
            .column_cache
            .as_ref()
            .unwrap()
            .2
            .iter()
            .map(|width| (width * zoom * scale).round() / scale)
            .collect();
        let freeze_rows = sheet.freeze_rows.min(rows);
        let mut offsets = vec![0.0; rows + 1];
        for r in 0..rows {
            let height = sheet
                .row_heights
                .get(&r)
                .map_or(default_height, |pt| pt * 4.0 / 3.0);
            offsets[r + 1] = offsets[r]
                + if sheet.hidden_rows.contains(&r) {
                    0.0
                } else {
                    (height * zoom * scale).round().max(1.0) / scale
                };
        }
        // Fill handle release: apply what the drag outlined.
        if self.fill_drag.is_some() && ui.input(|i| i.pointer.any_released()) {
            let drag = self.fill_drag.take();
            let target = self.fill_target.take();
            let ctrl = ui.input(|i| i.modifiers.command);
            if let (Some(drag), Some(target)) = (drag, target) {
                self.apply_fill(drag, target, ctrl);
            }
        }
        let calc = self.calc_preview(&state.grid, state.sheet);
        let row_params = EditorRowPaint {
            offsets: &offsets,
            sheet,
            widths: &widths,
            cols,
            row_w: 40.0,
            calc: &calc,
            selected: state.selected,
            range_end: state.range_end,
            freeze_rows: sheet.freeze_rows.min(rows),
            show_formulas: editor_show_formulas,
            show_gridlines: state.show_gridlines,
            find_active,
            find_set: &find_set,
            find_scroll_pending: state.find_scroll_pending,
            zoom,
        };
        let selected = state.selected;
        egui::ScrollArea::both()
            .auto_shrink(false)
            .id_salt("editor-grid")
            .show(ui, |ui| {
                // Flush grid: egui's default item spacing would offset rows
                // (show_rows positions rows at cell_h + spacing.y) and
                // columns (pitch = width + spacing.x) away from the painted
                // cell rects, so merged regions sliced per row showed gaps
                // and misaligned widths. A sheet is a flush lattice.
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.spacing_mut().interact_size.y = 20.0;
                let header_h = 20.0;
                let row_w = 40.0;
                // Column headers: click selects the column, the right
                // edge resizes it (grip + resize cursor + readout),
                // double-click auto-fits it. The selected cell's column
                // lights up.
                let sel_col = selected.map(|(_, c)| c);
                let range_cols =
                    range_rect(state.selected, state.range_end).map(|b| b.start().1..=b.end().1);
                ui.horizontal(|ui| {
                    ui.allocate_exact_size(egui::vec2(row_w, header_h), egui::Sense::hover());
                    for (c, width) in widths.iter().enumerate() {
                        let label = column_letter(c);
                        let active = sel_col == Some(c)
                            || range_cols.as_ref().is_some_and(|r| r.contains(&c));
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(*width, header_h),
                            egui::Sense::click_and_drag(),
                        );
                        if active {
                            ui.painter().rect_filled(rect, 0, ACCENT_SOFT);
                        }
                        if *width > 10.0 {
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                label,
                                egui::FontId::proportional(10.0),
                                if active { ACCENT_INK } else { TEXT_SOFT },
                            );
                        }
                        // Resize affordance: the right edge of the header.
                        // The rest selects the column; the edge resizes
                        // it, with a resize cursor, a lit grip and a
                        // live readout.
                        let pointer = ui.input(|i| i.pointer.interact_pos());
                        let on_resize_edge = *width > HEADER_RESIZE_ZONE + 2.0
                            && pointer.is_some_and(|pos| {
                                pos.y >= rect.top()
                                    && pos.y <= rect.bottom()
                                    && pos.x > rect.right() - HEADER_RESIZE_ZONE
                                    && pos.x <= rect.right()
                            });
                        // Classify by the press origin (see the row header):
                        // the pointer leaves the edge zone before egui
                        // decides the drag has started.
                        let pressed_on_edge =
                            ui.input(|i| i.pointer.press_origin()).is_some_and(|pos| {
                                pos.y >= rect.top()
                                    && pos.y <= rect.bottom()
                                    && pos.x > rect.right() - HEADER_RESIZE_ZONE
                                    && pos.x <= rect.right()
                            });
                        if resp.drag_started() && pressed_on_edge {
                            self.col_resize_drag = Some(c);
                            if let Some(ed) = self.editor.as_mut() {
                                ed.begin_mutation();
                            }
                        } else if resp.drag_started()
                            && let Some(ed) = self.editor.as_mut()
                        {
                            ed.selected = Some((0, c));
                            ed.range_end = Some((rows.saturating_sub(1), c));
                            ed.cell_edit = None;
                            ed.formula_buffer = ed.active_sheet().cell(0, c).edit_text();
                        }
                        if resp.drag_stopped() && self.col_resize_drag == Some(c) {
                            self.col_resize_drag = None;
                        }
                        let resizing_this = self.col_resize_drag == Some(c);
                        if on_resize_edge || resizing_this {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
                        }
                        {
                            let painter = ui.painter();
                            painter.line_segment(
                                [rect.right_top(), rect.right_bottom()],
                                stroke(1.0, STROKE_STRONG),
                            );
                            if on_resize_edge || resizing_this {
                                let x = rect.right() - 1.0;
                                painter.line_segment(
                                    [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                                    stroke(2.0, ACCENT_INK),
                                );
                                let grip_x = rect.right() - 4.0;
                                painter.line_segment(
                                    [
                                        egui::pos2(grip_x, rect.center().y - 5.0),
                                        egui::pos2(grip_x, rect.center().y + 5.0),
                                    ],
                                    stroke(2.0, ACCENT_INK),
                                );
                            }
                        }
                        if resizing_this && resp.dragged() {
                            let delta = resp.drag_delta().x;
                            if delta != 0.0
                                && let Some(ed) = self.editor.as_mut()
                            {
                                let cur = widths[c];
                                let units = (((cur + delta) / zoom) - 10.0) / 7.0;
                                let units = units.clamp(2.0, 80.0);
                                ed.active_sheet_mut().col_widths.insert(c, units);
                                ed.dirty = true;
                                if let Some(pos) = pointer {
                                    draw_size_readout(
                                        ui.ctx(),
                                        pos,
                                        &format!("{units:.2}"),
                                    );
                                }
                            }
                        } else if self.header_double_clicked(ui, 0x2000 + c as u64, &resp) {
                            if let Some(ed) = self.editor.as_mut() {
                                ed.begin_mutation();
                                let sh = ed.active_sheet_mut();
                                let longest = (0..sh.rows.len())
                                    .filter_map(|r| sh.rows.get(r).and_then(|row| row.get(c)))
                                    .map(|v| v.value_text().len())
                                    .max()
                                    .unwrap_or(0);
                                let units = ((longest as f32 * 6.2 + 22.0) / 7.0).clamp(9.0, 60.0);
                                sh.col_widths.insert(c, units);
                                ed.dirty = true;
                            }
                        } else if resp.clicked()
                            && let Some(ed) = self.editor.as_mut()
                        {
                            ed.selected = Some((0, c));
                            ed.range_end = Some((rows.saturating_sub(1), c));
                            ed.cell_edit = None;
                            ed.formula_buffer = ed.active_sheet().cell(0, c).edit_text();
                        }
                        resp.on_hover_text(if on_resize_edge || resizing_this {
                            format!(
                                "Column {}. Drag the right edge to resize; double-click to auto-fit.",
                                column_letter(c)
                            )
                        } else {
                            format!(
                                "Column {}. Click to select; double-click to auto-fit.",
                                column_letter(c)
                            )
                        });
                    }
                });
                let mut overlay = None;
                for r in 0..freeze_rows {
                    if offsets[r+1] > offsets[r] {
                        find_scroll_done |= self.paint_editor_row(ui, &row_params, r, &mut overlay);
                    }
                }
                if let (Some(edit), Some(ed)) = (overlay.take(), self.editor.as_mut()) {
                    edit.show(ui, ed);
                }
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .id_salt("editor-grid-rows")
                    .show_viewport(ui, |ui, viewport| {
                        let base = offsets[freeze_rows];
                        let origin = ui.max_rect().min;
                        ui.set_height(offsets[rows] - base);
                        let first = offsets.partition_point(|y| *y <= viewport.top() + base)
                            .saturating_sub(1).max(freeze_rows);
                        let end = offsets.partition_point(|y| *y < viewport.bottom() + base).min(rows);
                        if state.find_scroll_pending
                            && let Some((row, col)) = state.selected
                            && row >= freeze_rows && row < rows && col < cols
                            && !(first..end).contains(&row)
                        {
                            let x = row_w + widths[..col].iter().sum::<f32>();
                            let target = egui::Rect::from_min_size(
                                origin + egui::vec2(x, offsets[row] - base),
                                egui::vec2(widths[col], offsets[row+1] - offsets[row]),
                            );
                            ui.scroll_to_rect(target, None);
                            find_scroll_done = true;
                        }
                        ui.add_space(offsets[first] - base);
                        for r in first..end {
                            if offsets[r+1] > offsets[r] {
                                ui.push_id(r, |ui| {
                                    find_scroll_done |= self.paint_editor_row(ui, &row_params, r, &mut overlay);
                                });
                            }
                        }
                        if let (Some(edit), Some(ed)) = (overlay.take(), self.editor.as_mut()) {
                            edit.show(ui, ed);
                        }
                    });
            });
        if find_scroll_done && let Some(editor) = self.editor.as_mut() {
            editor.find_scroll_pending = false;
        }
    }

    /// The spreadsheet status bar: selection statistics on the left, sheet
    /// identity and zoom on the right. Lives in its own bottom panel so it
    /// can never be pushed off the window by the grid scroll.
    fn draw_editor_status(&mut self, ui: &mut egui::Ui) {
        let Some(state) = self.editor.clone() else {
            return;
        };
        // Status bar: Excel-style selection statistics on the left,
        // sheet identity and zoom on the right.
        let stats_range = range_rect(state.selected, state.range_end);
        let mut line = String::new();
        if let Some(bounds) = &stats_range {
            let (r0, c0) = bounds.start();
            let (r1, c1) = bounds.end();
            line.push_str(&a1_of(r0, c0));
            if (r0, c0) != (r1, c1) {
                line.push_str(&format!(":{}", a1_of(r1, c1)));
            }
            let sheet_stats =
                &state.grid.sheets[state.sheet.min(state.grid.sheets.len().saturating_sub(1))];
            let calc = self.calc_preview(&state.grid, state.sheet);
            let mut sum = 0.0f64;
            let mut numeric = 0usize;
            let mut count_all = 0usize;
            let mut min_v: Option<f64> = None;
            let mut max_v: Option<f64> = None;
            for r in r0..=r1.min(sheet_stats.rows.len().saturating_sub(1)) {
                for c in c0..=c1 {
                    let Some(row) = sheet_stats.rows.get(r) else {
                        continue;
                    };
                    let Some(value) = row.get(c) else {
                        continue;
                    };
                    if *value != gridloom_core::edit::GridValue::Empty {
                        count_all += 1;
                    }
                    let number = match calc.get(&(r, c)) {
                        Some(gridloom_core::edit::CachedValue::Number(n)) => Some(*n),
                        Some(_) => None,
                        None => match value {
                            gridloom_core::edit::GridValue::Number(n) => Some(*n),
                            gridloom_core::edit::GridValue::Formula {
                                cached: Some(gridloom_core::edit::CachedValue::Number(n)),
                                ..
                            } => Some(*n),
                            _ => None,
                        },
                    };
                    if let Some(n) = number {
                        sum += n;
                        numeric += 1;
                        min_v = Some(min_v.map_or(n, |m: f64| m.min(n)));
                        max_v = Some(max_v.map_or(n, |m: f64| m.max(n)));
                    }
                }
            }
            if numeric > 0 && bounds.start() != bounds.end() {
                line.push_str(&format!(
                    "  \u{00b7}  Sum {}  \u{00b7}  Average {}  \u{00b7}  Min {}  \u{00b7}  Max {}  \u{00b7}  Numeric count {}",
                    format_number(sum),
                    format_number(sum / numeric as f64),
                    format_number(min_v.unwrap_or(0.0)),
                    format_number(max_v.unwrap_or(0.0)),
                    format_count_usize(numeric)
                ));
            } else if count_all > 0 && bounds.start() != bounds.end() {
                line.push_str(&format!(
                    "  \u{00b7}  {} cell{}",
                    format_count_usize(count_all),
                    if count_all == 1 { "" } else { "s" }
                ));
            }
        } else {
            line.push_str("Ready");
        }
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let room = ui.available_width();
            let reserve = if room >= 640.0 { 300.0 } else { 140.0 };
            elided_label(
                ui,
                &line,
                font_mono(11.0),
                TEXT_SOFT,
                (room - reserve).max(32.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ribbon_button(ui, "+", false).clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.zoom = (ed.zoom + 0.1).clamp(0.5, 2.0);
                }
                if ribbon_button(
                    ui,
                    &format!("{}%", (state.zoom * 100.0).round() as i32),
                    false,
                )
                .clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.zoom = 1.0;
                }
                if ribbon_button(ui, "-", false).clicked()
                    && let Some(ed) = self.editor.as_mut()
                {
                    ed.zoom = (ed.zoom - 0.1).clamp(0.5, 2.0);
                }
                if room >= 640.0 {
                    let sheet = state.active_sheet();
                    let label = if sheet.auto_filter.is_some() {
                        format!("Filtered   {}", sheet.name)
                    } else {
                        format!("Sheet {} of {}", state.sheet + 1, state.grid.sheets.len())
                    };
                    elided_label(ui, &label, font_strong(11.0), TEXT_SOFT, 154.0);
                }
            });
        });
    }

    /// Preview the exact export bytes before any file is chosen.
    fn draw_export_modal(&mut self, ctx: &egui::Context) {
        let Some(content) = self.export_preview.clone() else {
            return;
        };
        #[derive(PartialEq)]
        enum Action {
            None,
            Cancel,
            Save,
        }
        let mut action = Action::None;
        let mut preview = content.clone();
        let response = egui::Modal::new(egui::Id::new("export-modal"))
            .backdrop_color(modal_scrim())
            .show(ctx, |ui| {
                ui.set_width(560.0);
                ui.label(
                    egui::RichText::new("Export findings (CSV)")
                        .strong()
                        .size(13.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "These are the exact bytes that will be written. The file contains no cell values, formulas, or absolute paths. Saving opens a destination picker; an existing file asks first.",
                    )
                    .size(11.0)
                    .color(TEXT_DIM),
                );
                ui.add_space(8.0);
                ui.add_enabled_ui(false, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut preview)
                            .desired_width(540.0)
                            .desired_rows(12)
                            .font(font_mono(9.5)),
                    );
                });
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Save CSV", Btn::Primary).clicked() {
                        action = Action::Save;
                    }
                    ui.add_space(8.0);
                    if button(ui, "Cancel", Btn::Secondary).clicked() {
                        action = Action::Cancel;
                    }
                });
            });
        if action == Action::Save {
            self.export_preview = None;
            if let Some(dest) = save_dialog_csv() {
                if dest.exists() {
                    self.overwrite_confirm = Some(OverwriteConfirm::ExportCsv { dest, content });
                } else {
                    self.perform_export_write(dest, content);
                }
            }
        }
        if action == Action::Cancel || response.should_close() {
            self.export_preview = None;
        }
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
                    OverwriteConfirm::ExportCsv { dest, .. } => dest.display().to_string(),
                };
                let is_export = matches!(confirm, OverwriteConfirm::ExportCsv { .. });
                ui.label(
                    egui::RichText::new(if is_export {
                        format!(
                            "{} already exists. Replacing it overwrites the export file.",
                            dest
                        )
                    } else {
                        format!(
                            "{} already exists. Replacing it overwrites the copy; the source workbook stays untouched.",
                            dest
                        )
                    })
                    .size(11.0)
                    .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, if is_export { "Replace file" } else { "Replace copy" }, Btn::Primary).clicked() {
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
                }
                OverwriteConfirm::RepairCopy {
                    dest,
                    relative_path,
                } => {
                    if let Some(project) = self.selected.clone() {
                        self.perform_repair_copy(project.id, relative_path, dest.clone(), true);
                    }
                }
                OverwriteConfirm::ExportCsv { dest, content } => {
                    self.perform_export_write(dest.clone(), content.clone());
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
            self.library_open = true;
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

        // Header: title block left, actions right on desktop widths;
        // stacked on compact widths so nothing clips at phone sizes.
        let scan_label = if scanning {
            "Scanning"
        } else if latest.is_some() {
            "Scan again"
        } else {
            "Run scan"
        };
        let scan_enabled = !scanning && database_ready;
        let scan_kind = if scanning { Btn::Quiet } else { Btn::Primary };
        let status_pill = latest
            .clone()
            .map(|run| (run.status, scan_status_label(run.status).to_string()));
        if ui.available_width() < 620.0 {
            ui.vertical(|ui| {
                elided_label(
                    ui,
                    &project.name,
                    font_bold(18.0),
                    TEXT,
                    ui.available_width() - 8.0,
                );
                ui.add_space(2.0);
                elided_label(
                    ui,
                    &project.root_path,
                    font_mono(9.5),
                    TEXT_SOFT,
                    ui.available_width() - 8.0,
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let resp = button_impl(
                        ui,
                        scan_label,
                        scan_kind,
                        0.0,
                        scan_enabled,
                        Some(Glyph::Play),
                    );
                    if scan_enabled && resp.clicked() {
                        self.start_scan();
                    }
                    ui.add_space(8.0);
                    if self.report.is_some() && button(ui, "Export CSV", Btn::Secondary).clicked() {
                        self.request_export();
                    }
                    if button_icon(ui, "Refresh", Btn::Secondary, Glyph::Refresh, 0.0).clicked() {
                        self.refresh_selected();
                        self.reload_report();
                        if let Err(message) = self.refresh_projects() {
                            self.push_toast(message, Tone::Error);
                        }
                        self.check_folder_changed();
                    }
                });
            });
        } else {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let title_max = (ui.available_width() - 360.0).max(160.0);
                    elided_label(ui, &project.name, font_bold(18.0), TEXT, title_max);
                    ui.add_space(2.0);
                    let path_max = (ui.available_width() - 360.0).max(160.0);
                    elided_label(ui, &project.root_path, font_mono(9.5), TEXT_SOFT, path_max);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let resp = button_impl(
                        ui,
                        scan_label,
                        scan_kind,
                        0.0,
                        scan_enabled,
                        Some(Glyph::Play),
                    );
                    if scan_enabled && resp.clicked() {
                        self.start_scan();
                    }
                    ui.add_space(8.0);
                    if self.report.is_some()
                        && button_icon(ui, "Export CSV", Btn::Secondary, Glyph::Save, 0.0).clicked()
                    {
                        self.request_export();
                    }
                    if button_icon(ui, "Refresh", Btn::Secondary, Glyph::Refresh, 0.0).clicked() {
                        self.refresh_selected();
                        self.reload_report();
                        if let Err(message) = self.refresh_projects() {
                            self.push_toast(message, Tone::Error);
                        }
                        self.check_folder_changed();
                    }
                    if let Some((status, label)) = &status_pill {
                        ui.add_space(8.0);
                        egui::Frame::new()
                            .fill(BG_SUNK)
                            .stroke(stroke(1.0, STROKE))
                            .corner_radius(7)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    status_dot(ui, run_status_color(*status), 4.0);
                                    ui.label(
                                        egui::RichText::new(label)
                                            .size(10.5)
                                            .color(run_status_color(*status)),
                                    );
                                });
                            });
                    }
                });
            });
        }
        ui.add_space(12.0);
        // Folder-change banner: manual check only (project open, Refresh,
        // scan finish); no background watcher by design.
        if self.folder_changed && !scanning {
            egui::Frame::new()
                .fill(WARNING_BG)
                .stroke(stroke(1.0, STROKE))
                .corner_radius(8)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(16.0, 16.0),
                            egui::Sense::hover(),
                        );
                        draw_icon(ui.painter(), rect, Glyph::Alert, WARNING_TEXT, WARNING_BG);
                        ui.label(
                            egui::RichText::new("Folder changed since the last scan baseline.")
                                .strong()
                                .size(11.5)
                                .color(WARNING_TEXT),
                        );
                        if button(ui, "Scan again", Btn::Primary).clicked() {
                            self.accept_folder_baseline();
                            self.start_scan();
                        }
                        if button(ui, "Dismiss", Btn::Quiet).clicked() {
                            self.accept_folder_baseline();
                        }
                    });
                    ui.label(
                        egui::RichText::new(
                            "Findings below cover the folder as it was. A new scan reads the current files; source workbooks are never modified.",
                        )
                        .size(10.5)
                        .color(WARNING_TEXT),
                    );
                });
            ui.add_space(10.0);
        }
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
                    && let Some(folder) =
                        pick_folder_dialog("Choose a folder for the repaired copies")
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
            let compact_cols = width < 640.0;
            let widths = if compact_cols {
                solve_columns(
                    width - 20.0,
                    &[(120.0, 3.0, false), (130.0, 0.0, true), (76.0, 0.0, true)],
                )
            } else {
                solve_columns(
                    width - 20.0,
                    &[
                        (120.0, 3.0, false),
                        (64.0, 0.0, true),
                        (130.0, 0.0, true),
                        (64.0, 0.0, true),
                        (76.0, 0.0, true),
                        (80.0, 0.0, true),
                    ],
                )
            };
            table_header(
                ui,
                width,
                if compact_cols {
                    &["Path", "Status", "Size"]
                } else {
                    &["Path", "Format", "Status", "Sheets", "Formulas", "Size"]
                },
                &widths,
                if compact_cols {
                    &[false, false, true]
                } else {
                    &[false, false, false, true, true, true]
                },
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
                        if !compact_cols {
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
                        }
                        let status_w = if compact_cols { widths[1] } else { widths[2] };
                        painter.circle_filled(egui::pos2(x + 4.0, cy), 4.0, row.status_color);
                        cell_text(
                            painter,
                            x + 14.0,
                            cy,
                            row.status,
                            font.clone(),
                            row.status_color,
                            status_w - 20.0,
                            false,
                        );
                        x += status_w;
                        if compact_cols {
                            cell_text(
                                painter,
                                x + widths[2] - 6.0,
                                cy,
                                &row.size,
                                font.clone(),
                                TEXT,
                                widths[2] - 12.0,
                                true,
                            );
                        }
                        for (value, w) in if compact_cols {
                            Vec::<(&String, f32)>::new()
                        } else {
                            vec![
                                (&row.sheets, widths[3]),
                                (&row.formulas, widths[4]),
                                (&row.size, widths[5]),
                            ]
                        } {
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
                let file_name = relative_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(relative_path)
                    .to_string();
                // Land on the first visible sheet: files whose first sheet
                // is hidden (or a blank non-worksheet) would otherwise
                // open on an empty canvas.
                let first_sheet = grid.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
                self.editor = Some(EditorState {
                    project_id,
                    relative_path: relative_path.to_string(),
                    file_name,
                    is_xlsm: relative_path.to_lowercase().ends_with(".xlsm"),
                    grid: Arc::new(grid),
                    sheet: first_sheet,
                    selected: Some((0, 0)),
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
                    ribbon_tab: RibbonTab::Home,
                    clipboard: None,
                    clipboard_cut: false,
                    zoom: 1.0,
                    show_gridlines: true,
                    name_box_buffer: String::new(),
                    replace_open: false,
                    replace_buffer: String::new(),
                    pending_save: false,
                    recent_fills: Vec::new(),
                    recent_inks: Vec::new(),
                });
                if let Some(ed) = self.editor.as_mut() {
                    ed.select_cell(0, 0);
                }
                self.library_open = false;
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
        let Some(dest) = save_dialog(&default_name) else {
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
            Ok(saved) => {
                if let Some(editor) = self.editor.as_mut()
                    && editor.project_id == project_id
                    && editor.relative_path == relative_path
                    && editor.grid.as_ref() == grid
                {
                    editor.dirty = false;
                    editor.saved_copy_name =
                        saved.file_name().map(|n| n.to_string_lossy().into_owned());
                }
                self.push_toast(format!("Copy saved to {}", saved.display()), Tone::Ok);
            }
            Err(error) => self.push_toast(error.message, Tone::Error),
        }
    }

    fn repair_workbook_copy_flow(&mut self, project_id: i64, relative_path: &str) {
        let default_name = copy_file_name(relative_path, "- repaired");
        let Some(dest) = save_dialog(&default_name) else {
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

    /// Build the exact CSV bytes for the open report and open the
    /// preview. Saving goes through the native dialog + overwrite
    /// confirmation (SECURITY.md export rules).
    fn request_export(&mut self) {
        let Some(report) = self.report.clone() else {
            return;
        };
        let label = self
            .selected
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "project".to_string());
        self.export_preview = Some(gridloom_core::export::csv_findings_export(&report, &label));
    }

    fn perform_export_write(&mut self, dest: std::path::PathBuf, content: String) {
        match std::fs::write(&dest, content) {
            Ok(()) => self.push_toast(format!("Findings exported to {}", dest.display()), Tone::Ok),
            Err(e) => self.push_toast(format!("Export failed: {}", e), Tone::Error),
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
                if let Some(found) = report.remaining_findings {
                    parts.push(format!(
                        "re-check found {} findings in the copy",
                        format_count_usize(found)
                    ));
                }
                if report.styles_preserved {
                    parts.push("styles kept".to_string());
                }
                if report.content_type_overrides_added > 0 {
                    parts.push(format!(
                        "{} package parts re-registered for Excel",
                        format_count_usize(report.content_type_overrides_added)
                    ));
                }
                let unnamed = report
                    .skipped_parts_total
                    .saturating_sub(report.skipped_part_names.len());
                if unnamed > 0 {
                    parts.push(format!(
                        "{} more parts skipped without a readable name",
                        format_count_usize(unnamed)
                    ));
                }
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

        // Project removal lives here, away from the rows it used to haunt:
        // one confirmed action for the open project, never a hover surprise.
        if let Some(project) = self.selected.clone() {
            card(ui, egui::Margin::same(16), |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Project")
                        .strong()
                        .size(12.0)
                        .color(TEXT),
                );
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&project.name).size(11.5).color(TEXT));
                ui.label(
                    egui::RichText::new(&project.root_path)
                        .font(egui::FontId::monospace(10.0))
                        .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(
                        "Removes the project from GridLoom. Files on disk are never touched.",
                    )
                    .size(10.5)
                    .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                if button_icon(ui, "Remove this project", Btn::Danger, Glyph::Trash, 0.0).clicked()
                {
                    self.delete_target = Some(project.clone());
                    self.delete_error = None;
                }
            });
            ui.add_space(12.0);
        }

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
                    && let Some(folder) = pick_folder_dialog("Choose the workbook folder")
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
        .with_min_inner_size([360.0, 560.0]);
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
            grid: Arc::new(WorkbookGrid {
                sheets: vec![egui_grid_sheet("Sheet1")],
                truncated: false,
            }),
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
            ribbon_tab: RibbonTab::Home,
            clipboard: None,
            clipboard_cut: false,
            zoom: 1.0,
            show_gridlines: true,
            name_box_buffer: String::new(),
            replace_open: false,
            replace_buffer: String::new(),
            pending_save: false,
            recent_fills: Vec::new(),
            recent_inks: Vec::new(),
        };
        state.begin_mutation();
        let snapshot = state.clone();
        assert!(Arc::ptr_eq(&snapshot.grid, &state.grid));
        state.active_sheet_mut().ensure(0, 0);
        assert!(!Arc::ptr_eq(&snapshot.grid, &state.grid));
        state.active_sheet_mut().rows[0][0] =
            gridloom_core::edit::GridValue::parse_edit_text("999");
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
            grid: Arc::new(WorkbookGrid {
                sheets: vec![egui_grid_sheet("Sheet1")],
                truncated: false,
            }),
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
            ribbon_tab: RibbonTab::Home,
            clipboard: None,
            clipboard_cut: false,
            zoom: 1.0,
            show_gridlines: true,
            name_box_buffer: String::new(),
            replace_open: false,
            replace_buffer: String::new(),
            pending_save: false,
            recent_fills: Vec::new(),
            recent_inks: Vec::new(),
        };
        state.undo();
        state.redo();
        assert_eq!(state.grid.sheets.len(), 1);
    }
}

#[cfg(test)]
mod editor_grid_render_tests {
    use super::*;

    fn fixture_grid() -> WorkbookGrid {
        let path =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/simple.xlsx");
        gridloom_core::edit::read_workbook_grid(
            &path,
            &gridloom_core::limits::AnalysisLimits::default(),
        )
        .expect("read fixture grid")
    }

    fn editor_with(grid: WorkbookGrid) -> EditorState {
        EditorState {
            project_id: 1,
            relative_path: "simple.xlsx".into(),
            file_name: "simple.xlsx".into(),
            is_xlsm: false,
            grid: Arc::new(grid),
            sheet: 0,
            selected: Some((0, 0)),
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
            ribbon_tab: RibbonTab::Home,
            clipboard: None,
            clipboard_cut: false,
            zoom: 1.0,
            show_gridlines: true,
            name_box_buffer: String::new(),
            replace_open: false,
            replace_buffer: String::new(),
            pending_save: false,
            recent_fills: Vec::new(),
            recent_inks: Vec::new(),
        }
    }

    #[test]
    fn merged_editor_uses_the_displayed_text_position() {
        let dir = std::env::temp_dir().join(format!("gl-align-{}", std::process::id()));
        let mut app = GridLoomApp::new(
            gridloom_app::initialize_state(&dir),
            Arc::new(EventQueue::default()),
        );
        let mut ed = editor_with(fixture_grid());
        ed.active_sheet_mut().merge_range(0, 0, 4, 1).unwrap();
        ed.select_cell(3, 1);
        let text = ed.formula_buffer.clone();
        app.editor = Some(ed);
        app.screen = Screen::Editor;
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let frame = |app: &mut GridLoomApp| {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
                },
            );
            out.shapes
                .iter()
                .rev()
                .find_map(|s| {
                    if let egui::Shape::Text(t) = &s.shape
                        && t.galley.job.text == text
                        && s.clip_rect
                            .intersects(t.galley.rect.translate(t.pos.to_vec2()))
                    {
                        return Some(t.pos);
                    }
                    None
                })
                .expect("visible text")
        };
        frame(&mut app);
        let display = frame(&mut app);
        let ed = app.editor.as_mut().unwrap();
        ed.cell_edit = ed.selected;
        ed.cell_edit_buffer = text.clone();
        ed.cell_edit_focus_pending = true;
        let edit = frame(&mut app);
        assert!(
            display.distance(edit) <= 1.0,
            "display {display:?}, edit {edit:?}"
        );
    }

    #[test]
    fn merged_editor_position_matches_for_wrap_align_and_row_heights() {
        use gridloom_core::edit::{AlignH, CellFormat, GridValue, SheetGrid};
        type Case = (&'static str, CellFormat, &'static str, Vec<(usize, f32)>);
        let cases: Vec<Case> = vec![
            (
                "wrap",
                CellFormat {
                    wrap: true,
                    ..CellFormat::default()
                },
                "Alpha beta gamma delta epsilon zeta eta theta iota kappa lambda",
                Vec::new(),
            ),
            (
                "center",
                CellFormat {
                    align: AlignH::Center,
                    ..CellFormat::default()
                },
                "Merged words stay put",
                Vec::new(),
            ),
            (
                "right",
                CellFormat {
                    align: AlignH::Right,
                    ..CellFormat::default()
                },
                "Merged words stay put",
                Vec::new(),
            ),
            (
                "custom heights",
                CellFormat::default(),
                "Merged words stay put",
                vec![(0, 30.0), (1, 10.0), (2, 40.0), (3, 15.0), (4, 25.0)],
            ),
            (
                "large bold",
                CellFormat {
                    size: 16.0,
                    bold: true,
                    ..CellFormat::default()
                },
                "Merged words stay put",
                Vec::new(),
            ),
        ];
        for (label, fmt, text, heights) in cases {
            let dir = std::env::temp_dir().join(format!("gl-align-{label}-{}", std::process::id()));
            let mut app = GridLoomApp::new(
                gridloom_app::initialize_state(&dir),
                Arc::new(EventQueue::default()),
            );
            let mut sheet = SheetGrid::new("Data".into());
            sheet.rows = vec![
                vec![GridValue::Text(text.into()), GridValue::Empty],
                vec![GridValue::Empty; 2],
                vec![GridValue::Empty; 2],
                vec![GridValue::Empty; 2],
                vec![GridValue::Empty; 2],
            ];
            sheet.formats.insert((0, 0), fmt);
            sheet.row_heights = heights.into_iter().collect();
            sheet.merge_range(0, 0, 4, 1).unwrap();
            let mut ed = editor_with(WorkbookGrid {
                sheets: vec![sheet],
                truncated: false,
            });
            ed.select_cell(2, 1);
            app.editor = Some(ed);
            app.screen = Screen::Editor;
            let ctx = egui::Context::default();
            apply_fonts(&ctx);
            apply_theme(&ctx);
            let find = |app: &mut GridLoomApp| {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
                    },
                );
                out.shapes
                    .iter()
                    .rev()
                    .find_map(|s| {
                        if let egui::Shape::Text(t) = &s.shape
                            && t.galley.job.text == text
                            && s.clip_rect
                                .intersects(t.galley.rect.translate(t.pos.to_vec2()))
                        {
                            return Some(t.pos);
                        }
                        None
                    })
                    .expect("visible text")
            };
            find(&mut app);
            let display = find(&mut app);
            let ed = app.editor.as_mut().unwrap();
            ed.cell_edit = ed.selected;
            ed.cell_edit_buffer = text.into();
            ed.cell_edit_focus_pending = true;
            let edit = find(&mut app);
            assert!(
                display.distance(edit) <= 1.0,
                "{label}: display {display:?}, edit {edit:?}"
            );
        }
    }

    #[test]
    fn frozen_merge_editor_is_built_once_and_stays_put() {
        use gridloom_core::edit::{GridValue, SheetGrid};
        let dir = std::env::temp_dir().join(format!("gl-frozen-merge-{}", std::process::id()));
        let mut app = GridLoomApp::new(
            gridloom_app::initialize_state(&dir),
            Arc::new(EventQueue::default()),
        );
        let mut sheet = SheetGrid::new("Data".into());
        sheet.rows = vec![
            vec![
                GridValue::Text("Frozen merge words".into()),
                GridValue::Empty,
            ],
            vec![GridValue::Empty; 2],
            vec![GridValue::Empty; 2],
            vec![GridValue::Empty; 2],
            vec![GridValue::Empty; 2],
        ];
        sheet.freeze_rows = 2;
        sheet.merge_range(0, 0, 4, 1).unwrap();
        let mut ed = editor_with(WorkbookGrid {
            sheets: vec![sheet],
            truncated: false,
        });
        ed.select_cell(0, 0);
        app.editor = Some(ed);
        app.screen = Screen::Editor;
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let frame = |app: &mut GridLoomApp| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
                },
            )
        };
        let positions = |out: &egui::FullOutput| -> Vec<egui::Pos2> {
            out.shapes
                .iter()
                .filter_map(|s| {
                    if let egui::Shape::Text(t) = &s.shape
                        && t.galley.job.text == "Frozen merge words"
                        && s.clip_rect
                            .intersects(t.galley.rect.translate(t.pos.to_vec2()))
                    {
                        Some(t.pos)
                    } else {
                        None
                    }
                })
                .collect()
        };
        frame(&mut app);
        let display_out = frame(&mut app);
        let display = *positions(&display_out).last().expect("displayed text");
        let ed = app.editor.as_mut().unwrap();
        ed.cell_edit = Some((0, 0));
        ed.cell_edit_buffer = "Frozen merge words".into();
        ed.cell_edit_focus_pending = true;
        let edit_out = frame(&mut app);
        let edit_positions = positions(&edit_out);
        // Formula bar plus exactly one in-cell editor, never one per pane.
        assert_eq!(
            edit_positions.len(),
            2,
            "formula bar + one editor: {edit_positions:?}"
        );
        let edit = *edit_positions.last().unwrap();
        assert!(
            display.distance(edit) <= 1.0,
            "display {display:?}, edit {edit:?}"
        );
    }

    #[test]
    fn header_edge_drag_resizes_and_center_drag_selects() {
        let dir = std::env::temp_dir().join(format!("gl-resize-{}", std::process::id()));
        let mut app = GridLoomApp::new(
            gridloom_app::initialize_state(&dir),
            Arc::new(EventQueue::default()),
        );
        app.editor = Some(editor_with(fixture_grid()));
        app.screen = Screen::Editor;
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1195.0, 720.0));
        let run = |app: &mut GridLoomApp, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
                },
            )
        };
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.job.text.clone(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect()
        };
        let press = |pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = |pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        let drag = |app: &mut GridLoomApp, from: egui::Pos2, to: egui::Pos2| {
            let _ = run(app, vec![egui::Event::PointerMoved(from)]);
            let _ = run(app, vec![press(from)]);
            let steps = 16;
            for i in 1..=steps {
                let pos = from.lerp(to, i as f32 / steps as f32);
                let _ = run(app, vec![egui::Event::PointerMoved(pos)]);
            }
            let _ = run(app, vec![release(to)]);
            let _ = run(app, vec![]);
        };

        let _ = run(&mut app, vec![]);
        let all = texts(&run(&mut app, vec![]));
        // Column letters form the one row of many single-letter labels
        // sharing a top (ribbon glyphs like the "A"/"B" buttons are alone).
        let header_row: Vec<(String, egui::Rect)> = {
            let mut groups: std::collections::HashMap<i64, Vec<(String, egui::Rect)>> =
                Default::default();
            for (t, r) in &all {
                if t.len() == 1 && t.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                    groups
                        .entry((r.top() / 4.0).round() as i64)
                        .or_default()
                        .push((t.clone(), *r));
                }
            }
            groups
                .into_values()
                .max_by_key(|g| g.len())
                .expect("column header row")
        };
        let header_center = |label: &str| {
            header_row
                .iter()
                .find(|(t, _)| t == label)
                .map(|(_, r)| r.center())
                .unwrap_or_else(|| panic!("header {label} not painted"))
        };
        let col_a = header_center("A");
        let _col_b = header_center("B");
        // Center drag on a column header selects; it must not resize.
        drag(&mut app, col_a, col_a + egui::vec2(40.0, 0.0));
        assert!(
            !app.editor
                .as_ref()
                .unwrap()
                .active_sheet()
                .col_widths
                .contains_key(&0),
            "center drag must select, not resize"
        );
        // Edge drag (right boundary of A) resizes exactly that column.
        // A's header width follows the same content sizing the grid
        // paints with, so the boundary is half that width right of
        // A's letter center (the A/B midpoint only works for equal widths).
        let width_a = {
            let sheet = &app.editor.as_ref().unwrap().active_sheet().clone();
            if let Some(w) = sheet.col_widths.get(&0) {
                (*w * 7.0 + 10.0).clamp(28.0, 600.0)
            } else {
                let longest = (0..sheet.rows.len())
                    .filter_map(|r| sheet.rows.get(r).and_then(|row| row.first()))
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
            }
        };
        let edge = egui::pos2(col_a.x + width_a / 2.0 - 2.0, col_a.y);
        drag(&mut app, edge, edge + egui::vec2(40.0, 0.0));
        let ed = app.editor.as_ref().unwrap();
        let units = ed.active_sheet().col_widths[&0];
        assert!(units > 10.0, "edge drag widens column A, got {units}");
        assert_eq!(ed.undo_stack.len(), 1, "one drag is one undo step");
        app.editor.as_mut().unwrap().undo();
        assert!(
            !app.editor
                .as_ref()
                .unwrap()
                .active_sheet()
                .col_widths
                .contains_key(&0)
        );

        // Rows: same split at the header's bottom edge.
        let all = texts(&run(&mut app, vec![]));
        // Row numbers share one left edge down the header column.
        let row_headers: Vec<(String, egui::Rect)> = {
            let mut groups: std::collections::HashMap<i64, Vec<(String, egui::Rect)>> =
                Default::default();
            for (t, r) in &all {
                if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) && r.left() < 90.0 {
                    groups
                        .entry((r.left() / 4.0).round() as i64)
                        .or_default()
                        .push((t.clone(), *r));
                }
            }
            groups
                .into_values()
                .max_by_key(|g| g.len())
                .expect("row header column")
        };
        let row_center = |label: &str| {
            row_headers
                .iter()
                .find(|(t, _)| t == label)
                .map(|(_, r)| r.center())
                .unwrap_or_else(|| panic!("row header {label} not painted"))
        };
        let row1 = row_center("1");
        let row2 = row_center("2");
        drag(&mut app, row1, row1 + egui::vec2(0.0, 24.0));
        assert!(
            !app.editor
                .as_ref()
                .unwrap()
                .active_sheet()
                .row_heights
                .contains_key(&0),
            "center drag must select the row, not resize it"
        );
        let undo_before = app.editor.as_ref().unwrap().undo_stack.len();
        let redge = egui::pos2(row1.x, (row1.y + row2.y) / 2.0 - 2.0);
        drag(&mut app, redge, redge + egui::vec2(0.0, 24.0));
        let ed = app.editor.as_ref().unwrap();
        let pt = ed.active_sheet().row_heights[&0];
        assert!(pt > 24.0, "edge drag grows row 1, got {pt}pt");
        assert_eq!(
            ed.undo_stack.len(),
            undo_before + 1,
            "one drag is one undo step"
        );
    }

    /// The fill handle: press the selection's bottom-right square, drag
    /// past the edge, release — Excel's autofill. Numbers continue as a
    /// linear series, a lone value copies, formulas shift references.
    #[test]
    fn fill_handle_extends_series_copies_and_shifts_formulas() {
        let dir = std::env::temp_dir().join(format!("gl-fill-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp data dir");
        let mut app = GridLoomApp::new(
            gridloom_app::initialize_state(&dir),
            Arc::new(EventQueue::default()),
        );
        app.editor = Some(editor_with(fixture_grid()));
        {
            let ed = app.editor.as_mut().unwrap();
            let sheet = ed.active_sheet_mut();
            sheet.rows[0][0] = gridloom_core::edit::GridValue::Number(1.0);
            sheet.rows[1][0] = gridloom_core::edit::GridValue::Number(2.0);
            sheet.rows[2][0] = gridloom_core::edit::GridValue::Formula {
                src: "=\"x\"".into(),
                cached: None,
            };
            ed.selected = Some((0, 0));
            ed.range_end = Some((1, 0));
        }
        app.screen = Screen::Editor;
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1195.0, 720.0));
        let run = |app: &mut GridLoomApp, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
                },
            )
        };
        let press = |pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = |pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        let _ = run(&mut app, vec![]);
        let edges = |out: &egui::FullOutput| -> Vec<(f32, f32, f32)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::LineSegment { points, stroke }
                        if stroke.width >= 2.0
                            && stroke.color == ACCENT_INK
                            && (points[0].y - points[1].y).abs() < 0.5 =>
                    {
                        Some((
                            points[0].y,
                            points[0].x.min(points[1].x),
                            points[0].x.max(points[1].x),
                        ))
                    }
                    _ => None,
                })
                .collect()
        };
        let out = run(&mut app, vec![]);
        // The selection box's bottom edge is its lowest horizontal stroke.
        let (bottom_y, _left_x, right_x) = edges(&out)
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("selection box bottom edge");
        let handle = egui::pos2(right_x, bottom_y);
        // Press the handle, sweep two rows down, release.
        let _ = run(&mut app, vec![egui::Event::PointerMoved(handle)]);
        let _ = run(&mut app, vec![press(handle)]);
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(handle + egui::vec2(0.0, 30.0))],
        );
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(handle + egui::vec2(0.0, 60.0))],
        );
        let _ = run(&mut app, vec![release(handle + egui::vec2(0.0, 60.0))]);
        let _ = run(&mut app, vec![]);
        {
            let ed = app.editor.as_ref().unwrap();
            let sheet = ed.active_sheet();
            assert_eq!(
                sheet.cell(2, 0),
                &gridloom_core::edit::GridValue::Number(3.0),
                "1,2 filled down continues 3"
            );
            assert_eq!(
                sheet.cell(3, 0),
                &gridloom_core::edit::GridValue::Number(4.0)
            );
            assert_eq!(
                ed.selected,
                Some((0, 0)),
                "a fill drag must not move the selection"
            );
        }
        // Single-value copy across columns: select A1, drag the handle
        // right through B and C.
        app.editor.as_mut().unwrap().selected = Some((0, 0));
        app.editor.as_mut().unwrap().range_end = Some((0, 0));
        let out = run(&mut app, vec![]);
        let (bottom_y, _l, right_x) = edges(&out)
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("single-cell box bottom edge");
        let handle = egui::pos2(right_x, bottom_y);
        // Ride mid-cell, not on a row boundary: egui hit-tests boundary
        // positions to the later widget.
        let sweep_y = -10.0;
        let _ = run(&mut app, vec![egui::Event::PointerMoved(handle)]);
        let _ = run(&mut app, vec![press(handle)]);
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(
                handle + egui::vec2(38.0, sweep_y),
            )],
        );
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(
                handle + egui::vec2(115.0, sweep_y),
            )],
        );
        let _ = run(&mut app, vec![release(handle + egui::vec2(115.0, sweep_y))]);
        let _ = run(&mut app, vec![]);
        {
            let ed = app.editor.as_ref().unwrap();
            let sheet = ed.active_sheet();
            assert_eq!(
                sheet.cell(0, 1),
                &gridloom_core::edit::GridValue::Number(1.0),
                "a lone value copies right"
            );
            assert_eq!(
                sheet.cell(0, 2),
                &gridloom_core::edit::GridValue::Number(1.0)
            );
        }
        // Formula fill: A2 = "=A1+1" filled down one row becomes "=A2+1".
        {
            let ed = app.editor.as_mut().unwrap();
            let sheet = ed.active_sheet_mut();
            sheet.rows[1][0] = gridloom_core::edit::GridValue::Formula {
                src: "=A1+1".into(),
                cached: None,
            };
            ed.selected = Some((1, 0));
            ed.range_end = Some((1, 0));
        }
        let out = run(&mut app, vec![]);
        let (bottom_y, _l, right_x) = edges(&out)
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("formula box bottom edge");
        let handle = egui::pos2(right_x, bottom_y);
        let _ = run(&mut app, vec![egui::Event::PointerMoved(handle)]);
        let _ = run(&mut app, vec![press(handle)]);
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(handle + egui::vec2(0.0, 30.0))],
        );
        let _ = run(&mut app, vec![release(handle + egui::vec2(0.0, 30.0))]);
        let _ = run(&mut app, vec![]);
        match app.editor.as_ref().unwrap().active_sheet().cell(2, 0) {
            gridloom_core::edit::GridValue::Formula { src, .. } => {
                assert_eq!(src, "=A2+1", "filled formulas shift relative refs");
            }
            other => panic!("expected a filled formula, got {other:?}"),
        }
        // Up-fill: a formula dragged upward shifts references negatively.
        // A2 = "=A3*2" (A3 blank) dragged up one row -> A1 = "=A2*2".
        {
            let ed = app.editor.as_mut().unwrap();
            let sheet = ed.active_sheet_mut();
            sheet.rows[1][0] = gridloom_core::edit::GridValue::Formula {
                src: "=A3*2".into(),
                cached: None,
            };
            ed.selected = Some((1, 0));
            ed.range_end = Some((1, 0));
        }
        let out = run(&mut app, vec![]);
        let (bottom_y, _l, right_x) = edges(&out)
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("up-fill box bottom edge");
        let handle = egui::pos2(right_x, bottom_y);
        let _ = run(&mut app, vec![egui::Event::PointerMoved(handle)]);
        let _ = run(&mut app, vec![press(handle)]);
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(handle - egui::vec2(0.0, 30.0))],
        );
        let _ = run(&mut app, vec![release(handle - egui::vec2(0.0, 30.0))]);
        let _ = run(&mut app, vec![]);
        match app.editor.as_ref().unwrap().active_sheet().cell(0, 0) {
            gridloom_core::edit::GridValue::Formula { src, .. } => {
                assert_eq!(src, "=A2*2", "up-fill shifts references negatively");
            }
            other => panic!("expected an up-filled formula, got {other:?}"),
        }
        // Ctrl+drag a single value: Excel's series modifier (+1 per cell).
        {
            let ed = app.editor.as_mut().unwrap();
            let sheet = ed.active_sheet_mut();
            sheet.rows[0][0] = gridloom_core::edit::GridValue::Number(5.0);
            ed.selected = Some((0, 0));
            ed.range_end = Some((0, 0));
        }
        let out = run(&mut app, vec![]);
        let (bottom_y, _l, right_x) = edges(&out)
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("ctrl box bottom edge");
        let handle = egui::pos2(right_x, bottom_y);
        let ctrl = egui::Modifiers::COMMAND;
        let _ = run(&mut app, vec![egui::Event::PointerMoved(handle)]);
        let _ = run(&mut app, vec![press(handle)]);
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(handle + egui::vec2(38.0, -10.0))],
        );
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(handle + egui::vec2(115.0, -10.0))],
        );
        // Ctrl lives in RawInput.modifiers (the app reads it at release).
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![release(handle + egui::vec2(115.0, -10.0))],
                modifiers: ctrl,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
            },
        );
        let _ = run(&mut app, vec![]);
        {
            let ed = app.editor.as_ref().unwrap();
            let sheet = ed.active_sheet();
            assert_eq!(
                sheet.cell(0, 1),
                &gridloom_core::edit::GridValue::Number(6.0),
                "Ctrl+drag a single value fills a +1 series"
            );
            assert_eq!(
                sheet.cell(0, 2),
                &gridloom_core::edit::GridValue::Number(7.0)
            );
        }
        // Dragging empty cells fills blanks, never zeros.
        {
            let ed = app.editor.as_mut().unwrap();
            let sheet = ed.active_sheet_mut();
            sheet.ensure(1, 3);
            sheet.rows[1][3] = gridloom_core::edit::GridValue::Empty;
            ed.selected = Some((1, 3));
            ed.range_end = Some((1, 3));
        }
        let out = run(&mut app, vec![]);
        let (bottom_y, _l, right_x) = edges(&out)
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("empty box bottom edge");
        let handle = egui::pos2(right_x, bottom_y);
        let _ = run(&mut app, vec![egui::Event::PointerMoved(handle)]);
        let _ = run(&mut app, vec![press(handle)]);
        let _ = run(
            &mut app,
            vec![egui::Event::PointerMoved(handle + egui::vec2(0.0, 22.0))],
        );
        let _ = run(&mut app, vec![release(handle + egui::vec2(0.0, 22.0))]);
        let _ = run(&mut app, vec![]);
        assert_eq!(
            app.editor.as_ref().unwrap().active_sheet().cell(2, 3),
            &gridloom_core::edit::GridValue::Empty,
            "filling blanks stays blank"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Double-click is the Excel shortcut: on a column header's edge it
    /// auto-fits the width from content; on a row header's body it
    /// toggles the row's visibility.
    #[test]
    fn double_click_header_edge_autofits_and_row_toggles_hidden() {
        let dir = std::env::temp_dir().join(format!("gl-autofit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp data dir");
        let mut app = GridLoomApp::new(
            gridloom_app::initialize_state(&dir),
            Arc::new(EventQueue::default()),
        );
        app.editor = Some(editor_with(fixture_grid()));
        {
            let sheet = app.editor.as_mut().unwrap().active_sheet_mut();
            sheet.col_widths.insert(0, 60.0);
        }
        app.screen = Screen::Editor;
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1195.0, 720.0));
        let run = |app: &mut GridLoomApp, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
                },
            )
        };
        let press = |pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = |pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        let _ = run(&mut app, vec![]);
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.job.text.clone(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect()
        };
        let all = texts(&run(&mut app, vec![]));
        let header_row: Vec<(String, egui::Rect)> = {
            let mut groups: std::collections::HashMap<i64, Vec<(String, egui::Rect)>> =
                Default::default();
            for (t, r) in &all {
                if t.len() == 1 && t.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                    groups
                        .entry((r.top() / 4.0).round() as i64)
                        .or_default()
                        .push((t.clone(), *r));
                }
            }
            groups
                .into_values()
                .max_by_key(|g| g.len())
                .expect("column header row")
        };
        let col_a = header_row
            .iter()
            .find(|(t, _)| t == "A")
            .map(|(_, r)| r.center())
            .expect("header A");
        // 60 units paints 430 px wide; the header's right edge sits half
        // that right of the letter's center.
        let edge = col_a + egui::vec2(213.0, 0.0); // 2px inside the boundary
        let _ = run(&mut app, vec![egui::Event::PointerMoved(edge)]);
        let _ = run(&mut app, vec![press(edge)]);
        let _ = run(&mut app, vec![release(edge)]);
        let _ = run(&mut app, vec![press(edge)]);
        let _ = run(&mut app, vec![release(edge)]);
        let units = app
            .editor
            .as_ref()
            .unwrap()
            .active_sheet()
            .col_widths
            .get(&0)
            .copied()
            .expect("auto-fit stores an explicit width");
        assert_eq!(
            units, 9.0,
            "double-click the edge: width auto-fits from content (clamped to the 9-unit minimum)"
        );
        // Row header double-click toggles visibility.
        let row_one = all
            .iter()
            .find(|(t, r)| t == "1" && r.left() < 40.0)
            .map(|(_, r)| r.center())
            .expect("row number 1");
        let _ = run(&mut app, vec![egui::Event::PointerMoved(row_one)]);
        let _ = run(&mut app, vec![press(row_one)]);
        let _ = run(&mut app, vec![release(row_one)]);
        let _ = run(&mut app, vec![press(row_one)]);
        let _ = run(&mut app, vec![release(row_one)]);
        assert!(
            app.editor
                .as_ref()
                .unwrap()
                .active_sheet()
                .hidden_rows
                .contains(&0),
            "double-click the row number hides the row"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn formula_preview_updates_when_a_precedent_changes() {
        use gridloom_core::edit::{GridValue, SheetGrid};
        let dir = std::env::temp_dir().join(format!("gl-calc-{}", std::process::id()));
        let mut app = GridLoomApp::new(
            gridloom_app::initialize_state(&dir),
            Arc::new(EventQueue::default()),
        );
        let mut sheet = SheetGrid::new("Data".into());
        sheet.rows = vec![vec![
            GridValue::Number(3.0),
            GridValue::parse_edit_text("=A1*2+1"),
        ]];
        let mut ed = editor_with(WorkbookGrid {
            sheets: vec![sheet],
            truncated: false,
        });
        ed.select_cell(0, 1);
        app.editor = Some(ed);
        app.screen = Screen::Editor;
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let frame = |app: &mut GridLoomApp| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
                },
            )
        };
        let texts = |out: &egui::FullOutput| -> Vec<String> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                    _ => None,
                })
                .collect()
        };
        frame(&mut app);
        let shown = texts(&frame(&mut app));
        assert!(
            shown.iter().any(|t| t == "7"),
            "preview shows 3*2+1, saw {shown:?}"
        );
        let ed = app.editor.as_mut().unwrap();
        ed.active_sheet_mut().rows[0][0] = GridValue::Number(10.0);
        ed.dirty = true;
        let shown = texts(&frame(&mut app));
        assert!(
            shown.iter().any(|t| t == "21"),
            "preview follows the precedent, saw {shown:?}"
        );
        assert!(
            shown.iter().any(|t| t == "=A1*2+1"),
            "formula bar keeps the source"
        );
        // The stored formula and its (absent) cache are untouched.
        assert_eq!(
            app.editor.as_ref().unwrap().active_sheet().cell(0, 1),
            &GridValue::Formula {
                src: "A1*2+1".into(),
                cached: None
            }
        );
    }

    #[test]
    fn merged_editor_clamps_to_the_visible_slice() {
        // The merge box extends well above the on-screen slice (anchor
        // scrolled off). The editor must place its text inside the
        // visible slice, where the user clicked, not above the viewport.
        let mut ed = editor_with(fixture_grid());
        ed.cell_edit_buffer = "Clamped words".into();
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 400.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let visible = egui::Rect::from_min_max(
                        egui::pos2(100.0, 120.0),
                        egui::pos2(300.0, 170.0),
                    );
                    ui.set_clip_rect(visible);
                    CellEditor {
                        rect: egui::Rect::from_min_max(
                            egui::pos2(100.0, 40.0),
                            egui::pos2(300.0, 290.0),
                        ),
                        anchor: (0, 0),
                        last_r: 4,
                        font: egui::FontId::proportional(11.0),
                        text_color: TEXT,
                        align: egui::Align::Min,
                        wrap: false,
                    }
                    .show(ui, &mut ed);
                });
            },
        );
        let pos = out
            .shapes
            .iter()
            .rev()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Clamped words" => Some(t.pos),
                _ => None,
            })
            .expect("editor text painted");
        assert!(
            pos.y >= 120.0 && pos.y < 170.0,
            "editor text must stay in the visible slice, got {pos:?}"
        );
    }

    #[test]
    fn type_into_merged_cell_cancel_commit_and_undo() {
        let dir = std::env::temp_dir().join(format!("gl-typing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = GridLoomApp::new(
            gridloom_app::initialize_state(&dir),
            Arc::new(EventQueue::default()),
        );
        let mut ed = editor_with(fixture_grid());
        ed.active_sheet_mut().merge_range(0, 0, 1, 1).unwrap();
        ed.select_cell(1, 1);
        let original = ed.grid.clone();
        app.editor = Some(ed);
        app.screen = Screen::Editor;
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let frame = |app: &mut GridLoomApp, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 700.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
            });
        };
        let key = |key| egui::Event::Key {
            key,
            pressed: true,
            physical_key: None,
            repeat: false,
            modifiers: Default::default(),
        };
        frame(&mut app, vec![]);
        app.discard_editor_confirm = true;
        frame(&mut app, vec![egui::Event::Text("blocked".into())]);
        assert!(app.editor.as_ref().unwrap().cell_edit.is_none());
        app.discard_editor_confirm = false;
        frame(&mut app, vec![egui::Event::Text("draft".into())]);
        assert_eq!(app.editor.as_ref().unwrap().cell_edit, Some((0, 0)));
        frame(&mut app, vec![key(egui::Key::Escape)]);
        let ed = app.editor.as_ref().unwrap();
        assert!(ed.cell_edit.is_none() && !ed.dirty && ed.undo_stack.is_empty());
        assert_eq!(ed.grid, original);
        frame(&mut app, vec![egui::Event::Text("4".into())]);
        frame(&mut app, vec![egui::Event::Text("2".into())]);
        frame(&mut app, vec![key(egui::Key::Enter)]);
        let ed = app.editor.as_mut().unwrap();
        assert_eq!(ed.active_sheet().cell(0, 0).value_text(), "42");
        assert_eq!(ed.selected, Some((2, 0)));
        ed.undo();
        assert_eq!(ed.grid, original);
    }

    #[test]
    fn name_box_stays_inside_editor_limits() {
        assert_eq!(parse_a1_range("$BL$500"), Some((499, 63, 499, 63)));
        assert_eq!(parse_a1_range("BM1"), None);
        assert_eq!(parse_a1_range("B501"), None);
        assert_eq!(parse_a1_range(&format!("{}1", "Z".repeat(100))), None);
    }

    #[test]
    fn editor_grid_paints_cell_text() {
        let data_dir = std::env::temp_dir().join(format!(
            "gridloom-grid-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&data_dir).expect("temp data dir");
        let state = gridloom_app::initialize_state(&data_dir);
        let events = std::sync::Arc::new(EventQueue::default());
        let mut app = GridLoomApp::new(state, events);
        app.editor = Some(editor_with(fixture_grid()));
        app.screen = Screen::Editor;

        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1200.0, 800.0),
            )),
            ..Default::default()
        };
        // Two frames: the first settles layout/scroll areas.
        let _first = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
        });
        let out = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
        });

        let mut total = 0usize;
        let mut text_shapes = 0usize;
        for clipped in &out.shapes {
            total += 1;
            if matches!(clipped.shape, egui::Shape::Text(_)) {
                text_shapes += 1;
            }
        }
        let _ = std::fs::remove_dir_all(&data_dir);
        assert!(
            text_shapes > 10,
            "editor grid painted only {text_shapes} text shapes out of {total} total shapes"
        );
    }

    #[test]
    fn explicit_black_font_color_stays_readable() {
        use gridloom_core::edit::{CellFormat, GridValue};
        // FF000000 default-font files (LibreOffice-style) on the dark grid.
        let black = CellFormat {
            color: Some((0, 0, 0)),
            ..CellFormat::default()
        };
        let on_dark = cell_text_color(&black, &GridValue::Number(42.0), false);
        assert_ne!(on_dark, egui::Color32::BLACK);
        assert_eq!(on_dark, TEXT);
        // Automatic text on a light fill flips to dark ink.
        let white_fill = CellFormat {
            fill: Some((255, 255, 255)),
            ..CellFormat::default()
        };
        let on_light = cell_text_color(&white_fill, &GridValue::Text("hi".into()), false);
        assert_ne!(on_light, TEXT);
        assert!(fill_luminance((255, 255, 255)) > 0.55);
        // Explicit colors survive untouched.
        let red = CellFormat {
            color: Some((200, 30, 30)),
            ..CellFormat::default()
        };
        assert_eq!(
            cell_text_color(&red, &GridValue::Number(1.0), false),
            egui::Color32::from_rgb(200, 30, 30)
        );
        // Uncached formulas keep the green tint on dark cells.
        let formula = GridValue::Formula {
            src: "SUM(A1:A2)".into(),
            cached: None,
        };
        assert_eq!(
            cell_text_color(&CellFormat::default(), &formula, false),
            ACCENT_INK
        );
    }

    /// Diagnostic (run with --ignored --nocapture): measures the real
    /// editor shell layout at the three real window sizes and prints the
    /// grid band and any text painted past the window edges.
    #[test]
    #[ignore]
    fn editor_layout_probe() {
        for (w, h) in [(880.0, 600.0), (1024.0, 700.0), (1366.0, 740.0)] {
            let data_dir = std::env::temp_dir().join(format!(
                "gridloom-probe-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            std::fs::create_dir_all(&data_dir).expect("temp data dir");
            let state = gridloom_app::initialize_state(&data_dir);
            let events = std::sync::Arc::new(EventQueue::default());
            let mut app = GridLoomApp::new(state, events);
            app.editor = Some(editor_with(fixture_grid()));
            app.screen = Screen::Editor;
            let ctx = egui::Context::default();
            apply_fonts(&ctx);
            apply_theme(&ctx);
            let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w, h));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let draw = |app: &mut GridLoomApp, ctx: &egui::Context| {
                egui::TopBottomPanel::top("titlebar")
                    .exact_height(38.0)
                    .frame(egui::Frame::new().fill(TITLEBAR))
                    .show(ctx, |ui| app.draw_titlebar(ui));
                egui::SidePanel::left("library")
                    .default_width(192.0)
                    .width_range(168.0..=280.0)
                    .frame(
                        egui::Frame::new()
                            .fill(RAIL)
                            .stroke(stroke(1.0, STROKE))
                            .inner_margin(egui::Margin::same(12)),
                    )
                    .show(ctx, |ui| app.draw_library(ui));
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(BG)
                            .inner_margin(egui::Margin::symmetric(24, 20)),
                    )
                    .show(ctx, |ui| app.draw_editor(ui));
            };
            let _first = ctx.run(input.clone(), |ctx| draw(&mut app, ctx));
            let out = ctx.run(input, |ctx| draw(&mut app, ctx));
            let _ = std::fs::remove_dir_all(&data_dir);
            // Group text shapes by clip rect; the busiest clip that is
            // clearly smaller than the screen is the worksheet scroll.
            use std::collections::HashMap;
            let key = |r: egui::Rect| {
                format!(
                    "{:.1},{:.1},{:.1},{:.1}",
                    r.left(),
                    r.top(),
                    r.right(),
                    r.bottom()
                )
            };
            let mut by_clip: HashMap<String, (egui::Rect, usize)> = HashMap::new();
            for c in &out.shapes {
                if let egui::Shape::Text(_) = &c.shape {
                    let k = key(c.clip_rect);
                    by_clip.entry(k).or_insert((c.clip_rect, 0)).1 += 1;
                }
            }
            let grid_clip = by_clip
                .values()
                .filter(|(r, n)| {
                    *n >= 3 && r.height() < screen.height() - 60.0 && r.width() < screen.width()
                })
                .max_by_key(|(_, n)| *n)
                .map(|(r, _)| *r)
                .unwrap_or(screen);
            if w == 880.0 {
                let mut rows: Vec<(f32, String)> = Vec::new();
                for c in &out.shapes {
                    if let egui::Shape::Text(t) = &c.shape {
                        let text = t.galley.job.text.clone();
                        let y = t.pos.y;
                        rows.push((y, text.chars().take(28).collect()));
                    }
                }
                rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                for (y, text) in rows.iter().filter(|(y, _)| *y > 160.0 && *y < 700.0) {
                    println!("    y={:.0}  {}", y, text);
                }
            }
            let mut beyond_bottom = 0usize;
            let mut beyond_right = 0usize;
            let mut grid_texts = 0usize;
            let mut lowest_grid_text = 0.0f32;
            for c in &out.shapes {
                if let egui::Shape::Text(t) = &c.shape {
                    let r = t.galley.rect;
                    let in_grid = c.clip_rect == grid_clip;
                    if in_grid {
                        grid_texts += 1;
                        lowest_grid_text =
                            lowest_grid_text.max(r.bottom().min(c.clip_rect.bottom()));
                    }
                    if r.bottom() > screen.bottom() + 1.0 {
                        beyond_bottom += 1;
                    }
                    if r.right() > screen.right() + 1.0 && !in_grid {
                        beyond_right += 1;
                    }
                }
            }
            let mut clips: Vec<(egui::Rect, usize)> = by_clip.into_values().collect();
            clips.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            for (r, n) in clips.iter().take(4) {
                println!(
                    "    clip {r:?} h={:.0} top={:.0} right={:.0} bottom={:.0} texts={n}",
                    r.height(),
                    r.top(),
                    r.right(),
                    r.bottom()
                );
            }
            println!(
                "{w}x{h}: grid clip h={:.0} top={:.0} | grid texts {grid_texts} | lowest {:.0} | texts past bottom {beyond_bottom} | non-grid past right {beyond_right}",
                grid_clip.height(),
                grid_clip.top(),
                lowest_grid_text
            );
        }
    }

    /// Guard: at every supported window size, in the real shell (titlebar,
    /// library panel, central margins), no layout rect may be inverted or
    /// extend past the window, and the worksheet must own the lower band.
    /// A grid whose cells carry explicit black fonts and white fills
    /// (typical library-generated .xlsx) must still paint readable text:
    /// no text section may come out pure black on the dark canvas.
    #[test]
    fn black_font_grid_paints_readable_text() {
        use gridloom_core::edit::{CellFormat, GridValue};
        let mut grid = fixture_grid();
        let sheet = &mut grid.sheets[0];
        sheet.ensure(0, 0);
        sheet.rows[0][0] = GridValue::Text("visible".to_string());
        sheet.apply_format(
            0,
            0,
            0,
            0,
            CellFormat {
                color: Some((0, 0, 0)),
                fill: Some((255, 255, 255)),
                ..CellFormat::default()
            },
        );
        sheet.ensure(1, 0);
        sheet.rows[1][0] = GridValue::Number(7.0);
        sheet.apply_format(
            1,
            0,
            1,
            0,
            CellFormat {
                color: Some((0, 0, 0)),
                ..CellFormat::default()
            },
        );
        let data_dir = std::env::temp_dir().join(format!(
            "gridloom-grid-test2-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&data_dir).expect("temp data dir");
        let state = gridloom_app::initialize_state(&data_dir);
        let events = std::sync::Arc::new(EventQueue::default());
        let mut app = GridLoomApp::new(state, events);
        app.editor = Some(editor_with(grid));
        app.screen = Screen::Editor;
        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1200.0, 800.0),
            )),
            ..Default::default()
        };
        let _first = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
        });
        let out = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
        });
        let _ = std::fs::remove_dir_all(&data_dir);
        let mut saw_visible = false;
        let mut saw_black_on_dark = false;
        for clipped in &out.shapes {
            if let egui::Shape::Text(text_shape) = &clipped.shape {
                for section in &text_shape.galley.job.sections {
                    if section.format.color == egui::Color32::BLACK {
                        saw_black_on_dark = true;
                    }
                    let slice = &text_shape.galley.job.text[section.byte_range.clone()];
                    if slice.contains("visible") {
                        saw_visible = true;
                    }
                }
            }
        }
        assert!(saw_visible, "cell text 'visible' was not painted");
        assert!(
            !saw_black_on_dark,
            "a text section painted pure black (invisible on the dark grid)"
        );
    }

    /// Regression for the sheet tab strip: the add control is the "+" icon
    /// hugging the tabs (no "Add sheet" words anywhere), the close mark arms
    /// on the first click, removes on the second, and the arm never leaks
    /// onto another sheet (stale confirm) — it clears on removal and when
    /// navigating away.
    #[test]
    fn sheet_tab_strip_add_and_close_arm_behavior() {
        let data_dir = std::env::temp_dir().join(format!("gl-tab-strip-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).expect("temp data dir");
        let state = gridloom_app::initialize_state(&data_dir);
        let mut app = GridLoomApp::new(state, Arc::new(EventQueue::default()));
        let mut grid = fixture_grid();
        grid.sheets.push(egui_grid_sheet("Extra A"));
        grid.sheets.push(egui_grid_sheet("Extra B"));
        app.editor = Some(editor_with(grid));
        app.screen = Screen::Editor;

        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1195.0, 700.0));
        let draw = |app: &mut GridLoomApp, ctx: &egui::Context| {
            egui::TopBottomPanel::top("titlebar")
                .exact_height(38.0)
                .frame(egui::Frame::new().fill(TITLEBAR))
                .show(ctx, |ui| app.draw_titlebar(ui));
            egui::SidePanel::left("library")
                .default_width(192.0)
                .width_range(168.0..=280.0)
                .frame(
                    egui::Frame::new()
                        .fill(RAIL)
                        .stroke(stroke(1.0, STROKE))
                        .inner_margin(egui::Margin::same(12)),
                )
                .show(ctx, |ui| app.draw_library(ui));
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(BG)
                        .inner_margin(egui::Margin::symmetric(24, 20)),
                )
                .show(ctx, |ui| app.draw_editor(ui));
        };
        let press = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        let run = |app: &mut GridLoomApp, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| draw(app, ctx))
        };
        // A click the way egui registers one: hover, press, release.
        let click = |app: &mut GridLoomApp, pos: egui::Pos2| {
            let _ = run(app, vec![egui::Event::PointerMoved(pos)]);
            let _ = run(app, vec![press(pos)]);
            run(app, vec![release(pos)]);
        };
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    // galley.rect is galley-local; the shape's pos anchors it
                    // on screen.
                    egui::Shape::Text(t) => Some((
                        t.galley.job.text.clone(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect()
        };

        let _ = run(&mut app, vec![]);
        let out = run(&mut app, vec![]);
        let all = texts(&out);
        assert!(
            !all.iter().any(|(t, _)| t.contains("Add sheet")),
            "the words 'Add sheet' are painted somewhere: the icon-only add control regressed"
        );

        // The + button hugs the tabs: a click just right of the last tab's
        // text adds a sheet. If the button drifted away, this misses.
        let (_, extra_b) = all
            .iter()
            .find(|(t, _)| t == "Extra B")
            .expect("tab text 'Extra B' painted");
        let strip_cy = (extra_b.top() + extra_b.bottom()) * 0.5;
        let sheets_before = app.editor.as_ref().unwrap().grid.sheets.len();
        let plus = egui::pos2(extra_b.right() + 30.0, strip_cy);
        click(&mut app, plus);
        let new_name = {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(
                ed.grid.sheets.len(),
                sheets_before + 1,
                "clicking right of the last tab must add a sheet"
            );
            assert_eq!(ed.sheet, sheets_before, "the new sheet becomes active");
            ed.grid.sheets.last().unwrap().name.clone()
        };

        // First close-mark click arms; nothing is removed yet, and the mark
        // paints the danger fill.
        let out3 = run(&mut app, vec![]);
        let all3 = texts(&out3);
        let (_, sel_tab) = all3
            .iter()
            .find(|(t, _)| *t == new_name)
            .expect("selected tab text painted");
        let x_center = egui::pos2(
            sel_tab.right() + 18.0,
            (sel_tab.top() + sel_tab.bottom()) * 0.5,
        );
        click(&mut app, x_center);
        {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(
                ed.remove_sheet_confirm,
                Some(ed.sheet),
                "first close-mark click must arm the removal"
            );
            assert_eq!(
                ed.grid.sheets.len(),
                sheets_before + 1,
                "an armed close mark must not remove yet"
            );
        }
        let out4 = run(&mut app, vec![]);
        assert!(
            out4.shapes.iter().any(|c| matches!(&c.shape,
                egui::Shape::Rect(r) if r.fill == DANGER_BG && r.rect.contains(x_center))),
            "the armed close mark must paint the danger fill"
        );

        // Second click removes; the arm is cleared so the next sheet's close
        // mark can never come up pre-armed (the stale-confirm bug).
        click(&mut app, x_center);
        {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(
                ed.grid.sheets.len(),
                sheets_before,
                "second close-mark click removes the sheet"
            );
            assert!(
                ed.remove_sheet_confirm.is_none(),
                "removal must clear the arm"
            );
        }

        // Arming then navigating to another tab disarms.
        let out5 = run(&mut app, vec![]);
        let all5 = texts(&out5);
        let (_, sel5) = all5
            .iter()
            .find(|(t, _)| *t == "Extra B")
            .expect("Extra B selected after removal");
        let x5 = egui::pos2(sel5.right() + 18.0, (sel5.top() + sel5.bottom()) * 0.5);
        click(&mut app, x5);
        assert!(
            app.editor.as_ref().unwrap().remove_sheet_confirm.is_some(),
            "arm Extra B's close mark"
        );
        let (_, other) = all5
            .iter()
            .find(|(t, _)| *t == "Extra A")
            .expect("Extra A tab text");
        let other_pos = egui::pos2(other.center().x, (other.top() + other.bottom()) * 0.5);
        click(&mut app, other_pos);
        assert!(
            app.editor.as_ref().unwrap().remove_sheet_confirm.is_none(),
            "switching tabs must disarm the pending removal"
        );
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// Regression: the compact ribbon. Group captions must share one
    /// baseline (fixed row height), adjacent groups must sit next to each
    /// other (the caption used to take `available_width` and blank out the
    /// strip), and the Color selector's popup falls back to the palette and
    /// then lists the worksheet's recent colors.
    #[test]
    fn ribbon_is_compact_and_color_popup_tracks_worksheet_recents() {
        let data_dir = std::env::temp_dir().join(format!("gl-ribbon-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).expect("temp data dir");
        let state = gridloom_app::initialize_state(&data_dir);
        let mut app = GridLoomApp::new(state, Arc::new(EventQueue::default()));
        app.editor = Some(editor_with(fixture_grid()));
        app.screen = Screen::Editor;

        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1195.0, 700.0));
        let draw = |app: &mut GridLoomApp, ctx: &egui::Context| {
            egui::TopBottomPanel::top("titlebar")
                .exact_height(38.0)
                .frame(egui::Frame::new().fill(TITLEBAR))
                .show(ctx, |ui| app.draw_titlebar(ui));
            egui::SidePanel::left("library")
                .default_width(192.0)
                .width_range(168.0..=280.0)
                .frame(
                    egui::Frame::new()
                        .fill(RAIL)
                        .stroke(stroke(1.0, STROKE))
                        .inner_margin(egui::Margin::same(12)),
                )
                .show(ctx, |ui| app.draw_library(ui));
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(BG)
                        .inner_margin(egui::Margin::symmetric(24, 20)),
                )
                .show(ctx, |ui| app.draw_editor(ui));
        };
        let press = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        // Advance the clock slightly per frame: popups fade in over
        // style.animation_time measured against input time, which stays at
        // zero in a fixed harness — every popup would render at opacity 0.
        // The step stays under egui's max_click_duration so synthetic
        // press+release pairs still count as clicks.
        let frame_time = std::cell::Cell::new(0.0f64);
        let run = |app: &mut GridLoomApp, events: Vec<egui::Event>| {
            let t = frame_time.get() + 0.02;
            frame_time.set(t);
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| draw(app, ctx))
        };
        // Settle a just-opened popup: past the sizing pass and far enough
        // through the fade-in that its shapes paint at full opacity.
        let settle = |app: &mut GridLoomApp| {
            let mut out = None;
            for _ in 0..10 {
                out = Some(run(app, vec![]));
            }
            out.expect("settle frames")
        };
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.job.text.clone(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect()
        };
        let click = |app: &mut GridLoomApp, pos: egui::Pos2| {
            let _ = run(app, vec![egui::Event::PointerMoved(pos)]);
            let _ = run(app, vec![press(pos)]);
            run(app, vec![release(pos)])
        };

        let _ = run(&mut app, vec![]);
        let out = run(&mut app, vec![]);
        let all = texts(&out);

        // 1. Home-tab group captions exist and sit on ONE baseline.
        let captions = [
            "Clipboard",
            "Font",
            "Color",
            "Alignment",
            "Number",
            "Editing",
        ];
        let baseline: Vec<f32> = captions
            .iter()
            .filter_map(|c| {
                all.iter()
                    .find(|(t, _)| t == c)
                    .map(|(_, r)| (r.top() + r.bottom()) * 0.5)
            })
            .collect();
        assert_eq!(
            baseline.len(),
            captions.len(),
            "every Home caption must be painted, found {baseline:?} for {captions:?}"
        );
        for y in &baseline[1..] {
            assert!(
                (y - baseline[0]).abs() < 0.5,
                "group captions must share one baseline, got {baseline:?}"
            );
        }

        // 2. The strip stays compact: with the library rail the six Home
        // groups span ~1250px (they scroll at narrow widths, as Excel's
        // do). The old layout stretched every caption to available_width
        // (~300px of blank per group), nearly doubling that span.
        let first = all
            .iter()
            .find(|(t, _)| t == captions[0])
            .map(|(_, r)| *r)
            .unwrap();
        let last = all
            .iter()
            .find(|(t, _)| t == captions[captions.len() - 1])
            .map(|(_, r)| *r)
            .unwrap();
        let span = last.right() - first.left();
        assert!(
            span < 1400.0,
            "Home groups span {span:.0}px — a caption took available_width again"
        );

        // 3. The fill selector popup opens on the palette (no recents yet).
        let (_, color_caption) = all
            .iter()
            .find(|(t, _)| *t == "Color")
            .expect("Color group caption painted");
        // The two selectors sit inside the Color group under the caption.
        let sel_y = color_caption.top() - 20.0;
        let fill_sel = egui::pos2(color_caption.left() - 22.0, sel_y);
        let _ = click(&mut app, fill_sel);
        let out_open = settle(&mut app);
        let open_texts = texts(&out_open);
        assert!(
            open_texts.iter().any(|(t, _)| t == "Palette"),
            "the fill selector popup must open showing the palette fallback"
        );
        // The first palette swatch: find the popup's swatch rect by its fill.
        let first = FILL_PALETTE[0];
        let first_color = rgb_to_color(first);
        let swatch = out_open.shapes.iter().find_map(|c| match &c.shape {
            egui::Shape::Rect(r) if r.fill == first_color && r.rect.width() < 24.0 => Some(r.rect),
            _ => None,
        });
        let Some(swatch) = swatch else {
            panic!("the popup's first palette swatch must be painted");
        };
        click(&mut app, swatch.center());
        {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(
                ed.recent_fills,
                vec![(ed.sheet, first)],
                "applying a color must record it as recent on this worksheet"
            );
            let (r, c) = ed.selected.expect("selection present");
            assert_eq!(
                ed.grid.sheets[ed.sheet].format_at(r, c).fill,
                Some(first),
                "the pick must apply to the selection"
            );
        }
        // Reopen: the popup now lists worksheet recents instead of the palette.
        let again_texts = {
            let _ = run(&mut app, vec![]);
            let all2 = texts(&run(&mut app, vec![]));
            let (_, cap) = all2
                .iter()
                .find(|(t, _)| *t == "Color")
                .expect("Color caption");
            let _ = click(&mut app, egui::pos2(cap.left() - 22.0, cap.top() - 20.0));
            texts(&settle(&mut app))
        };
        assert!(
            again_texts
                .iter()
                .any(|(t, _)| t == "Recent on this worksheet"),
            "the popup must list the worksheet's recent colors once they exist"
        );

        // 4. Recency is per worksheet: colors from another sheet don't show.
        let other = (app.editor.as_ref().unwrap().sheet + 1) as usize;
        let other_rgb = FILL_PALETTE[1];
        EditorState::remember_recent(
            &mut app.editor.as_mut().unwrap().recent_fills,
            other,
            other_rgb,
        );
        assert!(
            !EditorState::recent_on_sheet(
                &app.editor.as_ref().unwrap().recent_fills,
                app.editor.as_ref().unwrap().sheet
            )
            .contains(&other_rgb),
            "another worksheet's colors must not appear in this sheet's popup"
        );
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// Regression: formula suggestions — "=SU" lists the catalog matches
    /// under the bar, Tab accepts the top one, and the trailing-partial
    /// helper only fires mid-formula.
    #[test]
    fn formula_bar_suggests_functions() {
        assert_eq!(trailing_partial_function("=SU"), "SU");
        assert_eq!(trailing_partial_function("=IF(A1,LE"), "LE");
        assert_eq!(
            innermost_open_function("=SUMIF(A1:A3,SUM(1,2"),
            Some("SUM".into()),
            "the innermost open function guides the argument hint"
        );
        assert_eq!(
            innermost_open_function("=SUM(A1)"),
            None,
            "closed: no guide"
        );
        assert_eq!(innermost_open_function("=SUM("), Some("SUM".into()));
        assert_eq!(trailing_partial_function("=SUM(A1)"), "");
        assert_eq!(trailing_partial_function("SUM(A1)"), "");
        assert_eq!(trailing_partial_function(""), "");
        assert_eq!(
            formula_suggestions("SU", 6),
            vec!["SUM", "SUMIF"],
            "prefix matches, catalog order"
        );
        assert!(formula_suggestions("ZZZ", 6).is_empty());
        let mut buffer = "=SU".to_string();
        accept_formula_suggestion(&mut buffer, "SUM");
        assert_eq!(buffer, "=SUM(");

        let data_dir = std::env::temp_dir().join(format!("gl-fxsug-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).expect("temp data dir");
        let state = gridloom_app::initialize_state(&data_dir);
        let mut app = GridLoomApp::new(state, Arc::new(EventQueue::default()));
        let mut editor = editor_with(fixture_grid());
        editor.formula_buffer = "=SU".to_string();
        editor.formula_focus = true;
        app.editor = Some(editor);
        app.screen = Screen::Editor;

        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1195.0, 700.0));
        let run = |app: &mut GridLoomApp, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
            })
        };
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.job.text.clone(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect()
        };

        let _ = run(&mut app, vec![]);
        let _ = run(&mut app, vec![]); // the Area's first frame is egui's invisible sizing pass
        let out = run(&mut app, vec![]);
        let all = texts(&out);
        assert!(
            all.iter().any(|(t, _)| t == "SUM"),
            "typing =SU must list SUM in the suggestion popup"
        );
        assert!(
            !all.iter().any(|(t, _)| t == "AVERAGE"),
            "non-matching functions must not appear"
        );
        // Tab accepts the top match into the buffer.
        let tab = egui::Event::Key {
            key: egui::Key::Tab,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
            physical_key: None,
        };
        let _ = run(&mut app, vec![tab]);
        let _ = run(&mut app, vec![]);
        assert_eq!(
            app.editor.as_ref().unwrap().formula_buffer,
            "=SUM(",
            "Tab must accept the top suggestion"
        );
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// Regression: pressing a cell sets the anchor on press and sweeping
    /// with the button held extends the range; merging that range keeps
    /// every value, concatenated row-major into the anchor cell.
    #[test]
    fn drag_selects_a_range_and_merge_keeps_every_value() {
        let data_dir = std::env::temp_dir().join(format!("gl-drag-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).expect("temp data dir");
        let state = gridloom_app::initialize_state(&data_dir);
        let mut app = GridLoomApp::new(state, Arc::new(EventQueue::default()));
        app.editor = Some(editor_with(fixture_grid()));
        app.screen = Screen::Editor;

        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1195.0, 700.0));
        let run = |app: &mut GridLoomApp, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
            })
        };
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.job.text.clone(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect()
        };
        let press = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };

        let _ = run(&mut app, vec![]);
        let all = texts(&run(&mut app, vec![]));
        let center = |label: &str| {
            all.iter()
                .find(|(t, _)| t == label)
                .map(|(_, r)| r.center())
                .unwrap_or_else(|| panic!("cell {label} not painted"))
        };
        let a1 = center("10");
        let b2 = center("40");
        // Press A1, sweep to B2 across frames, release.
        let _ = run(&mut app, vec![egui::Event::PointerMoved(a1)]);
        let _ = run(&mut app, vec![press(a1)]);
        let mid = egui::pos2((a1.x + b2.x) * 0.5, (a1.y + b2.y) * 0.5);
        let _ = run(&mut app, vec![egui::Event::PointerMoved(mid)]);
        let _ = run(&mut app, vec![egui::Event::PointerMoved(b2)]);
        {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(ed.selected, Some((0, 0)), "press sets the anchor");
            assert_eq!(
                ed.range_end,
                Some((1, 1)),
                "sweeping with the button held extends the range"
            );
        }
        let _ = run(&mut app, vec![release(b2)]);
        {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(
                ed.range_end,
                Some((1, 1)),
                "a swept release is a drag, not a click, so the range survives"
            );
        }
        app.ribbon_merge(false);
        {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(ed.grid.sheets[ed.sheet].merges, vec![(0, 0, 1, 1)]);
            assert_eq!(
                ed.grid.sheets[ed.sheet].cell(0, 0),
                &gridloom_core::edit::GridValue::Text("10 20 30 40".to_string()),
                "merge keeps every value, row-major, in the anchor"
            );
            assert_eq!(
                ed.grid.sheets[ed.sheet].cell(1, 1),
                &gridloom_core::edit::GridValue::Empty
            );
        }
        // Visual merge (Excel pane model): the anchor paints a strip as
        // wide as the whole merge, and the covered row paints its own
        // slice — the region reads as one cell without any spanning
        // overpaint that the scroll area could cover.
        let out = run(&mut app, vec![]);
        let anchor_strip = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.fill == ACCENT_SOFT && r.rect.width() > 90.0 => {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("the merged anchor must paint a merge-wide strip");
        let covered_strip = out.shapes.iter().any(|c| match &c.shape {
            egui::Shape::Rect(r) => {
                (r.rect.left() - anchor_strip.left()).abs() < 2.0
                    && (r.rect.top() - anchor_strip.bottom()).abs() < 2.0
                    && r.rect.height() > 15.0
            }
            _ => false,
        });
        assert!(
            covered_strip,
            "the covered row of a merge must paint its own slice directly below the anchor"
        );
        for zoom in [0.5, 0.7, 1.0, 1.3, 2.0] {
            app.editor.as_mut().unwrap().zoom = zoom;
            let out = run(&mut app, vec![]);
            let strips: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == ACCENT_SOFT
                            && rect.rect.left() == anchor_strip.left()
                            && rect.rect.top() >= anchor_strip.top() - 0.5
                            && rect.rect.width() > 90.0 * zoom =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(strips.len(), 2, "A1:B2 at {zoom}");
            assert!(
                (strips[1].top() - strips[0].bottom()).abs() < 0.1,
                "gap at {zoom}"
            );
            let area = strips[0].union(strips[1]);
            let right_edge = out
                .shapes
                .iter()
                .filter(|s| {
                    matches!(&s.shape,
                        egui::Shape::LineSegment { points, stroke } if stroke.color == ACCENT_INK
                            && points[0].x == area.right() && points[1].x == area.right()
                            && area.contains(points[0]) && area.contains(points[1])
                    )
                })
                .count();
            assert_eq!(right_edge, 2, "right outline at {zoom}");
            assert!(
                !out.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::LineSegment { points, .. }
                        if area.shrink(1.0).contains(points[0].lerp(points[1], 0.5))
                )),
                "internal edge at {zoom}"
            );
        }
        let ed = app.editor.as_mut().unwrap();
        ed.undo();
        ed.select_cell(1, 0);
        ed.active_sheet_mut().ensure(2, 0);
        ed.active_sheet_mut().rows[2][0] = gridloom_core::edit::GridValue::Number(90.0);
        ed.ribbon_tab = RibbonTab::Data;
        let click_action = |app: &mut GridLoomApp, label: &str| {
            let _ = run(app, vec![]);
            let menu = texts(&run(app, vec![]));
            let pos = menu
                .iter()
                .find(|(text, _)| text == label)
                .unwrap()
                .1
                .center();
            let _ = run(app, vec![egui::Event::PointerMoved(pos)]);
            let _ = run(app, vec![press(pos)]);
            let _ = run(app, vec![release(pos)]);
        };
        click_action(&mut app, "By cell value");
        let filtered = app.editor.as_ref().unwrap().active_sheet();
        assert!(filtered.hidden_rows.contains(&2));
        assert!(!filtered.hidden_rows.contains(&1));
        click_action(&mut app, "Clear filter");
        let ed = app.editor.as_mut().unwrap();
        assert!(ed.active_sheet().hidden_rows.is_empty());
        ed.undo();
        assert!(ed.active_sheet().hidden_rows.contains(&2));
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// Regression for the user-reported bugs: a pure vertical drag A1:A5
    /// must select exactly that column box (no horizontal cells), merging
    /// it must produce one region covering all five rows, and editing the
    /// merged cell must not blank the row's other cells.
    #[test]
    fn vertical_drag_merge_and_incell_edit_behave() {
        let data_dir = std::env::temp_dir().join(format!("gl-vdrag-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).expect("temp data dir");
        let state = gridloom_app::initialize_state(&data_dir);
        let mut app = GridLoomApp::new(state, Arc::new(EventQueue::default()));
        app.editor = Some(editor_with(fixture_grid()));
        app.screen = Screen::Editor;

        let ctx = egui::Context::default();
        apply_fonts(&ctx);
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1195.0, 700.0));
        let run = |app: &mut GridLoomApp, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_editor(ui));
            })
        };
        let texts = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.job.text.clone(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect()
        };
        let press = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };

        let _ = run(&mut app, vec![]);
        let all = texts(&run(&mut app, vec![]));
        let center = |label: &str| {
            all.iter()
                .find(|(t, _)| t == label)
                .map(|(_, r)| r.center())
                .unwrap_or_else(|| panic!("cell {label} not painted"))
        };
        // Column A: the fixture paints 10 (A1), 30 (A2); rows continue below.
        // B1 also displays 30 now (the formula preview recomputes it), so
        // A2 is the "30" in A's column below A1, not the first "30" painted.
        let a1 = center("10");
        let a2 = all
            .iter()
            .filter(|(t, r)| t == "30" && r.center().y > a1.y)
            .min_by_key(|(_, r)| ((r.center().x - a1.x).abs() * 1000.0) as i64)
            .map(|(_, r)| r.center())
            .expect("A2 painted");
        let row_step = a2.y - a1.y;
        let a5 = egui::pos2(a1.x, a1.y + row_step * 4.0);
        // Press A1, sweep straight down one cell per frame, release on A5.
        let _ = run(&mut app, vec![egui::Event::PointerMoved(a1)]);
        let _ = run(&mut app, vec![press(a1)]);
        for i in 1..=4 {
            let _ = run(
                &mut app,
                vec![egui::Event::PointerMoved(egui::pos2(
                    a1.x,
                    a1.y + row_step * i as f32,
                ))],
            );
        }
        {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(ed.selected, Some((0, 0)), "anchor stays at A1");
            assert_eq!(
                ed.range_end,
                Some((4, 0)),
                "a straight vertical drag ends exactly at A5"
            );
            let b1_in = range_rect(ed.selected, ed.range_end).is_some_and(|b| b.contains(&(0, 1)));
            assert!(!b1_in, "B1 must not be part of a vertical A1:A5 drag");
        }
        let _ = run(&mut app, vec![release(a5)]);
        let secondary = |pressed| egui::Event::PointerButton {
            pos: a5,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        let _ = run(&mut app, vec![secondary(true)]);
        let _ = run(&mut app, vec![secondary(false)]);
        let menu = texts(&run(&mut app, vec![]));
        let merge = menu
            .iter()
            .find(|(t, _)| t == "Merge cells")
            .expect("merge action")
            .1
            .center();
        let _ = run(&mut app, vec![egui::Event::PointerMoved(merge)]);
        let _ = run(&mut app, vec![press(merge)]);
        let _ = run(&mut app, vec![release(merge)]);
        {
            let ed = app.editor.as_ref().unwrap();
            assert_eq!(
                ed.grid.sheets[ed.sheet].merges,
                vec![(0, 0, 4, 0)],
                "merging A1:A5 creates exactly one region covering all five rows"
            );
            assert_eq!(ed.formula_buffer, "10 30");
        }
        let painted = run(&mut app, vec![]);
        let (i, center) = painted
            .shapes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, s)| {
                if let egui::Shape::Text(t) = &s.shape
                    && t.galley.job.text == "10 30"
                    && t.pos.y > a1.y - row_step / 2.0
                {
                    let center = t.galley.rect.translate(t.pos.to_vec2()).center();
                    if s.clip_rect.contains(center) {
                        return Some((i, center));
                    }
                }
                None
            })
            .expect("visible merged text");
        assert!(!painted.shapes[i+1..].iter().any(|s| matches!(&s.shape,
            egui::Shape::Rect(rect) if rect.fill.a() == 255 && rect.rect.contains(center) && s.clip_rect.contains(center)
        )), "later row fills obscure the merged text");
        // While the in-cell editor is open on the merged anchor, the rest
        // of row 1 must still paint (the old early-return blanked them).
        let _ = run(&mut app, vec![egui::Event::PointerMoved(a1)]);
        let _ = run(&mut app, vec![press(a1)]);
        let _ = run(&mut app, vec![release(a1)]);
        let _ = run(&mut app, vec![press(a1)]);
        let _ = run(&mut app, vec![release(a1)]);
        let editing = app.editor.as_ref().unwrap().cell_edit.is_some();
        let out = run(&mut app, vec![]);
        let during = texts(&out);
        // B1 displays its previewed result (30), in row 1 right of A1.
        let b1_painted = during.iter().any(|(t, r)| {
            t == "30"
                && r.top() < 300.0
                && (r.center().y - a1.y).abs() < row_step / 2.0
                && r.center().x > a1.x + 30.0
        });
        assert!(
            !editing || b1_painted,
            "editing a cell must not blank its horizontal neighbours"
        );
        // Freeze the header row like a real workbook, then re-render: a
        // merge crossing the frozen boundary must paint a slice in EVERY
        // pane row (the old spanning rect was overpainted by the scroll
        // area and the merge visually fell apart below the header).
        app.editor.as_mut().unwrap().active_sheet_mut().freeze_rows = 1;
        let _ = run(&mut app, vec![]);
        let out = run(&mut app, vec![]);
        // Derive the anchor slice's geometry from the paint itself.
        let anchor_strip = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Rect(rect)
                    if rect.rect.contains(a1)
                        && rect.rect.width() > 40.0
                        && rect.rect.height() > 15.0
                        && rect.rect.height() < 40.0 =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .expect("the merged anchor's row slice must paint");
        let col_left = anchor_strip.left();
        // Chain the merge's row slices downward: frozen pane and scroll
        // pane are separate passes, so slice tops are not uniform — only
        // their existence and order matter.
        let mut tops: Vec<f32> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(rect)
                    if (rect.rect.left() - col_left).abs() < 2.0
                        && rect.rect.width() > 40.0
                        && rect.rect.height() > 15.0
                        && rect.rect.height() < 40.0
                        && (rect.fill == BG_CARD || rect.fill == ACCENT_SOFT) =>
                {
                    Some(rect.rect.top())
                }
                _ => None,
            })
            .collect();
        tops.sort_by(|a, b| a.total_cmp(b));
        tops.dedup_by(|a, b| (*a - *b).abs() < 2.0);
        for row in 0..5 {
            let top = anchor_strip.top() + row as f32 * anchor_strip.height();
            assert!(
                tops.iter().any(|y| (y - top).abs() < 0.5),
                "gap at {top}, rows {tops:?}"
            );
        }
        let interior_top = anchor_strip.top() + 1.0;
        let interior_bottom = anchor_strip.top() + 5.0 * anchor_strip.height() - 1.0;
        let crossing = out.shapes.iter().any(|c| match &c.shape {
            egui::Shape::LineSegment {
                points: line,
                stroke,
            } => {
                let (a, b) = (line[0], line[1]);
                let horizontal = (a.y - b.y).abs() < 0.5;
                let inside_x = a.x.min(b.x) < anchor_strip.right() && a.x.max(b.x) > col_left;
                horizontal
                    && inside_x
                    && a.y > interior_top
                    && a.y < interior_bottom
                    && stroke.width > 0.0
            }
            _ => false,
        });
        assert!(
            !crossing,
            "a merged region must have no internal gridlines (strip model)"
        );
        let _ = run(&mut app, vec![egui::Event::PointerMoved(a5)]);
        let _ = run(&mut app, vec![press(a5)]);
        let _ = run(&mut app, vec![release(a5)]);
        let ed = app.editor.as_mut().unwrap();
        assert_eq!(ed.selection_bounds(), Some((0, 0, 4, 0)));
        let arrow = |key, shift| egui::Event::Key {
            key,
            pressed: true,
            repeat: false,
            physical_key: None,
            modifiers: egui::Modifiers {
                shift,
                ..Default::default()
            },
        };
        let _ = run(&mut app, vec![arrow(egui::Key::ArrowDown, false)]);
        assert_eq!(
            app.editor.as_ref().unwrap().selection_bounds(),
            Some((5, 0, 5, 0))
        );
        let _ = run(&mut app, vec![arrow(egui::Key::ArrowUp, false)]);
        let ed = app.editor.as_mut().unwrap();
        assert_eq!(ed.selection_bounds(), Some((0, 0, 4, 0)));
        ed.selected = Some((0, 1));
        ed.range_end = Some((4, 0));
        app.ribbon_merge(true);
        assert!(
            app.editor
                .as_ref()
                .unwrap()
                .active_sheet()
                .merges
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&data_dir);
    }
}
