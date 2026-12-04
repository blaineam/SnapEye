import XCTest
import SnapEyeKit
@testable import SnapEye

/// The slide surface of the shared Rust engine, through its C interface, on the simulator.
final class StudioDeckTests: XCTestCase {
    func testSyntheticDeckGivesFramesAndStageInfo() throws {
        let deck = try StudioDeck(titles: ["Welcome", "Interview", "Thanks"], notes: ["hi", "", "bye"])
        XCTAssertEqual(deck.count, 3)
        deck.renderSize = (640, 360)
        let frame = try XCTUnwrap(deck.frame(at: 1))
        XCTAssertEqual(frame.title, "Interview")
        let image = try XCTUnwrap(UIImage(data: frame.image), "a PNG came back")
        XCTAssertEqual(Int(image.size.width * image.scale), 640)
        XCTAssertEqual(Int(image.size.height * image.scale), 360)
        let s = deck.stage(at: 0)
        XCTAssertEqual(s.title, "Welcome"); XCTAssertEqual(s.next, "Interview"); XCTAssertEqual(s.notes, "hi")
        XCTAssertEqual(s.count, 3); XCTAssertNil(deck.stage(at: 2).next)
        XCTAssertNil(deck.frame(at: 9))
    }

    func testBadDeckFailsWithAMessage() {
        XCTAssertThrowsError(try StudioDeck(data: Data("not a deck".utf8))) { e in
            XCTAssertFalse(e.localizedDescription.isEmpty)
        }
    }

    @MainActor func testDeckDrivesThePresentationModel() throws {
        let m = PresentationModel(source: try StudioDeck(titles: ["A", "B"]))
        m.start()
        XCTAssertEqual(m.audienceFrame?.title, "A")
        XCTAssertFalse(try XCTUnwrap(m.audienceFrame).image.isEmpty)
        m.next(); XCTAssertEqual(m.stage.title, "B"); XCTAssertEqual(m.stage.progress, "2 of 2")
    }
}
