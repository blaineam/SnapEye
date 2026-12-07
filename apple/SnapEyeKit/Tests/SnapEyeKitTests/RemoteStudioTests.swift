import XCTest
@testable import SnapEyeKit

/// Against a real headless computer when one is running:
///   cargo run -p studio-host --example remote_host -- tok design/demo-studio      (prints PORT=n)
///   SNAPEYE_REMOTE_HOST=http://127.0.0.1:n/?t=tok swift test --filter RemoteStudioTests
final class RemoteStudioTests: XCTestCase {
    func testTheSharedStudioClientDrivesAPairedComputer() throws {
        guard let link = ProcessInfo.processInfo.environment["SNAPEYE_REMOTE_HOST"] else { throw XCTSkip("no headless computer running (set SNAPEYE_REMOTE_HOST)") }
        // Pair as the phone does; someone (or the headless host) chooses Allow on the computer.
        let pairer = RemotePairer(invite: try RemoteInvite(link: link))
        let waiting = try pairer.ask(name: "swift test")
        var paired: RemotePairing?
        for _ in 0..<60 where paired == nil {
            if case .allowed(let p) = try pairer.answer(waiting.ticket) { paired = p } else { Thread.sleep(forTimeInterval: 1) }
        }
        let t = RemoteStudioTransport(pairing: try XCTUnwrap(paired, "the computer allowed the pairing"))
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
