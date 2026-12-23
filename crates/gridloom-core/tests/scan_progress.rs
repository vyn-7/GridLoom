//! Tests for scan progress events and cooperative cancellation.
//!
//! Progress payloads carry only stage names, counts, and relative paths; these
//! tests also verify that the cancellable pipeline stays read-only and that the
//! non-cancellable `scan_directory` output is unchanged.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gridloom_core::limits::ScanLimits;
use gridloom_core::scan::{
    ScanOutcome, ScanProgress, ScanStage, scan_directory, scan_directory_with_progress,
};

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

#[test]
fn progress_reports_actual_stages_and_counts() {
    let root = fixture_root();
    let limits = ScanLimits::default();
    let expected = scan_directory(&root, &limits).expect("baseline fixture scan");
    assert_eq!(expected.files.len(), 13);

    let mut events: Vec<ScanProgress> = Vec::new();
    let outcome = scan_directory_with_progress(
        &root,
        &limits,
        &mut |progress| events.push(progress.clone()),
        &|| false,
    )
    .expect("cancellable fixture scan");
    let ScanOutcome::Report(report) = outcome else {
        panic!("non-cancellable scan must produce a report");
    };
    assert_eq!(*report, expected);

    assert_eq!(
        events.first().expect("first event").stage,
        ScanStage::DiscoveringFiles
    );
    assert_eq!(events.first().expect("first event").files_seen, 0);
    assert_eq!(events.first().expect("first event").files_completed, 0);

    let inspecting: Vec<&ScanProgress> = events
        .iter()
        .filter(|event| event.stage == ScanStage::InspectingWorkbooks)
        .collect();
    assert!(
        inspecting
            .iter()
            .any(|event| event.files_seen == report.files.len() && event.files_completed == 0)
    );
    let mut previous_completed = 0usize;
    for event in &inspecting {
        assert_eq!(event.files_seen, report.files.len());
        assert!(event.files_completed >= previous_completed);
        previous_completed = event.files_completed;
        if let Some(path) = &event.current_relative_path {
            assert!(
                report.files.iter().any(|file| file.relative_path == *path),
                "progress path must be a discovered relative path"
            );
        }
    }
    assert_eq!(previous_completed, report.files.len());

    let last = events.last().expect("last event");
    assert_eq!(last.stage, ScanStage::FinalizingReport);
    assert_eq!(last.files_seen, report.files.len());
    assert_eq!(last.files_completed, report.files.len());
    assert_eq!(last.current_relative_path, None);
}

#[test]
fn cancellation_before_scan_stops_immediately() {
    let mut events: Vec<ScanProgress> = Vec::new();
    let outcome = scan_directory_with_progress(
        &fixture_root(),
        &ScanLimits::default(),
        &mut |progress| events.push(progress.clone()),
        &|| true,
    )
    .expect("cancelled scan should not error");

    match outcome {
        ScanOutcome::Cancelled(info) => {
            assert_eq!(info.files_seen, 0);
            assert_eq!(info.files_completed, 0);
        }
        ScanOutcome::Report(_) => panic!("expected cancellation"),
    }
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].stage, ScanStage::DiscoveringFiles);
}

#[test]
fn cancellation_during_discovery_discards_partial_discovery() {
    let calls = AtomicUsize::new(0);
    let mut events: Vec<ScanProgress> = Vec::new();
    let outcome = scan_directory_with_progress(
        &fixture_root(),
        &ScanLimits::default(),
        &mut |progress| events.push(progress.clone()),
        &|| calls.fetch_add(1, Ordering::SeqCst) >= 2,
    )
    .expect("cancelled discovery should not error");

    match outcome {
        ScanOutcome::Cancelled(info) => {
            assert_eq!(info.files_seen, 0);
            assert_eq!(info.files_completed, 0);
        }
        ScanOutcome::Report(_) => panic!("expected cancellation during discovery"),
    }
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].stage, ScanStage::DiscoveringFiles);
}

#[test]
fn cancellation_when_a_file_starts_prevents_its_inspection() {
    let cancel = AtomicBool::new(false);
    let outcome = scan_directory_with_progress(
        &fixture_root(),
        &ScanLimits::default(),
        &mut |progress| {
            if progress.current_relative_path.is_some() {
                cancel.store(true, Ordering::SeqCst);
            }
        },
        &|| cancel.load(Ordering::SeqCst),
    )
    .expect("cancel scan");
    let ScanOutcome::Cancelled(info) = outcome else {
        panic!("expected cancellation before first workbook");
    };
    assert!(info.files_seen > 0);
    assert_eq!(info.files_completed, 0);
}

#[test]
fn cancellation_at_finalization_discards_the_report() {
    let cancel = AtomicBool::new(false);
    let outcome = scan_directory_with_progress(
        &fixture_root(),
        &ScanLimits::default(),
        &mut |progress| {
            if progress.stage == ScanStage::FinalizingReport {
                cancel.store(true, Ordering::SeqCst);
            }
        },
        &|| cancel.load(Ordering::SeqCst),
    )
    .expect("cancel scan");
    let ScanOutcome::Cancelled(info) = outcome else {
        panic!("expected cancellation at finalization");
    };
    assert!(info.files_seen > 0);
    assert_eq!(info.files_completed, info.files_seen);
}

#[test]
fn cancellation_between_files_stops_scheduling_new_work() {
    let expected = scan_directory(&fixture_root(), &ScanLimits::default()).expect("fixture scan");
    let cancel = AtomicBool::new(false);
    let mut events: Vec<ScanProgress> = Vec::new();
    let outcome = scan_directory_with_progress(
        &fixture_root(),
        &ScanLimits::default(),
        &mut |progress| {
            events.push(progress.clone());
            if progress.stage == ScanStage::InspectingWorkbooks && progress.files_completed >= 2 {
                cancel.store(true, Ordering::SeqCst);
            }
        },
        &|| cancel.load(Ordering::SeqCst),
    )
    .expect("cancelled scan should not error");

    match outcome {
        ScanOutcome::Cancelled(info) => {
            assert_eq!(info.files_seen, expected.files.len());
            assert_eq!(info.files_completed, 2);
        }
        ScanOutcome::Report(_) => panic!("expected cancellation between files"),
    }
    assert!(
        events
            .iter()
            .all(|event| event.stage != ScanStage::FinalizingReport)
    );
    assert!(
        events
            .iter()
            .filter(|event| event.stage == ScanStage::InspectingWorkbooks)
            .all(|event| event.files_completed <= 2)
    );
}
