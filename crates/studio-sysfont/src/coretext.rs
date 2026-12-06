//! macOS and iOS: ask CoreText for a font and let CoreGraphics draw the letter. The system's own
//! Chinese font (PingFang) keeps its outlines in a form only the system can read, and on iPhone and
//! iPad there is no other with the Simplified Chinese letters.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use fontdue::{LineMetrics, Metrics, OutlineBounds};

type Ref = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CgRect {
    origin: Point,
    size: Size,
}

#[repr(C)]
struct Range {
    location: isize,
    length: isize,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: Ref);
    fn CFStringCreateWithCharacters(alloc: Ref, chars: *const u16, len: isize) -> Ref;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGBitmapContextCreate(
        data: *mut u8,
        width: usize,
        height: usize,
        bits: usize,
        bytes_per_row: usize,
        space: Ref,
        info: u32,
    ) -> Ref;
    fn CGColorSpaceCreateDeviceGray() -> Ref;
    fn CGColorSpaceRelease(space: Ref);
    fn CGContextRelease(ctx: Ref);
    fn CGContextSetGrayFillColor(ctx: Ref, gray: f64, alpha: f64);
    fn CGContextSetShouldSmoothFonts(ctx: Ref, smooth: bool);
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    fn CTFontCreateWithName(name: Ref, size: f64, matrix: Ref) -> Ref;
    fn CTFontCreateForString(font: Ref, string: Ref, range: Range) -> Ref;
    fn CTFontGetGlyphsForCharacters(
        font: Ref,
        chars: *const u16,
        glyphs: *mut u16,
        count: isize,
    ) -> bool;
    fn CTFontCreateCopyWithAttributes(font: Ref, size: f64, matrix: Ref, attrs: Ref) -> Ref;
    fn CTFontGetAdvancesForGlyphs(
        font: Ref,
        orientation: u32,
        glyphs: *const u16,
        advances: *mut Size,
        count: isize,
    ) -> f64;
    fn CTFontGetBoundingRectsForGlyphs(
        font: Ref,
        orientation: u32,
        glyphs: *const u16,
        rects: *mut CgRect,
        count: isize,
    ) -> CgRect;
    fn CTFontDrawGlyphs(
        font: Ref,
        glyphs: *const u16,
        positions: *const Point,
        count: usize,
        ctx: Ref,
    );
    fn CTFontGetAscent(font: Ref) -> f64;
    fn CTFontGetDescent(font: Ref) -> f64;
    fn CTFontGetLeading(font: Ref) -> f64;
}

/// A system font CoreText chose for some letter. Kept for the life of the process.
pub struct CtFont(Ref);

// SAFETY: a CTFont is immutable once made, and Apple documents it as safe to use from any thread.
unsafe impl Send for CtFont {}
// SAFETY: as above; every method here only reads it or makes a new object from it.
unsafe impl Sync for CtFont {}

fn cf_string(units: &[u16]) -> Ref {
    // SAFETY: the pointer and length describe `units`, which outlives the call.
    unsafe { CFStringCreateWithCharacters(std::ptr::null(), units.as_ptr(), units.len() as isize) }
}

/// The glyph this font has for `ch` (the first of a surrogate pair carries it), if it has one.
fn glyph_in(font: Ref, ch: char) -> Option<u16> {
    let mut units = [0u16; 2];
    let units = ch.encode_utf16(&mut units);
    let mut glyphs = [0u16; 2];
    // SAFETY: both arrays hold at least `units.len()` entries.
    let all = unsafe {
        CTFontGetGlyphsForCharacters(
            font,
            units.as_ptr(),
            glyphs.as_mut_ptr(),
            units.len() as isize,
        )
    };
    (all && glyphs[0] != 0).then_some(glyphs[0])
}

fn find(ch: char) -> Option<Ref> {
    static BASE: OnceLock<CtFont> = OnceLock::new();
    let base = BASE.get_or_init(|| {
        let name = cf_string(&"Helvetica".encode_utf16().collect::<Vec<_>>());
        // SAFETY: `name` is a live CFString; a null matrix means the identity.
        let font = unsafe { CTFontCreateWithName(name, 12.0, std::ptr::null()) };
        // SAFETY: created above and not used again.
        unsafe { CFRelease(name) };
        CtFont(font)
    });
    let mut units = [0u16; 2];
    let units = ch.encode_utf16(&mut units);
    let text = cf_string(units);
    // SAFETY: the base font and the string are live, and the range is the whole string.
    let font = unsafe {
        CTFontCreateForString(
            base.0,
            text,
            Range {
                location: 0,
                length: units.len() as isize,
            },
        )
    };
    // SAFETY: created above and not used again.
    unsafe { CFRelease(text) };
    if font.is_null() {
        return None;
    }
    // The "last resort" font answers with a placeholder box for anything: it has no real glyph
    // for a private-use code point either, which is how it is told apart.
    if glyph_in(font, ch).is_none() || glyph_in(font, '\u{10FFFD}').is_some() {
        // SAFETY: we own this reference and drop it.
        unsafe { CFRelease(font) };
        return None;
    }
    Some(font)
}

/// The system font for `ch`, remembered per letter.
pub fn font_for(ch: char) -> Option<&'static CtFont> {
    static SEEN: OnceLock<Mutex<HashMap<char, Option<&'static CtFont>>>> = OnceLock::new();
    let mut seen = SEEN
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *seen
        .entry(ch)
        .or_insert_with(|| find(ch).map(|f| &*Box::leak(Box::new(CtFont(f)))))
}

/// A copy of a font at one size, released when dropped.
struct Sized(Ref);

impl Drop for Sized {
    fn drop(&mut self) {
        // SAFETY: we created it and nothing else holds it.
        unsafe { CFRelease(self.0) };
    }
}

impl CtFont {
    fn at(&self, px: f32) -> Sized {
        // SAFETY: the font is live; null matrix and attributes keep its own.
        Sized(unsafe {
            CTFontCreateCopyWithAttributes(
                self.0,
                f64::from(px.max(0.1)),
                std::ptr::null(),
                std::ptr::null(),
            )
        })
    }

    pub fn glyph(&self, ch: char) -> u16 {
        glyph_in(self.0, ch).unwrap_or(0)
    }

    fn measure(&self, sized: &Sized, glyph: u16) -> Metrics {
        let mut advance = Size {
            width: 0.0,
            height: 0.0,
        };
        let mut rect = CgRect {
            origin: Point { x: 0.0, y: 0.0 },
            size: advance,
        };
        // SAFETY: one glyph in, one advance and one rectangle out.
        unsafe {
            CTFontGetAdvancesForGlyphs(sized.0, 0, &glyph, &mut advance, 1);
            CTFontGetBoundingRectsForGlyphs(sized.0, 0, &glyph, &mut rect, 1);
        }
        let (mut xmin, mut ymin, mut width, mut height) = (0, 0, 0, 0);
        if rect.size.width > 0.0 && rect.size.height > 0.0 {
            // One pixel of room all round for the anti-aliased edge.
            xmin = rect.origin.x.floor() as i32 - 1;
            ymin = rect.origin.y.floor() as i32 - 1;
            width = ((rect.origin.x + rect.size.width).ceil() as i32 + 1 - xmin) as usize;
            height = ((rect.origin.y + rect.size.height).ceil() as i32 + 1 - ymin) as usize;
        }
        Metrics {
            xmin,
            ymin,
            width,
            height,
            advance_width: advance.width as f32,
            advance_height: 0.0,
            bounds: OutlineBounds {
                xmin: rect.origin.x as f32,
                ymin: rect.origin.y as f32,
                width: rect.size.width as f32,
                height: rect.size.height as f32,
            },
        }
    }

    pub fn metrics(&self, ch: char, px: f32) -> Metrics {
        self.measure(&self.at(px), self.glyph(ch))
    }

    /// Coverage, one byte a pixel, top row first (as `fontdue` gives it).
    pub fn rasterize(&self, ch: char, px: f32) -> (Metrics, Vec<u8>) {
        let sized = self.at(px);
        let glyph = self.glyph(ch);
        let m = self.measure(&sized, glyph);
        let mut bitmap = vec![0u8; m.width * m.height];
        if bitmap.is_empty() {
            return (m, bitmap);
        }
        // SAFETY: `bitmap` is exactly width x height bytes and outlives the context.
        unsafe {
            let space = CGColorSpaceCreateDeviceGray();
            let ctx = CGBitmapContextCreate(
                bitmap.as_mut_ptr(),
                m.width,
                m.height,
                8,
                m.width,
                space,
                0, // no alpha channel: the gray value is the coverage
            );
            CGColorSpaceRelease(space);
            if !ctx.is_null() {
                CGContextSetShouldSmoothFonts(ctx, false);
                CGContextSetGrayFillColor(ctx, 1.0, 1.0);
                let at = Point {
                    x: f64::from(-m.xmin),
                    y: f64::from(-m.ymin),
                };
                CTFontDrawGlyphs(sized.0, &glyph, &at, 1, ctx);
                CGContextRelease(ctx);
            }
        }
        (m, bitmap)
    }

    pub fn line_metrics(&self, px: f32) -> LineMetrics {
        let sized = self.at(px);
        // SAFETY: the sized font is live.
        let (a, d, g) = unsafe {
            (
                CTFontGetAscent(sized.0) as f32,
                CTFontGetDescent(sized.0) as f32,
                CTFontGetLeading(sized.0) as f32,
            )
        };
        LineMetrics {
            ascent: a,
            descent: -d,
            line_gap: g,
            new_line_size: a + d + g,
        }
    }
}
