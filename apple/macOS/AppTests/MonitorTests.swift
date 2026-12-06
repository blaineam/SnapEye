import XCTest
@testable import SnapEye

/// With no monitor output on the Mac, the engine offers no monitor switch, so the mixer shows none (nothing dead).
@MainActor
final class MonitorTests: XCTestCase {
    func testNoMonitorSwitchWithoutAMonitorOutput() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let state = try XCTUnwrap(host.dispatch(["op": "state"])?["state"] as? [String: Any])
        let options = (state["options"] as? [[String: Any]]) ?? []
        XCTAssertFalse(options.contains { ($0["id"] as? String)?.hasPrefix("monitor:") == true }, "no monitor option")
        XCTAssertTrue(options.contains { ($0["id"] as? String)?.hasPrefix("pan:") == true }, "the other channel controls are still there")
    }
}
