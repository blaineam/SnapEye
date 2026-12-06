import Foundation
import AVFoundation
#if canImport(UIKit)
import UIKit
#endif

/// What the engine's media pool needs to know about a video file.
public struct MediaInfo: Equatable, Sendable {
    public var id: String, name: String, path: String
    public var durationUs: Int64, sizeBytes: Int64
    public var hasAudio: Bool
    public var width: Int, height: Int
    public var thumbnailPath: String?

    /// The argument of the `media_import` press.
    public var importArgument: [String: Any] {
        var a: [String: Any] = ["id": id, "path": path, "name": name, "duration_us": durationUs, "size_bytes": sizeBytes,
                                "has_audio": hasAudio, "width": width, "height": height]
        if let thumbnailPath { a["thumbnail"] = thumbnailPath }
        return a
    }
}

public enum MediaProbeError: Error, LocalizedError, Equatable {
    case notVideo, empty
    public var errorDescription: String? {
        switch self {
        case .notVideo: return tr("That file has no video.")
        case .empty: return tr("That video has no length.")
        }
    }
}

public enum MediaProbe {
    /// Reads a video file: length, size, whether it has sound, and a picture from near the start saved as a PNG next to
    /// it (`<name>.thumb.png`) when it can be made.
    public static func probe(url: URL, id: String? = nil) async throws -> MediaInfo {
        let asset = AVURLAsset(url: url)
        guard let video = try await asset.loadTracks(withMediaType: .video).first else { throw MediaProbeError.notVideo }
        let duration = try await asset.load(.duration)
        guard duration.seconds > 0, duration.isNumeric else { throw MediaProbeError.empty }
        let size = try await video.load(.naturalSize)
        let transform = try await video.load(.preferredTransform)
        let upright = size.applying(transform)
        let audio = try await asset.loadTracks(withMediaType: .audio)
        let bytes = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int64) ?? 0
        var thumb: String?
        let gen = AVAssetImageGenerator(asset: asset)
        gen.appliesPreferredTrackTransform = true
        gen.maximumSize = CGSize(width: 320, height: 320)
        if let cg = try? await gen.image(at: CMTime(seconds: min(0.5, duration.seconds / 2), preferredTimescale: 600)).image,
           let png = pngData(cg) {
            let t = url.deletingPathExtension().appendingPathExtension("thumb.png")
            if (try? png.write(to: t)) != nil { thumb = t.path }
        }
        return MediaInfo(id: id ?? UUID().uuidString.lowercased(), name: url.deletingPathExtension().lastPathComponent, path: url.path,
                         durationUs: Int64((duration.seconds * 1_000_000).rounded()), sizeBytes: bytes, hasAudio: !audio.isEmpty,
                         width: Int(abs(upright.width)), height: Int(abs(upright.height)), thumbnailPath: thumb)
    }

    private static func pngData(_ image: CGImage) -> Data? {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, image, nil)
        return CGImageDestinationFinalize(dest) ? data as Data : nil
    }
}
