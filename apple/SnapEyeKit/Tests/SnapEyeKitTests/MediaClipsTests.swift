import XCTest
@testable import SnapEyeKit

/// A fake engine that answers like the protocol's media presses, enough for the model and views to be driven.
final class MediaFakeTransport: StudioTransport, @unchecked Sendable {
    var clips: [[String: Any]] = []
    var log: [String] = []
    func send(_ request: String) -> String? {
        guard let r = try? JSONSerialization.jsonObject(with: Data(request.utf8)) as? [String: Any] else { return nil }
        let id = r["id"] as? String ?? "", arg = r["arg"] as? [String: Any] ?? [:]
        log.append(id)
        switch id {
        case "media_import":
            clips.append(["kind": "clip", "id": (arg["name"] as? String ?? "clip").lowercased(), "name": arg["name"] ?? "clip", "durationMs": (arg["duration_us"] as? Int64 ?? 0) / 1000,
                          "hasAudio": arg["has_audio"] ?? false, "state": "idle", "positionMs": 0, "loop": false, "volume": 1.0, "playOnTake": true, "onEnd": "hold",
                          "thumb": arg["thumbnail"] ?? "", "sceneId": NSNull(), "error": NSNull()])
        case "media_play": for i in clips.indices { clips[i]["state"] = "playing" }
        case "media_pause": for i in clips.indices { clips[i]["state"] = "paused" }
        default: break
        }
        let state: [String: Any] = ["title": "", "status": "", "live": false, "controls": [], "options": [], "items": clips, "preview": [String: Any]()]
        return String(data: try! JSONSerialization.data(withJSONObject: ["ok": true, "state": state]), encoding: .utf8)
    }
}

final class MediaClipsTests: XCTestCase {
    func tempClip(tone: Bool = true) throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("clip-\(UUID().uuidString).mp4")
        return try TestClip.make(seconds: 3, at: url, tone: tone)
    }

    func testProbeReadsLengthSizeTracksAndAThumbnail() async throws {
        let url = try tempClip(); defer { try? FileManager.default.removeItem(at: url) }
        let info = try await MediaProbe.probe(url)
        XCTAssertEqual(Double(info.durationUs) / 1_000_000, 3.0, accuracy: 0.2)
        XCTAssertTrue(info.hasAudio); XCTAssertTrue(info.hasVideo)
        XCTAssertEqual(info.width, 320); XCTAssertEqual(info.height, 180)
        XCTAssertGreaterThan(info.sizeBytes, 1_000)
        let thumb = try XCTUnwrap(info.thumbnail)
        XCTAssertTrue(thumb.hasPrefix("data:image/jpeg;base64,"))
    }

    func testAVideoOnlyFileHasNoAudioBadge() async throws {
        let url = try tempClip(tone: false); defer { try? FileManager.default.removeItem(at: url) }
        let info = try await MediaProbe.probe(url)
        XCTAssertFalse(info.hasAudio)
    }

    func testAFileThatIsNotAVideoIsRefusedInWords() async {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("nothing-\(UUID().uuidString).mp4")
        try? Data("not a video".utf8).write(to: url); defer { try? FileManager.default.removeItem(at: url) }
        do { _ = try await MediaProbe.probe(url); XCTFail("should refuse") }
        catch { XCTAssertFalse(error.localizedDescription.isEmpty) }
    }

    @MainActor
    func testImportSendsTheProbedFactsAndTheClipShowsInTheState() async throws {
        let url = try tempClip(); defer { try? FileManager.default.removeItem(at: url) }
        let t = MediaFakeTransport()
        let model = StudioModel(transport: t)
        let ok = await model.importMedia(url, name: "Bumper")
        XCTAssertTrue(ok)
        XCTAssertEqual(t.log, ["media_import"])
        let clip = try XCTUnwrap(model.state.clips.first)
        XCTAssertEqual(clip.name, "Bumper"); XCTAssertTrue(clip.hasAudio)
        XCTAssertEqual(clip.durationMs, 3000, accuracy: 200)
        XCTAssertNotNil(clip.thumbImage, "the thumbnail decodes")
        XCTAssertEqual(clip.timeText.hasSuffix("0:03"), true)
        await model.press("media_play", arg: ["clip": clip.id])
        XCTAssertTrue(try XCTUnwrap(model.state.clips.first).playing)
    }

    @MainActor
    func testANonVideoFileShowsAMessageAndNothingIsImported() async {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("bad-\(UUID().uuidString).mp4")
        try? Data("x".utf8).write(to: url); defer { try? FileManager.default.removeItem(at: url) }
        let t = MediaFakeTransport(); let model = StudioModel(transport: t)
        let ok = await model.importMedia(url)
        XCTAssertFalse(ok); XCTAssertNotNil(model.message); XCTAssertTrue(t.log.isEmpty)
    }

    func testClipTimeAndProgressText() throws {
        let item = try JSONDecoder().decode(StudioItem.self, from: Data(#"{"kind":"clip","id":"a","name":"A","state":"paused","positionMs":12500,"durationMs":90000,"hasAudio":false}"#.utf8))
        let c = try XCTUnwrap(StudioClipItem(item))
        XCTAssertEqual(c.timeText, "0:12 / 1:30"); XCTAssertEqual(c.progress, 12.5 / 90, accuracy: 0.001); XCTAssertFalse(c.playing)
        XCTAssertNil(StudioClipItem(try JSONDecoder().decode(StudioItem.self, from: Data(#"{"kind":"scene","id":"s"}"#.utf8))))
    }
}
