import XCTest
import AppKit
@testable import SnapEyeKit
@testable import SnapEye

/// The program monitor window shows the engine's program picture live, in a window of its own. Which display a full-screen
/// monitor lands on, and AirPlay, need real displays: the owner's check.
@MainActor
final class ProgramMonitorTests: XCTestCase {
    func testTheWindowShowsTheProgramPictureAndClosesCleanly() throws {
        let frames = EngineFrameSource()
        let monitor = ProgramMonitorController(source: frames)
        XCTAssertFalse(monitor.isOpen)
        monitor.show(); defer { monitor.close() }
        XCTAssertTrue(monitor.isOpen)
        XCTAssertNil(monitor.shownImage, "nothing is going out yet")
        var px = Data(count: 16 * 9 * 4)
        for i in stride(from: 0, to: px.count, by: 4) { px[i] = 255; px[i + 3] = 255 }   // a red picture
        frames.push(.main, width: 16, height: 9, rgba: px)
        monitor.draw()
        let img = try XCTUnwrap(monitor.shownImage?.cgImage(forProposedRect: nil, context: nil, hints: nil))
        XCTAssertEqual(img.width, 16)
        XCTAssertEqual(img.height, 9)
        XCTAssertTrue(NSApp.windows.contains { $0.accessibilityIdentifier() == "program-monitor" && $0.isVisible })
        monitor.toggle()
        XCTAssertFalse(monitor.isOpen)
    }

    func testSeveralDisplaysCanShowTheOutputAtOnce() {
        let model = PresentationOutputModel()
        model.update(displays: [PresentationDisplay(id: "1", name: "A", size: CGSize(width: 1920, height: 1080)), PresentationDisplay(id: "2", name: "B", size: CGSize(width: 1920, height: 1080)), PresentationDisplay(id: "3", name: "TV", size: CGSize(width: 1920, height: 1080), isAirPlay: true)])
        model.assign(.main, to: "2", allowDuplicates: true); model.assign(.main, to: "3", allowDuplicates: true); model.assign(.stage, to: "1")
        // The Mac's own controller does the same: choosing the audience picture on a second display keeps the first.
        let c = PresentationController(); c.model.update(displays: model.displays)
        c.assign(.main, to: "1"); c.assign(.main, to: "2")
        XCTAssertEqual([c.model.feed(on: "1"), c.model.feed(on: "2")], [.main, .main])
        XCTAssertEqual([model.feed(on: "1"), model.feed(on: "2"), model.feed(on: "3")], [.stage, .main, .main])
    }
}
