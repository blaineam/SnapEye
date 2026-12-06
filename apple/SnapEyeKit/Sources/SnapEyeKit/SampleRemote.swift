import Foundation

/// A pretend studio for "Try without a computer": the Remote tab shows the same buttons a paired computer would send, and
/// pressing them changes what the sample says is on air. Nothing is connected; the screen says so.
public struct SampleRemote: Equatable, Sendable {
    public static var scenes: [(id: String, name: String)] { [("wide", tr("Wide shot")), ("close", tr("Close-up")), ("two", tr("Two-up"))] }
    public private(set) var scene = "wide"
    public private(set) var live = false
    public private(set) var recording = false
    public private(set) var titleUp = false
    public private(set) var muted = false
    public private(set) var cue = 0
    public static var cues: [String] { [tr("Welcome"), tr("First topic"), tr("Interview"), tr("Wrap up")] }
    public init() {}

    public var state: RemoteState {
        var controls = Self.scenes.map { RemoteControl(id: "scene:" + $0.id, label: $0.name, active: $0.id == scene) }
        controls += [
            RemoteControl(id: "cue", label: tr("Next cue:") + " " + Self.cues[(cue + 1) % Self.cues.count], primary: true),
            RemoteControl(id: "title", label: titleUp ? tr("Hide title") : tr("Show title"), active: titleUp),
            RemoteControl(id: "mute", label: muted ? tr("Unmute") : tr("Mute"), active: muted),
            RemoteControl(id: "record", label: recording ? tr("Stop recording") : tr("Record"), active: recording),
            RemoteControl(id: "live", label: live ? tr("End show") : tr("Go live"), active: live),
        ]
        let name = Self.scenes.first { $0.id == scene }?.name ?? scene
        return RemoteState(title: tr("Sample show:") + " " + Self.cues[cue], status: (live ? tr("On air:") : tr("Preview:")) + " " + name, live: live, controls: controls)
    }

    public mutating func press(_ id: String) {
        if id.hasPrefix("scene:") { scene = String(id.dropFirst(6)); return }
        switch id {
        case "cue": cue = (cue + 1) % Self.cues.count
        case "title": titleUp.toggle()
        case "mute": muted.toggle()
        case "record": recording.toggle()
        case "live": live.toggle()
        default: break
        }
    }
}
