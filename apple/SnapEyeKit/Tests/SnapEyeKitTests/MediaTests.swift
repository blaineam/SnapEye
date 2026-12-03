import XCTest
@testable import SnapEyeKit

@MainActor
final class MediaTests: XCTestCase {
    func testProbeReadsLengthSizeSoundAndMakesAThumbnail() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("probe-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = try TestClip.make(seconds: 3, at: dir.appendingPathComponent("Sermon intro.mp4"))
        let info = try await ClipFileProbe.probe(url: url, id: "c1")
        XCTAssertEqual(info.name, "Sermon intro"); XCTAssertEqual(Double(info.durationUs) / 1e6, 3.0, accuracy: 0.15)
        XCTAssertEqual(info.width, 320); XCTAssertEqual(info.height, 180); XCTAssertTrue(info.hasAudio); XCTAssertGreaterThan(info.sizeBytes, 1000)
        let thumb = try XCTUnwrap(info.thumbnailPath); XCTAssertTrue(FileManager.default.fileExists(atPath: thumb))
        let arg = info.importArgument
        XCTAssertEqual(arg["id"] as? String, "c1"); XCTAssertEqual(arg["has_audio"] as? Bool, true); XCTAssertEqual(arg["thumbnail"] as? String, thumb)
        // No sound: no badge.
        let silent = try TestClip.make(seconds: 1, at: dir.appendingPathComponent("silent.mp4"), tone: false)
        let s = try await ClipFileProbe.probe(url: silent)
        XCTAssertFalse(s.hasAudio)
    }
    func testNotAVideoIsRefused() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("x-\(UUID().uuidString).txt")
        try Data("hello".utf8).write(to: url); defer { try? FileManager.default.removeItem(at: url) }
        do { _ = try await ClipFileProbe.probe(url: url); XCTFail("should refuse") } catch { }
    }
    /// Hand-written, in the engine's real shape (`kind: "clip"`); `MediaFixtureTests` reads a dump of the real engine.
    func testStateParsesThePoolAndClips() throws {
        let json = #"{"ok":true,"state":{"title":"","status":"","live":false,"controls":[],"options":[],"items":[{"kind":"media_item","id":"m1","name":"Intro","path":"/a/b.mp4","duration_us":3000000,"size_bytes":1234,"has_audio":true,"width":320,"height":180,"thumbnail":"/a/b.thumb.png","in_use":true},{"kind":"clip","id":"c1","name":"Intro","state":"playing","position_us":1500000,"duration_us":3000000,"volume":0.8,"loop":false,"hasAudio":true,"black":false}],"preview":null}}"#
        let s = try StudioClient(transport: FakeStudio([json])).state()
        XCTAssertEqual(s.poolFiles.first?.durationSeconds, 3.0); XCTAssertEqual(s.poolFiles.first?.hasAudio, true); XCTAssertEqual(s.poolFiles.first?.inUse, true)
        let c = try XCTUnwrap(s.engineClips.first); XCTAssertTrue(c.playing); XCTAssertEqual(c.progress, 0.5, accuracy: 1e-9); XCTAssertEqual(c.volume, 0.8)
    }
}
