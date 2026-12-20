//! Benchmark harness for GridLoom's scan pipeline.
//!
//! Runs `scan_directory` repeatedly over a folder and reports per-iteration
//! wall-clock timings plus a determinism check (the structured result must be
//! identical across iterations for the same bytes and analyzer version).
//!
//! No external benchmark framework is used: Phase 6 needs repeatable numbers
//! on named synthetic fixtures, not statistical competition with criterion.
//! Timings are machine-specific and are recorded as such in
//! `docs/22_PHASE6_EVIDENCE.md`.
//!
//! Usage: `gridloom-bench [FOLDER] [ITERATIONS]` (defaults: `fixtures`, `7`).

use std::path::PathBuf;
use std::time::Instant;

use gridloom_core::domain::ScanReport;
use gridloom_core::limits::ScanLimits;
use gridloom_core::scan::scan_directory;

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(default_fixture_folder);
    let iterations: usize = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(7)
        .clamp(1, 100);

    if !folder.is_dir() {
        eprintln!("error: {} is not a directory", folder.display());
        std::process::exit(2);
    }

    println!(
        "gridloom-bench: folder={} iterations={iterations}",
        folder.display()
    );

    // Warm-up (not recorded): warms the page cache and lazy statics.
    let warmup = scan_directory(&folder, &ScanLimits::default())
        .unwrap_or_else(|error| panic!("warm-up scan failed: {error:?}"));
    println!(
        "warm-up: {} candidate files, {} findings",
        warmup.totals.candidate_files, warmup.totals.findings_total
    );

    let mut durations_ms: Vec<f64> = Vec::with_capacity(iterations);
    let mut reference: Option<ScanReport> = None;

    for iteration in 1..=iterations {
        let start = Instant::now();
        let report = scan_directory(&folder, &ScanLimits::default())
            .unwrap_or_else(|error| panic!("scan failed on iteration {iteration}: {error:?}"));
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        durations_ms.push(elapsed);

        if let Some(previous) = &reference {
            if previous != &report {
                eprintln!(
                    "error: iteration {iteration} result differs from iteration 1; \
                     the pipeline must be deterministic for the same bytes"
                );
                std::process::exit(1);
            }
        } else {
            reference = Some(report);
        }

        println!("iteration {iteration}: {elapsed:.1} ms");
    }

    let report = reference.expect("at least one iteration ran");
    durations_ms.sort_by(|a, b| a.total_cmp(b));
    let min = durations_ms[0];
    let max = durations_ms[durations_ms.len() - 1];
    let median = percentile(&durations_ms, 50.0);
    let p95 = percentile(&durations_ms, 95.0);

    println!("determinism: identical result across all {iterations} iterations");
    println!(
        "totals: candidate_files={} parsed={} partial={} failed={} findings={}",
        report.totals.candidate_files,
        report.totals.parsed_files,
        report.totals.partial_files,
        report.totals.failed_files,
        report.totals.findings_total,
    );
    println!("timings ms: min {min:.1} / median {median:.1} / p95 {p95:.1} / max {max:.1}");
}

fn default_fixture_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// Linear-interpolated percentile of an ascending-sorted sample.
fn percentile(sorted: &[f64], p: f64) -> f64 {
    assert!(!sorted.is_empty(), "percentile of empty sample");
    assert!((0.0..=100.0).contains(&p), "percentile out of range");
    if sorted.len() == 1 {
        return sorted[0];
    }
    let rank = (p / 100.0) * (sorted.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    let fraction = rank - lower as f64;
    sorted[lower] + (sorted[upper] - sorted[lower]) * fraction
}

#[cfg(test)]
mod tests {
    use super::percentile;

    #[test]
    fn percentile_interpolates_and_handles_single_sample() {
        let sample = [10.0, 20.0, 30.0, 40.0];
        assert_eq!(percentile(&sample, 0.0), 10.0);
        assert_eq!(percentile(&sample, 50.0), 25.0);
        assert_eq!(percentile(&sample, 100.0), 40.0);
        assert!((percentile(&sample, 95.0) - 38.5).abs() < 1e-9);
        assert_eq!(percentile(&[7.0], 95.0), 7.0);
    }

    #[test]
    #[should_panic(expected = "percentile of empty sample")]
    fn percentile_rejects_empty_sample() {
        let _ = percentile(&[], 50.0);
    }
}
