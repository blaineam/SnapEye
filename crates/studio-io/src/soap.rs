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

/// Plain HTTP or HTTPS for `studio-camera`'s vendor profiles (Axis, Reolink, Dahua, Hikvision,
/// PTZOptics): the same pinned-certificate rules as [`TlsSoapTransport`].
pub struct TlsHttp {
    pub timeout: Duration,
    pub pin: Option<String>,
}

impl TlsHttp {
    pub fn new(pin: Option<String>) -> Self {
        Self {
            timeout: Duration::from_secs(5),
            pin,
        }
    }
}

impl studio_camera::http::Http for TlsHttp {
    fn send(
        &mut self,
        req: &studio_camera::http::HttpRequest,
    ) -> Result<studio_camera::http::HttpResponse, CamError> {
        let u = Url::parse(&req.url)
            .ok_or_else(|| CamError::Io(format!("not a camera address: {}", req.url)))?;
        let mut headers: Vec<(&str, String)> = vec![("Accept", "*/*".to_owned())];
        for (k, v) in &req.headers {
            headers.push((k.as_str(), v.clone()));
        }
        let body = match &req.body {
            Some((ct, b)) => {
                headers.push(("Content-Type", ct.clone()));
                b.as_str()
            }
            None => "",
        };
        let r = request(
            &u,
            &req.method,
            &headers,
            body,
            self.timeout,
            self.pin.as_deref(),
        )
        .map_err(|e| match e {
            HttpError::Unreachable(_) => CamError::Timeout,
            other => CamError::Io(other.to_string()),
        })?;
        Ok(studio_camera::http::HttpResponse {
            status: r.status,
            headers: r
                .headers
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect(),
            body: r.body,
        })
    }
}

/// The lookup `studio_camera::factory::standard` wants: a camera's credential account to the
/// `user:password` text kept in the operating system's credential store.
pub fn credential_lookup(
    store: std::sync::Arc<dyn crate::secrets::SecretStore>,
) -> studio_camera::factory::CredentialLookup {
    Box::new(move |account| store.get(account).ok().flatten())
}
