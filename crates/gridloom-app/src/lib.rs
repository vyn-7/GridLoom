//! Toolkit-agnostic application layer for GridLoom.
//!
//! This crate owns the validated actions, local database state, background
//! scan workers, and event payloads that used to live in the Tauri shell. It
//! does not depend on any UI toolkit so the same behavior can be driven by
//! native desktop and later mobile frontends, and tested headlessly.
//!
//! It never exposes a generic filesystem or shell bridge: the UI selects a
//! folder or supplies a path, and every action validates its inputs here.
//!
//! AI assistance: see `docs/17_AI_USAGE_LOG.md` (pure-Rust migration entry).

pub mod errors;
pub mod events;
pub mod paths;
pub mod service;
pub mod types;

pub use errors::AppError;
pub use events::{AppEvent, ChannelSink, EventSink};
pub use paths::{
    APP_IDENTIFIER, DATABASE_FILE_NAME, default_data_dir, initialize_default, initialize_state,
};
pub use service::AppState;
pub use types::{
    AppInfo, CancelScanResult, LimitsInfo, ProjectSummary, ScanFinishedEvent, ScanProgressEvent,
    ScanStarted,
};
