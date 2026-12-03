import XCTest
import SnapEyeKit
@testable import SnapEye

/// The Rust slides engine through the C interface: a synthetic deck, its pictures and stage information.
final class SlideDeckTests: XCTestCase {
    func testSyntheticDeckRendersAndReportsStageInfo() throws {
        let deck = try SlideDeck(titles: ["Welcome", "Worship", "Sermon"], notes: ["hi", "", "closing"])
        XCTAssertEqual(deck.count, 3)
        let img = try XCTUnwrap(deck.image(0, width: 640, height: 360))
        XCTAssertEqual(img.width, 640); XCTAssertEqual(img.height, 360)
        let st = try XCTUnwrap(deck.stage(0))
        XCTAssertEqual(st, .init(index: 0, count: 3, title: "Welcome", next: "Worship", notes: "hi", clicks: 0))
        XCTAssertNil(try XCTUnwrap(deck.stage(2)).next, "no next slide after the last")
    }

    func testBadFileGivesAMessage() {
        XCTAssertThrowsError(try SlideDeck(data: Data("not a deck".utf8))) { e in
            XCTAssertFalse((e as? LocalizedError)?.errorDescription?.isEmpty ?? true)
        }
    }

    func testPresentationWindowsGetCurrentAndNextSlide() throws {
        let src = DeckFrameSource(deck: try SlideDeck(titles: ["A", "B", "C"]))
        let main0 = try XCTUnwrap(src.frame(for: .main, pixelSize: .init(width: 320, height: 180)))
        let stage0 = try XCTUnwrap(src.frame(for: .stage, pixelSize: .init(width: 320, height: 180)))
        func bytes(_ i: CGImage) -> Data { i.dataProvider!.data! as Data }
        XCTAssertNotEqual(bytes(main0), bytes(stage0), "stage shows the next slide")
        src.current = 1
        XCTAssertEqual(src.stage?.title, "B")
        src.current = 99                      // clamps to the last slide
        XCTAssertEqual(src.stage?.index, 2)
        XCTAssertEqual(bytes(try XCTUnwrap(src.frame(for: .stage, pixelSize: .init(width: 320, height: 180)))),
                       bytes(try XCTUnwrap(src.frame(for: .main, pixelSize: .init(width: 320, height: 180)))),
                       "on the last slide the stage shows it too")
    }
}
