import XCTest
import CoreGraphics
@testable import SnapEyeKit

final class RecordingToolsTests: XCTestCase {
    private func clip() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("tools-\(UUID().uuidString).mp4")
        try TestClip.make(seconds: 4, at: url, width: 320, height: 180, fps: 30, tone: true)
        return url
    }
    private func centre(_ image: CGImage) -> (r: Int, g: Int, b: Int) {
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: -image.width / 2, y: -image.height / 2, width: image.width, height: image.height))
        return (Int(px[0]), Int(px[1]), Int(px[2]))
    }

    func testAStillAtAChosenTimeIsFullSizeAndTheRightPicture() async throws {
        let url = try clip(); defer { try? FileManager.default.removeItem(at: url) }
        let img = try await RecordingTools.still(from: url, at: 1.5)   // the second second of the clip is green
        XCTAssertEqual(img.width, 320); XCTAssertEqual(img.height, 180)
        let c = centre(img)
        XCTAssertGreaterThan(c.g, 150); XCTAssertLessThan(c.r, 100)
        XCTAssertNotNil(RecordingTools.png(img))
    }

    func testThreeMarksMakeThreeStillsInOrderAtTheRightTimes() async throws {
        let url = try clip(); defer { try? FileManager.default.removeItem(at: url) }
        let imgs = try await RecordingTools.stills(from: url, at: [0.5, 1.5, 2.5])   // red, green, blue
        XCTAssertEqual(imgs.count, 3)
        let c = imgs.map(centre)
        XCTAssertGreaterThan(c[0].r, 150); XCTAssertGreaterThan(c[1].g, 150); XCTAssertGreaterThan(c[2].b, 150)
        XCTAssertEqual(RecordingTools.stillNames(base: "Recording", count: 3), ["Recording still 1.png", "Recording still 2.png", "Recording still 3.png"])
    }

    func testATrimOfAKnownRangeHasTheRightLengthAndLeavesTheOriginal() async throws {
        let url = try clip(); defer { try? FileManager.default.removeItem(at: url) }
        let before = try Data(contentsOf: url)
        let out = FileManager.default.temporaryDirectory.appendingPathComponent("trim-\(UUID().uuidString).mp4"); defer { try? FileManager.default.removeItem(at: out) }
        try await RecordingTools.trim(url, from: 1.0, to: 3.0, output: out)
        let d = await RecordingTools.duration(of: out)
        XCTAssertEqual(d, 2.0, accuracy: 0.2)
        XCTAssertEqual(try Data(contentsOf: url), before, "the original is kept")
        do { try await RecordingTools.trim(url, from: 3, to: 2, output: out); XCTFail("end before start is refused") } catch {}
    }
}
