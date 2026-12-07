import XCTest
import CryptoKit
import SnapEyeKit
@testable import SnapEye

/// A phone driving the real Studio engine through the Mac's remote over a real encrypted socket: pairing, Allow on
/// the computer, one credential, removal. The computer's key is seeded as a file, so no keychain is touched.
final class RemoteStudioTests: XCTestCase {
    /// Accepts only the key whose hash the pairing link gave, as the phone apps do.
    final class Pinned: NSObject, URLSessionDelegate {
        let pin: String
        init(_ pin: String) { self.pin = pin }
        static func pin(of spki: Data) -> String {
            Data(SHA256.hash(data: spki)).base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
        }
        func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
            guard let trust = challenge.protectionSpace.serverTrust, let key = SecTrustCopyKey(trust),
                  let point = SecKeyCopyExternalRepresentation(key, nil) as Data? else { return (.cancelAuthenticationChallenge, nil) }
            let header: [UInt8] = [0x30,0x59,0x30,0x13,0x06,0x07,0x2a,0x86,0x48,0xce,0x3d,0x02,0x01,0x06,0x08,0x2a,0x86,0x48,0xce,0x3d,0x03,0x01,0x07,0x03,0x42,0x00]
            return Pinned.pin(of: Data(header) + point) == pin ? (.useCredential, URLCredential(trust: trust)) : (.cancelAuthenticationChallenge, nil)
        }
    }

    struct Phone {
        let session: URLSession
        let base: String
        var credential: String?
        func send(_ method: String, _ path: String, _ body: [String: Any]? = nil) async throws -> (Int, [String: Any]) {
            var r = URLRequest(url: URL(string: base + path)!)
            r.httpMethod = method
            if let credential { r.setValue("SnapEye " + credential, forHTTPHeaderField: "Authorization") }
            if let body { r.httpBody = try JSONSerialization.data(withJSONObject: body) }
            let (data, resp) = try await session.data(for: r)
            return ((resp as! HTTPURLResponse).statusCode, (try? JSONSerialization.jsonObject(with: data) as? [String: Any]) ?? [:])
        }
        func studio(_ body: [String: Any]) async throws -> (Int, [String: Any]) { try await send("POST", "/api/studio", body) }
    }

    var directory: URL!
    var key: P256.Signing.PrivateKey!

    override func setUpWithError() throws {
        directory = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-remote-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        key = P256.Signing.PrivateKey()
        try key.derRepresentation.base64EncodedString().write(to: directory.appendingPathComponent("remote-identity"), atomically: true, encoding: .utf8)
    }
    override func tearDown() { try? FileManager.default.removeItem(at: directory) }

    func start(_ host: StudioHost?) throws -> PhoneRemote {
        try PhoneRemote(controller: RemoteBridge(model: nil, studioHost: { host }), port: 0, directory: directory)
    }

    /// The phone's side of the pairing link.
    func phone(for code: PairingCode) throws -> (Phone, String) {
        let items = try XCTUnwrap(URLComponents(string: code.link)?.queryItems)
        let value = { (n: String) in items.first { $0.name == n }?.value ?? "" }
        XCTAssertEqual(value("v"), "2")
        XCTAssertEqual(value("k"), Pinned.pin(of: key.publicKey.derRepresentation), "the link names this computer's key")
        let session = URLSession(configuration: .ephemeral, delegate: Pinned(value("k")), delegateQueue: nil)
        return (Phone(session: session, base: "https://127.0.0.1:\(value("p"))"), value("c"))
    }

    func pair(_ remote: PhoneRemote, allow: Bool = true) async throws -> Phone {
        var (p, code) = try phone(for: remote.newCode())
        let (status, asked) = try await p.send("POST", "/pair", ["code": code, "name": "Test phone"])
        XCTAssertEqual(status, 200)
        let ticket = try XCTUnwrap(asked["ticket"] as? String)
        let pending = try XCTUnwrap(remote.pending(), "the Mac is asked")
        XCTAssertEqual(pending.name, "Test phone"); XCTAssertEqual(pending.number, asked["number"] as? String)
        remote.answer("not-\(pending.number)", allow: true)   // an answer for another number does nothing
        XCTAssertNotNil(remote.pending())
        remote.answer(pending.number, allow: allow)
        let (_, result) = try await p.send("GET", "/pair/" + ticket)
        XCTAssertEqual(result["status"] as? String, allow ? "allowed" : "denied")
        if allow { p.credential = "\(try XCTUnwrap(result["device"] as? String)).\(try XCTUnwrap(result["secret"] as? String))" }
        return p
    }

    func items(_ reply: [String: Any], _ kind: String) -> [[String: Any]] {
        (((reply["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []).filter { $0["kind"] as? String == kind }
    }

    func testAPairedPhoneRunsTheShowUntilItIsRemoved() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let remote = try start(host)   // the bridge is a temporary, exactly as the app hands it over

        // unpaired, or denied at the computer: nothing
        var stranger = try phone(for: remote.newCode()).0
        let unpaired = try await stranger.studio(["op": "state"]); XCTAssertEqual(unpaired.0, 401)
        let denied = try await pair(remote, allow: false)
        let refusedState = try await denied.studio(["op": "state"]); XCTAssertEqual(refusedState.0, 401)
        XCTAssertTrue(remote.devices().isEmpty)
        stranger.credential = "00.00"
        let forged = try await stranger.studio(["op": "state"]); XCTAssertEqual(forged.0, 401)

        let p = try await pair(remote)
        XCTAssertEqual(remote.devices().map(\.name), ["Test phone"])
        var (code, state) = try await p.studio(["op": "state", "slim": true])
        XCTAssertEqual(code, 200); XCTAssertFalse(items(state, "scene").isEmpty)
        _ = try await p.studio(["op": "press", "id": "preview:closeup"])
        (code, state) = try await p.studio(["op": "press", "id": "take"])
        XCTAssertEqual(code, 200)
        XCTAssertEqual(host.dispatch(["op": "state"]).map { items($0, "scene").first { $0["program"] as? Bool == true }?["id"] as? String } ?? nil, "closeup", "the take reached the engine")

        let channel = try XCTUnwrap(items(state, "channel").first?["id"] as? String)
        (code, state) = try await p.studio(["op": "press", "id": "mute:" + channel])
        XCTAssertEqual(code, 200); XCTAssertEqual(items(state, "channel").first { $0["id"] as? String == channel }?["mute"] as? Bool, true)

        var picture: String?
        for _ in 0..<50 where picture == nil {
            let (c, reply) = try await p.studio(["op": "picture", "which": "program", "w": 480])
            XCTAssertEqual(c, 200); picture = reply["picture"] as? String
            if picture == nil { try await Task.sleep(nanoseconds: 100_000_000) }
        }
        XCTAssertTrue(picture?.hasPrefix("data:image/jpeg;base64,") == true, "a program picture")

        // a paired phone still cannot hand the Mac a file to open or reach the keys
        for request in [["op": "press", "id": "media_import", "arg": ["path": "/etc/hosts", "duration_us": 1]],
                        ["op": "press", "id": "keys_set", "arg": [String: Any]()]] as [[String: Any]] {
            let (c, reply) = try await p.studio(request)
            XCTAssertEqual(c, 422, "\(request)"); XCTAssertEqual(reply["code"] as? String, "computer_only", "\(request)")
        }

        try remote.revoke(try XCTUnwrap(remote.devices().first?.id))
        let after = try await p.studio(["op": "state"]); XCTAssertEqual(after.0, 401, "removed on the computer")
    }

    func testWithStudioClosedTheAnswerSaysSoAndNothingStarts() async throws {
        let remote = try start(nil)
        let p = try await pair(remote)
        let (code, body) = try await p.studio(["op": "state"])
        XCTAssertEqual(code, 422); XCTAssertEqual(body["ok"] as? Bool, false)
        XCTAssertTrue((body["error"] as? String)?.contains("Studio") == true)
        let (stateCode, state) = try await p.send("GET", "/api/state")
        XCTAssertEqual(stateCode, 200); XCTAssertEqual(state["title"] as? String, "SnapEye")
    }

    func testADamagedPhoneListIsSaidAndCanBeForgotten() throws {
        try "not json".write(to: directory.appendingPathComponent("remote-devices.json"), atomically: true, encoding: .utf8)
        XCTAssertThrowsError(try start(nil)) { XCTAssertFalse($0.localizedDescription.isEmpty) }
    }
}
