import XCTest
import SnapEyeKit
@testable import SnapEye

/// The typed Studio client against the real engine, through its C interface, on the simulator.
@MainActor
final class StudioHostTests: XCTestCase {
    func host() -> StudioHost { StudioHost(recordingsDirectory: FileManager.default.temporaryDirectory, keysFile: nil) }

    func testRealEngineStateReadsIntoTypedParts() throws {
        let s = try StudioClient(transport: host()).state()
        XCTAssertFalse(s.scenes.isEmpty); XCTAssertEqual(s.programScene, "wide")
        XCTAssertNotNil(s.control("take")); XCTAssertNotNil(s.option("transition"))
        XCTAssertFalse(s.channels.isEmpty); XCTAssertNotNil(s.option("gain:" + s.channels[0].itemID))
        XCTAssertNotNil(s.follow)
    }

    func testPressesChangeTheRealEngine() throws {
        let c = StudioClient(transport: host())
        var s = try c.press("preview:pulpit"); XCTAssertEqual(s.previewScene, "pulpit")
        s = try c.press("cut"); XCTAssertEqual(s.programScene, "pulpit")
        s = try c.set(option: "duration_ms", value: 800); XCTAssertEqual(s.option("duration_ms")?.number, 800)
        s = try c.set(option: "transition", value: "cut"); XCTAssertEqual(s.option("transition")?.text, "cut")
        let ch = try XCTUnwrap(s.channels.first)
        s = try c.press("mute:" + ch.itemID); XCTAssertTrue(try XCTUnwrap(s.channels.first { $0.itemID == ch.itemID }).mute)
        s = try c.set(option: "gain:" + ch.itemID, value: -6.0); XCTAssertEqual(s.option("gain:" + ch.itemID)?.number, -6)
    }

    func testRealEngineRefusesWhatItCannotDo() {
        XCTAssertThrowsError(try StudioClient(transport: host()).press("no_such_control")) { XCTAssertFalse($0.localizedDescription.isEmpty) }
    }

    func testRecordingStartsAndStops() throws {
        let c = StudioClient(transport: host())
        var s = try c.press("record"); XCTAssertTrue(s.recording)
        s = try c.press("record"); XCTAssertFalse(s.recording)
    }

    func testModelDrivesTheRealEngine() async {
        let m = StudioModel(transport: host())
        await m.refresh(); XCTAssertEqual(m.state.programScene, "wide")
        await m.press("preview:pulpit"); await m.press("take")
        XCTAssertEqual(m.state.previewScene, "wide")   // a take swaps program and preview
    }
}
