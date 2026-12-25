import Foundation
import CoreGraphics

/// How a video file turns its pictures upright: the quarter turns and the mirroring in a track's `preferredTransform`
/// (a phone held upright records a landscape picture and a 90 degree turn in the file). `AVAssetReaderTrackOutput`
/// hands out the pictures as they were stored, not turned, so whoever reads a file for playing turns them with this.
/// Everything is whole pixels: a transform that is not a quarter turn is snapped to the nearest one.
public struct PictureOrientation: Equatable, Sendable {
    /// The transform's linear part, each entry -1, 0 or 1: x' = a x + c y, y' = b x + d y.
    public let a: Int, b: Int, c: Int, d: Int

    public static let identity = PictureOrientation(a: 1, b: 0, c: 0, d: 1)

    public init(a: Int, b: Int, c: Int, d: Int) { self.a = a; self.b = b; self.c = c; self.d = d }

    public init(_ t: CGAffineTransform) {
        let big = max(abs(t.a), abs(t.b), abs(t.c), abs(t.d))
        guard big > 0.0001 else { self = .identity; return }
        let m = [t.a / big, t.b / big, t.c / big, t.d / big]
        // A transform that is no quarter turn (45 degrees rounds to a shear) is left alone.
        let r = m.map { Int($0.rounded()) }
        let o = PictureOrientation(a: r[0], b: r[1], c: r[2], d: r[3])
        self = abs(o.a * o.d - o.b * o.c) == 1 ? o : .identity
    }

    public var mirrored: Bool { a * d - b * c < 0 }
    /// True when the picture's sides trade places (a quarter turn or a transpose).
    public var swapsSides: Bool { b != 0 }

    /// The upright size of a stored picture of `width` x `height`.
    public func uprightSize(width: Int, height: Int) -> (width: Int, height: Int) {
        swapsSides ? (height, width) : (width, height)
    }

    /// Writes the stored picture (`src`, BGRA, `srcStride` bytes a row, `srcWidth` x `srcHeight`) upright as tightly
    /// packed top-down RGBA into `dst` (rows of `dstWidth` pixels). Only what fits in `dstWidth` x `dstHeight` is written.
    public func copyUpright(src: UnsafePointer<UInt8>, srcStride: Int, srcWidth: Int, srcHeight: Int,
                            into dst: UnsafeMutablePointer<UInt8>, dstWidth: Int, dstHeight: Int) {
        let (uw, uh) = uprightSize(width: srcWidth, height: srcHeight)
        let w = min(uw, dstWidth), h = min(uh, dstHeight)
        guard w > 0, h > 0 else { return }
        // Where the stored picture's corners land, to move the turned picture back to the top left.
        let xs = [0, a * srcWidth, c * srcHeight, a * srcWidth + c * srcHeight]
        let ys = [0, b * srcWidth, d * srcHeight, b * srcWidth + d * srcHeight]
        let minX = Double(xs.min()!), minY = Double(ys.min()!)
        // Back from the upright picture to the stored one: n = det * [[d, -c], [-b, a]] (q + min), at pixel centres.
        let det = a * d - b * c
        let k00 = det * d, k01 = -det * c, k10 = -det * b, k11 = det * a
        let cx = Int((Double(k00) * (minX + 0.5) + Double(k01) * (minY + 0.5) - 0.5).rounded())
        let cy = Int((Double(k10) * (minX + 0.5) + Double(k11) * (minY + 0.5) - 0.5).rounded())
        let stepU = k00 * 4 + k10 * srcStride       // bytes to move for one pixel to the right in the upright picture
        let stepV = k01 * 4 + k11 * srcStride       // and for one row down
        for v in 0..<h {
            var s = src + (cy * srcStride + cx * 4) + v * stepV
            var o = dst + v * dstWidth * 4
            for _ in 0..<w {
                o[0] = s[2]; o[1] = s[1]; o[2] = s[0]; o[3] = s[3]
                o += 4; s += stepU
            }
        }
    }
}
