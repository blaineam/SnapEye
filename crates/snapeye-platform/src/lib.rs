//! Selects the capture backend for the current OS.

use snapeye_core::{Capabilities, CaptureBackend, CaptureTarget, Error, Frame, Result};

/// Placeholder backend that reports nothing supported. Replaced per-OS as
/// real backends land; keeps the workspace building on every platform.
pub struct UnimplementedBackend {
    os: &'static str,
}

impl CaptureBackend for UnimplementedBackend {
    fn name(&self) -> &'static str {
        self.os
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            notes: vec![format!("{} backend not implemented yet", self.os)],
            ..Default::default()
        }
    }

    fn capture_still(&mut self, _target: &CaptureTarget) -> Result<Frame> {
        Err(Error::Unsupported("backend not implemented yet"))
    }
}

pub fn default_backend() -> Box<dyn CaptureBackend> {
    Box::new(UnimplementedBackend {
        os: std::env::consts::OS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_reports_nothing_and_errors() {
        let mut b = default_backend();
        assert!(!b.capabilities().screen);
        assert!(b
            .capture_still(&CaptureTarget::Screen { monitor: None })
            .is_err());
    }
}
