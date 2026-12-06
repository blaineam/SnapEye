import XCTest
import CoreGraphics
import SnapEyeKit
@testable import SnapEye

/// The title designer's presses and live preview against the real engine.
@MainActor
final class TitleDesignerTests: XCTestCase {
    func state(_ host: StudioHost) -> [[String: Any]] { ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? [] }
    func press(_ host: StudioHost, _ id: String, _ arg: [String: Any]) -> [String: Any]? { host.dispatch(["op": "press", "id": id, "arg": arg]) }
    func design(_ host: StudioHost) -> [String: Any]? { state(host).first { $0["kind"] as? String == "overlay" && $0["overlay_kind"] as? String == "design" } }

    func request(_ overlay: [String: Any], moment: String = "hold", at: Int = 0) -> String {
        var o = overlay; o["kind"] = o.removeValue(forKey: "overlay_kind") ?? "design"
        for k in ["anim_in", "anim_out"] { if var a = o[k] as? [String: Any], let ms = a["duration_ms"] as? Int { a["duration_us"] = ms * 1000; a.removeValue(forKey: "duration_ms"); o[k] = a } }
        return String(decoding: try! JSONSerialization.data(withJSONObject: ["overlay": o, "width": 640, "moment": moment, "at_ms": at]), as: UTF8.self)
    }

    func testStartFromAPresetEditALayerAndSeeItInThePreview() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let model = StudioModel(transport: host)
        await model.refresh()
        let gallery = (state(host).first { $0["kind"] as? String == "titles" }?["gallery"] as? [[String: Any]]) ?? []
        XCTAssertGreaterThanOrEqual(gallery.filter { $0["source"] as? String == "design_preset" }.count, 6, "shipped designs to start from")
        let add = try XCTUnwrap(gallery.first { $0["source"] as? String == "design_preset" }?["add"] as? [String: Any])
        XCTAssertEqual(press(host, add["press"] as! String, add["arg"] as! [String: Any])?["ok"] as? Bool, true)
        let ov = try XCTUnwrap(design(host)); let id = ov["id"] as! String
        // the preview is drawn
        let before = try XCTUnwrap(host.designPreview(request(ov)), "a preview")
        XCTAssertGreaterThan(before.width, 100)
        // the model's own preview path (what the editor uses) works from the state item
        let img = await model.designPreview(overlay: ov, width: 640)
        XCTAssertNotNil(img, "model.designPreview")
        // edit a layer colour: the picture changes
        let layer = try XCTUnwrap(((ov["design"] as? [String: Any])?["layers"] as? [[String: Any]])?.first { $0["type"] as? String == "shape" })["id"] as! String
        XCTAssertEqual(press(host, "design_layer_edit", ["id": id, "layer": layer, "patch": ["fill": ["kind": "solid", "color": "#ff0000"]]])?["ok"] as? Bool, true)
        let after = try XCTUnwrap(host.designPreview(request(try XCTUnwrap(design(host)))))
        XCTAssertNotEqual(before.rgba, after.rgba, "the colour change shows")
        // scrub: the start of the entrance differs from the held title
        let start = try XCTUnwrap(host.designPreview(request(try XCTUnwrap(design(host)), moment: "in", at: 0)))
        XCTAssertNotEqual(start.rgba, after.rgba, "the entrance at 0 ms is not the finished title")
    }

    func testPresetsAnimationsAndLayersRoundTrip() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let first = try XCTUnwrap(((state(host).first { $0["kind"] as? String == "titles" }?["gallery"] as? [[String: Any]]) ?? []).first { $0["source"] as? String == "design_preset" })
        _ = press(host, "design_add", ["preset": first["id"] as! String])
        let id = try XCTUnwrap(design(host)?["id"] as? String)
        XCTAssertEqual(press(host, "design_edit", ["id": id, "anim_in": ["kind": "scale", "duration_ms": 700, "easing": "back", "stagger_ms": 50]])?["ok"] as? Bool, true)
        let a = (design(host)?["design"] as? [String: Any])?["anim_in"] as? [String: Any]
        XCTAssertEqual(a?["kind"] as? String, "scale"); XCTAssertEqual(a?["duration_us"] as? Int, 700_000)
        // add and delete a layer
        XCTAssertEqual(press(host, "design_layer_add", ["id": id, "layer": ["id": "extra", "type": "text", "rect": ["x": 0.1, "y": 0.1, "w": 0.5, "h": 0.3], "opacity": 1, "step": 1, "text": "Hi", "family": "Inter", "bold": false, "italic": false, "size": 0.4, "color": "#ffffff", "align": "left", "letter_spacing": 0, "line_height": 1.15, "uppercase": false, "fit": "shrink"]])?["ok"] as? Bool, true)
        func layerIDs() -> [String] { (((design(host)?["design"] as? [String: Any])?["layers"]) as? [[String: Any]] ?? []).compactMap { $0["id"] as? String } }
        XCTAssertTrue(layerIDs().contains("extra"))
        XCTAssertEqual(press(host, "design_layer_delete", ["id": id, "layer": "extra"])?["ok"] as? Bool, true)
        XCTAssertFalse(layerIDs().contains("extra"))
        // save as my preset, it appears as an own preset, then delete it
        XCTAssertEqual(press(host, "design_save_preset", ["id": id, "name": "Mine"])?["ok"] as? Bool, true)
        func own() -> [[String: Any]] { (((state(host).first { $0["kind"] as? String == "titles" }?["gallery"] as? [[String: Any]]) ?? []).filter { $0["own"] as? Bool == true }) }
        XCTAssertEqual(own().count, 1)
        XCTAssertEqual(press(host, "design_delete_preset", ["preset": own()[0]["id"] as! String])?["ok"] as? Bool, true)
        XCTAssertTrue(own().isEmpty)
        // a refusal changes nothing and says so in words
        let bad = press(host, "design_layer_edit", ["id": id, "layer": "nope", "patch": ["opacity": 0.5]])
        XCTAssertEqual(bad?["ok"] as? Bool, false)
    }
}
