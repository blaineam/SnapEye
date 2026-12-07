import XCTest
@testable import SnapEyeKit
@testable import SnapEye

/// Every layout button sends an id the engine has (one that did not was refused on every press).
@MainActor
final class LayoutChoiceTests: XCTestCase {
    func testEveryLayoutButtonNamesALayoutTheEngineHas() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let items = try XCTUnwrap((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]])
        let known = Set(items.filter { $0["kind"] as? String == "layout" }.compactMap { $0["id"] as? String })
        XCTAssertFalse(known.isEmpty)
        for choice in StudioLayoutChoice.all {
            XCTAssertTrue(known.contains(choice.id), "\(choice.name) sends '\(choice.id)', which the engine does not have: \(known.sorted())")
        }
    }

    func testEveryLayoutButtonIsAcceptedOnTheProgramScene() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        for choice in StudioLayoutChoice.all {
            let r = host.dispatch(["op": "press", "id": "layout:" + choice.id])
            XCTAssertEqual(r?["ok"] as? Bool, true, "\(choice.id): \(r?["error"] ?? "")")
        }
    }
}
