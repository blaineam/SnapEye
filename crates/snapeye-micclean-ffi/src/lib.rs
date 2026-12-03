//! C interface to [`snapeye_core::micclean::MicCleaner`] for the macOS app (Swift). The header is
//! `apple/macOS/Sources/CSnapEyeClean/include/snapeye_micclean.h`; a test here keeps it in step.
//!
//! One handle per microphone. Sound goes through in place, as interleaved 48 kHz stereo `f32`,
//! and comes out `snapeye_micclean_latency()` frames late; the caller moves its timestamps
//! earlier by that much.

use snapeye_core::micclean::MicCleaner;

/// A new clean-up; free it with [`snapeye_micclean_free`].
#[no_mangle]
pub extern "C" fn snapeye_micclean_new() -> *mut MicCleaner {
    Box::into_raw(Box::new(MicCleaner::new()))
}

/// How many frames late the cleaned sound is. The same for every handle.
#[no_mangle]
pub extern "C" fn snapeye_micclean_latency() -> u32 {
    MicCleaner::new().latency_frames() as u32
}

/// Clean `frames` frames of interleaved stereo in place.
///
/// # Safety
/// `handle` comes from [`snapeye_micclean_new`] and is not used from two threads at once;
/// `samples` points to `frames * 2` readable and writable `f32`s.
#[no_mangle]
pub unsafe extern "C" fn snapeye_micclean_process(
    handle: *mut MicCleaner,
    samples: *mut f32,
    frames: usize,
) {
    if handle.is_null() || samples.is_null() || frames == 0 {
        return;
    }
    // SAFETY: the caller promises both pointers are valid for these lengths.
    let (cleaner, buf) = unsafe {
        (
            &mut *handle,
            std::slice::from_raw_parts_mut(samples, frames * 2),
        )
    };
    cleaner.clean_stream(buf);
}

/// Free a clean-up. Null is ignored.
///
/// # Safety
/// `handle` comes from [`snapeye_micclean_new`] and is not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn snapeye_micclean_free(handle: *mut MicCleaner) {
    if !handle.is_null() {
        // SAFETY: the caller promises the handle is live and now given up.
        drop(unsafe { Box::from_raw(handle) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_c_interface_cleans_and_reports_the_same_latency_as_the_rust_one() {
        let h = snapeye_micclean_new();
        assert_eq!(
            snapeye_micclean_latency() as i64,
            MicCleaner::new().latency_frames()
        );
        // a second of hiss: after the noise floor has been heard it comes out much quieter
        let mut state = 12345u32;
        let mut hiss = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
        };
        let mut last = 0.0f32;
        for _ in 0..600 {
            let mut block: Vec<f32> = (0..480)
                .flat_map(|_| {
                    let v = hiss() * 0.05;
                    [v, v]
                })
                .collect();
            // SAFETY: a live handle and a buffer of 480 stereo frames.
            unsafe { snapeye_micclean_process(h, block.as_mut_ptr(), 480) };
            last = block.iter().map(|v| v * v).sum::<f32>() / block.len() as f32;
        }
        let input = 0.05f32 * 0.05 / 3.0;
        assert!(last < input / 4.0, "{last} vs {input}");
        // SAFETY: the handle is live and given up here.
        unsafe { snapeye_micclean_free(h) };
        // SAFETY: null is allowed.
        unsafe { snapeye_micclean_free(std::ptr::null_mut()) };
    }

    #[test]
    fn the_header_declares_every_function() {
        let h =
            include_str!("../../../apple/macOS/Sources/CSnapEyeClean/include/snapeye_micclean.h");
        for f in [
            "snapeye_micclean_new",
            "snapeye_micclean_latency",
            "snapeye_micclean_process",
            "snapeye_micclean_free",
        ] {
            assert!(h.contains(f), "{f} is missing from the header");
        }
    }
}
