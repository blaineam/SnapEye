import Foundation
import Speech
import AVFoundation
import CoreMedia

/// Live captions from the microphone with Apple's on-device recogniser. Words become cues with the
/// shared rules (`Captions`), the latest partial text drives a floating caption, and on stop the
/// `.srt` and `.vtt` files are written beside the recording. Needs Speech Recognition permission and a
/// microphone, so it is exercised on a real Mac; the cue and file logic is covered by `CaptionsTests`.
public final class LiveCaptioner {
    private let recognizer: SFSpeechRecognizer?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private let norm = AudioNormalizer()
    private var words: [SpokenWord] = []
    private var origin: CMTime?
    private let lock = NSLock()
    /// Called on any thread with the text to show right now.
    public var onCaption: ((String) -> Void)?

    public init(locale: Locale = .current) { recognizer = SFSpeechRecognizer(locale: locale) }

    public static func requestAuthorization() async -> Bool {
        await withCheckedContinuation { k in SFSpeechRecognizer.requestAuthorization { k.resume(returning: $0 == .authorized) } }
    }

    public var available: Bool { recognizer?.isAvailable == true && SFSpeechRecognizer.authorizationStatus() == .authorized }

    public func start(origin: CMTime) {
        // On-device only: a language without an on-device model gets no captions, never a server round trip (the privacy text says it runs on the Mac).
        guard let r = recognizer, r.isAvailable, r.supportsOnDeviceRecognition else { return }
        self.origin = origin
        let req = SFSpeechAudioBufferRecognitionRequest()
        req.shouldReportPartialResults = true
        req.requiresOnDeviceRecognition = true
        request = req
        task = r.recognitionTask(with: req) { [weak self] result, _ in
            guard let self, let result else { return }
            self.onCaption?(String(result.bestTranscription.formattedString.suffix(84)))
            if result.isFinal { self.collect(result.bestTranscription) }
        }
    }

    /// Feed microphone buffers (any format).
    public func append(_ sb: CMSampleBuffer) {
        guard let request else { return }
        let s = norm.samples(sb)
        guard !s.isEmpty, let fmt = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 2, interleaved: true),
              let buf = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: AVAudioFrameCount(s.count / 2)) else { return }
        buf.frameLength = AVAudioFrameCount(s.count / 2)
        s.withUnsafeBufferPointer { buf.floatChannelData![0].update(from: $0.baseAddress!, count: s.count) }
        request.append(buf)
    }

    private func collect(_ t: SFTranscription) {
        lock.lock(); defer { lock.unlock() }
        // Segment timestamps count from the start of the recognition request: the recording's own clock.
        words += t.segments.map { SpokenWord($0.substring, Int($0.timestamp * 1e6), Int(($0.timestamp + $0.duration) * 1e6)) }
    }

    /// Ends recognition (the recogniser delivers its final result) and writes the sidecar files.
    @discardableResult
    public func finish(beside recording: URL) async -> (vtt: URL, srt: URL)? {
        request?.endAudio()
        try? await Task.sleep(nanoseconds: 1_500_000_000)   // the final result arrives shortly after endAudio
        task?.cancel(); request = nil; task = nil
        lock.lock(); let w = words; lock.unlock()
        guard !w.isEmpty else { return nil }
        return try? Captions.writeSidecars(beside: recording, cues: Captions.cues(from: w))
    }
}
