import Foundation
import AVFoundation
import CoreVideo
import AudioToolbox

public struct MP4Error: Error, LocalizedError, Equatable {
    public var message: String
    public var errorDescription: String? { tr(message) }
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
    public var failureMessage: String? { lock.lock(); defer { lock.unlock() }; return failed }
    /// A file made beside the program (a source's own file) does not hold up the show: when its encoder is behind, the picture is
    /// left out of that file (a gap, counted in `skipped`) instead of the engine waiting for it, and the file fails only when its
    /// encoder takes nothing for `skipLimit` pictures in a row. The program file waits (see `maxWaitSteps`) and never skips.
    public let tolerant: Bool
    public private(set) var skipped = 0
    private var consecutiveSkips = 0
    private let skipLimit: Int
    private var lastPTS: Int64 = 0
    private let startedAt = Date()

    /// `width` and `height` are rounded down to even numbers, which H.264 needs.
    /// With `audio`, the file also gets an AAC track (48 kHz stereo) fed by `appendAudio`.
    /// `displayTransform` marks the file's pictures as turned or mirrored for display (the track's `preferredTransform`, as a phone's
    /// camera marks a portrait video); the pictures are stored as given. For tests and imports.
    public init(url: URL, width: Int, height: Int, fps: Double, audio: Bool = false, tolerant: Bool = false, displayTransform: CGAffineTransform = .identity) throws {
        self.width = max(2, width & ~1); self.height = max(2, height & ~1)
        self.tolerant = tolerant
        skipLimit = max(30, Int((fps * 5).rounded()))     // five seconds of pictures
        try? FileManager.default.removeItem(at: url)
        writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        var compression: [String: Any] = [AVVideoAverageBitRateKey: max(1_000_000, self.width * self.height * 4),
                                          AVVideoExpectedSourceFrameRateKey: Int(fps.rounded())]
        if tolerant {
            // A source's own file runs beside the program's and the other sources' encoders, so it asks the hardware for as little as it
            // can: no picture reordering (a reordering encoder holds a run of pictures before it gives the first one back, and the
            // owner's phone lost every camera file after exactly five pictures: its failure arrived as the first pictures came back, with
            // "no picture memory"), a key picture every two seconds, and an automatic profile level. A guess at the cause, not a proof:
            // it only makes each of these encoders lighter, and a file that still fails is started again as a new part by the engine.
            compression[AVVideoAllowFrameReorderingKey] = false
            compression[AVVideoMaxKeyFrameIntervalKey] = max(1, Int(fps.rounded()) * 2)
            compression[AVVideoProfileLevelKey] = AVVideoProfileLevelH264HighAutoLevel
        }
        input = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: self.width, AVVideoHeightKey: self.height,
            AVVideoCompressionPropertiesKey: compression,
        ])
        input.expectsMediaDataInRealTime = true
        if displayTransform != .identity { input.transform = displayTransform }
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
        guard writer.startWriting() else { throw MP4Error(message: Self.describe(writer.error) ?? "The video file could not be started.") }
    }

    /// The writer's own words for an error: its text, domain and code, and what lies under it. "The operation could not be
    /// completed" alone says nothing; the code is what can be looked up.
    static func describe(_ error: Error?) -> String? {
        guard let e = error as NSError? else { return nil }
        var text = "\(e.localizedDescription) [\(e.domain) \(e.code)"
        if let u = e.userInfo[NSUnderlyingErrorKey] as? NSError { text += "; under it \(u.domain) \(u.code): \(u.localizedDescription)" }
        return text + "]"
    }

    private static func statusName(_ s: AVAssetWriter.Status) -> String {
        switch s { case .unknown: return "unknown"; case .writing: return "writing"; case .completed: return "completed"; case .failed: return "failed"; case .cancelled: return "cancelled"; @unknown default: return "?" }
    }

    /// Fails the file with a reason that says what was happening: the picture count, the time, the writer's status and error.
    /// Call with the lock held.
    private func fail(_ why: String) {
        var text = why + " (" + "\(count) pictures written, at \(String(format: "%.1f", Double(lastPTS) / 1e6)) s of the recording, writer \(Self.statusName(writer.status))"
        if let d = Self.describe(writer.error) { text += ", " + d }
        text += ", \(String(format: "%.1f", Date().timeIntervalSince(startedAt))) s after it opened)"
        failed = text
    }

    /// What `append` did with a picture.
    public enum AppendResult: Equatable { case written, skipped, failed }

    /// How many 5 ms steps an append waits for the file to take more before it gives up and fails the file (1 s by default, which is
    /// right for a live recording; an offline generator on a loaded machine sets this much higher).
    public var maxWaitSteps = 200

    /// One picture. `bgra` points at `height` rows of `stride` bytes. Returns false when the file failed.
    @discardableResult
    public func append(bgra: UnsafePointer<UInt8>, width w: Int, height h: Int, stride: Int, ptsMicros: Int64) -> Bool {
        appendPicture(bgra: bgra, width: w, height: h, stride: stride, ptsMicros: ptsMicros) != .failed
    }

    /// As `append`, saying whether the picture was written, left out (a tolerant file whose encoder is behind) or the file failed.
    public func appendPicture(bgra: UnsafePointer<UInt8>, width w: Int, height h: Int, stride: Int, ptsMicros: Int64) -> AppendResult {
        lock.lock(); defer { lock.unlock() }
        guard failed == nil else { return .failed }
        startIfNeeded()
        lastPTS = ptsMicros
        var waited = 0
        let steps = tolerant ? 0 : maxWaitSteps
        let asked = Date()
        while !input.isReadyForMoreMediaData && waited < steps { Thread.sleep(forTimeInterval: 0.005); waited += 1 }
        if input.isReadyForMoreMediaData { FrameTally.encoders.taken(tolerant ? "sources" : "program", ms: Date().timeIntervalSince(asked) * 1000) }
        else { FrameTally.encoders.dropped(tolerant ? "sources" : "program") }
        if !input.isReadyForMoreMediaData {
            // A writer that has failed is not "behind": say what it says.
            if writer.status == .failed { fail("The video file's writer failed."); return .failed }
            if tolerant {
                skipped += 1; consecutiveSkips += 1
                if consecutiveSkips > skipLimit { fail("The video file's encoder took no picture for five seconds."); return .failed }
                return .skipped
            }
            fail("The video file is not keeping up."); return .failed
        }
        consecutiveSkips = 0
        guard let pool = adaptor.pixelBufferPool else { fail("The video file has no picture memory."); return .failed }
        var pb: CVPixelBuffer?
        guard CVPixelBufferPoolCreatePixelBuffer(nil, pool, &pb) == kCVReturnSuccess, let buf = pb else { fail("Out of memory for a video picture."); return .failed }
        CVPixelBufferLockBaseAddress(buf, [])
        if let dst = CVPixelBufferGetBaseAddress(buf)?.assumingMemoryBound(to: UInt8.self) {
            let dstStride = CVPixelBufferGetBytesPerRow(buf)
            let rows = min(height, h), bytes = min(width, w) * 4
            for y in 0..<rows { memcpy(dst + y * dstStride, bgra + y * stride, bytes) }
        }
        CVPixelBufferUnlockBaseAddress(buf, [])
        guard adaptor.append(buf, withPresentationTime: CMTime(value: ptsMicros, timescale: 1_000_000)) else {
            fail("A video picture could not be written."); return .failed
        }
        count += 1
        return .written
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
        while !audioInput.isReadyForMoreMediaData && waited < maxWaitSteps { Thread.sleep(forTimeInterval: 0.005); waited += 1 }
        guard audioInput.isReadyForMoreMediaData, audioInput.append(buf) else { fail(audioInput.isReadyForMoreMediaData ? "The sound could not be written." : "The sound track is not keeping up."); return false }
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
        if writer.status != .completed { throw MP4Error(message: (Self.describe(writer.error)).map { "The video file could not be finished. " + $0 } ?? "The video file could not be finished.") }
        return count
    }
}

/// Reads a finished .mp4 picture by picture as tightly packed top-down RGBA with times in microseconds, for the
/// editor's re-render. AVAssetReader.
public final class MP4Reader: @unchecked Sendable {
    private let url: URL
    private let asset: AVURLAsset
    private let videoTrack: AVAssetTrack
    private let id = ClipTrace.nextID()
    /// This reader's own serial queue (its calls are made one at a time, at the highest priority). One queue for all readers let a
    /// slow call on one file (the sound's seek, the spare picture decoder) hold up the first picture of another for tens of seconds.
    public let queue = DispatchQueue(label: "snapeye.file-reader", qos: .userInteractive)
    private var reader: AVAssetReader
    private var output: AVAssetReaderTrackOutput
    /// The upright picture size `next` delivers (the stored size with the file's turn applied).
    public let width: Int, height: Int
    /// The file's own turn and mirroring (its track's `preferredTransform`), which `next` undoes: the reader hands out
    /// the pictures as stored, and a phone's portrait video is stored sideways.
    public let orientation: PictureOrientation
    /// Why reading stopped when it was not the end of the file (the AVAssetReader failed). The engine hook turns it into an
    /// error return instead of an "end", so a clip does not quietly freeze or restart.
    public private(set) var failure: String?
    /// The AVAssetReader's status and error, for diagnostics.
    public var debugStatus: String { "status \(reader.status.rawValue)" + (reader.error.map { " error: \($0.localizedDescription)" } ?? "") }
    /// A picture found while seeking accurately, handed out by the next `next(into:)` before reading on.
    private var held: [(pts: Int64, rgba: [UInt8])] = []
    /// After an accurate seek the reader restarts just past the held pictures; anything at or before this is dropped.
    private var skipThrough: Int64?

    public init(url: URL) throws {
        let t0 = CFAbsoluteTimeGetCurrent()
        self.url = url
        let asset = AVURLAsset(url: url)
        guard let track = asset.tracksSync(.video).first else { throw MP4Error(message: "There is no video in that file.") }
        track.loadSync(["naturalSize", "preferredTransform"])
        let orientation = PictureOrientation(track.preferredTransform)
        let upright = orientation.uprightSize(width: Int(abs(track.naturalSize.width).rounded()), height: Int(abs(track.naturalSize.height).rounded()))
        self.asset = asset; self.videoTrack = track
        self.orientation = orientation
        width = upright.width; height = upright.height
        (reader, output) = try Self.makeReader(asset: asset, track: track)
        ClipTrace.log(id, "open", t0, "\(width)x\(height)")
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
        let t0 = CFAbsoluteTimeGetCurrent()
        guard let sample = output.copyNextSampleBuffer(), let pb = CMSampleBufferGetImageBuffer(sample) else {
            if reader.status == .failed { failure = reader.error?.localizedDescription ?? "The video could not be read." }
            ClipTrace.log(id, "next", t0, "none \(debugStatus)")
            return nil
        }
        defer { ClipTrace.log(id, "next", t0, "picture") }
        CVPixelBufferLockBaseAddress(pb, .readOnly); defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        guard let src = CVPixelBufferGetBaseAddress(pb)?.assumingMemoryBound(to: UInt8.self) else { return nil }
        let stride = CVPixelBufferGetBytesPerRow(pb)
        orientation.copyUpright(src: src, srcStride: stride, srcWidth: CVPixelBufferGetWidth(pb), srcHeight: CVPixelBufferGetHeight(pb),
                                into: rgba, dstWidth: width, dstHeight: height)
        let t = CMSampleBufferGetPresentationTimeStamp(sample)
        return Int64((t.seconds * 1_000_000).rounded())
    }

    /// Continue reading pictures from `micros` into the file: the next `next(into:)` returns the first picture at or
    /// after that time (for a clip that is cued or scrubbed). Seeking to 0 is the same as `rewind()`.
    /// With `accurate`, the next picture is the one AT OR JUST BEFORE `micros` (decoding from the keyframe before it and
    /// discarding up to there), the way a clip jumped to a cue point must show; otherwise the first picture at or after.
    public func seek(toMicros micros: Int64, accurate: Bool) throws {
        guard accurate, micros > 0 else { try seek(toMicros: micros); return }
        // Start a short way before the cue: the reader decodes from the keyframe before it by itself, and every picture read
        // here is a bridge call (on a loaded CI simulator ~100 ms each, so a 2 s lead-in took 4 s). A lead-in of a few frames is
        // enough to have a picture at or before the cue.
        try seek(toMicros: max(0, micros - 300_000))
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
        guard !queue.isEmpty else { return }
        // The reader is already positioned just past the last picture read, so it simply carries on after the held ones
        // (no second AVAssetReader: each one costs tens of ms to hundreds under load).
        held = queue
    }

    public func seek(toMicros micros: Int64) throws {
        let t0 = CFAbsoluteTimeGetCurrent()
        held = []
        skipThrough = nil
        failure = nil
        reader.cancelReading()
        (reader, output) = try Self.makeReader(asset: asset, track: videoTrack, from: max(0, micros))
        ClipTrace.log(id, "seek", t0, "to \(micros) us")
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
        let t0 = CFAbsoluteTimeGetCurrent()
        videoTrack.loadSync(["nominalFrameRate"])
        let fps = videoTrack.nominalFrameRate > 0 ? videoTrack.nominalFrameRate : 30
        let (num, den) = (Int((fps * 1000).rounded()), 1000)
        let t = videoTrack.preferredTransform
        let deg = Int((atan2(Double(t.b), Double(t.a)) * 180 / .pi).rounded())
        let info = ClipInfo(durationUs: durationMicros, width: width, height: height, fpsNum: num, fpsDen: den,
                        hasAudio: hasAudioTrack, rotation: ((deg % 360) + 360) % 360)
        ClipTrace.log(id, "info", t0)
        return info
    }

    /// The file's length in microseconds (the longer of its picture and sound tracks).
    public var durationMicros: Int64 {
        asset.loadSync(["duration"])
        return Int64((asset.duration.seconds * 1_000_000).rounded())
    }

    public func rewind() throws {
        let t0 = CFAbsoluteTimeGetCurrent()
        held = []; skipThrough = nil; failure = nil
        reader.cancelReading()
        (reader, output) = try Self.makeReader(asset: asset, track: videoTrack)
        ClipTrace.log(id, "rewind", t0)
    }

    // The sound is read the way the engine pulls it: in short chunks, one after the other. One AVAssetReader stays open and
    // each chunk continues where the last ended; only a jump (a seek, a loop) opens a new one. (A new reader per 50 ms
    // chunk is slow and, under load, was the cause of clip sound dropping out.)
    private var audioReader: AVAssetReader?
    private var audioOutput: AVAssetReaderTrackOutput?
    private var audioNext = -1                   // the absolute frame the next chunk should start at to continue
    private var audioCarry: [Float] = []         // interleaved samples already decoded for frame `audioNext`
    private var audioEnded = false
    private lazy var hasAudioTrack: Bool = !asset.tracksSync(.audio).isEmpty

    private var extFile: ExtAudioFileRef?
    private var extNext = -1, extEnded = false, extFailed = false

    private func restartExt(at frame: Int) -> Bool {
        if let f = extFile { ExtAudioFileDispose(f); extFile = nil }
        extEnded = false
        var f: ExtAudioFileRef?
        guard ExtAudioFileOpenURL(url as CFURL, &f) == noErr, let file = f else { return false }
        var fileFormat = AudioStreamBasicDescription(); var size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        guard ExtAudioFileGetProperty(file, kExtAudioFileProperty_FileDataFormat, &size, &fileFormat) == noErr, fileFormat.mSampleRate > 0 else { ExtAudioFileDispose(file); return false }
        var client = AudioStreamBasicDescription(mSampleRate: 48_000, mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked, mBytesPerPacket: 8, mFramesPerPacket: 1, mBytesPerFrame: 8,
            mChannelsPerFrame: 2, mBitsPerChannel: 32, mReserved: 0)
        guard ExtAudioFileSetProperty(file, kExtAudioFileProperty_ClientDataFormat, UInt32(MemoryLayout<AudioStreamBasicDescription>.size), &client) == noErr else { ExtAudioFileDispose(file); return false }
        if frame > 0 {   // seek positions are in the file's own sample rate
            let fileFrame = Int64((Double(frame) * fileFormat.mSampleRate / 48_000).rounded())
            guard ExtAudioFileSeek(file, fileFrame) == noErr else { ExtAudioFileDispose(file); return false }
        }
        extFile = file; extNext = frame
        return true
    }

    deinit { if let f = extFile { ExtAudioFileDispose(f) } }

    private func restartAudio(at frame: Int) -> Bool {
        audioReader?.cancelReading(); audioReader = nil; audioOutput = nil; audioCarry = []; audioEnded = false
        guard let track = asset.tracksSync(.audio).first, let r = try? AVAssetReader(asset: asset) else { return false }
        let o = AVAssetReaderTrackOutput(track: track, outputSettings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true,
            AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsNonInterleaved: false, AVSampleRateKey: 48_000, AVNumberOfChannelsKey: 2,
        ])
        r.timeRange = CMTimeRange(start: CMTime(value: Int64(frame), timescale: 48_000), duration: .positiveInfinity)
        guard r.canAdd(o) else { return false }
        r.add(o)
        guard r.startReading() else { ClipTrace.log(id, "audio-start-failed", CFAbsoluteTimeGetCurrent(), r.error?.localizedDescription ?? ""); return false }
        audioReader = r; audioOutput = o; audioNext = frame
        return true
    }

    /// The file's sound as interleaved stereo Float at 48 kHz: `frames` sample frames starting `atMicros` into the file
    /// into `out` (zero-filled first, so a short or missing track leaves silence). Returns the number of sample frames
    /// that are real sound: 0 when the file has no sound track or the chunk is past its end. AVAssetReader hides the AAC
    /// encoder delay, so the times are the file's own.
    public func readAudio(atMicros: Int64, frames: Int, into out: UnsafeMutablePointer<Float>) -> Int {
        memset(out, 0, frames * 2 * MemoryLayout<Float>.size)
        guard frames > 0, hasAudioTrack else { return 0 }
        let start = Int((Double(atMicros) * 48_000 / 1_000_000).rounded())
        // The file is decoded with ExtAudioFile (AudioConverter, no audio device): AVAssetReader's decoded sound goes through an
        // offline AudioQueue mixer whose lock a machine without audio hardware (a CI virtual machine) can hold for ever, which hung
        // the first sound of every clip there. AVAssetReader stays as the fallback for files ExtAudioFile cannot open.
        if !extFailed {
            if extFile == nil || start != extNext {
                if !restartExt(at: start) { extFailed = true; return readAudio(atMicros: atMicros, frames: frames, into: out) }
            } else if extEnded { extNext = start + frames; return 0 }
            var filled = 0
            while filled < frames {
                var n = UInt32(frames - filled)
                var list = AudioBufferList(mNumberBuffers: 1, mBuffers: AudioBuffer(mNumberChannels: 2, mDataByteSize: n * 8, mData: UnsafeMutableRawPointer(out + filled * 2)))
                guard ExtAudioFileRead(extFile!, &n, &list) == noErr, n > 0 else { extEnded = true; break }
                filled += Int(n)
            }
            extNext = start + frames
            return filled
        }
        if audioReader == nil || start != audioNext {
            guard restartAudio(at: start) else { return 0 }
        } else if audioEnded && audioCarry.isEmpty { audioNext = start + frames; return 0 }
        var filled = 0, real = 0
        // Whatever was left over from the last sample buffer comes first.
        if !audioCarry.isEmpty {
            let n = min(frames, audioCarry.count / 2)
            audioCarry.withUnsafeBufferPointer { memcpy(out, $0.baseAddress!, n * 2 * 4) }
            audioCarry.removeFirst(n * 2); filled = n; real = n
        }
        while filled < frames, let o = audioOutput, let sb = o.copyNextSampleBuffer() {
            guard let block = CMSampleBufferGetDataBuffer(sb) else { continue }
            var count = CMSampleBufferGetNumSamples(sb)
            let bufStart = Int((CMSampleBufferGetPresentationTimeStamp(sb).seconds * 48_000).rounded())
            let cursor = start + filled
            var skip = 0
            if bufStart < cursor { skip = cursor - bufStart }
            else if bufStart > cursor {                       // a gap in the file: silence up to where the sound resumes
                let gap = min(bufStart - cursor, frames - filled); filled += gap; real += gap
                if filled >= frames { audioCarry = []; /* the buffer is dropped: gaps are rare and short */ break }
            }
            count -= skip
            guard count > 0 else { continue }
            var length = 0; var ptr: UnsafeMutablePointer<CChar>?
            guard CMBlockBufferGetDataPointer(block, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &length, dataPointerOut: &ptr) == kCMBlockBufferNoErr, let base = ptr else { continue }
            count = min(count, length / 8 - skip)
            guard count > 0 else { continue }
            let src = UnsafeRawPointer(base).assumingMemoryBound(to: Float.self) + skip * 2
            let take = min(count, frames - filled)
            memcpy(out + filled * 2, src, take * 2 * 4)
            filled += take; real += take
            if take < count { audioCarry = Array(UnsafeBufferPointer(start: src + take * 2, count: (count - take) * 2)) }
        }
        if filled < frames { audioEnded = true }
        audioNext = start + frames
        return real
    }
}

/// Blocking readers for the engine's synchronous file hooks and for tests. They use AVFoundation's callback API with a
/// semaphore, NOT Swift concurrency: the engine calls the reader from several of its own threads at once (it opens the same
/// file four times to prime its decoders), and waiting on the cooperative task pool from those threads stalled them for
/// seconds whenever the pool was busy.
extension AVAssetTrack {
    public var durationSecondsSync: Double {
        loadSync(["timeRange"]); return timeRange.duration.seconds
    }
    /// Wait for these keys to load (a no-op when they already have).
    func loadSync(_ keys: [String]) {
        let done = DispatchSemaphore(value: 0)
        loadValuesAsynchronously(forKeys: keys) { done.signal() }
        done.wait()
    }
}

extension AVAsset {
    public func tracksSync(_ type: AVMediaType) -> [AVAssetTrack] {
        let done = DispatchSemaphore(value: 0)
        var result: [AVAssetTrack] = []
        loadTracks(withMediaType: type) { tracks, _ in result = tracks ?? []; done.signal() }
        done.wait()
        return result
    }
    func loadSync(_ keys: [String]) {
        let done = DispatchSemaphore(value: 0)
        loadValuesAsynchronously(forKeys: keys) { done.signal() }
        done.wait()
    }
}

/// Timing and status of the reader's calls, for finding stalls: set SNAPEYE_CLIP_TRACE=1 (stderr) or assign `trace`.
public enum ClipTrace {
    public nonisolated(unsafe) static var sink: ((String) -> Void)? = ProcessInfo.processInfo.environment["SNAPEYE_CLIP_TRACE"] != nil
        ? { FileHandle.standardError.write(Data(($0 + "\n").utf8)) } : nil
    static let origin = CFAbsoluteTimeGetCurrent()
    static func log(_ id: Int, _ op: String, _ t0: CFAbsoluteTime, _ extra: String = "") {
        guard let sink else { return }
        let now = CFAbsoluteTimeGetCurrent()
        sink(String(format: "[CLIPTRACE %.3f reader#%d thread %@ %@ took %.1f ms %@]", now - origin, id, Thread.isMainThread ? "main" : "\(pthread_mach_thread_np(pthread_self()))", op, (now - t0) * 1000, extra))
    }
    nonisolated(unsafe) static var counter = 0
    static func nextID() -> Int { counter += 1; return counter }
}

/// What each open writer last said about itself, by the handle the engine holds, so the engine can put the writer's own words in
/// a recording's problem text after a call returns -1 (and after `finish`, when the writer is already gone). Without it every
/// failure reads "(-1)" and nothing says which of the writer's several reasons it was.
public enum MP4WriterReasons {
    nonisolated(unsafe) private static var live: [UInt: MP4Writer] = [:]
    nonisolated(unsafe) private static var last: [UInt: String] = [:]
    private static let lock = NSLock()

    /// Tolerant (a source's own file, which skips a picture when behind) unless the file is the program's.
    public static func isTolerant(fileName: String) -> Bool { !fileName.hasPrefix("program") }

    public static func opened(_ writer: MP4Writer, handle: UnsafeMutableRawPointer) {
        lock.lock(); live[UInt(bitPattern: handle)] = writer; lock.unlock()
    }
    /// The file was closed: its last words (the failure, or why finishing failed) are kept for the call that asks next.
    public static func closed(handle: UnsafeMutableRawPointer, words: String?) {
        lock.lock(); live[UInt(bitPattern: handle)] = nil
        if let words, !words.isEmpty { last[UInt(bitPattern: handle)] = words }
        if last.count > 64 { last.removeValue(forKey: last.keys.first!) }
        lock.unlock()
    }
    /// The writer's own words, or "" for none.
    public static func reason(handle: UnsafeMutableRawPointer) -> String {
        lock.lock(); defer { lock.unlock() }
        let key = UInt(bitPattern: handle)
        if let w = live[key] { return w.failureMessage ?? "" }
        return last.removeValue(forKey: key) ?? ""
    }
}
