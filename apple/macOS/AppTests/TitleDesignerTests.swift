import XCTest
import CoreGraphics
import SwiftUI
@testable import SnapEyeKit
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

    func testTransparentPreviewKeepsTheTitlesOwnAlphaAndSafeAreaMovesIt() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        _ = press(host, "design_add", ["preset": "lower-third-bar"])
        let ov = try XCTUnwrap(design(host))
        func req(_ extra: [String: Any]) -> String {
            var o = ov; o["kind"] = o.removeValue(forKey: "overlay_kind") ?? "design"
            for k in ["anim_in", "anim_out"] { if var a = o[k] as? [String: Any], let ms = a["duration_ms"] as? Int { a["duration_us"] = ms * 1000; a.removeValue(forKey: "duration_ms"); o[k] = a } }
            var r: [String: Any] = ["overlay": o, "width": 640, "moment": "hold"]; extra.forEach { r[$0.key] = $0.value }
            return String(decoding: try! JSONSerialization.data(withJSONObject: r), as: UTF8.self)
        }
        let clear = try XCTUnwrap(host.designPreview(req(["bg": "none"])))
        XCTAssertEqual(clear.rgba[3], 0, "the corner is clear")
        func bbox(_ f: (width: Int, height: Int, rgba: Data)) -> (x: Int, y: Int, x2: Int, y2: Int)? {
            var b: (Int, Int, Int, Int)? = nil
            for y in 0..<f.height { for x in 0..<f.width where f.rgba[(y * f.width + x) * 4 + 3] > 8 { b = (min(b?.0 ?? x, x), min(b?.1 ?? y, y), max(b?.2 ?? x, x), max(b?.3 ?? y, y)) } }
            return b.map { (x: $0.0, y: $0.1, x2: $0.2, y2: $0.3) }
        }
        let off = try XCTUnwrap(bbox(clear)), tit = try XCTUnwrap(bbox(try XCTUnwrap(host.designPreview(req(["bg": "none", "safe_area": "title"])))))
        XCTAssertGreaterThan(tit.x, off.x + 10, "the safe area pulls the title in from the left")
        XCTAssertLessThan(tit.y2, off.y2 - 5, "and up from the bottom")
        // the editor's own geometry predicts the drawn box (within a few pixels at 640 wide)
        let box = TitleGeometry.box(anchor: "bottom_left", marginPct: ov["margin_pct"] as? Double ?? 4, sizePct: ov["size_pct"] as? Double ?? 36, aspect: 0.2, safeArea: "title")
        XCTAssertEqual(Double(tit.x), box.minX * 640, accuracy: 4); XCTAssertEqual(Double(tit.x2 + 1), box.maxX * 640, accuracy: 4)
        XCTAssertEqual(Double(tit.y2 + 1), box.maxY * 360, accuracy: 4)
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

/// The designer drawn with the real engine's preview (what the person sees), written out for the screenshot gallery.
@MainActor
final class TitleDesignerPictureTests: XCTestCase {
    func render<V: View>(_ view: V, size: CGSize, dark: Bool, waitFor seconds: Double) -> NSImage? {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height))
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: dark ? .darkAqua : .aqua); win.contentView = hosting
        win.displayIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(seconds))
        hosting.layoutSubtreeIfNeeded()
        guard let rep = hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) else { return nil }
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        let img = NSImage(size: size); img.addRepresentation(rep); return img
    }

    func testTheEditorShowsTheEnginesPictureNotAPlaceholder() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let model = StudioModel(transport: host)
        _ = host.dispatch(["op": "press", "id": "design_add", "arg": ["preset": "lower-third-bar", "fields": ["name": DemoStudioNames.host().name, "role": DemoStudioNames.host().role]]])
        await model.refresh()
        let id = try XCTUnwrap(model.state.items("overlay").first { TitleOverlay($0) != nil }?.itemID)
        let out = ProcessInfo.processInfo.environment["SNAPEYE_SCREENS"].map { URL(fileURLWithPath: $0) }
        let overlay = try XCTUnwrap(model.state.items("overlay").first { $0.itemID == id }?.raw.foundation as? [String: Any])
        let drawn = await model.designPreview(overlay: overlay, width: 960, moment: "hold", safeArea: "off", transparent: true)
        XCTAssertNotNil(drawn, "the engine's own picture")
        for dark in [false, true] {
            let view = ScrollView { TitleEditor(model: model, overlayID: id, chooseImage: { nil }, done: {}, initialPreview: drawn, backdrop: StudioDemoTransport.testPicture(0, size: CGSize(width: 960, height: 540))).padding(16) }.background(SE.bg)
            let img = try XCTUnwrap(render(view, size: CGSize(width: 390, height: 844), dark: dark, waitFor: 2.0))
            if let out, let tiff = img.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff), let png = rep.representation(using: .png, properties: [:]) {
                try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
                try png.write(to: out.appendingPathComponent("title-editor-phone-real-\(dark ? "dark" : "light").png"))
            }
            // the engine's own picture is in the view: it must not be the dark placeholder everywhere
            let cg = try XCTUnwrap(img.cgImage(forProposedRect: nil, context: nil, hints: nil))
            let probe = try XCTUnwrap(cg.cropping(to: CGRect(x: 0, y: 150, width: cg.width, height: 420)))
            var seen = Set<UInt32>()
            let ctx = CGContext(data: nil, width: 64, height: 64, bitsPerComponent: 8, bytesPerRow: 64 * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.draw(probe, in: CGRect(x: 0, y: 0, width: 64, height: 64))
            let px = ctx.data!.bindMemory(to: UInt8.self, capacity: 64 * 64 * 4)
            for i in 0..<(64 * 64) { seen.insert(UInt32(px[i * 4]) << 16 | UInt32(px[i * 4 + 1]) << 8 | UInt32(px[i * 4 + 2])) }
            XCTAssertGreaterThan(seen.count, 6, "\(dark ? "dark" : "light"): a drawn picture, not a flat placeholder")
        }
    }
}

/// The slim state, expanded by the shared client, has the same items as the engine's full state.
@MainActor
final class SlimStateEngineTests: XCTestCase {
    func testTheExpandedSlimStateMatchesTheFullOne() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        _ = host.dispatch(["op": "press", "id": "design_add", "arg": ["preset": "lower-third-bar"]])
        let full = try XCTUnwrap((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]])
        let s = try StudioClient(transport: host).state()
        for kind in ["layout", "design_preset", "design_font", "design_anim", "titles", "overlay", "scene", "stream", "plugin_catalog", "channel"] {
            XCTAssertEqual(s.items(kind).count, full.filter { $0["kind"] as? String == kind }.count, "same number of \(kind) items")
        }
        XCTAssertTrue(s.items("catalog").isEmpty)
        let layout = try XCTUnwrap(s.items("layout").first { $0.itemID == "side-by-side" })
        XCTAssertEqual(layout.raw["tiles"]?.array?.count, 2, "tiles are put back")
        let gallery = try XCTUnwrap(s.items("titles").first?.raw["gallery"]?.array)
        let fullGallery = try XCTUnwrap(full.first { $0["kind"] as? String == "titles" }?["gallery"] as? [[String: Any]])
        XCTAssertEqual(gallery.count, fullGallery.count, "the whole gallery")
        XCTAssertEqual(Set(gallery.compactMap { $0["id"]?.string }), Set(fullGallery.compactMap { $0["id"] as? String }))
    }
}
