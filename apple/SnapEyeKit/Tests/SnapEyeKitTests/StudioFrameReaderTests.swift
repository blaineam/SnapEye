import XCTest
@testable import SnapEyeKit

final class StudioFrameReaderTests: XCTestCase {
    /// An engine whose picture is `w`x`h`: the copy is refused (0) when the buffer is too small, as the real one does.
    func engine(_ w: UInt32, _ h: UInt32) -> (StudioFrameReader.Copy, StudioFrameReader.Size) {
        let copy: StudioFrameReader.Copy = { buf, cap, ow, oh in
            guard Int(w * h * 4) <= cap else { return 0 }
            buf[0] = 7; buf[Int(w * h * 4) - 1] = 9
            ow = w; oh = h; return 1
        }
        let size: StudioFrameReader.Size = { ow, oh in ow = w; oh = h; return 1 }
        return (copy, size)
    }

    func testEverySizeGetsAPictureOfExactlyItsSize() {
        // the sizes the Output sheet offers and a phone's full-detail view
        for (w, h) in [(640, 360), (1920, 1080), (2560, 1440), (2868, 1613), (3840, 2160), (5120, 2880)] as [(UInt32, UInt32)] {
            let (c, s) = engine(w, h)
            let f = StudioFrameReader().read(copy: c, size: s)
            XCTAssertEqual(f?.width, Int(w)); XCTAssertEqual(f?.height, Int(h)); XCTAssertEqual(f?.rgba.count, Int(w * h * 4))
            XCTAssertEqual(f?.rgba.first, 7); XCTAssertEqual(f?.rgba.last, 9)
        }
    }

    func testAPictureThatGrowsBetweenTheQuestionAndTheCopyIsReadAtItsNewSize() {
        var asked = 0
        let (copy, _) = engine(200, 100)
        let f = StudioFrameReader().read(copy: copy, size: { w, h in asked += 1; w = asked == 1 ? 100 : 200; h = asked == 1 ? 50 : 100; return 1 })
        XCTAssertEqual(f?.width, 200); XCTAssertEqual(asked, 2)
    }

    func testAPictureThatShrinksIsItsOwnSize() {
        let (copy, _) = engine(100, 50)
        let f = StudioFrameReader().read(copy: copy, size: { w, h in w = 200; h = 100; return 1 })
        XCTAssertEqual(f?.width, 100); XCTAssertEqual(f?.rgba.count, 100 * 50 * 4)
    }

    func testNoPictureYetIsNilAndAnAbsurdSizeIsRefused() {
        XCTAssertNil(StudioFrameReader().read(copy: { _, _, _, _ in 0 }, size: { _, _ in 0 }))
        XCTAssertNil(StudioFrameReader().read(copy: { _, _, _, _ in 0 }, size: { w, h in w = 640; h = 360; return 1 }))
        XCTAssertNil(StudioFrameReader().read(copy: { _, _, _, _ in 1 }, size: { w, h in w = 60000; h = 60000; return 1 }))
    }

    func testThePumpsTurnIncludesItsWorkAndAlwaysRestsALittle() {
        XCTAssertEqual(PicturePace.rest(afterMs: 0, hot: false), 66.7, accuracy: 0.1)
        XCTAssertEqual(PicturePace.rest(afterMs: 40, hot: false), 26.7, accuracy: 0.1)
        XCTAssertEqual(PicturePace.rest(afterMs: 40, hot: true), 60, accuracy: 0.1)
        XCTAssertEqual(PicturePace.rest(afterMs: 500, hot: false), 15)
    }

    func testTheTallySaysWhatEachCameraDidAndStartsAgain() {
        let t = FrameTally()
        XCTAssertNil(t.take())
        t.taken("back", ms: 10, age: 40, size: "3840x2160"); t.taken("back", ms: 30, age: 60, size: "3840x2160"); t.dropped("back"); t.taken("front", ms: 2)
        XCTAssertEqual(t.take(), "back 3840x2160: 2 pictures, 1 dropped, 50 ms old on arrival, 20.0/30 ms each; front: 1 pictures, 0 dropped, 0 ms old on arrival, 2.0/2 ms each")
        XCTAssertNil(t.take())
    }
}
