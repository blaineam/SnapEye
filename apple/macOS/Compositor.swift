import Foundation
import CoreImage
import CoreVideo

/// Draws the webcam into a corner of each screen frame (GPU, Core Image).
public final class Compositor {
    private let ctx = CIContext(options: [.useSoftwareRenderer: false])
    public init() {}

    /// Rect of the overlay inside a `w` x `h` frame: `fraction` of the width, 4:3-free (uses camera aspect), 24 px margin.
    public static func overlayRect(frame: (w: Int, h: Int), camera: (w: Int, h: Int), corner: Corner, fraction: Float) -> CGRect {
        let ow = CGFloat(frame.w) * CGFloat(min(max(fraction, 0.05), 0.5))
        let oh = ow * CGFloat(camera.h) / CGFloat(max(camera.w, 1))
        let m: CGFloat = 24
        let left = corner == .topLeft || corner == .bottomLeft
        let top = corner == .topLeft || corner == .topRight
        // Core Image's origin is bottom-left.
        return CGRect(x: left ? m : CGFloat(frame.w) - ow - m, y: top ? CGFloat(frame.h) - oh - m : m, width: ow, height: oh)
    }

    public func composite(screen: CVPixelBuffer, camera: CVPixelBuffer, corner: Corner, fraction: Float) {
        let r = Self.overlayRect(frame: (CVPixelBufferGetWidth(screen), CVPixelBufferGetHeight(screen)),
                                 camera: (CVPixelBufferGetWidth(camera), CVPixelBufferGetHeight(camera)), corner: corner, fraction: fraction)
        var cam = CIImage(cvPixelBuffer: camera)
        cam = cam.transformed(by: CGAffineTransform(scaleX: r.width / cam.extent.width, y: r.height / cam.extent.height)
            .concatenating(CGAffineTransform(translationX: r.minX, y: r.minY)))
        ctx.render(cam.composited(over: CIImage(cvPixelBuffer: screen)), to: screen)
    }
}
