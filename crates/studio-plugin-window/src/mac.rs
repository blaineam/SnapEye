//! macOS: an `NSWindow` whose content view is the editor's parent `NSView`. AppKit only works on
//! the main thread, so everything here must be called from it (the app's main thread; the test
//! runs its own `main`).

use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSPoint, NSRect, NSRunLoop, NSSize, NSString};

/// `CGColorRef`'s pointee, so the message's type encoding matches.
#[repr(C)]
struct CGColor {
    _p: [u8; 0],
}
// SAFETY: the same encoding Core Graphics' own bindings use.
unsafe impl objc2::encode::RefEncode for CGColor {
    const ENCODING_REF: objc2::encode::Encoding =
        objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("CGColor", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGSessionCopyCurrentDictionary() -> *const std::ffi::c_void;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(x: *const std::ffi::c_void);
}

/// Whether this process can reach a window server (a logged-in GUI session). Without one (an SSH
/// session or a headless runner) AppKit aborts the process, so windows must not be attempted.
pub fn gui_available() -> bool {
    // lets tests exercise the headless path on a machine that has a display
    if std::env::var_os("STUDIO_FORCE_NO_GUI").is_some() {
        return false;
    }
    // SAFETY: a plain query; the returned dictionary is released.
    unsafe {
        let d = CGSessionCopyCurrentDictionary();
        if d.is_null() {
            false
        } else {
            CFRelease(d);
            true
        }
    }
}

pub struct EditorWindow {
    window: Retained<NSWindow>,
    view: Retained<NSView>,
}

impl EditorWindow {
    /// Create and show a window with a content area of `width` by `height`. Main thread only.
    pub fn create(title: &str, width: u32, height: u32) -> Result<EditorWindow, String> {
        if !gui_available() {
            return Err("no display: there is no window server in this session".into());
        }
        let mtm =
            MainThreadMarker::new().ok_or("AppKit windows must be made on the main thread")?;
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let frame = NSRect::new(
            NSPoint::new(100.0, 100.0),
            NSSize::new(width as f64, height as f64),
        );
        // SAFETY: standard AppKit construction on the main thread.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Titled | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str(title));
        let view = NSView::initWithFrame(NSView::alloc(mtm), frame);
        window.setContentView(Some(&view));
        window.makeKeyAndOrderFront(None);
        Ok(EditorWindow { window, view })
    }

    /// The `NSView*` to give a plug-in editor as its parent.
    pub fn handle(&self) -> u64 {
        Retained::as_ptr(&self.view) as usize as u64
    }

    pub fn client_size(&self) -> (u32, u32) {
        let s = self.view.frame().size;
        (s.width as u32, s.height as u32)
    }

    /// Size of the first subview (the plug-in's editor view), if there is one.
    pub fn child_size(&self) -> Option<(u32, u32)> {
        let subs = self.view.subviews();
        let v = subs.firstObject()?;
        let s = v.frame().size;
        Some((s.width as u32, s.height as u32))
    }

    /// Whether the first subview has a layer with a background colour (a painted editor).
    pub fn child_has_painted_layer(&self) -> bool {
        let subs = self.view.subviews();
        let Some(v) = subs.firstObject() else {
            return false;
        };
        // SAFETY: plain Objective-C property reads.
        unsafe {
            let layer: *mut AnyObject = msg_send![&*v, layer];
            if layer.is_null() {
                return false;
            }
            let colour: *const CGColor = msg_send![layer, backgroundColor];
            !colour.is_null()
        }
    }

    pub fn resize_client(&self, width: u32, height: u32) {
        self.window
            .setContentSize(NSSize::new(width as f64, height as f64));
    }

    /// Show or hide the window (without taking focus when shown).
    pub fn set_visible(&self, visible: bool) {
        if visible {
            self.window.orderFront(None);
        } else {
            self.window.orderOut(None);
        }
    }

    pub fn is_visible(&self) -> bool {
        self.window.isVisible()
    }

    /// Put the window's top-left corner at screen point (`x`, `y`), y counted up from the bottom.
    pub fn move_to(&self, x: i32, y: i32) {
        self.window
            .setFrameTopLeftPoint(NSPoint::new(x as f64, y as f64));
    }

    pub fn invalidate(&self) {
        self.view.setNeedsDisplay(true);
    }

    /// Run the main run loop for `how_long`.
    pub fn pump(&self, how_long: Duration) {
        let end = Instant::now() + how_long;
        while Instant::now() < end {
            let until = NSDate::dateWithTimeIntervalSinceNow(0.01);
            NSRunLoop::currentRunLoop().runUntilDate(&until);
        }
    }
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        self.window.close();
    }
}

#[allow(dead_code)]
fn _assert_main_thread_only() {
    fn is<T: MainThreadOnly>() {}
    is::<NSWindow>();
}
