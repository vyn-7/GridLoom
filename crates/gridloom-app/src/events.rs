use std::sync::mpsc::Sender;

use crate::types::{ScanFinishedEvent, ScanProgressEvent};

/// Events emitted from scan worker threads toward the UI/application host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppEvent {
    ScanProgress(ScanProgressEvent),
    ScanFinished(ScanFinishedEvent),
}

/// Receives scan events. Implementations must not block the scan worker for
/// long; the UI host typically forwards them to its event loop.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: AppEvent);
}

/// Simple channel-backed sink used by tests and native UI event loops.
#[derive(Debug, Clone)]
pub struct ChannelSink {
    sender: Sender<AppEvent>,
}

impl ChannelSink {
    pub fn new(sender: Sender<AppEvent>) -> Self {
        Self { sender }
    }
}

impl EventSink for ChannelSink {
    fn emit(&self, event: AppEvent) {
        // A closed receiver means the listener went away; the scan still
        // completes and persists honestly without panicking the worker.
        let _ = self.sender.send(event);
    }
}
