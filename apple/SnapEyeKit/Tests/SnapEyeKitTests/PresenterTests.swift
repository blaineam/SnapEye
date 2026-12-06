import XCTest
import SwiftUI
@testable import SnapEyeKit

final class PresenterTests: XCTestCase {
    func testKeysMapToActionsLikeASlideProgram() {
        for k in [KeyEquivalent.rightArrow, .downArrow, .space, .return, .pageDown] { XCTAssertEqual(PresenterKeys.action(for: k), .next) }
        for k in [KeyEquivalent.leftArrow, .upArrow, .pageUp, .delete] { XCTAssertEqual(PresenterKeys.action(for: k), .previous) }
        XCTAssertEqual(PresenterKeys.action(for: .home), .first); XCTAssertEqual(PresenterKeys.action(for: .end), .last)
        XCTAssertEqual(PresenterKeys.action(for: .escape), .stop)
        XCTAssertEqual(PresenterKeys.action(for: KeyEquivalent("b")), .blank); XCTAssertEqual(PresenterKeys.action(for: KeyEquivalent(".")), .blank)
        XCTAssertNil(PresenterKeys.action(for: KeyEquivalent("z")))
    }
    func testTheClock() {
        XCTAssertEqual(presenterClock(0), "00:00"); XCTAssertEqual(presenterClock(75), "01:15"); XCTAssertEqual(presenterClock(3725), "1:02:05"); XCTAssertEqual(presenterClock(-4), "00:00")
    }
    @MainActor func testTheModelWalksTheDeckTheWayTheViewDrivesIt() {
        let m = PresentationModel(source: SampleDeck(titles: ["A", "B", "C", "D"]))
        m.start(); XCTAssertTrue(m.presenting)
        m.next(); m.next(); XCTAssertEqual(m.index, 2); XCTAssertEqual(m.stage.next, "D")
        m.next(); m.next(); XCTAssertEqual(m.index, 3, "stops at the last slide")
        m.previous(); XCTAssertEqual(m.index, 2)
        m.go(to: 0); XCTAssertEqual(m.index, 0); m.previous(); XCTAssertEqual(m.index, 0)
        m.toggleBlank(); XCTAssertNil(m.audienceFrame, "blank shows the audience nothing"); m.toggleBlank(); XCTAssertNotNil(m.audienceFrame)
        m.stop(); XCTAssertFalse(m.presenting)
    }
    @MainActor func testThePresenterDrawsBeforeAndWhilePresenting() throws {
        let m = PresentationModel(source: SampleDeck(titles: ["One", "Two", "Three"]))
        let overview = NSHostingView(rootView: PresenterView(model: m).frame(width: 900, height: 600))
        overview.frame = NSRect(x: 0, y: 0, width: 900, height: 600); overview.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(overview.fittingSize.width, 0)
        m.start()
        let live = NSHostingView(rootView: PresenterView(model: m).frame(width: 900, height: 600))
        live.frame = NSRect(x: 0, y: 0, width: 900, height: 600); live.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(live.fittingSize.width, 0)
    }
}
