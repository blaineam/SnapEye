import Foundation
import AVFoundation
import CoreVideo

public struct MP4Error: Error, LocalizedError, Equatable {
    public var message: String
    public var errorDescription: String? { message }
}

/// Writes pictures the engine hands over (top-down BGRA with a time in microseconds) into an H.264 .mp4, with
/// AVAssetWriter. Video only. Shared by the iOS and macOS apps, which register it with the engine's file-sink hook.
public final class MP4Writer: @unchecked Sendable {
    private let writer: AVAssetWriter
    private let input: AVAssetWriterInput
    private let adaptor: AVAssetWriterInputPixelBufferAdaptor
    private let width: Int, height: Int
    private var started = false
    public private(set) var count = 0
    private var failed: String?

    /// `width` and `height` are rounded down to even numbers, which H.264 needs.
    public init(url: URL, width: Int, height: Int, fps: Double) throws {
        self.width = max(2, width & ~1); self.height = max(2, height & ~1)
        try? FileManager.default.removeItem(at: url)
        writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        input = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: self.width, AVVideoHeightKey: self.height,
            AVVideoCompressionPropertiesKey: [AVVideoAverageBitRateKey: max(1_000_000, self.width * self.height * 4),
                                              AVVideoExpectedSourceFrameRateKey: Int(fps.rounded())],
        ])
        input.expectsMediaDataInRealTime = true
        adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: self.width, kCVPixelBufferHeightKey as String: self.height,
        ])
        guard writer.canAdd(input) else { throw MP4Error(message: "The video file could not be set up.") }
        writer.add(input)
        guard writer.startWriting() else { throw MP4Error(message: writer.error?.localizedDescription ?? "The video file could not be started.") }
    }

    /// One picture. `bgra` points at `height` rows of `stride` bytes. Returns false when the file failed.
    @discardableResult
    public func append(bgra: UnsafePointer<UInt8>, width w: Int, height h: Int, stride: Int, ptsMicros: Int64) -> Bool {
        guard failed == nil else { return false }
        if !started { writer.startSession(atSourceTime: .zero); started = true }
        var waited = 0
        while !input.isReadyForMoreMediaData && waited < 200 { Thread.sleep(forTimeInterval: 0.005); waited += 1 }
        guard input.isReadyForMoreMediaData, let pool = adaptor.pixelBufferPool else { failed = "The video file is not keeping up."; return false }
        var pb: CVPixelBuffer?
        guard CVPixelBufferPoolCreatePixelBuffer(nil, pool, &pb) == kCVReturnSuccess, let buf = pb else { failed = "Out of memory for a video picture."; return false }
        CVPixelBufferLockBaseAddress(buf, [])
        if let dst = CVPixelBufferGetBaseAddress(buf)?.assumingMemoryBound(to: UInt8.self) {
            let dstStride = CVPixelBufferGetBytesPerRow(buf)
            let rows = min(height, h), bytes = min(width, w) * 4
            for y in 0..<rows { memcpy(dst + y * dstStride, bgra + y * stride, bytes) }
        }
        CVPixelBufferUnlockBaseAddress(buf, [])
        guard adaptor.append(buf, withPresentationTime: CMTime(value: ptsMicros, timescale: 1_000_000)) else {
            failed = writer.error?.localizedDescription ?? "A video picture could not be written."; return false
        }
        count += 1
        return true
    }

    /// Ends the file. Returns the number of pictures written, or throws if the file is broken.
    @discardableResult
    public func finish() throws -> Int {
        if !started { writer.startSession(atSourceTime: .zero) }
        input.markAsFinished()
        let done = DispatchSemaphore(value: 0)
        writer.finishWriting { done.signal() }
        done.wait()
        if let failed { throw MP4Error(message: failed) }
        if writer.status != .completed { throw MP4Error(message: writer.error?.localizedDescription ?? "The video file could not be finished.") }
        return count
    }
}

/// Reads a finished .mp4 picture by picture as tightly packed top-down RGBA with times in microseconds, for the
/// editor's re-render. AVAssetReader.
public final class MP4Reader: @unchecked Sendable {
    private let url: URL
    private var reader: AVAssetReader
    private var output: AVAssetReaderTrackOutput
    public let width: Int, height: Int

    public init(url: URL) throws {
        self.url = url
        let asset = AVURLAsset(url: url)
        guard let track = asset.tracks(withMediaType: .video).first else { throw MP4Error(message: "There is no video in that file.") }
        let size = track.naturalSize.applying(track.preferredTransform)
        width = Int(abs(size.width)); height = Int(abs(size.height))
        (reader, output) = try Self.makeReader(asset: asset, track: track)
    }

    private static func makeReader(asset: AVURLAsset, track: AVAssetTrack) throws -> (AVAssetReader, AVAssetReaderTrackOutput) {
        let r = try AVAssetReader(asset: asset)
        let o = AVAssetReaderTrackOutput(track: track, outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA])
        o.alwaysCopiesSampleData = false
        guard r.canAdd(o) else { throw MP4Error(message: "That video could not be read.") }
        r.add(o)
        guard r.startReading() else { throw MP4Error(message: r.error?.localizedDescription ?? "That video could not be read.") }
        return (r, o)
    }

    /// The next picture into `rgba` (`width * height * 4` bytes). Returns its time, or nil at the end.
    public func next(into rgba: UnsafeMutablePointer<UInt8>) -> Int64? {
        guard let sample = output.copyNextSampleBuffer(), let pb = CMSampleBufferGetImageBuffer(sample) else { return nil }
        CVPixelBufferLockBaseAddress(pb, .readOnly); defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        guard let src = CVPixelBufferGetBaseAddress(pb)?.assumingMemoryBound(to: UInt8.self) else { return nil }
        let stride = CVPixelBufferGetBytesPerRow(pb)
        let w = min(width, CVPixelBufferGetWidth(pb)), h = min(height, CVPixelBufferGetHeight(pb))
        for y in 0..<h {
            let s = src + y * stride, d = rgba + y * width * 4
            for x in 0..<w { d[x * 4] = s[x * 4 + 2]; d[x * 4 + 1] = s[x * 4 + 1]; d[x * 4 + 2] = s[x * 4]; d[x * 4 + 3] = s[x * 4 + 3] }
        }
        let t = CMSampleBufferGetPresentationTimeStamp(sample)
        return Int64((t.seconds * 1_000_000).rounded())
    }

    public func rewind() throws {
        let asset = AVURLAsset(url: url)
        guard let track = asset.tracks(withMediaType: .video).first else { throw MP4Error(message: "There is no video in that file.") }
        reader.cancelReading()
        (reader, output) = try Self.makeReader(asset: asset, track: track)
    }
}
