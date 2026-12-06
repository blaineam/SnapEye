import Foundation
import AVFoundation
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

/// What a person does with a finished screen recording: pull full-resolution stills out of it at exact moments (several at once)
/// and save a trimmed copy. The original file is never changed.
public enum RecordingTools {
    public struct Failure: Error, LocalizedError, Equatable { public var message: String; public var errorDescription: String? { message } }

    public static func duration(of url: URL) async -> Double {
        ((try? await AVURLAsset(url: url).load(.duration).seconds) ?? 0).clamped(0, .greatestFiniteMagnitude)
    }

    /// One frame at `seconds`, at the video's own size, exactly at that time (not the nearest key frame).
    public static func still(from url: URL, at seconds: Double) async throws -> CGImage {
        let gen = AVAssetImageGenerator(asset: AVURLAsset(url: url))
        gen.appliesPreferredTrackTransform = true
        gen.requestedTimeToleranceBefore = .zero; gen.requestedTimeToleranceAfter = .zero
        let t = CMTime(seconds: max(0, seconds), preferredTimescale: 600)
        do { return try await gen.image(at: t).image }
        catch { throw Failure(message: error.localizedDescription) }
    }

    /// One still per marked moment, in the order given.
    public static func stills(from url: URL, at times: [Double]) async throws -> [CGImage] {
        var out: [CGImage] = []
        for t in times { out.append(try await still(from: url, at: t)) }
        return out
    }

    public static func png(_ image: CGImage) -> Data? {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, image, nil)
        return CGImageDestinationFinalize(dest) ? data as Data : nil
    }

    /// File names for a batch of stills, in order: "Recording 12-05 still 1.png", "… still 2.png".
    public static func stillNames(base: String, count: Int) -> [String] { (1...max(count, 1)).prefix(count).map { "\(base) still \($0).png" } }

    /// A copy of `url` from `start` to `end` seconds, written to `output` (replaced if it exists). Re-encodes nothing where it can.
    public static func trim(_ url: URL, from start: Double, to end: Double, output: URL) async throws {
        let asset = AVURLAsset(url: url)
        let total = try await asset.load(.duration).seconds
        guard start >= 0, end > start, end <= total + 0.05 else { throw Failure(message: tr("Choose a start before the end, inside the recording.")) }
        guard let export = AVAssetExportSession(asset: asset, presetName: AVAssetExportPresetPassthrough) else { throw Failure(message: tr("This recording cannot be trimmed.")) }
        try? FileManager.default.removeItem(at: output)
        export.timeRange = CMTimeRange(start: CMTime(seconds: start, preferredTimescale: 600), end: CMTime(seconds: min(end, total), preferredTimescale: 600))
        do { try await export.export(to: output, as: .mp4) } catch { throw Failure(message: error.localizedDescription) }
    }
}

private extension Double { func clamped(_ lo: Double, _ hi: Double) -> Double { Swift.min(Swift.max(self, lo), hi) } }
