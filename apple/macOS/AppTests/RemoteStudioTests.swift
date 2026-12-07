import XCTest
import SnapEyeMacCore
@testable import SnapEye

/// A paired phone driving the real Studio engine through the Mac's remote server over a real socket.
final class RemoteStudioTests: XCTestCase {
    let token = RemoteRouter.newToken()

    func post(_ port: UInt16, _ body: [String: Any], cookie: String?, marked: Bool = true) async throws -> (Int, [String: Any]) {
        var r = URLRequest(url: URL(string: "http://127.0.0.1:\(port)/api/studio")!)
        r.httpMethod = "POST"
        if marked { r.setValue("1", forHTTPHeaderField: "X-SnapEye") }
        if let cookie { r.setValue("\(RemoteRouter.cookieName)=\(cookie)", forHTTPHeaderField: "Cookie") }
        r.httpBody = try JSONSerialization.data(withJSONObject: body)
        let config = URLSessionConfiguration.ephemeral; config.httpShouldSetCookies = false
        let (data, resp) = try await URLSession(configuration: config).data(for: r)
        return ((resp as! HTTPURLResponse).statusCode, (try? JSONSerialization.jsonObject(with: data) as? [String: Any]) ?? [:])
    }

    func items(_ reply: [String: Any], _ kind: String) -> [[String: Any]] {
        (((reply["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []).filter { $0["kind"] as? String == kind }
    }

    func testAPairedPhoneRunsTheShowAndAnUnpairedOneIsRefused() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        // the bridge is a temporary, exactly as the app hands it over
        let server = RemoteServer(router: RemoteRouter(token: token, controller: RemoteBridge(model: nil, studioHost: { host })))
        try await server.start(port: 0, loopbackOnly: true)
        defer { server.stop() }
        let port = server.port

        // unpaired: no cookie, a wrong cookie, or a page from elsewhere without the header
        for cookie in [nil, RemoteRouter.newToken()] {
            let (code, body) = try await post(port, ["op": "state"], cookie: cookie)
            XCTAssertEqual(code, 401); XCTAssertNil(body["state"])
        }
        let unmarked = try await post(port, ["op": "state"], cookie: token, marked: false)
        XCTAssertEqual(unmarked.0, 403)

        var (code, state) = try await post(port, ["op": "state", "slim": true], cookie: token)
        XCTAssertEqual(code, 200); XCTAssertFalse(items(state, "scene").isEmpty)
        let before = items(state, "scene").first { $0["program"] as? Bool == true }?["id"] as? String
        _ = try await post(port, ["op": "press", "id": "preview:closeup"], cookie: token)
        (code, state) = try await post(port, ["op": "press", "id": "take"], cookie: token)
        XCTAssertEqual(code, 200)
        XCTAssertEqual(host.dispatch(["op": "state"]).map { items($0, "scene").first { $0["program"] as? Bool == true }?["id"] as? String } ?? nil, "closeup", "the take reached the engine (was \(before ?? ""))")

        let channel = try XCTUnwrap(items(state, "channel").first?["id"] as? String)
        (code, state) = try await post(port, ["op": "press", "id": "mute:" + channel], cookie: token)
        XCTAssertEqual(code, 200); XCTAssertEqual(items(state, "channel").first { $0["id"] as? String == channel }?["mute"] as? Bool, true)
        (code, state) = try await post(port, ["op": "set_option", "id": "gain:" + channel, "value": -9], cookie: token)
        XCTAssertEqual(code, 200)
        XCTAssertEqual(((state["state"] as? [String: Any])?["options"] as? [[String: Any]])?.first { $0["id"] as? String == "gain:" + channel }?["value"] as? Double, -9)

        (code, state) = try await post(port, ["op": "press", "id": "design_add", "arg": ["preset": "lower-third-bar"]], cookie: token)
        XCTAssertEqual(code, 200)
        let title = try XCTUnwrap(host.dispatch(["op": "state"]).map { items($0, "overlay").first?["id"] as? String } ?? nil)
        (code, _) = try await post(port, ["op": "press", "id": "design_show", "arg": ["id": title]], cookie: token); XCTAssertEqual(code, 200)
        XCTAssertEqual(host.dispatch(["op": "state"]).map { items($0, "overlay").first?["on"] as? Bool } ?? nil, true)
        (code, _) = try await post(port, ["op": "press", "id": "design_hide", "arg": ["id": title]], cookie: token); XCTAssertEqual(code, 200)

        var picture: String?
        for _ in 0..<50 where picture == nil {
            let (c, p) = try await post(port, ["op": "picture", "which": "program", "w": 480], cookie: token)
            XCTAssertEqual(c, 200); picture = p["picture"] as? String
            if picture == nil { try await Task.sleep(nanoseconds: 100_000_000) }
        }
        XCTAssertTrue(picture?.hasPrefix("data:image/jpeg;base64,") == true, "a program picture")
        _ = try await post(port, ["op": "press", "id": "thumbnails_watch", "arg": ["client": "phone", "scenes": ["wide"], "max_w": 160]], cookie: token)
        let thumb = try await post(port, ["op": "thumbnail", "id": "wide", "format": "jpeg"], cookie: token)
        XCTAssertEqual(thumb.0, 200)

        // a paired phone still cannot hand the Mac a file to open, or ask for something that is not a Studio request
        let file = try await post(port, ["op": "press", "id": "media_import", "arg": ["path": "/etc/hosts", "duration_us": 1]], cookie: token)
        XCTAssertEqual(file.0, 422)
        let other = try await post(port, ["op": "install", "id": "x"], cookie: token)
        XCTAssertEqual(other.0, 422)
    }

    func testWithStudioClosedTheAnswerSaysSoAndNothingStarts() async throws {
        let server = RemoteServer(router: RemoteRouter(token: token, controller: RemoteBridge(model: nil, studioHost: { nil })))
        try await server.start(port: 0, loopbackOnly: true)
        defer { server.stop() }
        let (code, body) = try await post(server.port, ["op": "state"], cookie: token)
        XCTAssertEqual(code, 422); XCTAssertEqual(body["ok"] as? Bool, false)
        XCTAssertTrue((body["error"] as? String)?.contains("Studio") == true)
    }

    func testTheSharedListDecidesAtTheMacsDoor() async throws {
        XCTAssertNil(StudioHost.phoneRefusal(["op": "press", "id": "design_edit", "arg": ["id": "t", "fields": ["name": "A"]]]))
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let server = RemoteServer(router: RemoteRouter(token: token, controller: RemoteBridge(model: nil, studioHost: { host })))
        try await server.start(port: 0, loopbackOnly: true)
        defer { server.stop() }
        let refused: [[String: Any]] = [
            ["op": "press", "id": "design_layer_add", "arg": ["id": "t", "layer": ["type": "image", "path": "/Users/x/secret.png"]]],
            ["op": "press", "id": "design_edit", "arg": ["id": "t", "fields": ["logo": "~/secret.png"]]],
            ["op": "press", "id": "source_add", "arg": ["id": "s", "kind": ["type": "screen", "display": 0]]],
            ["op": "press", "id": "plugin_add", "arg": ["channel": "mic1", "plugin": "x"]],
            ["op": "press", "id": "stream_dest_save", "arg": ["url": "rtmp://example.test/live"]],
            ["op": "press", "id": "keys_set", "arg": [:]],
            ["id": "take"],
        ]
        for request in refused {
            let (code, body) = try await post(server.port, request, cookie: token)
            XCTAssertEqual(code, 422, "\(request)"); XCTAssertEqual(body["code"] as? String, "computer_only", "\(request)")
        }
    }
}
