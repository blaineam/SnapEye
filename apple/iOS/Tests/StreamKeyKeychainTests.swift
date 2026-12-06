import XCTest
import SnapEyeKit
import StudioHostC
@testable import SnapEye

/// A stream key saved on iPhone or iPad goes to the iOS Keychain (this device only) and comes back after a relaunch,
/// and neither the state the screens read nor the destinations file ever holds it. Runs on the simulator against the
/// real engine, so it exercises the real Keychain, not a stand-in.
@MainActor
final class StreamKeyKeychainTests: XCTestCase {
    private let key = "sk_live_KEYCHAIN_TEST_8841"
    private let whip = "https://customer-test.example.test/WHIPTOKEN_8841/webRTC/publish"

    private func stream(_ s: StudioState) throws -> JSONValue { try XCTUnwrap(s.items("stream").first?.raw) }

    func testAStreamKeyIsSavedInTheKeychainAndReadBackAfterARelaunch() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("keychain-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let keys = dir.appendingPathComponent("studio-keys.json")
        var id = ""

        do {
            let c = StudioClient(transport: StudioHost(recordingsDirectory: dir, keysFile: keys))
            var s = try c.press("stream_dest_save", arg: ["name": "Keychain test \(UUID().uuidString.prefix(6))", "kind": "rtmp", "url": "rtmps://live.example.test:443/app", "key": key])
            var d = try XCTUnwrap(try stream(s)["destinations"]?.array?.last)
            id = d["id"]?.string ?? ""
            XCTAssertEqual(d["keySet"]?.bool, true, "the key was saved (the iOS Keychain took it)")
            XCTAssertEqual(try stream(s)["keyStorage"]?.string, "system", "on iPhone and iPad the key lives in the system store")
            s = try c.press("stream_dest_save", arg: ["name": "Whip test", "kind": "whip", "url": whip])
            d = try XCTUnwrap(try stream(s)["destinations"]?.array?.last)
            XCTAssertEqual(d["url"]?.string, "https://customer-test.example.test/\u{2026}", "an address that is a credential is shown without its secret")
            XCTAssertEqual(d["addressSecret"]?.bool, true)
            let text = String(data: try JSONEncoder().encode(s.items("stream").first?.raw), encoding: .utf8) ?? ""
            XCTAssertFalse(text.contains("KEYCHAIN_TEST") || text.contains("WHIPTOKEN"), "neither is in the state")
        }

        // "Relaunch": a new engine over the same folder reads the saved destinations and finds the key in the Keychain.
        let c2 = StudioClient(transport: StudioHost(recordingsDirectory: dir, keysFile: keys))
        let again = try stream(try c2.state())
        let mine = try XCTUnwrap(again["destinations"]?.array?.first { $0["id"]?.string == id }, "the destination is still there")
        XCTAssertEqual(mine["keySet"]?.bool, true, "the key is read back from the Keychain after a relaunch")
        XCTAssertTrue(again["destinations"]?.array?.allSatisfy { $0["keySet"]?.bool != nil } ?? false)

        // Nothing was written to a file: the destinations file holds no key and no address secret.
        let files = FileManager.default.enumerator(at: dir, includingPropertiesForKeys: nil)?.compactMap { $0 as? URL } ?? []
        for f in files where f.pathExtension == "json" {
            let body = (try? String(contentsOf: f, encoding: .utf8)) ?? ""
            XCTAssertFalse(body.contains("KEYCHAIN_TEST") || body.contains("WHIPTOKEN"), "\(f.lastPathComponent) holds a secret")
        }

        // Clean up: removing the destinations removes their Keychain items.
        for d in again["destinations"]?.array ?? [] { _ = try c2.press("stream_dest_remove", arg: ["id": d["id"]?.string ?? ""]) }
    }
}
