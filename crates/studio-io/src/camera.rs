//! What every part of Studio that deals with network cameras agrees on: a camera is a
//! [`CameraDescriptor`]. Discovery produces them, the add-by-address flow completes them, the
//! RTSP source consumes them, and camera control (ONVIF services, vendor profiles, presets) reads
//! them. It holds no secret: credentials are named by `credential_account` and live in the
//! operating system's store (`secrets`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    WsDiscovery,
    Ssdp,
    Mdns,
    Ndi,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CameraDescriptor {
    /// Stable between runs: the ONVIF endpoint reference (`urn:uuid:...`) when known, else the
    /// address.
    pub id: String,
    /// What to show; the user may rename it.
    pub name: String,
    /// Host or IP address (no port, no path).
    pub host: String,
    /// The RTSP address of the main stream, without credentials: `rtsp://192.168.1.50:554/stream1`.
    pub rtsp_url: Option<String>,
    /// The ONVIF device service address, for camera control: `http://192.168.1.50/onvif/device_service`.
    pub onvif_xaddr: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    /// Account in the credential store (`secrets::SecretStore`) holding `user:password` for this
    /// camera. Never the password itself.
    pub credential_account: Option<String>,
    /// SHA-256 of the certificate the camera presented the first time (hex), for HTTPS/RTSPS
    /// trust on first use; see `tofu`.
    pub tls_pin: Option<String>,
    pub found_via: Vec<Found>,
}

impl CameraDescriptor {
    /// Combine what two discoveries learned about the same camera (the same `id` or `host`):
    /// fields already known win, missing ones are filled in, the sources are joined.
    pub fn merge(&mut self, other: &CameraDescriptor) {
        macro_rules! fill {
            ($($f:ident),*) => { $( if self.$f.is_none() { self.$f = other.$f.clone(); } )* };
        }
        fill!(
            rtsp_url,
            onvif_xaddr,
            manufacturer,
            model,
            firmware,
            serial,
            credential_account,
            tls_pin
        );
        if self.name.is_empty() {
            self.name = other.name.clone();
        }
        for f in &other.found_via {
            if !self.found_via.contains(f) {
                self.found_via.push(*f);
            }
        }
    }

    pub fn same_camera(&self, other: &CameraDescriptor) -> bool {
        (!self.id.is_empty() && self.id == other.id)
            || (!self.host.is_empty() && self.host == other.host)
    }
}

/// A list of cameras that several discoveries add to without duplicates.
#[derive(Debug, Default)]
pub struct CameraList(pub Vec<CameraDescriptor>);

impl CameraList {
    pub fn add(&mut self, c: CameraDescriptor) {
        if let Some(e) = self.0.iter_mut().find(|e| e.same_camera(&c)) {
            e.merge(&c);
        } else {
            self.0.push(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_discoveries_of_one_camera_become_one_entry() {
        let mut l = CameraList::default();
        l.add(CameraDescriptor {
            id: "urn:uuid:1".into(),
            host: "10.0.0.5".into(),
            onvif_xaddr: Some("http://10.0.0.5/onvif".into()),
            found_via: vec![Found::WsDiscovery],
            ..Default::default()
        });
        l.add(CameraDescriptor {
            host: "10.0.0.5".into(),
            name: "Lobby".into(),
            rtsp_url: Some("rtsp://10.0.0.5/s1".into()),
            found_via: vec![Found::Mdns],
            ..Default::default()
        });
        l.add(CameraDescriptor {
            host: "10.0.0.6".into(),
            found_via: vec![Found::Ssdp],
            ..Default::default()
        });
        assert_eq!(l.0.len(), 2);
        let c = &l.0[0];
        assert_eq!(
            (
                c.name.as_str(),
                c.rtsp_url.as_deref(),
                c.onvif_xaddr.as_deref()
            ),
            (
                "Lobby",
                Some("rtsp://10.0.0.5/s1"),
                Some("http://10.0.0.5/onvif")
            )
        );
        assert_eq!(c.found_via, vec![Found::WsDiscovery, Found::Mdns]);
    }

    #[test]
    fn the_descriptor_holds_no_secret_and_round_trips() {
        let c = CameraDescriptor {
            host: "h".into(),
            credential_account: Some("camera/h".into()),
            tls_pin: Some("ab".repeat(32)),
            ..Default::default()
        };
        let j = serde_json::to_string(&c).unwrap();
        assert!(!j.contains("password"));
        assert_eq!(serde_json::from_str::<CameraDescriptor>(&j).unwrap(), c);
    }
}
