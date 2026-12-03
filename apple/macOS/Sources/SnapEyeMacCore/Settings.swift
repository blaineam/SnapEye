import Foundation

/// The same JSON as `snapeye-core::settings` (snake_case), so a settings file moves between
/// platforms. Missing keys fall back to defaults, like serde's `#[serde(default)]`.
public enum Destination: String, Codable { case desktop, clipboard, folder }
public enum ImageFormat: String, Codable {
    case png, jpeg, webp
    public var fileExtension: String { self == .jpeg ? "jpg" : rawValue }
}
public enum Corner: String, Codable { case topLeft = "top_left", topRight = "top_right", bottomLeft = "bottom_left", bottomRight = "bottom_right" }

public struct AudioSettings: Codable, Equatable {
    public var systemAudio = true, microphone = false, separateTracks = false
    public var app: String?
    /// Quick-mode microphone clean-up (Rust `clean_microphone`): `MicCleanup` runs the Rust engine on the
    /// microphone while recording, when the static library was built (scripts/build-clean-lib.sh).
    public var cleanMicrophone = false
    enum CodingKeys: String, CodingKey {
        case systemAudio = "system_audio", microphone, separateTracks = "separate_tracks", app
        case cleanMicrophone = "clean_microphone"
    }
    public init() {}
    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        systemAudio = try c.decodeIfPresent(Bool.self, forKey: .systemAudio) ?? true
        microphone = try c.decodeIfPresent(Bool.self, forKey: .microphone) ?? false
        separateTracks = try c.decodeIfPresent(Bool.self, forKey: .separateTracks) ?? false
        app = try c.decodeIfPresent(String.self, forKey: .app)
        cleanMicrophone = try c.decodeIfPresent(Bool.self, forKey: .cleanMicrophone) ?? false
    }
}

/// Rust `captions` settings block. The Mac app recognises speech with SFSpeechRecognizer, so `library` and
/// `model` (the Rust engine's choices) are kept for round-tripping only.
public struct CaptionSettings: Codable, Equatable {
    public var enabled = false
    public var library: String?
    public var model: String?
    public init() {}
    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
        library = try c.decodeIfPresent(String.self, forKey: .library)
        model = try c.decodeIfPresent(String.self, forKey: .model)
    }
    enum CodingKeys: String, CodingKey { case enabled, library, model }
    public func encode(to e: Encoder) throws {
        var c = e.container(keyedBy: CodingKeys.self)
        try c.encode(enabled, forKey: .enabled)
        try c.encode(library, forKey: .library)
        try c.encode(model, forKey: .model)
    }
}

public struct WebcamSettings: Codable, Equatable {
    public var overlay = false, saveSeparateFullRes = false
    public var corner = Corner.bottomRight
    public var sizeFraction: Float = 0.2
    enum CodingKeys: String, CodingKey { case overlay, corner, sizeFraction = "size_fraction", saveSeparateFullRes = "save_separate_full_res" }
    public init() {}
    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        overlay = try c.decodeIfPresent(Bool.self, forKey: .overlay) ?? false
        corner = try c.decodeIfPresent(Corner.self, forKey: .corner) ?? .bottomRight
        sizeFraction = try c.decodeIfPresent(Float.self, forKey: .sizeFraction) ?? 0.2
        saveSeparateFullRes = try c.decodeIfPresent(Bool.self, forKey: .saveSeparateFullRes) ?? false
    }
}

public struct VideoSettings: Codable, Equatable {
    public var fps = 60, showCursor = true, hardwareEncode = true
    public var audio = AudioSettings()
    public var webcam = WebcamSettings()
    enum CodingKeys: String, CodingKey { case fps, showCursor = "show_cursor", audio, webcam, hardwareEncode = "hardware_encode" }
    public init() {}
    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        fps = try c.decodeIfPresent(Int.self, forKey: .fps) ?? 60
        showCursor = try c.decodeIfPresent(Bool.self, forKey: .showCursor) ?? true
        audio = try c.decodeIfPresent(AudioSettings.self, forKey: .audio) ?? AudioSettings()
        webcam = try c.decodeIfPresent(WebcamSettings.self, forKey: .webcam) ?? WebcamSettings()
        hardwareEncode = try c.decodeIfPresent(Bool.self, forKey: .hardwareEncode) ?? true
    }
}

public struct Hotkeys: Codable, Equatable {
    public var screen, window, region, record, replay: Hotkey
    /// Apple's own Cmd+Shift+3/4/5 stay Apple's; SnapEye uses Control+Shift with the same digits.
    public static let defaults = Hotkeys(
        screen: try! Hotkey("Ctrl+Shift+3"), window: try! Hotkey("Ctrl+Shift+5"),
        region: try! Hotkey("Ctrl+Shift+4"), record: try! Hotkey("Ctrl+Shift+6"),
        replay: try! Hotkey("Ctrl+Shift+7"))
}

public struct RemoteSettings: Codable, Equatable {
    public var enabled = false
    public var port: UInt16 = 7878
    public var token = ""
    public init() {}
}

public struct Settings: Codable, Equatable {
    public var startAtLogin = true
    public var showThumbnail = true
    public var captureDelaySeconds = 0
    public var destination = Destination.desktop
    public var folder: String?
    public var imageFormat = ImageFormat.png
    public var video = VideoSettings()
    public var hotkeys = Hotkeys.defaults
    public var remote = RemoteSettings()
    /// Live captions while recording (quick mode): on-device speech recognition of the microphone, a floating
    /// caption and .srt/.vtt files beside the recording.
    public var captionSettings = CaptionSettings()
    public var captions: Bool {
        get { captionSettings.enabled }
        set { captionSettings.enabled = newValue }
    }

    enum CodingKeys: String, CodingKey {
        case captionSettings = "captions", startAtLogin = "start_at_login", showThumbnail = "show_thumbnail"
        case captureDelaySeconds = "capture_delay_seconds", destination, folder
        case imageFormat = "image_format", video, hotkeys, remote
    }
    public init() {}
    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        let def = Settings()
        startAtLogin = try c.decodeIfPresent(Bool.self, forKey: .startAtLogin) ?? def.startAtLogin
        showThumbnail = try c.decodeIfPresent(Bool.self, forKey: .showThumbnail) ?? def.showThumbnail
        captureDelaySeconds = try c.decodeIfPresent(Int.self, forKey: .captureDelaySeconds) ?? 0
        destination = try c.decodeIfPresent(Destination.self, forKey: .destination) ?? .desktop
        folder = try c.decodeIfPresent(String.self, forKey: .folder)
        imageFormat = try c.decodeIfPresent(ImageFormat.self, forKey: .imageFormat) ?? .png
        video = try c.decodeIfPresent(VideoSettings.self, forKey: .video) ?? VideoSettings()
        hotkeys = try c.decodeIfPresent(Hotkeys.self, forKey: .hotkeys) ?? .defaults
        remote = try c.decodeIfPresent(RemoteSettings.self, forKey: .remote) ?? RemoteSettings()
        captionSettings = try c.decodeIfPresent(CaptionSettings.self, forKey: .captionSettings) ?? CaptionSettings()
    }

    /// Moment for the toolbar to leave plus the countdown, capped at 30 s (matches Rust).
    public var captureWait: TimeInterval { 0.25 + Double(min(max(captureDelaySeconds, 0), 30)) }
}
