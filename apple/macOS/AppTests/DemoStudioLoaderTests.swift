import XCTest
import SnapEyeKit
@testable import SnapEye

/// The sample production built into the real engine, and cleared again.
@MainActor
final class DemoStudioLoaderTests: XCTestCase {
    static let pack = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../design/demo-studio").standardized

    func items(_ host: StudioHost) -> [[String: Any]] { ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? [] }

    func testLoadBuildsTheSampleScenesAndClearRemovesThemAgain() throws {
        let defaults = UserDefaults(suiteName: "snapeye.demo.test.\(UUID().uuidString)")!
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let before = items(host).filter { $0["kind"] as? String == "scene" }.compactMap { $0["id"] as? String }
        let loader = DemoStudioLoader(host: host, folder: Self.pack, defaults: defaults)
        XCTAssertTrue(loader.shouldLoad)
        XCTAssertTrue(loader.load())
        defer { loader.stop() }
        print("DEMO-REFUSALS: \(loader.lastRefusals)")
        let scenes = items(host).filter { $0["kind"] as? String == "scene" }.compactMap { $0["id"] as? String }
        for s in ["demo-single", "demo-wide-s", "demo-two-up", "demo-pip", "demo-screen", "demo-title"] { XCTAssertTrue(scenes.contains(s), "scene \(s) in \(scenes)") }
        for b in before { XCTAssertTrue(scenes.contains(b), "saved scene \(b) kept") }
        XCTAssertEqual(loader.lastRefusals, [], "nothing refused")
        let chans = items(host).filter { $0["kind"] as? String == "channel" }.compactMap { $0["id"] as? String }
        for c in ["demo-mic-host", "demo-mic-guest", "demo-music"] { XCTAssertTrue(chans.contains(c), "channel \(c) in \(chans)") }
        XCTAssertGreaterThanOrEqual(scenes.filter { $0.hasPrefix("demo-") || $0 == "clip" }.count, 7, "all seven sample scenes: \(scenes)")
        let layouts = items(host).filter { $0["kind"] as? String == "scene_layout" }
        print("DEMO-SCENE-LAYOUTS: \(layouts)")
        for l in items(host) where l["kind"] as? String == "layout" { print("DEMO-LAYOUT \(l["id"] ?? "") custom=\(l["custom"] ?? "") tiles=\(((l["tiles"] as? [[String: Any]]) ?? []).map { $0["slot"] ?? "" })") }
        print("DEMO-CLIPS \(items(host).filter { $0["kind"] as? String == "clip" || $0["kind"] as? String == "media_item" }.map { [$0["kind"] ?? "", $0["id"] ?? "", $0["name"] ?? ""] })")
        XCTAssertTrue(loader.shouldLoad, "loads on every launch until cleared")
        loader.clear()
        print("DEMO-CLEAR-REFUSALS: \(loader.lastRefusals)")
        let after = items(host).filter { $0["kind"] as? String == "scene" }.compactMap { $0["id"] as? String }
        XCTAssertFalse(after.contains { $0.hasPrefix("demo-") || $0 == "clip" }, "samples cleared: \(after)")
        XCTAssertFalse(items(host).filter { $0["kind"] as? String == "channel" }.compactMap { $0["id"] as? String }.contains { $0.hasPrefix("demo-") }, "sample channels cleared")
        for b in before { XCTAssertTrue(after.contains(b), "saved scene \(b) kept after clear") }
        XCTAssertFalse(loader.shouldLoad, "cleared stays cleared")
    }

    func testFramesDriftButStayTheRightSize() throws {
        let m = try DemoStudioManifest.load(from: Self.pack)
        let cam = try XCTUnwrap(m.cameras.first)
        let img = try XCTUnwrap(NSImage(contentsOf: Self.pack.appendingPathComponent(cam.image))?.cgImage(forProposedRect: nil, context: nil, hints: nil))
        let a = DemoStudioLoader.frame(img, motion: cam.motion, at: 0), b = DemoStudioLoader.frame(img, motion: cam.motion, at: 4)
        XCTAssertEqual(a.count, 1280 * 720 * 4); XCTAssertNotEqual(a, b, "the picture drifts")
        XCTAssertGreaterThan(Set(a.prefix(4000)).count, 10, "not a flat colour")
    }
}
