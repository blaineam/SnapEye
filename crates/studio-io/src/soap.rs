//! SOAP over HTTP or HTTPS for `studio-camera`'s ONVIF control: the transport it plugs in, so
//! cameras on https:// addresses work, with a pinned certificate for self-signed ones.

use crate::http::{request, HttpError, Url};
use std::time::Duration;
use studio_camera::control::CamError;
use studio_camera::onvif::SoapTransport;

pub struct TlsSoapTransport {
    pub timeout: Duration,
    /// SHA-256 of the one certificate to accept (from `CameraDescriptor::tls_pin`); with none,
    /// the system's trusted roots decide.
    pub pin: Option<String>,
}

impl TlsSoapTransport {
    pub fn new(pin: Option<String>) -> Self {
        Self {
            timeout: Duration::from_secs(5),
            pin,
        }
    }
}

impl SoapTransport for TlsSoapTransport {
    fn post(&mut self, url: &str, envelope: &str) -> Result<String, CamError> {
        let u =
            Url::parse(url).ok_or_else(|| CamError::Io(format!("not a camera address: {url}")))?;
        let r = request(
            &u,
            "POST",
            &[(
                "Content-Type",
                "application/soap+xml; charset=utf-8".to_owned(),
            )],
            envelope,
            self.timeout,
            self.pin.as_deref(),
        )
        .map_err(|e| match e {
            HttpError::Unreachable(_) => CamError::Timeout,
            other => CamError::Io(other.to_string()),
        })?;
        match r.status {
            200..=299 => Ok(r.body),
            401 | 403 => Err(CamError::Unauthorized),
            400 | 500 if r.body.contains("Fault") => Ok(r.body),
            s => Err(CamError::Protocol(format!("HTTP {s} from the camera"))),
        }
    }
}
