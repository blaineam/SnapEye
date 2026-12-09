import XCTest
import SnapEyeKit
@testable import SnapEye

/// The engine reopens the last session at launch; the sample studio has to cope: nothing added twice, pictures flowing again.
@MainActor
final class DemoRestoreMacTests: XCTestCase {
    func testASavedSessionWithTheSamplesGetsItsPicturesBackAndNoDuplicates() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-restore-" + UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let keys = dir.appendingPathComponent("studio-keys.json")
        let suite = "snapeye.restore.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite)); defer { defaults.removePersistentDomain(forName: suite) }

        func scenes(_ h: StudioHost) -> [String] {
            (((h.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? [])
                .filter { $0["kind"] as? String == "scene" }.compactMap { $0["id"] as? String }
        }
        var first: [String] = []
        do {
            let h = StudioHost(recordingsDirectory: dir, keysFile: keys)
            let loader = DemoStudioLoader(host: h, folder: DemoStudioLoaderTests.pack, defaults: defaults)
            try XCTSkipUnless(loader.available, "the sample studio is not in the app bundle")
            XCTAssertTrue(loader.load(), "the samples load: \(loader.lastRefusals)")
            loader.stop()
            first = scenes(h)
            XCTAssertTrue(first.contains { DemoStudioManifest.isSample($0) })
            try await Task.sleep(for: .seconds(3.5))
            _ = h.dispatch(["op": "press", "id": "preview:" + (first.first { DemoStudioManifest.isSample($0) } ?? "")])   // a press saves the session
        }
        let h2 = StudioHost(recordingsDirectory: dir, keysFile: keys)
        let loader2 = DemoStudioLoader(host: h2, folder: DemoStudioLoaderTests.pack, defaults: defaults)
        XCTAssertTrue(loader2.load(), "the restored session is taken as it is")
        loader2.stop()
        let second = scenes(h2)
        XCTAssertEqual(Set(second).filter(DemoStudioManifest.isSample), Set(first).filter(DemoStudioManifest.isSample), "the same sample scenes, none twice")
        XCTAssertEqual(second.count, Set(second).count)
        let source = try XCTUnwrap(loader2.manifest?.pictureSources().first?.id)
        let px = [UInt8](repeating: 0, count: 1280 * 720 * 4)
        px.withUnsafeBytes { XCTAssertTrue(h2.pushFrame(source: source, width: 1280, height: 720, bytesPerRow: 1280 * 4, bgra: $0.baseAddress!), "the restored sample source takes pictures") }
    }
}
