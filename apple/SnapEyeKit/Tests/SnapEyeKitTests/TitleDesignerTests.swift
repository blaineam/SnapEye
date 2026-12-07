import XCTest
import SwiftUI
@testable import SnapEyeKit

final class TitleDesignerPureTests: XCTestCase {
    func testTheSampleStrapWordsComeFromThePackAndTheFallbackMatchesIt() {
        let pack = DemoStudioTests.pack
        let h = DemoStudioNames.host(pack: pack)
        XCTAssertEqual(h.name, DemoStudioNames.fallback.name, "update DemoStudioNames.fallback with the manifest")
        XCTAssertEqual(h.role, DemoStudioNames.fallback.role)
        XCTAssertEqual(DemoStudioNames.host(pack: nil).name, DemoStudioNames.fallback.name)
    }

    func testBoxMatchesTheEnginePlacement() {
        // lower-third-bar: bottom_left, margin 4, size 36, aspect 0.2
        let b = TitleGeometry.box(anchor: "bottom_left", marginPct: 4, sizePct: 36, aspect: 0.2)
        XCTAssertEqual(b.minX, 0.04, accuracy: 1e-9); XCTAssertEqual(b.width, 0.36, accuracy: 1e-9)
        XCTAssertEqual(b.maxY, 1 - 0.04 / (9.0 / 16), accuracy: 1e-9, "the bottom edge sits one margin above the canvas bottom")
        let c = TitleGeometry.box(anchor: "center", marginPct: 0, sizePct: 50, aspect: 0.5)
        XCTAssertEqual(c.midX, 0.5, accuracy: 1e-9); XCTAssertEqual(c.midY, 0.5, accuracy: 1e-9)
        let r = TitleGeometry.box(anchor: "top_right", marginPct: 5, sizePct: 20, aspect: 0.25)
        XCTAssertEqual(r.maxX, 0.95, accuracy: 1e-9); XCTAssertEqual(r.minY, 0.05 / (9.0 / 16), accuracy: 1e-9)
    }
    func testSafeAreaPullsTheBoxInFromTheEdge() {
        let off = TitleGeometry.box(anchor: "bottom_left", marginPct: 4, sizePct: 36, aspect: 0.2)
        let title = TitleGeometry.box(anchor: "bottom_left", marginPct: 4, sizePct: 36, aspect: 0.2, safeArea: "title")
        XCTAssertEqual(title.minX - off.minX, 0.05, accuracy: 1e-9, "5% in from the left")
        XCTAssertEqual(off.maxY - title.maxY, 0.05 / (9.0 / 16) * (9.0 / 16), accuracy: 1e-9, "5% of the height up from the bottom")
        XCTAssertEqual(TitleGeometry.inset("action"), 0.035); XCTAssertEqual(TitleGeometry.inset("off"), 0); XCTAssertEqual(TitleGeometry.inset(nil), 0)
    }
    func testSnapPullsToEdgesAndCentre() {
        XCTAssertEqual(TitleGeometry.snap(0.01), 0); XCTAssertEqual(TitleGeometry.snap(0.49), 0.5); XCTAssertEqual(TitleGeometry.snap(0.98), 1); XCTAssertEqual(TitleGeometry.snap(0.3), 0.3)
        let r = TitleGeometry.snapped(CGRect(x: 0.015, y: 0.2, width: 0.4, height: 0.3))
        XCTAssertEqual(r.minX, 0); XCTAssertEqual(r.width, 0.4, accuracy: 1e-9)
        let inside = TitleGeometry.snapped(CGRect(x: 0.9, y: 0.9, width: 0.4, height: 0.4))
        XCTAssertLessThanOrEqual(inside.maxX, 1.0000001); XCTAssertLessThanOrEqual(inside.maxY, 1.0000001, "stays inside the box")
    }
    func testTimelineWalksInHoldOut() {
        XCTAssertEqual(TitleTimeline.total(durationMs: 400, staggerMs: 100, steps: 3), 600)
        XCTAssertEqual(TitleTimeline.total(durationMs: 400, staggerMs: 100, steps: 1), 400)
        XCTAssertTrue(TitleTimeline.moment(at: 100, inMs: 600, holdMs: 900, outMs: 300) == ("in", 100))
        XCTAssertTrue(TitleTimeline.moment(at: 700, inMs: 600, holdMs: 900, outMs: 300) == ("hold", 0))
        XCTAssertTrue(TitleTimeline.moment(at: 1700, inMs: 600, holdMs: 900, outMs: 300) == ("out", 200))
        XCTAssertEqual(TitleTimeline.length(inMs: 600, holdMs: 900, outMs: 300), 1800)
    }
    func testUnshapedScriptsAreFlaggedAndLatinCJKAreNot() {
        XCTAssertTrue(UnshapedScript.contains("مرحبا")); XCTAssertTrue(UnshapedScript.contains("नमस्ते")); XCTAssertTrue(UnshapedScript.contains("สวัสดี")); XCTAssertTrue(UnshapedScript.contains("שלום"))
        XCTAssertFalse(UnshapedScript.contains("Hello Zoë")); XCTAssertFalse(UnshapedScript.contains("こんにちは 你好 안녕"))
    }
    func testHexColoursRoundTrip() throws {
        XCTAssertNotNil(Color(hex: "#fff")); XCTAssertNotNil(Color(hex: "#0f172a")); XCTAssertNotNil(Color(hex: "#0f172a80")); XCTAssertNil(Color(hex: "nope"))
        XCTAssertEqual(Color(hex: "#38bdf8")?.hexString, "#38bdf8")
        XCTAssertEqual(Color(hex: "#ff000080")?.hexString.count, 9, "alpha is kept")
    }

    @MainActor func testOverlayParsingFromTheDemoState() async throws {
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let item = try XCTUnwrap(model.state.items("overlay").first)
        let ov = try XCTUnwrap(TitleOverlay(item))
        XCTAssertEqual(ov.layers.count, 4); XCTAssertEqual(ov.steps, 2)
        XCTAssertEqual(ov.fieldDefs.map(\.id), ["name", "role"]); XCTAssertEqual(ov.value("name"), DemoStudioNames.host().name)
        XCTAssertEqual(ov.anim("anim_in").kind, "slide_left"); XCTAssertEqual(ov.anim("anim_in").ms, 380); XCTAssertEqual(ov.anim("anim_in").staggerMs, 110)
        XCTAssertTrue(ov.output("stream")); XCTAssertNotNil(ov.layer("accent"))
        let gallery = try XCTUnwrap(model.state.items("titles").first?.raw["gallery"]?.array)
        XCTAssertTrue(gallery.contains { $0["source"]?.string == "design_preset" } && gallery.contains { $0["source"]?.string == "design" })
        XCTAssertFalse(model.state.items("design_font").isEmpty)
    }

    @MainActor func testThePreviewComesBackAsAPicture() async throws {
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let item = try XCTUnwrap(model.state.items("overlay").first)
        let img = await model.designPreview(overlay: try XCTUnwrap(item.raw.foundation as? [String: Any]), width: 640, moment: "in", atMs: 100)
        XCTAssertEqual(img?.width, 640)
    }
    @MainActor func testAHostWithNoPreviewGivesNil() async throws {
        final class Mute: StudioTransport { func send(_ r: String) -> String? { nil } }
        let img = await StudioModel(transport: Mute()).designPreview(overlay: ["overlay_kind": "design"])
        XCTAssertNil(img)
    }
}

final class TitlePlacementTests: XCTestCase {
    let box = CGRect(x: 0.04, y: 0.7, width: 0.36, height: 0.13)
    func testDraggingStaysInTheFrameAndCatchesOnAnchorsAndSafeMargins() {
        let anchors = [(anchor: "top_left", x: 0.04, y: 0.07), (anchor: "bottom_left", x: 0.04, y: 0.7)]
        XCTAssertEqual(TitlePlacement.moved(box: box, by: CGSize(width: 0.005, height: -0.63), anchors: anchors, safeInset: 0), .anchor("top_left"))
        if case .free(let fx, let fy) = TitlePlacement.moved(box: box, by: CGSize(width: 0.3, height: -0.3), anchors: anchors, safeInset: 0) {
            XCTAssertEqual(fx, 0.34, accuracy: 1e-9); XCTAssertEqual(fy, 0.4, accuracy: 1e-9)
        } else { XCTFail("away from every anchor it stays where it is put") }
        if case .free(let x, let y) = TitlePlacement.moved(box: box, by: CGSize(width: 5, height: 5), anchors: [], safeInset: 0) {
            XCTAssertEqual(x, 0.64, accuracy: 1e-9); XCTAssertEqual(y, 0.87, accuracy: 1e-9)
        } else { XCTFail("kept inside the frame") }
        if case .free(let x, _) = TitlePlacement.moved(box: box, by: CGSize(width: 0.02, height: -0.2), anchors: [], safeInset: 0.05) {
            XCTAssertEqual(x, 0.05, accuracy: 1e-9, "catches on the safe margin")
        } else { XCTFail() }
    }
}
