import XCTest
@testable import SnapEyeMacCore

final class FakeController: RemoteController, @unchecked Sendable {
    var pressed: [String] = []
    func state() -> [String: Any] { ["title": "Fake", "status": "idle", "controls": [["id": "go", "label": "Go", "active": false]]] }
    func press(_ id: String) -> String? { if id == "go" { pressed.append(id); return nil }; return "no button \(id)" }
}

final class RemoteTests: XCTestCase {
    let token = RemoteRouter.newToken()
    func req(_ m: String, _ t: String, cookie: String? = nil, marked: Bool = false, body: String = "") -> HTTPRequest {
        var h: [String: String] = [:]
        if let c = cookie { h["cookie"] = "\(RemoteRouter.cookieName)=\(c)" }
        if marked { h["x-snapeye"] = "1" }
        return HTTPRequest(method: m, target: t, headers: h, body: Data(body.utf8))
    }

    func testTokenShape() { XCTAssertEqual(token.count, 32); XCTAssertNotEqual(token, RemoteRouter.newToken()) }

    /// "New code": the server is restarted with a new secret, and a phone that holds the old one is refused everywhere.
    func testAfterANewCodeTheOldCookieIsRefused() {
        let c = FakeController()
        let old = token, new = RemoteRouter.newToken()
        let before = RemoteRouter(token: old, controller: c)
        XCTAssertEqual(before.handle(req("GET", "/api/state", cookie: old)).status, 200)
        let after = RemoteRouter(token: new, controller: c)
        XCTAssertEqual(after.handle(req("GET", "/api/state", cookie: old)).status, 401)
        XCTAssertEqual(after.handle(req("POST", "/api/press", cookie: old, marked: true, body: "{\"id\":\"go\"}")).status, 401)
        XCTAssertEqual(after.handle(req("POST", "/api/studio", cookie: old, marked: true, body: "{\"op\":\"state\"}")).status, 401)
        XCTAssertEqual(after.handle(req("GET", "/?t=\(old)")).status, 401, "the old link no longer pairs")
        XCTAssertEqual(after.handle(req("GET", "/api/state", cookie: new)).status, 200)
        XCTAssertTrue(c.pressed.isEmpty)
    }

    func testNothingWithoutTheCookie() {
        let c = FakeController(); let r = RemoteRouter(token: token, controller: c)
        for p in ["/", "/api/state"] { XCTAssertEqual(r.handle(req("GET", p)).status, 401) }
        XCTAssertEqual(r.handle(req("POST", "/api/press", cookie: "wrong", marked: true, body: "{\"id\":\"go\"}")).status, 401)
        XCTAssertEqual(r.handle(req("GET", "/api/state?t=\(token)")).status, 401, "token in the address is not enough for the API")
        XCTAssertTrue(c.pressed.isEmpty)
    }
    func testLinkSetsCookieThenPageAndStateWork() throws {
        let c = FakeController(); let r = RemoteRouter(token: token, controller: c)
        let link = r.handle(req("GET", "/?t=\(token)"))
        XCTAssertEqual(link.status, 303)
        XCTAssertTrue(try XCTUnwrap(link.headers["Set-Cookie"]).contains("HttpOnly; SameSite=Strict"))
        XCTAssertEqual(r.handle(req("GET", "/", cookie: token)).status, 200)
        let st = r.handle(req("GET", "/api/state", cookie: token))
        XCTAssertEqual(try (JSONSerialization.jsonObject(with: st.body) as! [String: Any])["title"] as? String, "Fake")
        XCTAssertEqual(r.handle(req("GET", "/?t=nope")).status, 401)
    }
    func testPressRulesMatchTheRustRemote() {
        let c = FakeController(); let r = RemoteRouter(token: token, controller: c)
        let body = "{\"id\":\"go\"}"
        XCTAssertEqual(r.handle(req("POST", "/api/press", cookie: token, marked: false, body: body)).status, 403)
        XCTAssertEqual(r.handle(req("POST", "/api/press", cookie: token, marked: true, body: body)).status, 200)
        XCTAssertEqual(c.pressed, ["go"])
        XCTAssertEqual(r.handle(req("POST", "/api/press", cookie: token, marked: true, body: "{\"id\":\"format-disk\"}")).status, 422)
        XCTAssertEqual(r.handle(req("POST", "/api/press", cookie: token, marked: true, body: "garbage")).status, 400)
        XCTAssertEqual(r.handle(req("GET", "/nope", cookie: token)).status, 404)
    }

    func testRealSocketRoundTrip() async throws {
        let c = FakeController(); let r = RemoteRouter(token: token, controller: c)
        let server = RemoteServer(router: r)
        try await server.start(port: 0, loopbackOnly: true)
        defer { server.stop() }
        XCTAssertNotEqual(server.port, 0)
        let cfg = URLSessionConfiguration.ephemeral; cfg.httpCookieAcceptPolicy = .always
        let s = URLSession(configuration: cfg)
        let base = URL(string: "http://127.0.0.1:\(server.port)")!
        let (_, bad) = try await s.data(from: base.appendingPathComponent("api/state"))
        XCTAssertEqual((bad as! HTTPURLResponse).statusCode, 401)
        let (page, ok) = try await s.data(from: URL(string: "http://127.0.0.1:\(server.port)/?t=\(token)")!)   // redirect, cookie kept
        XCTAssertEqual((ok as! HTTPURLResponse).statusCode, 200); XCTAssertTrue(String(decoding: page, as: UTF8.self).contains("SnapEye"))
        var post = URLRequest(url: base.appendingPathComponent("api/press")); post.httpMethod = "POST"
        post.setValue("1", forHTTPHeaderField: "X-SnapEye"); post.httpBody = Data("{\"id\":\"go\"}".utf8)
        let (_, pr) = try await s.data(for: post)
        XCTAssertEqual((pr as! HTTPURLResponse).statusCode, 200); XCTAssertEqual(c.pressed, ["go"])
    }
}
