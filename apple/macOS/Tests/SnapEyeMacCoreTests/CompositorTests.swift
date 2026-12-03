import XCTest
import CoreVideo
@testable import SnapEyeMacCore

final class CompositorTests: XCTestCase {
    func testOverlaySizeAndCorners() {
        let br = Compositor.overlayRect(frame: (1920, 1080), camera: (1280, 720), corner: .bottomRight, fraction: 0.2)
        XCTAssertEqual(br.width, 384, accuracy: 0.01); XCTAssertEqual(br.height, 216, accuracy: 0.01)
        XCTAssertEqual(br.maxX, 1920 - 24, accuracy: 0.01); XCTAssertEqual(br.minY, 24)   // Core Image origin is bottom-left
        let tl = Compositor.overlayRect(frame: (1920, 1080), camera: (1280, 720), corner: .topLeft, fraction: 0.2)
        XCTAssertEqual(tl.minX, 24); XCTAssertEqual(tl.maxY, 1080 - 24, accuracy: 0.01)
        XCTAssertEqual(Compositor.overlayRect(frame: (1000, 500), camera: (4, 3), corner: .topRight, fraction: 9).width, 500, accuracy: 0.01, "capped at half the frame")
    }

    func testCameraPixelsLandInTheChosenCorner() {
        let screen = MediaSynth.pixelBuffer(width: 400, height: 200, shade: 0)
        let cam = solid(width: 160, height: 120, b: 255, g: 0, r: 0)
        Compositor().composite(screen: screen, camera: cam, corner: .bottomRight, fraction: 0.25)   // 100x75 at the bottom right
        XCTAssertEqual(pixel(screen, 400 - 24 - 50, 200 - 24 - 37).0, 255, "inside the overlay: blue")
        XCTAssertNotEqual(pixel(screen, 20, 20).0, 255, "far from the overlay: untouched")
    }

    func solid(width: Int, height: Int, b: UInt8, g: UInt8, r: UInt8) -> CVPixelBuffer {
        let pb = MediaSynth.pixelBuffer(width: width, height: height, shade: 0)
        CVPixelBufferLockBaseAddress(pb, [])
        let base = CVPixelBufferGetBaseAddress(pb)!.assumingMemoryBound(to: UInt8.self), stride = CVPixelBufferGetBytesPerRow(pb)
        for y in 0..<height { for x in 0..<width { let p = base + y * stride + x * 4; p[0] = b; p[1] = g; p[2] = r; p[3] = 255 } }
        CVPixelBufferUnlockBaseAddress(pb, [])
        return pb
    }
    /// (blue, green, red) of a pixel, y from the top.
    func pixel(_ pb: CVPixelBuffer, _ x: Int, _ y: Int) -> (UInt8, UInt8, UInt8) {
        CVPixelBufferLockBaseAddress(pb, .readOnly); defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        let p = CVPixelBufferGetBaseAddress(pb)!.assumingMemoryBound(to: UInt8.self) + y * CVPixelBufferGetBytesPerRow(pb) + x * 4
        return (p[0], p[1], p[2])
    }
}
