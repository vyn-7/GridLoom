//! Deterministic command-line scan harness for LWRK's analysis core.
//!
//! Usage: `lwrk-scan <folder>`
//! Prints the scan report as pretty JSON to stdout and exits 0. A root-level
//! scan error prints a short message to stderr and exits non-zero. No network
//! access, source modification, or formula/macro execution occurs here.

use std::path::PathBuf;
use std::process::ExitCode;

use lwrk_core::limits::ScanLimits;
use lwrk_core::scan::scan_directory;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let root = match (args.next(), args.next()) {
        (Some(arg), None) if arg == "-h" || arg == "--help" => {
            println!("usage: lwrk-scan <folder>");
            return ExitCode::SUCCESS;
        }
        (Some(root), None) => PathBuf::from(root),
        _ => {
            eprintln!("usage: lwrk-scan <folder>");
            return ExitCode::from(2);
        }
    };

    match scan_directory(&root, &ScanLimits::default()) {
        Ok(report) => match report.to_json_pretty() {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("could not serialize scan report: {error}");
                ExitCode::from(1)
            }
        },
        Err(error) => {
            eprintln!("scan failed: {error}");
            ExitCode::from(1)
        }
    }
}
