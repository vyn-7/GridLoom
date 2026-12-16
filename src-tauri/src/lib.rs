//! Minimal Tauri shell for Legacy Workbook Rescue Kit.
//!
//! This file is the only place in the desktop app that knows about Tauri. The
//! analysis core lives in `crates/lwrk-core` and is deliberately not wired to
//! the UI yet; product screens and scan commands arrive in later phases.

use serde::Serialize;

/// Static shell facts exposed to the frontend over typed IPC.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    name: &'static str,
    version: &'static str,
    static_analysis_only: bool,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        name: "Legacy Workbook Rescue Kit",
        version: env!("CARGO_PKG_VERSION"),
        static_analysis_only: true,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app_info])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}
