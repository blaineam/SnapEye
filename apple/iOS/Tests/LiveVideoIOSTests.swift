import XCTest
import SnapEyeKit

/// The live H.264 decoder and the streaming encoder on the iOS simulator (VideoToolbox), with the engine's own fixtures.
final class LiveVideoIOSTests: XCTestCase {
    private func fixture(_ name: String) throws -> Data {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<3 { url.deleteLastPathComponent() }   // apple/
        return try Data(contentsOf: url.appendingPathComponent("SnapEyeKit/Tests/SnapEyeKitTests/Fixtures/" + name))
    }
    private func pixel(_ p: LiveH264Decoder.Picture, _ x: Int, _ y: Int) -> (Int, Int, Int) {
        let i = (y * p.width + x) * 4; return (Int(p.rgba[i]), Int(p.rgba[i + 1]), Int(p.rgba[i + 2]))
    }

    func testTheBarsStreamDecodesInSmallChunksAndASizeChangeRestarts() throws {
        let dec = LiveH264Decoder()
        let bars = try fixture("bars_320x180.h264")
        for c in stride(from: 0, to: bars.count, by: 1100) { dec.push(bars.subdata(in: c..<min(bars.count, c + 1100)), ptsUs: 5_000) }
        dec.flush()
        let p = try XCTUnwrap(dec.current, "a picture from the bars stream")
        XCTAssertEqual(p.width, 320); XCTAssertEqual(p.height, 180)
        let grey = pixel(p, 20, 20); XCTAssertTrue(grey.0 > 140 && grey.1 > 140 && grey.2 > 140, "grey bar \\(grey)")
        let red = pixel(p, 320 * 11 / 14, 20); XCTAssertTrue(red.0 > 140 && red.1 < 70 && red.2 < 70, "red bar \\(red)")
        let before = dec.restarts
        let r160 = try fixture("red_160x90.h264")
        for c in stride(from: 0, to: r160.count, by: 700) { dec.push(r160.subdata(in: c..<min(r160.count, c + 700)), ptsUs: 9_000) }
        dec.flush()
        let q = try XCTUnwrap(dec.current)
        XCTAssertEqual(q.width, 160); XCTAssertEqual(q.height, 90)
        let px = pixel(q, 80, 45); XCTAssertTrue(px.0 > 180 && px.1 < 70 && px.2 < 70, "solid red \\(px)")
        XCTAssertGreaterThan(dec.restarts, before)
    }

    func testTheEncodersStreamDecodesBackToTheSamePicture() throws {
        let w = 320, h = 180
        let enc = try XCTUnwrap(LiveEncoder(width: w, height: h, fps: 30, videoKbps: 1500, audioKbps: 96))
        var px = [UInt8](repeating: 255, count: w * h * 4)
        for y in 0..<h { for x in 0..<w { let i = (y * w + x) * 4
            if x < w / 2 { px[i] = 0; px[i + 1] = 200; px[i + 2] = 0 } else { px[i] = 220; px[i + 1] = 0; px[i + 2] = 0 } } }
        for n in 0..<60 { XCTAssertTrue(px.withUnsafeBufferPointer { enc.pushVideo(bgra: $0.baseAddress!, stride: w * 4, width: w, height: h, ptsUs: 1_000_000 + UInt64(n) * 33_333) }) }
        enc.finish()
        var video: [EncodedPacket] = []
        while let p = enc.nextPacket() { if p.kind == .video { video.append(p) } }
        XCTAssertGreaterThanOrEqual(video.count, 55)
        XCTAssertTrue(try XCTUnwrap(video.first).key)
        let dec = LiveH264Decoder()
        for p in video { dec.push(p.data, ptsUs: p.ptsUs) }
        dec.flush()
        let pic = try XCTUnwrap(dec.current)
        XCTAssertEqual(pic.width, w); XCTAssertEqual(pic.height, h)
        let l = pixel(pic, 40, 90), r = pixel(pic, 280, 90)
        XCTAssertTrue(l.1 > 120 && l.0 < 90 && l.2 < 90, "left half green \\(l)")
        XCTAssertTrue(r.2 > 130 && r.0 < 90 && r.1 < 90, "right half blue \\(r)")
    }
}
