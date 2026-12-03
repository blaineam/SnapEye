import XCTest
@testable import SnapEyeKit

final class MP4Tests: XCTestCase {
    private func solid(_ w: Int, _ h: Int, b: UInt8, g: UInt8, r: UInt8) -> [UInt8] {
        var a = [UInt8](repeating: 255, count: w * h * 4)
        for i in 0..<(w * h) { a[i * 4] = b; a[i * 4 + 1] = g; a[i * 4 + 2] = r }
        return a
    }

    func testWritesAndReadsBackPicturesWithTheirTimes() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = 128, h = 72
        let w1 = try MP4Writer(url: url, width: w, height: h, fps: 30)
        let red = solid(w, h, b: 0, g: 0, r: 255)      // BGRA red
        for i in 0..<30 { XCTAssertTrue(red.withUnsafeBufferPointer { w1.append(bgra: $0.baseAddress!, width: w, height: h, stride: w * 4, ptsMicros: Int64(i) * 33_333) }) }
        XCTAssertEqual(try w1.finish(), 30)

        let r1 = try MP4Reader(url: url)
        XCTAssertEqual(r1.width, w); XCTAssertEqual(r1.height, h)
        var buf = [UInt8](repeating: 0, count: w * h * 4)
        var times: [Int64] = []
        while let t = buf.withUnsafeMutableBufferPointer({ r1.next(into: $0.baseAddress!) }) {
            times.append(t)
            if times.count == 1 { // top-down RGBA, lossy but clearly red
                XCTAssertGreaterThan(buf[0], 200, "red"); XCTAssertLessThan(buf[1], 60); XCTAssertLessThan(buf[2], 60)
            }
        }
        XCTAssertEqual(times.count, 30)
        XCTAssertEqual(times.first, 0); XCTAssertEqual(try XCTUnwrap(times.last), 29 * 33_333, accuracy: 2_000)
        // Rewind plays it again.
        try r1.rewind()
        XCTAssertNotNil(buf.withUnsafeMutableBufferPointer { r1.next(into: $0.baseAddress!) })
    }

    func testOddSizesAreRoundedDownAndStridePaddingIsHonoured() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = 129, h = 73, stride = w * 4 + 16
        let wr = try MP4Writer(url: url, width: w, height: h, fps: 30)
        let pix = [UInt8](repeating: 128, count: stride * h)
        for i in 0..<5 { pix.withUnsafeBufferPointer { _ = wr.append(bgra: $0.baseAddress!, width: w, height: h, stride: stride, ptsMicros: Int64(i) * 40_000) } }
        XCTAssertEqual(try wr.finish(), 5)
        let r = try MP4Reader(url: url)
        XCTAssertEqual(r.width, 128); XCTAssertEqual(r.height, 72)
    }

    func testReaderRefusesAFileWithoutVideo() {
        XCTAssertThrowsError(try MP4Reader(url: URL(fileURLWithPath: "/nonexistent.mp4")))
    }
}
