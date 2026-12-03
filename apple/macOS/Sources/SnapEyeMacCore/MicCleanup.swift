import Foundation
import AVFoundation
import CoreMedia
#if HAVE_SNAPEYE_CLEAN
import CSnapEyeClean
#endif

/// Quick-mode microphone clean-up: the same self-tuning engine Studio uses (hum removal, noise
/// reduction, a gentle gate and a leveller), written in Rust and linked as a static library.
/// Where the library was not built, `isAvailable` is false and nothing is changed.
public final class MicCleanup {
    #if HAVE_SNAPEYE_CLEAN
    public static let isAvailable = true
    /// Frames the cleaned sound is late by.
    public static let latencyFrames = Int(snapeye_micclean_latency())
    private var handle: OpaquePointer?
    #else
    public static let isAvailable = false
    public static let latencyFrames = 0
    #endif
    private let normalizer = AudioNormalizer()
    private var seenFrames = 0

    public init?() {
        #if HAVE_SNAPEYE_CLEAN
        guard let h = snapeye_micclean_new() else { return nil }
        handle = h
        #else
        return nil
        #endif
    }

    deinit {
        #if HAVE_SNAPEYE_CLEAN
        if let h = handle { snapeye_micclean_free(h) }
        #endif
    }

    /// Clean interleaved 48 kHz stereo in place; the result is `latencyFrames` late.
    public func clean(_ samples: inout [Float]) {
        #if HAVE_SNAPEYE_CLEAN
        guard let h = handle, !samples.isEmpty else { return }
        let frames = samples.count / 2
        samples.withUnsafeMutableBufferPointer { snapeye_micclean_process(h, $0.baseAddress, frames) }
        #endif
    }

    /// Clean one microphone buffer. The result starts earlier by the latency, so it lines up with the
    /// picture and the other sound; the first `latencyFrames` frames (the clean-up's silence before
    /// the first sound reaches it) are dropped, which keeps the length and the alignment.
    public func clean(_ sb: CMSampleBuffer) -> CMSampleBuffer? {
        var s = normalizer.samples(sb)
        guard !s.isEmpty else { return nil }
        let frames = s.count / 2
        clean(&s)
        let late = Self.latencyFrames
        let pts = CMSampleBufferGetPresentationTimeStamp(sb)
        defer { seenFrames += frames }
        let drop = max(0, min(frames, late - seenFrames))
        if drop >= frames { return nil }
        let kept = drop == 0 ? s : Array(s[(drop * 2)...])
        let start = pts + CMTime(value: CMTimeValue(drop - late), timescale: 48_000)
        return MediaSynth.audioBuffer(interleaved: kept, start: start)
    }
}
