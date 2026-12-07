import XCTest
@testable import SnapEyeKit

/// Against a real headless computer when one is running:
///   cargo run -p studio-host --example remote_host -- tok design/demo-studio      (prints PORT=n)
///   SNAPEYE_REMOTE_HOST=http://127.0.0.1:n/?t=tok swift test --filter RemoteStudioTests
final class RemoteStudioTests: XCTestCase {
    func testTheSharedStudioClientDrivesAPairedComputer() throws {
        guard let link = ProcessInfo.processInfo.environment["SNAPEYE_REMOTE_HOST"] else { throw XCTSkip("no headless computer running (set SNAPEYE_REMOTE_HOST)") }
        let t = RemoteStudioTransport(pairing: try RemotePairing(link: link))
        let client = StudioClient(transport: t)
        let s = try client.state()
        XCTAssertGreaterThan(s.scenes.count, 2, "the computer's demo scenes")
        let other = try XCTUnwrap(s.scenes.first { !$0.program })
        _ = try client.press("preview:" + other.itemID)
        let after = try client.press("cut")
        XCTAssertEqual(after.programScene, other.itemID, "the scene is on air on the computer")
        XCTAssertFalse(after.channels.isEmpty, "the mixer")
    }
}
