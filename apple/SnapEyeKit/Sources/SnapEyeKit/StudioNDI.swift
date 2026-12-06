import Foundation

/// NDI needs a runtime the person installs on a computer. A phone or tablet app cannot load code it did not ship, so on
/// iPhone, iPad, Apple TV and Apple Vision nothing about NDI is shown: no toggle, no source, no note, no help text.
/// The engine says the same thing in the stream state (`ndi.available`); either one saying "no" hides NDI.
public enum NDIPlatform {
    /// Set by the host at start: false in a build that cannot ship NDI (the Mac App Store flavour).
    nonisolated(unsafe) public static var hostAllows = true
    public static var allowed: Bool {
        #if os(iOS) || os(tvOS) || os(visionOS) || os(watchOS)
        return false
        #else
        return hostAllows
        #endif
    }
}

extension StudioState {
    /// Whether this screen may mention NDI at all.
    public var ndiShown: Bool {
        NDIPlatform.allowed && (items("stream").first?.raw["ndi"]?["available"]?.bool ?? true)
    }
}
