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
        let loader = DemoStudioLoader(host: host, folder: Self.pack, defaults: defaults)
        XCTAssertTrue(loader.shouldLoad)
        XCTAssertTrue(loader.load())
        defer { loader.stop() }
        print("DEMO-REFUSALS: \(loader.lastRefusals)")
        let scenes = items(host).filter { $0["kind"] as? String == "scene" }.compactMap { $0["id"] as? String }
        for s in ["demo-single", "demo-wide-s", "demo-two-up", "demo-pip", "demo-screen", "demo-title"] { XCTAssertTrue(scenes.contains(s), "scene \(s) in \(scenes)") }
        for placeholder in ["wide", "closeup", "standby"] { XCTAssertFalse(scenes.contains(placeholder), "the colour placeholder \(placeholder) is gone: \(scenes)") }
        XCTAssertEqual(loader.lastRefusals, [], "nothing refused")
        // the clip went through the reader that ships (AVAssetReader): the engine lists it
        XCTAssertTrue(items(host).contains { $0["kind"] as? String == "clip" }, "the demo clip imported: \(items(host).compactMap { $0["kind"] as? String })")
        let cue = try XCTUnwrap(items(host).first { $0["id"] as? String == "demo-cue-4" })
        XCTAssertEqual((cue["actions"] as? [[String: Any]])?.first?["scene"] as? String, "demo-two-up", "the cue puts its scene on: \(cue)")
        let options = ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["options"] as? [[String: Any]]) ?? []
        XCTAssertEqual(options.first { $0["id"] as? String == "gain:demo-mic-host" }?["value"] as? Double, -6, "the pack's mixer level")
        XCTAssertEqual(options.first { $0["id"] as? String == "pan:demo-mic-host" }?["value"] as? Double ?? 0, -15, accuracy: 0.01)
        let chans = items(host).filter { $0["kind"] as? String == "channel" }.compactMap { $0["id"] as? String }
        XCTAssertFalse(chans.contains("mic1") || chans.contains("mic2"), "no empty starter microphones: \(chans)")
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
        XCTAssertEqual(after.filter { !["pause-card", "audio-only"].contains($0) }, ["scene-1"], "clearing leaves one empty scene, not the colours")
        XCTAssertFalse(loader.shouldLoad, "cleared stays cleared")
    }

    func freshDefaults() -> UserDefaults { UserDefaults(suiteName: "snapeye.demo.test.\(UUID().uuidString)")! }
    func sceneIDs(_ host: StudioHost) -> [String] { items(host).filter { $0["kind"] as? String == "scene" }.compactMap { $0["id"] as? String } }

    func testASampleDeletedByHandDoesNotComeBack() throws {
        let defaults = freshDefaults()
        let h1 = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let l1 = DemoStudioLoader(host: h1, folder: Self.pack, defaults: defaults)
        XCTAssertTrue(l1.load()); defer { l1.stop() }
        _ = h1.dispatch(["op": "press", "id": "preview:demo-single"]); _ = h1.dispatch(["op": "press", "id": "cut"]); _ = h1.dispatch(["op": "press", "id": "preview:demo-wide-s"])
        _ = h1.dispatch(["op": "press", "id": "layout_clear", "arg": ["scene": "demo-pip"]])
        XCTAssertEqual(h1.dispatch(["op": "press", "id": "source_remove", "arg": ["id": "demo-pip"]])?["ok"] as? Bool, true, "the person deletes a sample")
        l1.noteRemovals(presentIDs: l1.presentIDs())
        XCTAssertTrue(l1.removedByHand.contains("demo-pip"))
        let h2 = StudioHost(recordingsDirectory: nil, keysFile: nil)      // the next launch: a fresh engine, the same saved choices
        let l2 = DemoStudioLoader(host: h2, folder: Self.pack, defaults: defaults)
        XCTAssertTrue(l2.shouldLoad); XCTAssertTrue(l2.load()); defer { l2.stop() }
        let scenes = sceneIDs(h2)
        XCTAssertFalse(scenes.contains("demo-pip"), "the deleted sample stays deleted: \(scenes)")
        XCTAssertTrue(scenes.contains("demo-two-up") && scenes.contains("demo-single"), "the others are back")
    }

    /// Noting removals right after a load must not "delete" anything: picture sources are never listed as items, and a second
    /// launch has to bring every camera back.
    func testNothingIsTakenForDeletedWhenNothingWas() throws {
        let defaults = freshDefaults()
        let h1 = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let l1 = DemoStudioLoader(host: h1, folder: Self.pack, defaults: defaults)
        XCTAssertTrue(l1.load()); defer { l1.stop() }
        l1.noteRemovals(presentIDs: l1.presentIDs())
        XCTAssertEqual(l1.removedByHand, [], "nothing was deleted")
        let h2 = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let l2 = DemoStudioLoader(host: h2, folder: Self.pack, defaults: defaults)
        XCTAssertTrue(l2.load()); defer { l2.stop() }
        XCTAssertEqual(l2.lastRefusals, [], "every camera is back, so every layer can be placed")
        // a defaults file poisoned by an earlier build heals itself
        let poisoned = freshDefaults(); poisoned.set(["demo-guest", "demo-host"], forKey: DemoStudioLoader.removedKey)
        let l3 = DemoStudioLoader(host: StudioHost(recordingsDirectory: nil, keysFile: nil), folder: Self.pack, defaults: poisoned)
        XCTAssertEqual(l3.removedByHand, [])
    }

    func testAPersonWithTheirOwnSetUpGetsNoSamples() throws {
        // a scene of their own in the engine
        let defaults = freshDefaults()
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        XCTAssertEqual(host.dispatch(["op": "press", "id": "source_add", "arg": ["id": "my-cam", "name": "My camera", "kind": ["type": "phone", "peer": "my-cam"]]])?["ok"] as? Bool, true)
        let loader = DemoStudioLoader(host: host, folder: Self.pack, defaults: defaults)
        XCTAssertFalse(loader.load(), "own scene: nothing added")
        XCTAssertFalse(sceneIDs(host).contains { $0.hasPrefix("demo-") })
        XCTAssertTrue(sceneIDs(host).contains("my-cam"))
        // an upgrade from a version that had Studio but no samples: the window remembers its frame
        let upgraded = freshDefaults(); upgraded.set("0 0 100 100", forKey: DemoStudioLoader.usedBeforeKey)
        XCTAssertFalse(DemoStudioLoader(host: StudioHost(recordingsDirectory: nil, keysFile: nil), folder: Self.pack, defaults: upgraded).shouldLoad)
        XCTAssertTrue(DemoStudioLoader(host: StudioHost(recordingsDirectory: nil, keysFile: nil), folder: Self.pack, defaults: freshDefaults()).shouldLoad, "a new install gets them")
    }

    func testSampleChannelMetersMove() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let loader = DemoStudioLoader(host: host, folder: Self.pack, defaults: freshDefaults())
        XCTAssertTrue(loader.load()); defer { loader.stop() }
        var best = -200.0
        for _ in 0..<40 {
            Thread.sleep(forTimeInterval: 0.1)
            for c in items(host) where c["kind"] as? String == "channel" && (c["id"] as? String)?.hasPrefix("demo-mic") == true { best = max(best, (c["peak_db"] as? Double) ?? -200) }
        }
        XCTAssertGreaterThan(best, -70, "a sample channel's meter moves with no device")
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
