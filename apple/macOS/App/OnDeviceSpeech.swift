import Foundation
import Speech
import AVFoundation
import SnapEyeKit

/// Apple's on-device speech recogniser, for the autopilot. Apple's stores forbid downloading code at run time, so
/// iOS uses the system recogniser (no audio leaves the device: `requiresOnDeviceRecognition`) and sends the engine
/// words, not sound.
@MainActor
final class OnDeviceSpeech {
    enum Availability: Equatable { case ready, notAuthorised, noOnDeviceModel, unsupported }

    private let recogniser = SFSpeechRecognizer(locale: Locale.current) ?? SFSpeechRecognizer(locale: Locale(identifier: "en-US"))
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var running = false
    /// Word times are milliseconds since this moment, which should be when the engine's show clock started.
    var clockStart = Date()
    private var origin: Date { clockStart }
    /// Receives the words the system heard; set by the owner.
    var onWords: (([SpokenWord]) -> Void)?

    var availability: Availability {
        guard let r = recogniser else { return .unsupported }
        if SFSpeechRecognizer.authorizationStatus() == .denied || SFSpeechRecognizer.authorizationStatus() == .restricted { return .notAuthorised }
        return r.supportsOnDeviceRecognition ? .ready : .noOnDeviceModel
    }

    func requestAccess() async -> Bool {
        await withCheckedContinuation { c in SFSpeechRecognizer.requestAuthorization { c.resume(returning: $0 == .authorized) } }
    }

    func start() {
        guard !running, availability == .ready else { return }
        running = true
        begin()
    }

    func stop() {
        running = false
        task?.cancel(); request?.endAudio(); task = nil; request = nil
    }

    /// Audio from the microphone tap.
    func append(_ buffer: AVAudioPCMBuffer) { request?.append(buffer) }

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

    nonisolated static func words(from result: SFSpeechRecognitionResult, offsetMs: Int) -> [SpokenWord] {
        result.bestTranscription.segments.map { seg in
            let s = offsetMs + Int(seg.timestamp * 1000)
            return SpokenWord(text: seg.substring.lowercased(), startMs: s, endMs: s + Int(seg.duration * 1000),
                              confidence: Double(seg.confidence), final: result.isFinal)
        }
    }
}
