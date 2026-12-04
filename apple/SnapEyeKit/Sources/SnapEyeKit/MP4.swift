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
    private let audioInput: AVAssetWriterInput?
    private static let audioRate = 48_000
    private let lock = NSLock()
    private let width: Int, height: Int
    private var started = false
    public private(set) var count = 0
    private var failed: String?

    /// `width` and `height` are rounded down to even numbers, which H.264 needs.
    /// With `audio`, the file also gets an AAC track (48 kHz stereo) fed by `appendAudio`.
    public init(url: URL, width: Int, height: Int, fps: Double, audio: Bool = false) throws {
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
        if audio {
            let a = AVAssetWriterInput(mediaType: .audio, outputSettings: [
                AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: Self.audioRate, AVNumberOfChannelsKey: 2, AVEncoderBitRateKey: 192_000,
            ])
            a.expectsMediaDataInRealTime = true
            guard writer.canAdd(a) else { throw MP4Error(message: "The sound track could not be set up.") }
            writer.add(a)
            audioInput = a
        } else { audioInput = nil }
        guard writer.startWriting() else { throw MP4Error(message: writer.error?.localizedDescription ?? "The video file could not be started.") }
    }

    /// One picture. `bgra` points at `height` rows of `stride` bytes. Returns false when the file failed.
    @discardableResult
    public func append(bgra: UnsafePointer<UInt8>, width w: Int, height h: Int, stride: Int, ptsMicros: Int64) -> Bool {
        lock.lock(); defer { lock.unlock() }
        guard failed == nil else { return false }
        startIfNeeded()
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

    private func startIfNeeded() { if !started { writer.startSession(atSourceTime: .zero); started = true } }

    /// A run of sound: interleaved 32-bit float samples, 1 or 2 channels, in order and without gaps. `atMicros` is the
    /// position of the first sample on the same clock as the pictures. Other rates are resampled to 48 kHz.
    /// Returns false when the file failed or the file has no sound track.
    @discardableResult
    public func appendAudio(samples: UnsafePointer<Float>, frames: Int, channels: Int, rate: Int, atMicros: Int64) -> Bool {
        lock.lock(); defer { lock.unlock() }
        guard failed == nil, let audioInput, frames > 0, (1...2).contains(channels), rate > 0 else { return false }
        startIfNeeded()
        // Stereo, 48 kHz, as the track expects.
        let outRate = Self.audioRate
        let outFrames = rate == outRate ? frames : Int((Double(frames) * Double(outRate) / Double(rate)).rounded())
        var data = [Float](repeating: 0, count: outFrames * 2)
        for i in 0..<outFrames {
            let src = rate == outRate ? Double(i) : Double(i) * Double(rate) / Double(outRate)
            let i0 = min(Int(src), frames - 1), i1 = min(i0 + 1, frames - 1), f = Float(src - Double(i0))
            func sample(_ idx: Int, _ ch: Int) -> Float { samples[idx * channels + min(ch, channels - 1)] }
            data[i * 2] = sample(i0, 0) * (1 - f) + sample(i1, 0) * f
            data[i * 2 + 1] = sample(i0, 1) * (1 - f) + sample(i1, 1) * f
        }
        var asbd = AudioStreamBasicDescription(mSampleRate: Float64(outRate), mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked, mBytesPerPacket: 8, mFramesPerPacket: 1,
            mBytesPerFrame: 8, mChannelsPerFrame: 2, mBitsPerChannel: 32, mReserved: 0)
        var format: CMAudioFormatDescription?
        guard CMAudioFormatDescriptionCreate(allocator: nil, asbd: &asbd, layoutSize: 0, layout: nil, magicCookieSize: 0, magicCookie: nil, extensions: nil, formatDescriptionOut: &format) == noErr, let fmt = format else { failed = "The sound could not be described."; return false }
        let bytes = outFrames * 8
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: bytes, blockAllocator: nil, customBlockSource: nil, offsetToData: 0, dataLength: bytes, flags: kCMBlockBufferAssureMemoryNowFlag, blockBufferOut: &block) == noErr, let blk = block,
              data.withUnsafeBytes({ CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: blk, offsetIntoDestination: 0, dataLength: bytes) }) == noErr else { failed = "Out of memory for sound."; return false }
        let pts = CMTime(value: Int64((Double(atMicros) * Double(outRate) / 1_000_000).rounded()), timescale: CMTimeScale(outRate))
        var sb: CMSampleBuffer?
        guard CMAudioSampleBufferCreateReadyWithPacketDescriptions(allocator: nil, dataBuffer: blk, formatDescription: fmt, sampleCount: outFrames, presentationTimeStamp: pts, packetDescriptions: nil, sampleBufferOut: &sb) == noErr, let buf = sb else { failed = "A sound block could not be made."; return false }
        var waited = 0
        while !audioInput.isReadyForMoreMediaData && waited < 200 { Thread.sleep(forTimeInterval: 0.005); waited += 1 }
        guard audioInput.isReadyForMoreMediaData, audioInput.append(buf) else { failed = writer.error?.localizedDescription ?? "The sound could not be written."; return false }
        return true
    }

    /// Ends the file. Returns the number of pictures written, or throws if the file is broken.
    @discardableResult
    public func finish() throws -> Int {
        lock.lock(); startIfNeeded(); lock.unlock()
        input.markAsFinished(); audioInput?.markAsFinished()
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
    /// The AVAssetReader's status and error, for diagnostics.
    public var debugStatus: String { "status \(reader.status.rawValue)" + (reader.error.map { " error: \($0.localizedDescription)" } ?? "") }
    /// A picture found while seeking accurately, handed out by the next `next(into:)` before reading on.
    private var held: [(pts: Int64, rgba: [UInt8])] = []
    /// After an accurate seek the reader restarts just past the held pictures; anything at or before this is dropped.
    private var skipThrough: Int64?

    public init(url: URL) throws {
        self.url = url
        let asset = AVURLAsset(url: url)
        guard let track = asset.tracksSync(.video).first else { throw MP4Error(message: "There is no video in that file.") }
        let geometry = Blocking.run { try await track.load(.naturalSize, .preferredTransform) }
        let size = (geometry?.0 ?? .zero).applying(geometry?.1 ?? .identity)
        width = Int(abs(size.width)); height = Int(abs(size.height))
        (reader, output) = try Self.makeReader(asset: asset, track: track)
    }

    private static func makeReader(asset: AVURLAsset, track: AVAssetTrack, from micros: Int64 = 0) throws -> (AVAssetReader, AVAssetReaderTrackOutput) {
        let r = try AVAssetReader(asset: asset)
        if micros > 0 { r.timeRange = CMTimeRange(start: CMTime(value: micros, timescale: 1_000_000), duration: .positiveInfinity) }
        let o = AVAssetReaderTrackOutput(track: track, outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA])
        o.alwaysCopiesSampleData = false
        guard r.canAdd(o) else { throw MP4Error(message: "That video could not be read.") }
        r.add(o)
        guard r.startReading() else { throw MP4Error(message: r.error?.localizedDescription ?? "That video could not be read.") }
        return (r, o)
    }

    /// The next picture into `rgba` (`width * height * 4` bytes). Returns its time, or nil at the end.
    public func next(into rgba: UnsafeMutablePointer<UInt8>) -> Int64? {
        if !held.isEmpty {
            let h = held.removeFirst()
            h.rgba.withUnsafeBufferPointer { rgba.update(from: $0.baseAddress!, count: h.rgba.count) }
            return h.pts
        }
        return readNext(into: rgba)
    }

    private func readNext(into rgba: UnsafeMutablePointer<UInt8>) -> Int64? {
        while let t = readOne(into: rgba) {
            if let skip = skipThrough, t <= skip { continue }
            skipThrough = nil
            return t
        }
        return nil
    }

    private func readOne(into rgba: UnsafeMutablePointer<UInt8>) -> Int64? {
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

    /// Continue reading pictures from `micros` into the file: the next `next(into:)` returns the first picture at or
    /// after that time (for a clip that is cued or scrubbed). Seeking to 0 is the same as `rewind()`.
    /// With `accurate`, the next picture is the one AT OR JUST BEFORE `micros` (decoding from the keyframe before it and
    /// discarding up to there), the way a clip jumped to a cue point must show; otherwise the first picture at or after.
    public func seek(toMicros micros: Int64, accurate: Bool) throws {
        guard accurate, micros > 0 else { try seek(toMicros: micros); return }
        try seek(toMicros: max(0, micros - 2_000_000))
        var lastBefore: (Int64, [UInt8])?
        var firstAfter: (Int64, [UInt8])?
        var buf = [UInt8](repeating: 0, count: width * height * 4)
        while let t = buf.withUnsafeMutableBufferPointer({ next(into: $0.baseAddress!) }) {
            if t <= micros { lastBefore = (t, buf) } else { firstAfter = (t, buf); break }
        }
        // Hand out the picture at or before the time, then the one after it, then carry on from there.
        var queue: [(pts: Int64, rgba: [UInt8])] = []
        if let l = lastBefore { queue.append(l) }
        if let f = firstAfter { queue.append(f) }
        guard let tail = queue.last else { return }
        try seek(toMicros: tail.pts)
        skipThrough = tail.pts
        held = queue
    }

    public func seek(toMicros micros: Int64) throws {
        held = []
        skipThrough = nil
        let asset = AVURLAsset(url: url)
        guard let track = asset.tracks(withMediaType: .video).first else { throw MP4Error(message: "There is no video in that file.") }
        reader.cancelReading()
        (reader, output) = try Self.makeReader(asset: asset, track: track, from: max(0, micros))
    }

    /// The file's facts for a clip: length, the upright picture size `next` delivers, frame rate, sound, rotation.
    public struct ClipInfo: Equatable, Sendable {
        public var durationUs: Int64
        public var width: Int, height: Int
        public var fpsNum: Int, fpsDen: Int
        public var hasAudio: Bool
        public var rotation: Int
    }
    public var clipInfo: ClipInfo {
        let asset = AVURLAsset(url: url)
        let fps = asset.tracks(withMediaType: .video).first?.nominalFrameRate ?? 30
        let (num, den): (Int, Int) = fps > 0 ? (Int((fps * 1000).rounded()), 1000) : (30, 1)
        let t = asset.tracks(withMediaType: .video).first?.preferredTransform ?? .identity
        let deg = Int((atan2(Double(t.b), Double(t.a)) * 180 / .pi).rounded())
        return ClipInfo(durationUs: durationMicros, width: width, height: height, fpsNum: num, fpsDen: den,
                        hasAudio: !asset.tracks(withMediaType: .audio).isEmpty, rotation: ((deg % 360) + 360) % 360)
    }

    /// The file's length in microseconds (the longer of its picture and sound tracks).
    public var durationMicros: Int64 {
        Int64((AVURLAsset(url: url).duration.seconds * 1_000_000).rounded())
    }

    public func rewind() throws {
        held = []; skipThrough = nil
        let asset = AVURLAsset(url: url)
        guard let track = asset.tracksSync(.video).first else { throw MP4Error(message: "There is no video in that file.") }
        reader.cancelReading()
        (reader, output) = try Self.makeReader(asset: asset, track: track)
    }

    /// The file's sound as interleaved stereo Float at 48 kHz: `frames` sample frames starting `atMicros` into the file
    /// into `out` (zero-filled first, so a short or missing track leaves silence). Returns the number of sample frames
    /// that are real sound: 0 when the file has no sound track. AVAssetReader hides the AAC encoder delay, so the times
    /// are the file's own.
    public func readAudio(atMicros: Int64, frames: Int, into out: UnsafeMutablePointer<Float>) -> Int {
        memset(out, 0, frames * 2 * MemoryLayout<Float>.size)
        let asset = AVURLAsset(url: url)
        guard frames > 0, let track = asset.tracksSync(.audio).first, let r = try? AVAssetReader(asset: asset) else { return 0 }
        let o = AVAssetReaderTrackOutput(track: track, outputSettings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true,
            AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsNonInterleaved: false, AVSampleRateKey: 48_000, AVNumberOfChannelsKey: 2,
        ])
        r.timeRange = CMTimeRange(start: CMTime(value: atMicros, timescale: 1_000_000), duration: CMTime(value: Int64(frames), timescale: 48_000))
        guard r.canAdd(o) else { return 0 }
        r.add(o)
        guard r.startReading() else { return 0 }
        let startFrame = Int((Double(atMicros) * 48_000 / 1_000_000).rounded())
        var real = 0
        while let sb = o.copyNextSampleBuffer() {
            guard let block = CMSampleBufferGetDataBuffer(sb) else { continue }
            let pts = CMSampleBufferGetPresentationTimeStamp(sb)
            var at = Int((pts.seconds * 48_000).rounded()) - startFrame          // where this block lands in `out`
            var count = CMSampleBufferGetNumSamples(sb)
            var skip = 0
            if at < 0 { skip = -at; at = 0 }
            count -= skip
            guard count > 0, at < frames else { continue }
            count = min(count, frames - at)
            var length = 0; var ptr: UnsafeMutablePointer<CChar>?
            guard CMBlockBufferGetDataPointer(block, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &length, dataPointerOut: &ptr) == kCMBlockBufferNoErr, let base = ptr else { continue }
            let src = UnsafeRawPointer(base).assumingMemoryBound(to: Float.self) + skip * 2
            if (skip + count) * 2 * MemoryLayout<Float>.size > length { count = max(0, length / (2 * MemoryLayout<Float>.size) - skip) }
            memcpy(out + at * 2, src, count * 2 * MemoryLayout<Float>.size)
            real = max(real, at + count)
        }
        return real
    }
}

/// Blocking readers for the engine's synchronous file hooks and for tests (the async `load` API is the supported one;
/// these wait on it).
extension AVAssetTrack {
    public var durationSecondsSync: Double { Blocking.run { try await self.load(.timeRange).duration.seconds } ?? 0 }
}

extension AVAsset {
    public func tracksSync(_ type: AVMediaType) -> [AVAssetTrack] { Blocking.run { try await self.loadTracks(withMediaType: type) } ?? [] }
}

enum Blocking {
    /// Runs async work to completion on the calling (non-main) thread.
    static func run<T: Sendable>(_ work: @escaping @Sendable () async throws -> T) -> T? {
        let box = ResultBox<T>()
        let done = DispatchSemaphore(value: 0)
        Task.detached(priority: .userInitiated) { box.value = try? await work(); done.signal() }
        done.wait()
        return box.value
    }
    final class ResultBox<T>: @unchecked Sendable { var value: T? }
}
