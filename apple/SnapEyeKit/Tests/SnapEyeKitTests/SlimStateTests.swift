import XCTest
@testable import SnapEyeKit

final class SlimStateTests: XCTestCase {
    final class Fake: StudioTransport, @unchecked Sendable {
        var rev = 1
        var fetched: [String] = []
        var slimAsked = false
        func send(_ request: String) -> String? {
            let r = (try? JSONSerialization.jsonObject(with: Data(request.utf8))) as? [String: Any] ?? [:]
            if r["op"] as? String == "catalog" {
                let name = r["name"] as? String ?? ""; fetched.append(name)
                let catalog: [String: Any] = name == "layouts" ? ["pip-br": [["slot": "content"]]]
                    : name == "titles" ? ["items": [["kind": "design_font", "family": "Inter"]], "gallery": [["source": "design_preset", "id": "p1"]]]
                    : ["stream_presets": [["id": "yt"]], "plugin_catalog": ["kind": "plugin_catalog", "plugins": []], "keys.help": "x",
                       "defaults": ["controls": ["active": false, "primary": false, "disabled": false], "items": ["layout": ["custom": false], "cleanup": ["features": ["noise": ["on": false], "ducking": ["on": false]]]]]]
                return String(decoding: try! JSONSerialization.data(withJSONObject: ["ok": true, "name": name, "rev": rev, "catalog": catalog]), as: UTF8.self)
            }
            slimAsked = r["slim"] as? Bool == true
            let items: [[String: Any]] = [["kind": "layout", "id": "pip-br", "name": "PiP"], ["kind": "titles", "id": "titles", "gallery": [["source": "design", "id": "d1"]]],
                                          ["kind": "stream", "id": "stream"], ["kind": "keys", "id": "keys"], ["kind": "cleanup", "channel": "m", "features": ["noise": [:]]],
                                          ["kind": "catalog", "name": "layouts", "rev": rev], ["kind": "catalog", "name": "titles", "rev": 7], ["kind": "catalog", "name": "static", "rev": 3]]
            let state: [String: Any] = ["title": "T", "status": "Ready", "live": false, "controls": [["id": "take", "label": "Take"], ["id": "record", "label": "Record", "active": true]], "options": [], "items": items, "preview": NSNull()]
            return String(decoding: try! JSONSerialization.data(withJSONObject: ["ok": true, "state": state]), as: UTF8.self)
        }
    }

    func testSlimIsAskedCatalogsAreFetchedOncePerRevisionAndPutBack() throws {
        let t = Fake(), client = StudioClient(transport: t)
        let s = try client.state()
        XCTAssertTrue(t.slimAsked)
        XCTAssertEqual(Set(t.fetched), ["layouts", "titles", "static"])
        XCTAssertNil(s.items("catalog").first)
        XCTAssertEqual(s.items("layout").first?.raw["tiles"]?.array?.count, 1)
        XCTAssertEqual(s.items("titles").first?.raw["gallery"]?.array?.map { $0["id"]?.string }, ["p1", "d1"], "catalog gallery first")
        XCTAssertEqual(s.items("design_font").count, 1)
        XCTAssertEqual(s.items("stream").first?.raw["presets"]?.array?.count, 1)
        XCTAssertEqual(s.items("plugin_catalog").count, 1)
        XCTAssertEqual(s.items("keys").first?.raw["help"]?.string, "x")
        XCTAssertEqual(s.controls.map(\.active), [false, true], "left-out values come back, sent ones stay")
        XCTAssertEqual(s.items("layout").first?.raw["custom"]?.bool, false)
        let features = s.items("cleanup").first?.raw["features"]
        XCTAssertEqual(features?["noise"]?["on"]?.bool, false)
        XCTAssertNil(features?["ducking"], "a feature a channel doesn't have is not invented")
        t.fetched = []
        _ = try client.press("take")
        XCTAssertEqual(t.fetched, [], "same revisions: nothing fetched again")
        t.rev = 2
        _ = try client.state()
        XCTAssertEqual(t.fetched, ["layouts"], "only the one that changed")
    }
}

final class StripSceneTests: XCTestCase {
    func testHiddenBuiltInScenesStayOutOfTheStrip() throws {
        final class T: StudioTransport {
            func send(_ r: String) -> String? { #"{"ok":true,"state":{"title":"","status":"","live":false,"controls":[],"options":[],"preview":null,"items":[{"kind":"scene","id":"a","name":"A"},{"kind":"scene","id":"pause-card","name":"Paused","hidden":true},{"kind":"scene","id":"b","name":"B","hidden":false}]}}"# }
        }
        let s = try StudioClient(transport: T()).state()
        XCTAssertEqual(s.scenes.count, 3); XCTAssertEqual(s.stripScenes.map(\.itemID), ["a", "b"])
    }
}
