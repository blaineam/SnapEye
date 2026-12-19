import XCTest
@testable import SnapEyeKit

final class DemoStudioTests: XCTestCase {
    static let pack = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../design/demo-studio").standardized

    func testTheRealManifestParsesAndEveryFileExists() throws {
        let m = try DemoStudioManifest.load(from: Self.pack)
        XCTAssertGreaterThanOrEqual(m.cameras.count, 4); XCTAssertEqual(m.scenes.count, 7)
        let files = m.cameras.map(\.image) + m.graphics.map(\.image) + m.media.map(\.path) + m.audio.map(\.path)
        for f in files { XCTAssertTrue(FileManager.default.fileExists(atPath: Self.pack.appendingPathComponent(f).path), f) }
        for s in m.scenes { for l in s.layers { XCTAssertTrue(m.pictureSources().contains { $0.id == l.source } || m.media.contains { $0.id == l.source }, "scene \(s.id) uses \(l.source)") } }
        XCTAssertTrue(m.mixer.allSatisfy { DemoStudioManifest.isSample($0.id) } && m.scenes.allSatisfy { DemoStudioManifest.isSample($0.id) })
    }

    func testPlanAddsOnlySamplesAndInTheRightOrder() throws {
        let m = try DemoStudioManifest.load(from: Self.pack)
        let steps = DemoStudioPlan.steps(m, folder: Self.pack)
        func firstIndex(_ id: String) -> Int? { steps.firstIndex { if case .press(let p, _) = $0 { return p == id }; return false } }
        XCTAssertLessThan(try XCTUnwrap(firstIndex("source_add")), try XCTUnwrap(firstIndex("cue_add")), "sources before the rundown")
        for s in steps { if case .press(_, let a) = s, case .string(let id)? = a["id"] { XCTAssertTrue(DemoStudioManifest.isSample(id) || id.hasPrefix("demo"), "adds only samples: \(id)") } }
        let twoUp = steps.compactMap { s -> [DemoStep.Tile]? in if case .layers(let sc, let t) = s, sc == "demo-two-up" { return t }; return nil }.first
        XCTAssertEqual(twoUp?.map(\.source), ["demo-host", "demo-guest"])
    }

    func testCuesCarryTheirSceneAndTitlesAndTheMixerGetsThePacksLevels() throws {
        let m = try DemoStudioManifest.load(from: Self.pack)
        let steps = DemoStudioPlan.steps(m, folder: Self.pack)
        var cues: [String: [JSONFree]] = [:], sets: [String: Double] = [:]
        for s in steps {
            if case .press("cue_add", let a) = s, case .string(let id)? = a["id"], case .array(let actions)? = a["actions"] { cues[id] = actions }
            if case .set(let id, .number(let v)) = s { sets[id] = v }
        }
        XCTAssertEqual(cues.count, m.rundown?.count)
        func scene(_ id: String) -> String? { if case .object(let o)? = cues[id]?.first, case .string(let sc)? = o["scene"] { return sc }; return nil }
        XCTAssertEqual(scene("demo-cue-4"), "demo-two-up")
        XCTAssertEqual(scene("demo-cue-6"), "demo-clip", "the clip's own scene")
        let fourth = (cues["demo-cue-4"] ?? []).compactMap { a -> String? in if case .object(let o) = a, case .string(let ov)? = o["overlay"], o["on"] == .bool(true) { return ov }; return nil }
        XCTAssertEqual(fourth, ["demo-name-strap"], "exactly its own title is up")
        XCTAssertEqual(sets["gain:demo-mic-host"], -6); XCTAssertEqual(sets["pan:demo-mic-host"] ?? 0, -15, accuracy: 1e-9)
        XCTAssertEqual(sets["gain:demo-music"], -20)
    }

    /// Only the ids the pack gives are samples: a person's own clip demo-reel.mp4, title "Demo night" or channel "Demo mic" are theirs.
    func testOnlyThePacksOwnIdsAreSamples() throws {
        let m = try DemoStudioManifest.load(from: Self.pack)
        let pack = Set(m.cameras.map(\.id) + m.graphics.map(\.id) + m.media.map(\.id) + m.mixer.map(\.id) + m.scenes.map(\.id))
        XCTAssertEqual(pack, DemoStudioManifest.packIDs, "the list here and the pack agree")
        XCTAssertEqual(m.rundown?.count, 7)
        for id in ["demo-cue-1", "demo-cue-7", "c-demo-clip", "demo-mic-host"] { XCTAssertTrue(DemoStudioManifest.isSample(id), id) }
        for id in ["demo-reel", "c-demo-reel", "demo-night", "demo-mic", "demo-cue-8", "demo-cue-01", "my-cam"] { XCTAssertFalse(DemoStudioManifest.isSample(id), id) }
        XCTAssertFalse(DemoStudioPlan.hasOwnSetup(sceneIDs: ["scene-1", "demo-two-up"], sourceIDs: []))
        XCTAssertTrue(DemoStudioPlan.hasOwnSetup(sceneIDs: ["scene-1", "c-demo-reel"], sourceIDs: []), "a clip of their own is their own set-up")
    }

    func testClearRemovesOnlySamples() {
        let steps = DemoStudioPlan.clearSteps(sceneIDs: ["demo-two-up", "wide"], overlayIDs: ["demo-lower-third", "mine"], cueIDs: ["demo-cue-1", "c9"], channelIDs: ["demo-mic-host", "mic1"], mediaIDs: ["demo-clip", "x"], sourceIDs: ["demo-host", "cam"])
        var ids: [String] = []
        for s in steps { if case .press(_, let a) = s, case .string(let id)? = a["id"] { ids.append(id) } }
        XCTAssertTrue(ids.allSatisfy { $0.hasPrefix("demo-") }, "\(ids)")
        XCTAssertTrue(ids.contains("demo-two-up") && ids.contains("demo-host"))
    }

    func testDriftIsSmoothAndBounded() {
        let m = DemoStudioManifest.Motion(kind: "drift", zoom: 0.02, pan: 0.01, period_s: 18)
        XCTAssertEqual(DemoMotion.transform(m, at: 0).scale, 1, accuracy: 1e-9)
        for t in stride(from: 0.0, to: 40, by: 0.5) { let r = DemoMotion.transform(m, at: t); XCTAssertTrue((1...1.021).contains(r.scale)); XCTAssertLessThanOrEqual(abs(r.dx), 0.0101) }
        XCTAssertEqual(DemoMotion.transform(nil, at: 3).scale, 1)
    }
}

final class SampleMarksTests: XCTestCase {
    func testMarksAreOnlyHiddenWhenAskedForExplicitly() {
        XCTAssertFalse(SampleMarks.hidden(environment: [:], arguments: ["SnapEye"]))
        XCTAssertFalse(SampleMarks.hidden(environment: ["SNAPEYE_HIDE_SAMPLE_MARKS": "0"], arguments: []))
        XCTAssertTrue(SampleMarks.hidden(environment: ["SNAPEYE_HIDE_SAMPLE_MARKS": "1"], arguments: []))
        XCTAssertTrue(SampleMarks.hidden(environment: [:], arguments: ["SnapEye", "SNAPEYE_HIDE_SAMPLE_MARKS"]))
    }
}
