import Foundation
import Speech
import AVFoundation

/// Apple's on-device speech recogniser, for the autopilot (shared by the iOS and macOS apps). Apple's stores forbid downloading code at run time, so
/// iOS uses the system recogniser (no audio leaves the device: `requiresOnDeviceRecognition`) and sends the engine
/// words, not sound.
///
/// Nothing here asks the system anything on the main thread. Whether the recogniser can work on this device is a question
/// to a system service (the framework starts its recognition service to look for the language model and waits for it), and
/// a service that is slow to start kept the main thread waiting: about a second on every Studio start, and three to four
/// minutes on a CI simulator. The recogniser is made and asked on a background queue (`OffMain`); the answer comes back to
/// the main thread when it is there.
@MainActor
public final class OnDeviceSpeech {
    public enum Availability: Equatable, Sendable { case ready, notAuthorised, noOnDeviceModel, unsupported }

    /// What the system answered: the recogniser (kept, so it is made once) and whether it can be used.
    public struct Answer: @unchecked Sendable {
        public var recogniser: SFSpeechRecognizer?
        public var availability: Availability
        public init(recogniser: SFSpeechRecognizer?, availability: Availability) { self.recogniser = recogniser; self.availability = availability }
    }
    /// Asks the system; given the recogniser made earlier, if any. Never called on the main thread. Tests put their own here.
    public typealias Probe = @Sendable (SFSpeechRecognizer?) -> Answer

    /// The real question: make the recogniser for the person's language (English if there is none), then read the
    /// permission and whether the on-device model is there. These calls can wait for a system service.
    public nonisolated static let systemProbe: Probe = { existing in
        guard let r = existing ?? SFSpeechRecognizer(locale: Locale.current) ?? SFSpeechRecognizer(locale: Locale(identifier: "en-US")) else {
            return Answer(recogniser: nil, availability: .unsupported)
        }
        let permission = SFSpeechRecognizer.authorizationStatus()
        if permission == .denied || permission == .restricted { return Answer(recogniser: r, availability: .notAuthorised) }
        return Answer(recogniser: r, availability: r.supportsOnDeviceRecognition ? .ready : .noOnDeviceModel)
    }

    private let probe: Probe
    private let lane: OffMain
    private var recogniser: SFSpeechRecognizer?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var running = false
    /// Word times are milliseconds since this moment, which should be when the engine's show clock started.
    public var clockStart = Date()
    private var origin: Date { clockStart }

    /// Making this asks the system nothing: the recogniser is made by the first `availability()`, off the main thread.
    public init(probe: @escaping Probe = OnDeviceSpeech.systemProbe, lane: OffMain = OffMain("speech")) {
        self.probe = probe; self.lane = lane
    }
    /// Receives the words the system heard; set by the owner.
    public var onWords: (([SpokenWord]) -> Void)?

    /// The last answer of `availability()`; nil until the system has answered once.
    public private(set) var known: Availability?
    /// True from `start()` until `stop()` (or until the system says it cannot listen).
    public var isListening: Bool { running }

    /// Whether the system's recogniser can be used now. The system is asked on a background queue; the main thread does not wait.
    public func availability() async -> Availability {
        let held = Answer(recogniser: recogniser, availability: known ?? .unsupported), probe = probe
        let answer = await lane.run { probe(held.recogniser) }
        if let r = answer.recogniser { recogniser = r }
        known = answer.availability
        return answer.availability
    }

    public func requestAccess() async -> Bool {
        await withCheckedContinuation { c in SFSpeechRecognizer.requestAuthorization { c.resume(returning: $0 == .authorized) } }
    }

    /// Starts listening once the system says the recogniser is ready (asked off the main thread); a `stop()` in between wins.
    public func start() {
        guard !running else { return }
        running = true
        Task { @MainActor [weak self] in
            guard let self else { return }
            let answer = await self.availability()
            guard self.running, self.task == nil else { return }
            if answer == .ready { self.begin() } else { self.running = false }
        }
    }

    public func stop() {
        running = false
        task?.cancel(); request?.endAudio(); task = nil; request = nil
    }

    /// Audio from the microphone tap.
    public func append(_ buffer: AVAudioPCMBuffer) { request?.append(buffer) }

    private func begin() {
        guard running, let recogniser else { return }
        let req = SFSpeechAudioBufferRecognitionRequest()
        req.requiresOnDeviceRecognition = true
        req.shouldReportPartialResults = true
        req.addsPunctuation = false
        request = req
        let start = Date().timeIntervalSince(origin)
        task = recogniser.recognitionTask(with: req) { [weak self] result, error in
            Task { @MainActor in
                guard let self, self.running else { return }
                if let result {
                    let words = Self.words(from: result, offsetMs: Int(start * 1000))
                    if !words.isEmpty { self.onWords?(words) }
                    if result.isFinal { self.begin() }
                } else if error != nil {
                    self.begin()   // the system ends a request after about a minute; start the next one
                }
            }
        }
    }

    public nonisolated static func words(from result: SFSpeechRecognitionResult, offsetMs: Int) -> [SpokenWord] {
        result.bestTranscription.segments.map { seg in
            let s = offsetMs + Int(seg.timestamp * 1000)
            return SpokenWord(text: seg.substring.lowercased(), startMs: s, endMs: s + Int(seg.duration * 1000),
                              confidence: Double(seg.confidence), final: result.isFinal)
        }
    }
}
