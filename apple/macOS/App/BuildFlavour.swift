import Foundation
import SnapEyeKit

/// Which build is running. The Mac App Store build is sandboxed with library validation, so it cannot load code the
/// app did not ship (a downloaded speech engine, the NDI runtime, user-installed plug-ins). The notarised download
/// (Developer ID, hardened runtime, not sandboxed) can.
enum BuildFlavour: String {
    case macAppStore = "Mac App Store"
    case direct = "Download"

    /// A sandboxed process has a container id in its environment; the direct build does not.
    static var current: BuildFlavour {
        ProcessInfo.processInfo.environment["APP_SANDBOX_CONTAINER_ID"] != nil ? .macAppStore : .direct
    }

    struct Capabilities: Equatable {
        /// NDI send and receive through the NDI runtime the user installs.
        var ndi: Bool
        /// VST3 and Audio Unit plug-ins the user installs.
        var userPlugins: Bool
        /// The downloadable offline speech engine for the autopilot (Vosk).
        var downloadedSpeechEngine: Bool
        /// Apple's on-device speech recogniser for the autopilot and captions (both builds).
        var onDeviceSpeech: Bool { true }
    }

    var capabilities: Capabilities {
        switch self {
        case .macAppStore: Capabilities(ndi: false, userPlugins: false, downloadedSpeechEngine: false)
        case .direct: Capabilities(ndi: true, userPlugins: true, downloadedSpeechEngine: true)
        }
    }

    /// One plain sentence for the Studio window, nil when nothing is missing.
    var limitationsNote: String? {
        let c = capabilities
        var missing: [String] = []
        if !c.ndi { missing.append(tr("network video to and from other apps")) }
        if !c.userPlugins { missing.append(tr("your own audio plug-ins")) }
        if !c.downloadedSpeechEngine { missing.append(tr("the downloadable speech engine (Apple's on-device speech is used instead)")) }
        guard !missing.isEmpty else { return nil }
        return trf("The App Store version can't use %@. They are in the version you download from the website.", missing.joined(separator: ", "))
    }
}
