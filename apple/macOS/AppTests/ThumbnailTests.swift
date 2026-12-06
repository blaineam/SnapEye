import XCTest
@testable import SnapEye

/// The strip's small pictures come from the engine.
@MainActor
final class ThumbnailTests: XCTestCase {
    func testWatchingScenesGivesPictures() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let loader = DemoStudioLoader(host: host, folder: DemoStudioLoaderTests.pack, defaults: UserDefaults(suiteName: "snapeye.thumbs.\(UUID().uuidString)")!)
        XCTAssertTrue(loader.load()); defer { loader.stop() }
        XCTAssertEqual(host.dispatch(["op": "press", "id": "thumbnails_watch", "arg": ["client": "t", "scenes": ["demo-two-up", "demo-single"], "max_w": 320, "fps": 5]])?["ok"] as? Bool, true)
        var got: [String: Int] = [:]
        for _ in 0..<60 where got.count < 2 {
            Thread.sleep(forTimeInterval: 0.1); _ = host.frame(preview: false)
            for id in ["demo-two-up", "demo-single"] { if let t = host.thumbnail(id) { got[id] = t.width } }
        }
        XCTAssertEqual(got.count, 2, "both scenes have a small picture: \(got)")
        XCTAssertTrue(got.values.allSatisfy { $0 > 0 && $0 <= 320 })
    }
}
