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

/// The names people see for the videos they bring in. A picker may hand over a file under a made-up name
/// (`picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA.mov`); that is never shown: the file's own name is kept when it has one,
/// otherwise the clip is "Video" and the day and time it was made.
public enum ClipNames {
    /// True for a name no person chose: empty, a bare UUID or `picked-` and a UUID (also when cut short for display).
    public static func isMachineName(_ stem: String) -> Bool {
        let s = stem.trimmingCharacters(in: .whitespaces)
        if s.isEmpty { return true }
        let hex = "[0-9A-Fa-f]"
        let uuid = "\(hex){8}-\(hex){4}-\(hex){4}-\(hex){4}-\(hex){12}"
        return s.range(of: "^(picked-)?\(uuid)(-[0-9]+)?$", options: .regularExpression) != nil
            || s.range(of: "^picked-\(hex){8}(-|$)", options: .regularExpression) != nil
    }

    /// "Video 25 Dec, 12:06" (in the person's language and format), or just "Video" when the date is not known.
    public static func videoName(date: Date?) -> String {
        guard let date else { return tr("Video") }
        return trf("Video %@", date.formatted(.dateTime.month(.abbreviated).day().hour().minute()))
    }

    nonisolated(unsafe) private static var dates: [String: Date?] = [:]
    private static let lock = NSLock()
    /// When the file at `path` was made (remembered: the state is read many times a second).
    public static func fileDate(_ path: String) -> Date? {
        lock.lock(); defer { lock.unlock() }
        if let known = dates[path] { return known }
        let d = (try? FileManager.default.attributesOfItem(atPath: path))?[.creationDate] as? Date
        dates[path] = .some(d)
        return d
    }

    /// The name to show for a file called `stem` (no extension) made at `date`.
    public static func readable(_ stem: String, date: Date?) -> String {
        isMachineName(stem) ? videoName(date: date) : stem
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
        let made = (try? await asset.load(.creationDate))?.dateValue
            ?? (try? FileManager.default.attributesOfItem(atPath: url.path))?[.creationDate] as? Date
        return MediaInfo(id: id ?? UUID().uuidString.lowercased(), name: ClipNames.readable(url.deletingPathExtension().lastPathComponent, date: made), path: url.path,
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
