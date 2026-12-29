//! Background work stays out of the interface's way: the threads that decode clips, poll slow
//! sources, set up recordings and re-render run at the system's utility priority on Apple, so the
//! app's main thread is never starved by them on a busy or small machine (a phone, a CI
//! simulator). Elsewhere it does nothing.

/// Raise the calling thread to the system's user-initiated quality of service (Apple); no-op elsewhere. For the engine's turn and the
/// files' writers: the person is waiting for the live picture, and a plain thread is given the phone's slow cores first when the
/// phone is busy. The interface's main thread stays above it.
pub fn live() {
    #[cfg(target_vendor = "apple")]
    // SAFETY: as `background`.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
    }
}

/// Lower the calling thread to the system's utility quality of service (Apple); no-op elsewhere.
pub fn background() {
    #[cfg(target_vendor = "apple")]
    // SAFETY: sets the calling thread's own QoS class; no pointers, no shared state.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
}
