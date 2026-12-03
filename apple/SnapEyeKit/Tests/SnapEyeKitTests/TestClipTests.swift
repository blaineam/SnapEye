import XCTest
import AVFoundation
@testable import SnapEyeKit

final class TestClipTests: XCTestCase {
    func testTheGeneratedClipHasPicturesAndSoundOfTheRightLength() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("clip-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        try TestClip.make(seconds: 3, at: url)
        let asset = AVURLAsset(url: url)
        XCTAssertEqual(asset.tracksSync(.video).count, 1); XCTAssertEqual(asset.tracksSync(.audio).count, 1)
        XCTAssertEqual(try XCTUnwrap(asset.tracksSync(.audio).first).durationSecondsSync, 3.0, accuracy: 0.15)
        // The colour changes each second: red at 0.5 s, green at 1.5 s.
        let r = try MP4Reader(url: url)
        var buf = [UInt8](repeating: 0, count: r.width * r.height * 4); var seen: [UInt8] = []
        var i = 0
        while let _ = buf.withUnsafeMutableBufferPointer({ r.next(into: $0.baseAddress!) }) {
            if i == 15 || i == 45 { seen += [buf[0], buf[1]] }   // r, g of the centre-ish first pixel
            i += 1
        }
        XCTAssertEqual(i, 90)
        XCTAssertGreaterThan(seen[0], 150); XCTAssertLessThan(seen[1], 100)     // red
        XCTAssertLessThan(seen[2], 100); XCTAssertGreaterThan(seen[3], 150)     // green
    }
    func testAVideoOnlyClipHasNoSoundTrack() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("clip-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        try TestClip.make(seconds: 1, at: url, tone: false)
        XCTAssertTrue(AVURLAsset(url: url).tracksSync(.audio).isEmpty)
    }
}
