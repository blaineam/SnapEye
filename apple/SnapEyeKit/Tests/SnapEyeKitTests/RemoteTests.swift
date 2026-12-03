import XCTest
@testable import SnapEyeKit

/// A fake `snapeye-remote`: same auth rules as crates/snapeye-remote (cookie token, X-SnapEye on press).
final class FakeRemote: URLProtocol {
    nonisolated(unsafe) static var token = "tok123"
    nonisolated(unsafe) static var pressed: [String] = []
    nonisolated(unsafe) static var down = false

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}

    override func startLoading() {
        func reply(_ code: Int, _ body: String) {
            let r = HTTPURLResponse(url: request.url!, statusCode: code, httpVersion: nil, headerFields: nil)!
            client?.urlProtocol(self, didReceive: r, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(body.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
        if Self.down { client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost)); return }
        guard request.value(forHTTPHeaderField: "Cookie") == "snapeye_remote=\(Self.token)" else { return reply(401, "no") }
        switch (request.httpMethod, request.url!.path) {
        case ("GET", "/api/state"):
            reply(200, #"{"title":"Fake","status":"idle","controls":[{"id":"go","label":"Go","active":false,"primary":true},{"id":"mark","label":"Mark"}]}"#)
        case ("POST", "/api/press"):
            guard request.value(forHTTPHeaderField: "X-SnapEye") == "1" else { return reply(403, "missing header") }
            var data = request.httpBody
            if data == nil, let s = request.httpBodyStream {
                s.open(); defer { s.close() }
                var buf = [UInt8](repeating: 0, count: 1024); var d = Data()
                while s.hasBytesAvailable { let n = s.read(&buf, maxLength: 1024); if n <= 0 { break }; d.append(buf, count: n) }
                data = d
            }
            let id = (try? JSONSerialization.jsonObject(with: data ?? Data()) as? [String: String])?["id"]
            if id == "go" { Self.pressed.append("go"); reply(200, #"{"ok":true}"#) }
            else { reply(422, #"{"ok":false,"error":"no button x"}"#) }
        default: reply(404, "not found")
        }
    }
}

final class RemoteTests: XCTestCase {
    func session() -> URLSession {
        let c = URLSessionConfiguration.ephemeral
        c.protocolClasses = [FakeRemote.self]
        return URLSession(configuration: c)
    }
    func client(token: String = "tok123") throws -> RemoteClient {
        RemoteClient(pairing: try RemotePairing(link: "http://192.168.1.5:7878/?t=\(token)"), session: session())
    }
    override func setUp() { FakeRemote.pressed = []; FakeRemote.down = false }

    func testPairingLinkParsing() throws {
        let p = try RemotePairing(link: " http://10.0.0.4:7878/?t=abc&x=1 \n")
        XCTAssertEqual(p.token, "abc")
        XCTAssertEqual(p.base.absoluteString, "http://10.0.0.4:7878/")
        XCTAssertThrowsError(try RemotePairing(link: "http://10.0.0.4/")) // no token
        XCTAssertThrowsError(try RemotePairing(link: "javascript:alert(1)"))
        XCTAssertThrowsError(try RemotePairing(link: "not a link"))
    }

    func testStateShowsButtons() async throws {
        let s = try await client().state()
        XCTAssertEqual(s.title, "Fake")
        XCTAssertEqual(s.controls.map(\.id), ["go", "mark"])
        XCTAssertTrue(s.controls[0].primary)
        XCTAssertFalse(s.controls[1].active)
    }

    func testPressSendsMarkedRequest() async throws {
        try await client().press("go")
        XCTAssertEqual(FakeRemote.pressed, ["go"])
    }

    func testRefusedButtonCarriesServerMessage() async throws {
        do { try await client().press("format-disk"); XCTFail() }
        catch { XCTAssertEqual(error as? RemoteError, .rejected("no button x")) }
    }

    func testWrongTokenIsUnauthorized() async throws {
        do { _ = try await client(token: "bad").state(); XCTFail() }
        catch { XCTAssertEqual(error as? RemoteError, .unauthorized) }
    }

    func testUnreachableComputer() async throws {
        FakeRemote.down = true
        do { _ = try await client().state(); XCTFail() }
        catch { guard case .network = error as! RemoteError else { return XCTFail() } }
    }
}

@MainActor
final class CameraSessionTests: XCTestCase {
    func testAnswersAnOfferLink() async throws {
        let offer = try PhoneCode.encode(.init(type: .offer, sdp: String(repeating: "o", count: 200)))
        let link = FakeCameraLink()
        let s = CameraSession(link: link)
        await s.start(offerInput: "https://x/app/camera/#o=" + offer)
        XCTAssertNil(s.error)
        let ans = try PhoneCode.decode(try XCTUnwrap(s.answerCode))
        XCTAssertEqual(ans.type, .answer)
        s.stop()
        XCTAssertTrue(link.closed)
    }

    func testRejectsAnAnswerPastedAsOffer() async throws {
        let a = try PhoneCode.encode(.init(type: .answer, sdp: "v=0"))
        let s = CameraSession(link: FakeCameraLink())
        await s.start(offerInput: a)
        XCTAssertNil(s.answerCode)
        XCTAssertNotNil(s.error)
    }

    func testLinkFailureIsShown() async throws {
        let offer = try PhoneCode.encode(.init(type: .offer, sdp: "v=0"))
        let link = FakeCameraLink(); link.failWith = RemoteError.badLink
        let s = CameraSession(link: link)
        await s.start(offerInput: offer)
        XCTAssertEqual(s.state, .failed)
        XCTAssertNotNil(s.error)
    }
}
