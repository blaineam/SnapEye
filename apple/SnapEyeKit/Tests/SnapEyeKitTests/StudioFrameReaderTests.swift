import XCTest
@testable import SnapEyeKit

final class StudioFrameReaderTests: XCTestCase {
    /// An engine whose picture is `w`x`h`: the copy is refused (0) when the buffer is too small, as the real one does.
    func engine(_ w: UInt32, _ h: UInt32) -> (StudioFrameReader.Copy, StudioFrameReader.Size) {
        let copy: StudioFrameReader.Copy = { buf, cap, ow, oh in
            guard Int(w * h * 4) <= cap else { return 0 }
            buf[0] = 7; buf[Int(w * h * 4) - 1] = 7
            ow = w; oh = h; return 1
        }
        let size: StudioFrameReader.Size = { ow, oh in ow = w; oh = h; return 1 }
        return (copy, size)
    }

    func testEverySizeAboveFullHDGetsAPictureAtEachRate() {
        // the sizes the Output sheet offers and a phone's full-detail view; the rate does not change the picture's size
        for (w, h) in [(1920, 1080), (2560, 1440), (2868, 1613), (3840, 2160), (5120, 2880)] as [(UInt32, UInt32)] {
            for _ in [24, 30, 60] {
                var buffer = [UInt8](repeating: 0, count: 1920 * 1080 * 4)
                let (c, s) = engine(w, h)
                let f = StudioFrameReader().read(into: &buffer, copy: c, size: s)
                XCTAssertEqual(f?.width, Int(w)); XCTAssertEqual(f?.height, Int(h)); XCTAssertEqual(f?.rgba.count, Int(w * h * 4))
                XCTAssertGreaterThanOrEqual(buffer.count, Int(w * h * 4), "the buffer kept its new size for the next read")
            }
        }
    }

    func testNoPictureYetIsNilAndAnAbsurdSizeIsRefused() {
        var buffer = [UInt8](repeating: 0, count: 100)
        XCTAssertNil(StudioFrameReader().read(into: &buffer, copy: { _, _, _, _ in 0 }, size: { _, _ in 0 }))
        XCTAssertNil(StudioFrameReader().read(into: &buffer, copy: { _, _, _, _ in 0 }, size: { w, h in w = 60000; h = 60000; return 1 }))
        XCTAssertEqual(buffer.count, 100)
    }
}
