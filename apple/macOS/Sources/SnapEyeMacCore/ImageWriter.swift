import Foundation
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

public enum ImageWriterError: Error, Equatable { case unsupported(String), encodeFailed }

public enum ImageWriter {
    /// PNG and JPEG always; WebP only where ImageIO can encode it (reported honestly, never faked).
    public static func supports(_ f: ImageFormat) -> Bool {
        let types = CGImageDestinationCopyTypeIdentifiers() as? [String] ?? []
        switch f {
        case .png: return true
        case .jpeg: return true
        case .webp: return types.contains(UTType.webP.identifier)
        }
    }

    public static func encode(_ image: CGImage, as format: ImageFormat, quality: Double = 0.9) throws -> Data {
        guard supports(format) else { throw ImageWriterError.unsupported(format.rawValue) }
        let type: UTType = format == .png ? .png : (format == .jpeg ? .jpeg : .webP)
        let out = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(out, type.identifier as CFString, 1, nil) else { throw ImageWriterError.encodeFailed }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { throw ImageWriterError.encodeFailed }
        return out as Data
    }
}
