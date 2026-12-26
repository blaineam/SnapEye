import XCTest
import CoreGraphics
@testable import SnapEyeKit

/// The wide layout (Mac window, iPad): overlays float, they never reserve layout space (owner rule). A panel opening changes where the
/// bars are, never the picture, and the bars always have room beside the panel.
final class StudioWideStageTests: XCTestCase {
    static let windows: [CGSize] = [
        CGSize(width: 744, height: 1133), CGSize(width: 820, height: 1180), CGSize(width: 834, height: 1194),
        CGSize(width: 1024, height: 1366), CGSize(width: 1194, height: 834), CGSize(width: 1366, height: 1024), CGSize(width: 1280, height: 800),
    ]

    /// The picture's room has no panel in it at all: one function of the window.
    func testThePicturesRoomIsTheSameWithAPanelOpenAndWithNone() {
        for w in Self.windows {
            let room = StudioStage.pictureArea(in: w)
            XCTAssertGreaterThan(room.width, 0, "\(w)")
            XCTAssertEqual(room.maxX, w.width - StudioStage.trailing, accuracy: 0.01, "\(w): the rail is the only thing it keeps clear on the right")
            XCTAssertLessThanOrEqual(room.maxX, StudioStage.panelFrame(in: w).maxX + StudioStage.panelWidth, "\(w)")
        }
    }

    /// Record, Go Live and the strip are beside an open panel, never under it, and the room they are given is inside the window.
    func testTheBarsAreBesideAnOpenPanelAndInsideTheWindow() {
        for w in Self.windows {
            let panel = StudioStage.panelFrame(in: w)
            let bars = StudioStage.barsArea(in: w, panelOpen: true)
            XCTAssertLessThanOrEqual(bars.maxX, panel.minX, "\(w): the bars end before the panel begins")
            XCTAssertGreaterThanOrEqual(bars.minX, 0, "\(w)")
            XCTAssertLessThanOrEqual(bars.maxY, w.height + 0.01, "\(w)")
            XCTAssertGreaterThan(bars.width, 0, "\(w)")
            let none = StudioStage.barsArea(in: w, panelOpen: false)
            XCTAssertEqual(none.maxX, w.width - StudioStage.trailing, accuracy: 0.01, "\(w)")
            XCTAssertLessThan(bars.width, none.width, "\(w): an open panel narrows the bars, not the picture")
        }
    }

    /// The panel floats over the picture's right side: it is inside the window and under the top bar.
    func testThePanelIsInsideTheWindowUnderTheTopBar() {
        for w in Self.windows {
            let panel = StudioStage.panelFrame(in: w)
            XCTAssertGreaterThanOrEqual(panel.minX, 0, "\(w)")
            XCTAssertGreaterThanOrEqual(panel.minY, StudioStage.top - 0.01, "\(w)")
            XCTAssertLessThanOrEqual(panel.maxY, w.height, "\(w)")
            XCTAssertLessThan(panel.maxX, w.width - StudioStage.trailing + StudioStage.railWidth, "\(w)")
        }
    }
}
