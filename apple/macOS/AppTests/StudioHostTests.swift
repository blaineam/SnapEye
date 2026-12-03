import XCTest
@testable import SnapEye

/// The Studio engine (Rust) through the C interface and the Swift wrapper, with the wire format of
/// design/STUDIO-PROTOCOL.md.
final class StudioHostTests: XCTestCase {
    func testStateListsTheMergedControlsAndScenes() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let reply = try XCTUnwrap(host.dispatch(["op": "state"]))
        XCTAssertEqual(reply["ok"] as? Bool, true)
        let state = try XCTUnwrap(reply["state"] as? [String: Any])
        let controls = try XCTUnwrap(state["controls"] as? [[String: Any]])
        XCTAssertFalse(controls.isEmpty)
        let items = try XCTUnwrap(state["items"] as? [[String: Any]])
        XCTAssertGreaterThanOrEqual(items.filter { $0["kind"] as? String == "scene" }.count, 2)
        XCTAssertTrue(items.contains { $0["kind"] as? String == "keys" }, "keyboard map is part of the surface")
    }

    func testUnknownControlIsAnErrorAndBadJSONIsNil() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let e = try XCTUnwrap(host.dispatch(["op": "press", "id": "no_such_control"]))
        XCTAssertEqual(e["ok"] as? Bool, false)
        XCTAssertNil(host.dispatch(json: "not json"))
    }

    func testCuttingToAScene() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let s = try XCTUnwrap(host.dispatch(["op": "state"]))
        let state = try XCTUnwrap(s["state"] as? [String: Any])
        let controls = (state["controls"] as? [[String: Any]]) ?? []
        let cut = try XCTUnwrap(controls.first { ($0["id"] as? String) == "cut" || ($0["id"] as? String) == "take" }, "a cut/take control: \(controls.map { $0["id"] ?? "" })")
        let r = try XCTUnwrap(host.dispatch(["op": "press", "id": cut["id"] as Any]))
        XCTAssertEqual(r["ok"] as? Bool, true, "\(r)")
    }

    func testProgramPictureComesOutOfTheEngine() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        var f: (width: Int, height: Int, rgba: Data)?
        for _ in 0..<100 where f == nil { f = host.frame(); if f == nil { Thread.sleep(forTimeInterval: 0.05) } }
        let pic = try XCTUnwrap(f, "no program picture within 5 s (is there a graphics adapter?)")
        XCTAssertEqual(pic.width, 640); XCTAssertEqual(pic.height, 360)
        XCTAssertEqual(pic.rgba.count, 640 * 360 * 4)
        XCTAssertFalse(host.pilotListening)
        host.pilotFeed([0, 0.1, -0.1], rate: 16_000)   // accepted while disarmed, no crash
        // The picture reaches a presentation display through the frame source.
        let src = EngineFrameSource(); src.push(.main, width: pic.width, height: pic.height, rgba: pic.rgba)
        XCTAssertEqual(src.frame(for: .main, pixelSize: .zero)?.width, 640)
    }
}
