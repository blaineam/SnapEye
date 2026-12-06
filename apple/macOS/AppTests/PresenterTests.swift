import XCTest
import SnapEyeKit
@testable import SnapEye

/// The presenter driving the audience screen from a real deck (the slides engine).
@MainActor
final class MacPresenterTests: XCTestCase {
    func settle() { RunLoop.current.run(until: Date().addingTimeInterval(0.15)) }

    func testSlidesFollowThePresenterAndBlankHoldsTheAudienceBlack() throws {
        let deck = try SlideDeck(titles: ["One", "Two", "Three"], notes: ["n1", "n2", "n3"])
        let out = DeckFrameSource(deck: deck)
        let c = PresenterController.shared
        c.attach(deck: deck, output: out); settle()
        XCTAssertTrue(out.blanked, "black until Present is pressed")
        XCTAssertEqual(c.model.count, 3); XCTAssertEqual(c.model.stage.notes, "n1")
        c.model.start(); settle(); XCTAssertFalse(out.blanked)
        let first = try XCTUnwrap(out.frame(for: .main, pixelSize: CGSize(width: 320, height: 180)))
        c.model.next(); settle(); XCTAssertEqual(out.current, 1)
        let second = try XCTUnwrap(out.frame(for: .main, pixelSize: CGSize(width: 320, height: 180)))
        XCTAssertNotEqual(first.dataProvider?.data as Data?, second.dataProvider?.data as Data?, "the audience sees the next slide")
        let stage = try XCTUnwrap(out.frame(for: .stage, pixelSize: CGSize(width: 320, height: 180)))
        XCTAssertNotNil(stage, "the stage screen shows what comes next")
        c.model.toggleBlank(); settle(); XCTAssertTrue(out.blanked)
        let black = try XCTUnwrap(out.frame(for: .main, pixelSize: CGSize(width: 320, height: 180)))
        XCTAssertLessThan(black.width, 100, "a blank picture, not a slide")
        c.model.toggleBlank(); c.model.go(to: 2); settle(); XCTAssertEqual(out.current, 2)
        c.model.stop(); settle(); XCTAssertTrue(out.blanked, "stopped: the audience screen goes black")
    }

    func testTheSharedSourceGivesPicturesAndStageText() throws {
        let deck = try SlideDeck(titles: ["Alpha", "Beta"], notes: ["say hi", ""])
        let src = SlideDeckSource(deck: deck)
        XCTAssertEqual(src.count, 2)
        XCTAssertGreaterThan(try XCTUnwrap(src.frame(at: 0)).image.count, 1000, "a real picture")
        XCTAssertEqual(src.stage(at: 0).title, "Alpha"); XCTAssertEqual(src.stage(at: 0).next, "Beta"); XCTAssertEqual(src.stage(at: 0).notes, "say hi")
        XCTAssertNil(src.frame(at: 9))
    }
}
