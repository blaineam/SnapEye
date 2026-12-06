import XCTest
@testable import SnapEyeKit

final class SampleRemoteTests: XCTestCase {
    func testScenesGoLiveAndCuesChangeWhatTheSampleSays() {
        var r = SampleRemote()
        XCTAssertEqual(r.state.status, "Preview: Wide shot")
        r.press("scene:close")
        XCTAssertEqual(r.state.status, "Preview: Close-up")
        XCTAssertTrue(r.state.controls.first { $0.id == "scene:close" }!.active)
        r.press("live")
        XCTAssertTrue(r.state.live); XCTAssertEqual(r.state.status, "On air: Close-up")
        r.press("cue")
        XCTAssertEqual(r.state.title, "Sample show: First topic")
        r.press("record"); r.press("mute"); r.press("title")
        let c = r.state.controls
        XCTAssertTrue(c.first { $0.id == "record" }!.active && c.first { $0.id == "mute" }!.active && c.first { $0.id == "title" }!.active)
        r.press("live")
        XCTAssertFalse(r.state.live)
    }
}
