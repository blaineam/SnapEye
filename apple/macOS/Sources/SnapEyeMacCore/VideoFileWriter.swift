import Foundation
import AVFoundation
import CoreMedia
import VideoToolbox

public struct VideoFileOptions {
    public var width, height, fps: Int
    public var hevc: Bool
    /// 0, 1 (mixed) or 2 (system + microphone on separate tracks).
    public var audioTracks: Int
    public var bitrate: Int?
    /// Live capture drops a frame when the encoder is behind; offline use (tests, transcodes) waits instead.
    public var realTime = true
    public init(width: Int, height: Int, fps: Int = 60, hevc: Bool = true, audioTracks: Int = 1, bitrate: Int? = nil, realTime: Bool = true) {
        self.realTime = realTime
        self.width = width; self.height = height; self.fps = fps; self.hevc = hevc; self.audioTracks = audioTracks; self.bitrate = bitrate
    }
}

/// MP4/MOV writer over AVAssetWriter (hardware H.264/HEVC through VideoToolbox). Frames and audio
/// buffers carry their own timestamps; the first video frame defines t = 0 for every track, which
/// is what keeps A/V in sync when audio starts a little earlier or later.
public final class VideoFileWriter {
    private let writer: AVAssetWriter
    private let video: AVAssetWriterInput
    private let adaptor: AVAssetWriterInputPixelBufferAdaptor
    private let audio: [AVAssetWriterInput]
    private var origin: CMTime?
    private let lock = NSLock()
    private let realTime: Bool
    public private(set) var droppedVideoFrames = 0

    public init(url: URL, options o: VideoFileOptions) throws {
        try? FileManager.default.removeItem(at: url)
        realTime = o.realTime
        writer = try AVAssetWriter(outputURL: url, fileType: url.pathExtension.lowercased() == "mov" ? .mov : .mp4)
        var vs: [String: Any] = [
            AVVideoCodecKey: o.hevc ? AVVideoCodecType.hevc : AVVideoCodecType.h264,
            AVVideoWidthKey: o.width, AVVideoHeightKey: o.height,
        ]
        let bitrate = o.bitrate ?? max(2_000_000, o.width * o.height * o.fps / 8)
        vs[AVVideoCompressionPropertiesKey] = [AVVideoAverageBitRateKey: bitrate, AVVideoExpectedSourceFrameRateKey: o.fps]
        video = AVAssetWriterInput(mediaType: .video, outputSettings: vs)
        video.expectsMediaDataInRealTime = true
        adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: video, sourcePixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: o.width, kCVPixelBufferHeightKey as String: o.height,
        ])
        writer.add(video)
        var a: [AVAssetWriterInput] = []
        for _ in 0..<max(0, min(o.audioTracks, 2)) {
            let i = AVAssetWriterInput(mediaType: .audio, outputSettings: [
                AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 48_000, AVNumberOfChannelsKey: 2, AVEncoderBitRateKey: 192_000,
            ])
            i.expectsMediaDataInRealTime = true
            writer.add(i); a.append(i)
        }
        audio = a
        guard writer.startWriting() else { throw writer.error ?? CaptureError.failed("startWriting") }
    }

    public func appendVideo(_ pixels: CVPixelBuffer, at pts: CMTime) {
        lock.lock(); defer { lock.unlock() }
        if origin == nil { origin = pts; writer.startSession(atSourceTime: .zero) }
        if !realTime { waitReady(video, seconds: 5) }
        guard video.isReadyForMoreMediaData, let o = origin else { droppedVideoFrames += 1; return }
        _ = adaptor.append(pixels, withPresentationTime: CMTimeSubtract(pts, o))
    }

    /// Audio before the first video frame is dropped (it would sit before t = 0).
    public func appendAudio(track: Int, _ sample: CMSampleBuffer) {
        lock.lock(); defer { lock.unlock() }
        guard let o = origin, track < audio.count else { return }
        if !realTime { waitReady(audio[track], seconds: 0.2) }
        guard audio[track].isReadyForMoreMediaData else { return }
        let pts = CMSampleBufferGetPresentationTimeStamp(sample)
        guard pts >= o else { return }
        var timing = CMSampleTimingInfo(duration: CMSampleBufferGetDuration(sample),
                                        presentationTimeStamp: CMTimeSubtract(pts, o), decodeTimeStamp: .invalid)
        var shifted: CMSampleBuffer?
        CMSampleBufferCreateCopyWithNewTiming(allocator: nil, sampleBuffer: sample, sampleTimingEntryCount: 1,
                                              sampleTimingArray: &timing, sampleBufferOut: &shifted)
        if let s = shifted { _ = audio[track].append(s) }
    }

    /// Bounded wait, so offline use can never deadlock on interleaving.
    private func waitReady(_ i: AVAssetWriterInput, seconds: Double) {
        let end = Date().addingTimeInterval(seconds)
        while !i.isReadyForMoreMediaData && Date() < end { Thread.sleep(forTimeInterval: 0.001) }
    }

    private func closeInputs(_ end: CMTime?) {
        lock.lock(); defer { lock.unlock() }
        video.markAsFinished(); audio.forEach { $0.markAsFinished() }
        if let e = end, let o = origin { writer.endSession(atSourceTime: CMTimeSubtract(e, o)) }
    }

    public func finish(endingAt end: CMTime? = nil) async throws {
        closeInputs(end)
        await writer.finishWriting()
        if writer.status != .completed { throw writer.error ?? CaptureError.failed("finishWriting") }
    }
}
