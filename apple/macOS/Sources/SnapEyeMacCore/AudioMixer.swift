import Foundation
import AVFoundation
import CoreMedia

/// One source's audio placed on the recording timeline: gaps become silence, overlap is dropped,
/// jitter under 10 ms is ignored. Port of `snapeye-core::audio::Timeline` (positions in frames at 48 kHz).
public struct AudioTimeline {
    public static let rate = 48_000, channels = 2
    static let jitter = 480, maxBacklog = 12_000
    private var queue: [Float] = []
    private var head = 0
    public private(set) var emitted = 0
    public private(set) var silenceInserted = 0, framesSkipped = 0
    public init() {}

    private var queuedFrames: Int { (queue.count - head) / Self.channels }

    public mutating func push(pos: Int, _ samples: [Float]) {
        let frames = samples.count / Self.channels
        var end = emitted + queuedFrames
        if pos > end + Self.jitter {
            let gap = pos - end
            queue.append(contentsOf: [Float](repeating: 0, count: gap * Self.channels)); silenceInserted += gap
        }
        end = emitted + queuedFrames
        let skip = pos < end - Self.jitter ? min(end - pos, frames) : 0
        framesSkipped += skip
        queue.append(contentsOf: samples[(skip * Self.channels)...])
    }

    public mutating func take(until: Int) -> [Float] {
        let need = until - emitted
        if need <= 0 { return [] }
        let have = min(queuedFrames, need)
        var out = Array(queue[head..<(head + have * Self.channels)])
        head += have * Self.channels
        if have < need { out.append(contentsOf: [Float](repeating: 0, count: (need - have) * Self.channels)); silenceInserted += need - have }
        emitted = until
        let backlog = queuedFrames
        if backlog > Self.maxBacklog { let drop = backlog - Self.maxBacklog / 2; head += drop * Self.channels; framesSkipped += drop }
        if head > 1 << 20 { queue.removeFirst(head); head = 0 }
        return out
    }
}

/// Converts any audio sample buffer (planar or interleaved, any rate) to interleaved 48 kHz stereo floats.
public final class AudioNormalizer {
    private var converter: AVAudioConverter?
    private var inFormat: AVAudioFormat?
    static let out = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 2, interleaved: true)!
    public init() {}

    public func samples(_ sb: CMSampleBuffer) -> [Float] {
        guard let fd = CMSampleBufferGetFormatDescription(sb), let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(fd) else { return [] }
        let n = CMSampleBufferGetNumSamples(sb)
        var d = asbd.pointee
        guard n > 0, let f = AVAudioFormat(streamDescription: &d), let inBuf = AVAudioPCMBuffer(pcmFormat: f, frameCapacity: AVAudioFrameCount(n)) else { return [] }
        inBuf.frameLength = AVAudioFrameCount(n)
        guard CMSampleBufferCopyPCMDataIntoAudioBufferList(sb, at: 0, frameCount: Int32(n), into: inBuf.mutableAudioBufferList) == noErr else { return [] }
        if converter == nil || inFormat != f { converter = AVAudioConverter(from: f, to: Self.out); inFormat = f }
        guard let c = converter else { return [] }
        let cap = AVAudioFrameCount(Double(n) * 48_000 / f.sampleRate) + 64
        guard let outBuf = AVAudioPCMBuffer(pcmFormat: Self.out, frameCapacity: cap) else { return [] }
        var fed = false
        var err: NSError?
        c.convert(to: outBuf, error: &err) { _, status in
            if fed { status.pointee = .noDataNow; return nil }
            fed = true; status.pointee = .haveData; return inBuf
        }
        guard err == nil, let p = outBuf.floatChannelData?[0] else { return [] }
        return Array(UnsafeBufferPointer(start: p, count: Int(outBuf.frameLength) * 2))
    }
}

/// Mixes several sources into the single audio track of a recording. The video clock drives it:
/// every video frame asks for audio up to that moment, so audio and video cannot drift apart.
public final class AudioMixer {
    private var lines: [AudioTimeline]
    private let norm: [AudioNormalizer]
    private var origin: CMTime?
    private let lock = NSLock()
    public init(sources: Int) { lines = Array(repeating: AudioTimeline(), count: sources); norm = (0..<sources).map { _ in AudioNormalizer() } }

    public func add(source: Int, _ sb: CMSampleBuffer) {
        let s = norm[source].samples(sb)
        lock.lock(); defer { lock.unlock() }
        guard let o = origin, !s.isEmpty else { return }
        let pos = Int(((CMSampleBufferGetPresentationTimeStamp(sb) - o).seconds * 48_000).rounded())
        if pos + s.count / 2 < 0 { return }
        lines[source].push(pos: max(pos, 0), pos < 0 ? Array(s[(-pos * 2)...]) : s)
    }

    /// Returns the mixed audio from the last call up to `videoTime` as a sample buffer, or nil if there is none yet.
    public func pump(videoTime: CMTime) -> CMSampleBuffer? {
        lock.lock(); defer { lock.unlock() }
        if origin == nil { origin = videoTime; return nil }
        let until = Int(((videoTime - origin!).seconds * 48_000).rounded())
        let start = lines[0].emitted
        guard until - start >= 480 else { return nil }
        let parts = lines.indices.map { lines[$0].take(until: until) }
        let mixed = parts.dropFirst().reduce(parts[0]) { AudioMath.mix($0, $1) }
        return MediaSynth.audioBuffer(interleaved: mixed, start: origin! + CMTime(value: CMTimeValue(start), timescale: 48_000))
    }
}
