import XCTest
import SnapEyeKit
@testable import SnapEye

/// A Studio nobody set up is blank, and the samples are only in a session whose owner chose them: one saved with samples and
/// no word that they were chosen (what builds that loaded them by themselves left behind) opens without them, with everything
/// of the person's own still there.
@MainActor
final class SamplesNotChosenMacTests: XCTestCase {
    private func items(_ h: StudioHost, _ kind: String) -> [[String: Any]] {
        (((h.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []).filter { $0["kind"] as? String == kind }
    }
    private func ids(_ h: StudioHost, _ kind: String) -> [String] { items(h, kind).compactMap { $0["id"] as? String } }
    private func press(_ h: StudioHost, _ id: String, _ arg: [String: Any]) -> Bool { h.dispatch(["op": "press", "id": id, "arg": arg])?["ok"] as? Bool == true }

    func testABlankStudioAndASessionWithSamplesNobodyChose() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-samples-" + UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let keys = dir.appendingPathComponent("studio-keys.json")
        let suite = "snapeye.samples.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite)); defer { defaults.removePersistentDomain(forName: suite) }
        let visible: ([String]) -> [String] = { $0.filter { !["pause-card", "audio-only"].contains($0) } }
        do {
            // a person's Studio (it has a key file): one empty scene, no channel, no cue, nothing made up
            let h = StudioHost(recordingsDirectory: dir, keysFile: keys)
            XCTAssertEqual(visible(ids(h, "scene")), ["scene-1"], "a blank studio starts on one empty scene")
            XCTAssertEqual(ids(h, "channel"), [], "and has no channel the person did not add")
            XCTAssertEqual(ids(h, "cue"), []); XCTAssertEqual(ids(h, "overlay"), [])
            // the whole sample production goes in, as a build that loaded it by itself did
            let loader = DemoStudioLoader(host: h, folder: DemoStudioLoaderTests.pack, defaults: defaults)
            try XCTSkipUnless(loader.available, "the sample studio is not in the app bundle")
            XCTAssertTrue(loader.load(), "the samples load: \(loader.lastRefusals)")
            loader.stop()
            XCTAssertTrue(ids(h, "channel").contains("demo-mic-host") && ids(h, "scene").contains("demo-two-up"))
            XCTAssertFalse(ids(h, "scene").contains("scene-1"), "the empty scene made way for the samples")
            // beside it, the person's own: a camera and a channel they called "Host mic" themselves
            XCTAssertTrue(press(h, "source_add", ["id": "my-cam", "name": "Back camera", "scene": true, "kind": ["type": "phone", "peer": "my-cam"]]))
            XCTAssertTrue(press(h, "channel_add", ["id": "host-mic", "name": "Host mic", "channels": 1]))
            // ...and no word anywhere that the samples were chosen (those builds wrote none)
            let settings = dir.appendingPathComponent("Studio projects/settings.json")
            try Data(#"{"first_run_done":true}"#.utf8).write(to: settings)
            try await Task.sleep(for: .seconds(3.5))
            XCTAssertTrue(press(h, "preview:my-cam", [:]), "a press saves the session")
            let saved = try String(contentsOf: dir.appendingPathComponent("Studio projects/last-session.json"), encoding: .utf8)
            XCTAssertTrue(saved.contains("demo-mic-host") && !saved.contains(#""samples":"chosen""#), "the session holds samples nobody chose")
        }
        // the next launch
        let h2 = StudioHost(recordingsDirectory: dir, keysFile: keys)
        let all = ["scene", "source", "channel", "overlay", "cue", "media_item"].flatMap { ids(h2, $0) }
        XCTAssertEqual(all.filter(DemoStudioManifest.isSample), [], "no sample is left")
        XCTAssertTrue(ids(h2, "scene").contains("my-cam"), "the person's camera is: \(ids(h2, "scene"))")
        XCTAssertEqual(ids(h2, "channel"), ["host-mic"], "and so is the channel they named themselves")
        XCTAssertEqual(items(h2, "channel").first?["name"] as? String, "Host mic")
        let loader2 = DemoStudioLoader(host: h2, folder: DemoStudioLoaderTests.pack, defaults: defaults)
        XCTAssertFalse(loader2.resumeIfRestored(), "there is nothing to feed pictures to")
        XCTAssertTrue(FileManager.default.fileExists(atPath: dir.appendingPathComponent("Studio projects/last-session.before-samples-cleanup.backup").path), "what the session was is kept beside it")
        // asked for, the samples come back; removing them takes out exactly them
        XCTAssertTrue(press(h2, "project_samples", ["on": true]))
        XCTAssertEqual(items(h2, "projects").first?["samples"] as? String, "chosen")
        XCTAssertTrue(press(h2, "project_samples", ["on": false]))
        XCTAssertEqual(ids(h2, "channel"), ["host-mic"]); XCTAssertTrue(ids(h2, "scene").contains("my-cam"))
    }
}
