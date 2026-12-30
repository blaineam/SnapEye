import Foundation

/// The person's "Mic delay": a trim of where the microphones fall in a recording or stream against the camera pictures, in
/// milliseconds. 0 (the default) is the computed alignment (design/STUDIO-RECORDINGS.md, "Sound and picture together"); the real
/// phone's offset has been derived, not measured, so the person can always move it: plus puts the sound later against the picture
/// (raise it when the voice is heard before the lips move), minus earlier. Kept across launches in this app's defaults.
public enum MicDelay {
    public static let key = "studio.micDelayMs"
    public static let range = -300...500
    public static let step = 10

    public static func clamp(_ ms: Int) -> Int { min(max(ms, range.lowerBound), range.upperBound) }

    public static func load(_ d: UserDefaults = .standard) -> Int { clamp(d.integer(forKey: key)) }

    /// 0 removes the key: the default is the absence of a choice.
    public static func save(_ ms: Int, _ d: UserDefaults = .standard) {
        let v = clamp(ms)
        if v == 0 { d.removeObject(forKey: key) } else { d.set(v, forKey: key) }
    }

    /// The value as it is shown: "+120", "-80", "0".
    public static func signed(_ ms: Int) -> String {
        let v = clamp(ms)
        return v > 0 ? "+\(v)" : "\(v)"
    }

    /// A slider position snapped to the step.
    public static func snapped(_ raw: Double) -> Int { clamp(Int((raw / Double(step)).rounded()) * step) }
}
