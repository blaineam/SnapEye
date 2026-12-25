import Foundation

/// How long before it reached the engine a camera picture or a buffer of microphone sound was captured, from the capture time the
/// system stamps it with. The engine takes the age (not an absolute time) so that it does not have to share the system's clock:
/// it adds the age to its own idea of "now" at the moment the picture or sound arrives and gets the time it was captured at on
/// its own show clock. With it the program is made of what was captured at the same moment (see design/STUDIO-RECORDINGS.md,
/// "Sound and picture together"); without it (`nil`) the engine stamps everything on arrival, as it always did.
public enum CaptureAge {
    /// Ages above this are not believed (a clock that is not the one the stamp is on, a buffer that sat in a queue): `nil`.
    public static let limitSeconds = 2.0
    /// A stamp this far in the future (the two reads of the clock are a moment apart) is taken as now.
    public static let futureSlackSeconds = 0.05

    /// The age in microseconds of something stamped `capturedSeconds` when the clock reads `nowSeconds`, plus `extraSeconds` the
    /// stamp does not include (a microphone's input latency: the sound reached the microphone that much before the buffer's own
    /// time). `nil` when there is no stamp or it is not credible.
    ///
    /// `atLeastSeconds` is the length of a buffer of sound handed over whole: its last sample was captured before now, so its first is
    /// at least that old whatever the stamp says (a stamp that turned out to be the buffer's delivery time, not its first sample's,
    /// would otherwise make 100 ms of sound look new and put it 100 ms behind the pictures).
    public static func micros(capturedSeconds: Double?, nowSeconds: Double, extraSeconds: Double = 0, atLeastSeconds: Double = 0) -> UInt64? {
        guard let captured = capturedSeconds, captured.isFinite, nowSeconds.isFinite else { return nil }
        let raw = nowSeconds - captured
        if raw < -futureSlackSeconds { return nil }
        let age = max(max(0, raw), atLeastSeconds.isFinite ? max(0, atLeastSeconds) : 0) + max(0, extraSeconds)
        guard age <= limitSeconds else { return nil }
        return UInt64((age * 1_000_000).rounded())
    }
}
