import XCTest
@testable import SnapEyeKit

/// A fake computer speaking the secure remote's wire (design: remote-wire v2). TLS itself is checked against the real server.
final class FakeRemote: URLProtocol {
    nonisolated(unsafe) static var pressed: [String] = []
    nonisolated(unsafe) static var down = false
    nonisolated(unsafe) static var deadHost: String?
    nonisolated(unsafe) static var pairCode = 200
    nonisolated(unsafe) static var answers: [String] = ["pending", "allowed"]
    nonisolated(unsafe) static var forgotten = false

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
        if Self.down || request.url!.host == Self.deadHost { client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost)); return }
        guard request.url!.scheme == "https" else { return reply(400, "") }
        let path = request.url!.path
        if path == "/pair" { return reply(Self.pairCode, #"{"ticket":"ab","number":"4821"}"#) }
        if path == "/pair/ab" {
            let a = Self.answers.isEmpty ? "pending" : Self.answers.removeFirst()
            return reply(200, a == "allowed" ? #"{"status":"allowed","device":"d1","secret":"s3","computer":"Studio PC"}"# : #"{"status":""# + a + #""}"#)
        }
        guard request.value(forHTTPHeaderField: "Authorization") == "SnapEye d1.s3", request.value(forHTTPHeaderField: "Cookie") == nil else { return reply(401, "") }
        switch (request.httpMethod, path) {
        case ("GET", "/api/state"):
            reply(200, #"{"title":"Fake","status":"idle","controls":[{"id":"go","label":"Go","active":false,"primary":true},{"id":"mark","label":"Mark"}]}"#)
        case ("POST", "/api/press"):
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
        case ("DELETE", "/api/device"): Self.forgotten = true; reply(204, "")
        default: reply(404, "")
        }
    }
}

final class RemoteTests: XCTestCase {
    private let code = "0123456789abcdef0123456789abcdef"
    private func invite(hosts: String = "h=192.168.1.5") throws -> RemoteInvite { try RemoteInvite(link: "snapeye://pair?v=2&\(hosts)&p=8723&k=PIN&c=\(code)") }
    private func pairing(_ secret: String = "s3", hosts: [String] = ["192.168.1.5"]) -> RemotePairing { RemotePairing(hosts: hosts, port: 8723, pin: "PIN", device: "d1", secret: secret) }
    override func setUp() { FakeRemote.pressed = []; FakeRemote.down = false; FakeRemote.deadHost = nil; FakeRemote.pairCode = 200; FakeRemote.answers = ["pending", "allowed"]; FakeRemote.forgotten = false }

    func testTheSharedPinVector() throws {
        let spki = try XCTUnwrap(Data(base64Encoded: "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAECJ+flhfWJBXMBOiZ4BZWi8v9Kr1hYEfoHyIfwYoQw2nvokd96fdBJ3CGO+BghmJLXNW4Crkx+hMFEsK28Tvk+g=="))
        XCTAssertEqual(RemotePin.pin(rawP256: spki.suffix(65)), "0H8Cg1cC9po305Qt9m6nD7vg6b1BGEwrUr5a7swTWxU")
    }

    func testPairingLinkParsing() throws {
        let i = try invite(hosts: "h=192.168.1.20&h=studio-pc.local")
        XCTAssertEqual(i.hosts, ["192.168.1.20", "studio-pc.local"]); XCTAssertEqual(i.port, 8723); XCTAssertEqual(i.pin, "PIN"); XCTAssertEqual(i.code, code)
        XCTAssertThrowsError(try RemoteInvite(link: "http://10.0.0.4:7878/?t=abc")) { XCTAssertEqual($0 as? RemoteError, .oldLink) }
        XCTAssertThrowsError(try RemoteInvite(link: "snapeye://pair?v=1&h=a&p=1&k=x&c=\(code)")) { XCTAssertEqual($0 as? RemoteError, .oldLink) }
        for bad in ["javascript:alert(1)", "not a link", "snapeye://pair?v=2&p=1&k=x&c=\(code)", "snapeye://pair?v=2&h=a&p=0&k=x&c=\(code)", "snapeye://pair?v=2&h=a&p=1&k=x&c=short", "https://pair?v=2"] {
            XCTAssertThrowsError(try RemoteInvite(link: bad), bad)
        }
    }

    func testPairingAsksShowsTheNumberAndWaitsForAllow() throws {
        let pairer = RemotePairer(invite: try invite(), protocols: [FakeRemote.self])
        let w = try pairer.ask(name: "My iPhone")
        XCTAssertEqual(w.number, "4821")
        XCTAssertEqual(try pairer.answer(w.ticket), .pending)
        guard case .allowed(let p) = try pairer.answer(w.ticket) else { return XCTFail("allowed") }
        XCTAssertEqual(p.device, "d1"); XCTAssertEqual(p.secret, "s3"); XCTAssertEqual(p.computer, "Studio PC"); XCTAssertEqual(p.pin, "PIN")
    }

    func testPairingRefusalsAreSaidPlainly() throws {
        let pairer = RemotePairer(invite: try invite(), protocols: [FakeRemote.self])
        for (status, error) in [(401, RemoteError.expired), (409, .anotherPhoneWaiting), (429, .slowDown)] {
            FakeRemote.pairCode = status
            XCTAssertThrowsError(try pairer.ask(name: "x")) { XCTAssertEqual($0 as? RemoteError, error) }
        }
        FakeRemote.answers = ["denied"]
        XCTAssertEqual(try pairer.answer("ab"), .denied)
    }

    func testStatePressRefusalAndForget() async throws {
        let c = RemoteClient(pairing: pairing(), protocols: [FakeRemote.self])
        let state = try await c.state()
        XCTAssertEqual(state.controls.map(\.id), ["go", "mark"])
        try await c.press("go")
        XCTAssertEqual(FakeRemote.pressed, ["go"])
        do { try await c.press("x"); XCTFail("refused") } catch { XCTAssertEqual(error as? RemoteError, .rejected("no button x")) }
        await c.forget()
        XCTAssertTrue(FakeRemote.forgotten)
    }

    func testARemovedPhoneIsToldAndANextAddressIsTried() async throws {
        do { _ = try await RemoteClient(pairing: pairing("old"), protocols: [FakeRemote.self]).state(); XCTFail("removed") }
        catch { XCTAssertEqual(error as? RemoteError, .unauthorized) }
        FakeRemote.deadHost = "10.0.0.1"
        let s = try await RemoteClient(pairing: pairing(hosts: ["10.0.0.1", "192.168.1.5"]), protocols: [FakeRemote.self]).state()
        XCTAssertEqual(s.title, "Fake")
        FakeRemote.down = true
        do { _ = try await RemoteClient(pairing: pairing(), protocols: [FakeRemote.self]).state(); XCTFail("unreachable") }
        catch { guard case RemoteError.network = error else { return XCTFail("\(error)") } }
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
