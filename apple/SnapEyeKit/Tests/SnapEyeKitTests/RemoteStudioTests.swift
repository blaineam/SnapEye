import XCTest
@testable import SnapEyeKit

/// Against a real headless computer when one is running:
///   cargo run -p studio-host --example remote_host -- design/demo-studio      (prints PORT= and LINK=; it allows at once)
///   SNAPEYE_REMOTE_HOST='<the LINK>' swift test --filter RemoteStudioTests
/// This is the only test that does the real TLS handshake and pin check; the fake server in RemoteTests cannot.
final class RemoteStudioTests: XCTestCase {
    func testThePhoneRemoteAgainstARealComputer() async throws {
        guard let link = ProcessInfo.processInfo.environment["SNAPEYE_REMOTE_HOST"] else { throw XCTSkip("no headless computer running (set SNAPEYE_REMOTE_HOST)") }
        let invite = try RemoteInvite(link: link)

        // Another key than the computer's is refused in the handshake, before the code is sent.
        var impostor = invite; impostor.pin = String(invite.pin.reversed())
        XCTAssertThrowsError(try RemotePairer(invite: impostor).ask(name: "wrong pin")) { XCTAssertEqual($0 as? RemoteError, .wrongComputer) }

        let pairer = RemotePairer(invite: invite)
        let waiting = try pairer.ask(name: "swift test")
        XCTAssertEqual(waiting.number.count, 4)
        var paired: RemotePairing?
        for _ in 0..<60 where paired == nil {
            if case .allowed(let p) = try pairer.answer(waiting.ticket) { paired = p } else { try await Task.sleep(for: .seconds(1)) }
        }
        let p = try XCTUnwrap(paired, "the computer allowed the pairing")
        XCTAssertThrowsError(try pairer.ask(name: "again"), "a code works once") { XCTAssertEqual($0 as? RemoteError, .expired) }

        let remote = RemoteClient(pairing: p)
        _ = try await remote.state()
        let transport = RemoteStudioTransport(pairing: p)
        let client = StudioClient(transport: transport)
        let s = try client.state()
        XCTAssertGreaterThan(s.scenes.count, 2, "the computer's demo scenes")
        let other = try XCTUnwrap(s.scenes.first { !$0.program })
        _ = try client.press("preview:" + other.itemID)
        let after = try client.press("cut")
        XCTAssertEqual(after.programScene, other.itemID, "the scene is on air on the computer")
        XCTAssertFalse(after.channels.isEmpty, "the mixer")
        // Pictures, over the same kept-alive connection.
        StudioPictureRequests.watchThumbnails(transport, scenes: after.scenes.map(\.itemID))
        _ = StudioPictureRequests.picture(transport, which: "preview")
        try await Task.sleep(for: .seconds(3))
        XCTAssertNotNil(StudioPictureRequests.picture(transport, which: "program"), "the program picture")
        XCTAssertNotNil(StudioPictureRequests.picture(transport, which: "preview"), "the preview picture")
        XCTAssertNotNil(StudioPictureRequests.thumbnail(transport, id: other.itemID), "a strip picture")
        // Setting up stays on the computer.
        XCTAssertThrowsError(try client.press("source_add", arg: ["id": "x", "name": "x", "kind": "external"])) {
            XCTAssertEqual(($0 as? StudioError)?.message, StudioRefusal.words(code: "computer_only"))
        }
        // Forgotten means forgotten: the same credential is refused at once.
        await remote.forget()
        do { _ = try await remote.state(); XCTFail("still accepted after forget") }
        catch { XCTAssertEqual(error as? RemoteError, .unauthorized) }
    }

    /// Removal on the computer's side, with someone driving it: SNAPEYE_REMOTE_CONTROL names a folder. The test pairs with the
    /// link in SNAPEYE_REMOTE_HOST, writes its device id to <folder>/device, then waits for <folder>/revoked (the driver typed
    /// `revoke <id>`) and <folder>/reset (it typed `reset`) before checking what the phone is told.
    func testRemovalAndResetOnTheComputer() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let link = env["SNAPEYE_REMOTE_HOST"], let control = env["SNAPEYE_REMOTE_CONTROL"] else { throw XCTSkip("needs a driven headless computer") }
        let folder = URL(fileURLWithPath: control)
        func wait(_ name: String) async throws {
            for _ in 0..<120 where !FileManager.default.fileExists(atPath: folder.appendingPathComponent(name).path) { try await Task.sleep(for: .milliseconds(500)) }
            XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent(name).path), "the driver did \(name)")
        }
        let pairer = RemotePairer(invite: try RemoteInvite(link: link))
        let waiting = try pairer.ask(name: "removal test")
        var paired: RemotePairing?
        for _ in 0..<60 where paired == nil {
            if case .allowed(let p) = try pairer.answer(waiting.ticket) { paired = p } else { try await Task.sleep(for: .seconds(1)) }
        }
        let p = try XCTUnwrap(paired)
        let remote = RemoteClient(pairing: p)
        _ = try await remote.state()                       // in use, connection kept alive
        try Data(p.device.utf8).write(to: folder.appendingPathComponent("device"))
        try await wait("revoked")
        do { _ = try await remote.state(); XCTFail("still accepted after revoke") }
        catch { XCTAssertEqual(error as? RemoteError, .unauthorized) }
        try await wait("reset")
        // A new identity on the computer: the old pin no longer matches, so the phone says it is not the same computer.
        do { _ = try await RemoteClient(pairing: p).state(); XCTFail("still accepted after reset") }
        catch { XCTAssertEqual(error as? RemoteError, .wrongComputer) }
    }
}
