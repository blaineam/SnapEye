import Foundation
import AVFoundation
import CoreMedia
import ImageIO
#if canImport(ReplayKit)
import ReplayKit
#endif

/// Writes a screen recording straight to a .mov: H.264 video, plus app sound and microphone as two
/// separate AAC tracks. Nothing is buffered here (sample buffers go to the writer as they arrive), so
/// it fits in a ReplayKit broadcast extension's ~50 MB. Used by the extension and tested in CI with
/// synthetic frames, because ReplayKit itself cannot run on a CI runner.
public final class RecordingWriter {
    public enum Track { case video, appAudio, microphone }

    private let url: URL
    private var writer: AVAssetWriter?
    private var video: AVAssetWriterInput?
    private var appAudio: AVAssetWriterInput?
    private var mic: AVAssetWriterInput?
    public private(set) var started = false
    public private(set) var framesWritten = 0
    public private(set) var framesDropped = 0

    public init(url: URL) { self.url = url }

    /// The first video buffer decides the size and starts the file; audio before it is dropped.
    @discardableResult
    public func append(_ buffer: CMSampleBuffer, as track: Track) -> Bool {
        guard CMSampleBufferDataIsReady(buffer) else { return false }
        if !started {
            guard track == .video, start(first: buffer) else { return false }
        }
        guard writer?.status == .writing else { return false }
        let input: AVAssetWriterInput?
        switch track { case .video: input = video; case .appAudio: input = appAudio; case .microphone: input = mic }
        guard let input, input.isReadyForMoreMediaData else {
            if track == .video { framesDropped += 1 }
            return false
        }
        let ok = input.append(buffer)
        if ok && track == .video { framesWritten += 1 }
        return ok
    }

    private func start(first: CMSampleBuffer) -> Bool {
        guard let desc = CMSampleBufferGetFormatDescription(first),
              let w = try? AVAssetWriter(outputURL: url, fileType: .mov) else { return false }
        let dims = CMVideoFormatDescriptionGetDimensions(desc)
        let v = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264,
            AVVideoWidthKey: Int(dims.width), AVVideoHeightKey: Int(dims.height),
            AVVideoCompressionPropertiesKey: [
                AVVideoAverageBitRateKey: Int(dims.width) * Int(dims.height) * 4,
                AVVideoExpectedSourceFrameRateKey: 60,
                AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
            ],
        ])
        let audio: [String: Any] = [AVFormatIDKey: kAudioFormatMPEG4AAC, AVNumberOfChannelsKey: 1,
                                    AVSampleRateKey: 44_100, AVEncoderBitRateKey: 96_000]
        let a = AVAssetWriterInput(mediaType: .audio, outputSettings: audio)
        let m = AVAssetWriterInput(mediaType: .audio, outputSettings: audio)
        // A broadcast always hands over pictures in the screen's upright (portrait) pixels and says on each one how the
        // device was held. Without this a recording made with the phone on its side plays turned on its side.
        v.transform = Self.transform(for: Self.orientation(of: first), width: Int(dims.width), height: Int(dims.height))
        for i in [v, a, m] { i.expectsMediaDataInRealTime = true; if w.canAdd(i) { w.add(i) } }
        guard w.startWriting() else { return false }
        w.startSession(atSourceTime: CMSampleBufferGetPresentationTimeStamp(first))
        writer = w; video = v; appAudio = a; mic = m; started = true
        return true
    }

    /// The name under which the system attaches the picture's orientation to each broadcast buffer.
    public static var orientationKey: String {
        #if canImport(ReplayKit)
        return RPVideoSampleOrientationKey
        #else
        return "RPSampleBufferVideoOrientation"
        #endif
    }

    /// How the picture in `buffer` is to be turned to be seen upright; `.up` when the buffer does not say.
    public static func orientation(of buffer: CMSampleBuffer) -> CGImagePropertyOrientation {
        guard let n = CMGetAttachment(buffer, key: orientationKey as CFString, attachmentModeOut: nil) as? NSNumber,
              let o = CGImagePropertyOrientation(rawValue: n.uint32Value) else { return .up }
        return o
    }

    /// The track transform that shows a `width` x `height` picture upright: a quarter turn clockwise for `.right`, counter-
    /// clockwise for `.left`, a half turn for `.down` (the mirrored kinds turn like their plain ones). One orientation per
    /// file: a turn of the device during a recording is not followed.
    public static func transform(for orientation: CGImagePropertyOrientation, width: Int, height: Int) -> CGAffineTransform {
        let w = CGFloat(width), h = CGFloat(height)
        switch orientation {
        case .right, .rightMirrored: return CGAffineTransform(a: 0, b: 1, c: -1, d: 0, tx: h, ty: 0)
        case .left, .leftMirrored: return CGAffineTransform(a: 0, b: -1, c: 1, d: 0, tx: 0, ty: w)
        case .down, .downMirrored: return CGAffineTransform(a: -1, b: 0, c: 0, d: -1, tx: w, ty: h)
        default: return .identity
        }
    }

    /// Finishes the file. Returns false (and removes it) if nothing usable was written.
    public func finish(timeout: TimeInterval = 20) -> Bool {
        guard let writer, started else { return false }
        video?.markAsFinished(); appAudio?.markAsFinished(); mic?.markAsFinished()
        let done = DispatchSemaphore(value: 0)
        writer.finishWriting { done.signal() }
        _ = done.wait(timeout: .now() + timeout)
        if writer.status == .completed { return true }
        try? FileManager.default.removeItem(at: url)
        return false
    }
}
