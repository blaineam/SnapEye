import Foundation

/// One word from a speech recogniser, with times in milliseconds from the start of its audio.
public struct SpokenWord: Equatable, Sendable {
    public var text: String
    public var startMs: Int
    public var endMs: Int
    public var confidence: Double
    /// False while the recogniser may still revise it.
    public var final: Bool
    public init(text: String, startMs: Int, endMs: Int, confidence: Double = 1, final: Bool = true) {
        self.text = text; self.startMs = startMs; self.endMs = endMs; self.confidence = confidence; self.final = final
    }
    var json: [String: Any] {
        ["text": text, "start_ms": startMs, "end_ms": endMs, "confidence": confidence, "final": final]
    }
}
