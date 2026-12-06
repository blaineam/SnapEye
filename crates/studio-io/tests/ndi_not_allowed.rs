//! A build that may not use NDI (the sandboxed Mac App Store build) behaves like a phone: NDI is not
//! available, with no install hint. Its own test binary because the switch is process-wide.
use std::sync::Arc;
use studio_io::broadcast::Broadcaster;
use studio_io::ndi::{self, NdiError, NdiRuntime};
use studio_io::secrets::{MemoryStore, SecretStore};

#[test]
fn a_build_that_may_not_use_ndi_reports_it_unavailable_without_an_install_hint() {
    let store: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let mut b = Broadcaster::new(store, None);
    assert_eq!(
        b.ndi_available(),
        ndi::platform_supported(),
        "allowed by default"
    );
    ndi::set_allowed(false);
    assert!(!ndi::available() && !b.ndi_available());
    assert!(matches!(
        NdiRuntime::load(),
        Err(NdiError::NotOnThisPlatform)
    ));
    // Even a runtime that is there is not loaded.
    let e = NdiRuntime::load_from(std::path::Path::new("/anywhere/libndi.dylib"))
        .err()
        .unwrap();
    assert!(e.is_not_on_this_platform());
    let note = b.set_ndi(Some("SnapEye")).unwrap_err();
    assert!(
        !note.contains("install") && !note.contains("ndi.video") && !note.contains("computer"),
        "{note}"
    );
    ndi::set_allowed(true);
    assert_eq!(b.ndi_available(), ndi::platform_supported());
}
