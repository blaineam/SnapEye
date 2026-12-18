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

    /// A trimmed copy of `url` placed beside it in `library` under a name no file there has ("name (trimmed)", "(trimmed 2)"…),
    /// so an earlier copy is never replaced. The copy is written in `temporary` and moved in only when it is complete: a
    /// half-written copy is never in the library, and a failed one leaves nothing behind. The original is only ever read.
    @discardableResult
    public static func trimmedCopy(of url: URL, from start: Double, to end: Double, library: URL, temporary: URL) async throws -> URL {
        let fm = FileManager.default
        try fm.createDirectory(at: temporary, withIntermediateDirectories: true)
        let work = temporary.appendingPathComponent("trim-\(UUID().uuidString).mp4")
        defer { try? fm.removeItem(at: work) }
        try await trim(url, from: start, to: end, output: work)
        let existing = Set(((try? fm.contentsOfDirectory(atPath: library.path)) ?? []).map { ($0 as NSString).deletingPathExtension })
        let name = RecordingViewer.trimmedName(for: url.deletingPathExtension().lastPathComponent, existing: existing)
        let out = library.appendingPathComponent(name + ".mp4")
        do { try fm.moveItem(at: work, to: out) } catch { throw Failure(message: error.localizedDescription) }
        return out
    }

    /// How bright a picture is on 0...1 (mean luma of a 32 x 32 reduction).
    public static func meanLuma(of image: CGImage) -> Double {
        let side = 32
        var px = [UInt8](repeating: 0, count: side * side * 4)
        guard let ctx = CGContext(data: &px, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return 0 }
        ctx.interpolationQuality = .low
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: side, height: side))
        var sum = 0.0
        for i in 0..<(side * side) { sum += 0.2126 * Double(px[i * 4]) + 0.7152 * Double(px[i * 4 + 1]) + 0.0722 * Double(px[i * 4 + 2]) }
        return sum / Double(side * side) / 255
    }

    /// The picture that stands for a recording in a list, and the moment it was taken from.
    public struct Poster: @unchecked Sendable {
        public var image: CGImage
        /// The first tested moment that is not dark (`RecordingViewer.posterTime`); 0 when all are.
        public var time: Double
        /// How bright the recording's true first frame is, for the diary.
        public var firstLuma: Double
        public var duration: Double
    }

    /// Finds a recording's poster moment and makes its picture, longest side `maxSide`. A screen recording begins on SnapEye's
    /// own dark screen, so the first frame is a poor picture of it: the frames at the tested moments are read until one is
    /// not dark. Nil when the file has no readable picture. Pictures are read within a quarter of a second after each moment.
    public static func poster(of url: URL, maxSide: Double = 256) async -> Poster? {
        let asset = AVURLAsset(url: url)
        guard let seconds = try? await asset.load(.duration).seconds, seconds.isFinite, seconds > 0 else { return nil }
        let gen = AVAssetImageGenerator(asset: asset)
        gen.appliesPreferredTrackTransform = true
        gen.maximumSize = CGSize(width: maxSide, height: maxSide)
        let slack = CMTime(seconds: 0.25, preferredTimescale: 600)
        var first: (image: CGImage, luma: Double)?
        for t in RecordingViewer.posterTimes(duration: seconds) {
            // The true first frame is read exactly; a later moment may be a frame just after it, never one before it (the
            // viewer opens exactly at this time, and must show a picture at least as late as the one that was judged).
            gen.requestedTimeToleranceBefore = .zero; gen.requestedTimeToleranceAfter = t == 0 ? .zero : slack
            guard let image = try? await gen.image(at: CMTime(seconds: t, preferredTimescale: 600)).image else { continue }
            let luma = meanLuma(of: image)
            if first == nil { first = (image, luma) }
            if !RecordingViewer.isDark(luma: luma) { return Poster(image: image, time: t, firstLuma: first?.luma ?? luma, duration: seconds) }
            if Task.isCancelled { break }
        }
        return first.map { Poster(image: $0.image, time: 0, firstLuma: $0.luma, duration: seconds) }
    }
}

private extension Double { func clamped(_ lo: Double, _ hi: Double) -> Double { Swift.min(Swift.max(self, lo), hi) } }
