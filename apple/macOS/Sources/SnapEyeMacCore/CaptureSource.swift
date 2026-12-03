import Foundation
import CoreGraphics

public enum CaptureTarget: Equatable {
    case display(id: UInt32)
    case window(id: UInt32)
    case region(display: UInt32, rect: PixelRect)
}

public enum CaptureError: Error, Equatable {
    case permissionDenied
    case noSuchTarget
    case failed(String)
}

/// Where pixels come from. The real one is ScreenCaptureKit (`SCKCaptureSource`); tests use
/// `FakeCaptureSource`, because hosted CI cannot be granted Screen Recording.
public protocol CaptureSource: Sendable {
    var permissionGranted: Bool { get }
    func screenshot(_ target: CaptureTarget, showCursor: Bool) async throws -> CGImage
}

/// Deterministic source: a gradient with a marker square, so crops are checkable by pixel.
public struct FakeCaptureSource: CaptureSource {
    public var size: (width: Int, height: Int)
    public var granted: Bool
    public init(width: Int = 640, height: Int = 360, granted: Bool = true) { size = (width, height); self.granted = granted }
    public var permissionGranted: Bool { granted }

    public func screenshot(_ target: CaptureTarget, showCursor: Bool) async throws -> CGImage {
        guard granted else { throw CaptureError.permissionDenied }
        let full = Self.render(width: size.width, height: size.height)
        if case let .region(_, rect) = target {
            guard let r = rect.intersect(PixelRect(x: 0, y: 0, width: size.width, height: size.height)),
                  let c = full.cropping(to: CGRect(x: r.x, y: r.y, width: r.width, height: r.height))
            else { throw CaptureError.noSuchTarget }
            return c
        }
        return full
    }

    /// Pixel (x, y) = (x % 256, y % 256, 128, 255).
    public static func render(width: Int, height: Int) -> CGImage {
        var data = [UInt8](repeating: 255, count: width * height * 4)
        for y in 0..<height { for x in 0..<width {
            let i = (y * width + x) * 4
            data[i] = UInt8(x % 256); data[i + 1] = UInt8(y % 256); data[i + 2] = 128
        } }
        let provider = CGDataProvider(data: Data(data) as CFData)!
        return CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB)!,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)!
    }
}
