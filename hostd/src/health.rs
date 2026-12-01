//! Adapter health is distinct from the user's requested scanning state.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Disabled,
    Initializing,
    Running,
    Paused,
    #[cfg(any(target_os = "macos", test))]
    Blocked,
    Unavailable,
    Stopped,
}
#[derive(Clone, Copy)]
pub enum Scanner {
    Cellular,
    Ble,
    Wifi,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Health {
    pub state: Phase,
    pub reason: &'static str,
}
impl Default for Health {
    fn default() -> Self {
        Self {
            state: Phase::Initializing,
            reason: "not_started",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub cellular: Health,
    pub ble: Health,
    pub wifi: Health,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            ble: Health::default(),
            wifi: Health::default(),
            cellular: Health {
                state: Phase::Disabled,
                reason: "not_assigned",
            },
        }
    }
}

/// Bounded source-owned causes, independent of untrusted helper error text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiverFailure {
    Unknown,
    HelperIncompatible,
    SerialNoRecords,
    SerialTransport,
    ExternalReceiver,
}
impl ReceiverFailure {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Unknown => "receiver_task_failed",
            Self::HelperIncompatible => "receiver_helper_incompatible",
            Self::SerialNoRecords => "serial_no_valid_records",
            Self::SerialTransport => "serial_transport_failed",
            Self::ExternalReceiver => "external_receiver_failed",
        }
    }
    pub fn wrap(self, source: std::io::Error) -> std::io::Error {
        std::io::Error::new(
            source.kind(),
            ReceiverError {
                failure: self,
                source,
            },
        )
    }
    pub fn from_error(error: &std::io::Error) -> Self {
        error
            .get_ref()
            .and_then(|e| e.downcast_ref::<ReceiverError>())
            .map_or(Self::Unknown, |e| e.failure)
    }
}
#[derive(Debug)]
struct ReceiverError {
    failure: ReceiverFailure,
    source: std::io::Error,
}
impl std::fmt::Display for ReceiverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.source.fmt(f)
    }
}
impl std::error::Error for ReceiverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    #[test]
    fn classified_errors_preserve_kind_text_and_source() {
        let error = ReceiverFailure::SerialNoRecords
            .wrap(std::io::Error::new(std::io::ErrorKind::TimedOut, "fixture"));
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(error.to_string(), "fixture");
        assert_eq!(
            ReceiverFailure::from_error(&error),
            ReceiverFailure::SerialNoRecords
        );
        assert!(error.get_ref().unwrap().source().is_some());
        assert_eq!(
            ReceiverFailure::from_error(&std::io::Error::other("serial_no_valid_records")),
            ReceiverFailure::Unknown
        );
    }
}
