import Foundation

/// The sample production ("Open Desk") a shell loads where real cameras and saved set-ups are absent. Format and art are in
/// design/demo-studio (version 1). Everything it adds has an id starting `demo-`, so one action can clear it, and nothing
/// that already exists is touched.
public struct DemoStudioManifest: Decodable, Sendable {
    public struct Motion: Decodable, Sendable { public var kind: String; public var zoom: Double; public var pan: Double; public var period_s: Double }
    public struct Camera: Decodable, Sendable { public var id: String; public var name: String; public var image: String; public var motion: Motion? }
    public struct Graphic: Decodable, Sendable { public var id: String; public var name: String; public var kind: String; public var image: String; public var fields: [String: String]?; public var rect: [Double]? }
    public struct Media: Decodable, Sendable { public var id: String; public var name: String; public var path: String; public var duration_s: Double; public var loop: Bool? }
    public struct Bed: Decodable, Sendable { public var id: String; public var path: String; public var loop: Bool? }
    public struct Channel: Decodable, Sendable { public var id: String; public var name: String; public var bed: String?; public var gain_db: Double; public var pan: Double; public var chain: [String] }
    public struct Layer: Decodable, Sendable { public var source: String; public var rect: [Double]; public var frame: Bool? }
    public struct Scene: Decodable, Sendable { public var id: String; public var name: String; public var layers: [Layer] }
    public struct Cue: Decodable, Sendable { public var name: String; public var scene: String; public var title: String? }
    public struct Start: Decodable, Sendable { public var program: String; public var preview: String; public var music_on: Bool? }
    public var name: String
    public var cameras: [Camera]
    public var graphics: [Graphic]
    public var media: [Media]
    public var audio: [Bed]
    public var mixer: [Channel]
    public var scenes: [Scene]
    public var overlays_on: [String: [String]]?
    public var start: Start?
    public var rundown: [Cue]?

    public static func load(from folder: URL) throws -> DemoStudioManifest {
        try JSONDecoder().decode(DemoStudioManifest.self, from: Data(contentsOf: folder.appendingPathComponent("demo-studio.json")))
    }
    /// The ids the sample pack gives (design/demo-studio/demo-studio.json; a test holds the two together, as the engine's
    /// studio-core `samples.rs` does). Not every id starting "demo-" is a sample: a person's own clip demo-reel.mp4 or title
    /// "Demo night" gets one too.
    public static let packIDs: Set<String> = [
        "demo-wide", "demo-host", "demo-guest", "demo-desk", "demo-lower-third", "demo-name-strap", "demo-logo-bug", "demo-title-card",
        "demo-slide", "demo-clip", "demo-mic-host", "demo-mic-guest", "demo-music", "demo-clip-sound", "demo-single", "demo-wide-s",
        "demo-two-up", "demo-pip", "demo-screen", "demo-clip-s", "demo-title",
    ]
    /// Whether an id is one the sample pack gives: one of its own, a cue demo-cue-1 to demo-cue-7, or its clip's own scene.
    public static func isSample(_ id: String) -> Bool {
        if id.hasPrefix("c-") { return id == "c-demo-clip" }
        if id.hasPrefix("demo-cue-"), let n = Int(id.dropFirst("demo-cue-".count)), (1...7).contains(n), id == "demo-cue-\(n)" { return true }
        return packIDs.contains(id)
    }

    /// Cameras and full-screen graphics (title card, slide) are pictures a host pushes into engine sources.
    public func pictureSources() -> [(id: String, name: String, image: String, motion: Motion?)] {
        cameras.map { ($0.id, $0.name, $0.image, $0.motion) }
            + graphics.filter { $0.kind == "full_screen" || $0.kind == "slide" }.map { ($0.id, $0.name, $0.image, nil) }
    }
}

/// One thing a loader asks the engine to do.
public enum DemoStep: Equatable, Sendable {
    case press(String, [String: JSONFree])
    /// A fader or other option (`set_option`), with the sample channel it belongs to in the id ("gain:demo-mic-host").
    case set(String, JSONFree)
    /// A scene made from several layers: save a layout from the tiles, give it to the scene, fill each slot.
    case layers(scene: String, tiles: [Tile])
    public struct Tile: Equatable, Sendable { public var slot: String; public var source: String; public var rect: [Double]; public var frame: Bool }
}

/// A tiny Equatable JSON value for plan arguments (the real wire value is made when the step runs).
public enum JSONFree: Equatable, Sendable {
    case string(String), number(Double), bool(Bool), array([JSONFree]), object([String: JSONFree])
    public var any: Any {
        switch self {
        case .string(let s): return s
        case .number(let n): return n
        case .bool(let b): return b
        case .array(let a): return a.map(\.any)
        case .object(let o): return o.mapValues(\.any)
        }
    }
}

public enum DemoStudioPlan {
    /// The presses that build the sample production. `folder` is where the pack's files are (for absolute paths).
    /// Scenes a fresh engine starts with. Any other scene or source that is not a sample is the person's own.
    /// (`scene-1` is the one empty scene a blank studio starts with.)
    public static let starterScenes: Set<String> = ["scene-1", "wide", "closeup", "standby", "pause-card", "audio-only", "cam1", "cam2", "guest", "slides"]

    /// A person with their own set-up gets no samples: any scene or source that is neither a sample nor part of the fresh start.
    public static func hasOwnSetup(sceneIDs: [String], sourceIDs: [String]) -> Bool {
        sceneIDs.contains { !DemoStudioManifest.isSample($0) && !starterScenes.contains($0) }
            || sourceIDs.contains { !DemoStudioManifest.isSample($0) && !starterScenes.contains($0) && !$0.hasPrefix("builtin") }
    }

    /// The ids a step adds (so the loader can remember what it added, and skip what the person deleted by hand).
    public static func addedID(_ step: DemoStep) -> String? {
        switch step {
        case .press(_, let a): if case .string(let id)? = a["id"], DemoStudioManifest.isSample(id) { return id }; return nil
        case .layers(let scene, _): return scene
        case .set(let id, _): return id.split(separator: ":").last.map(String.init)
        }
    }

    public static func steps(_ m: DemoStudioManifest, folder: URL, skipping removed: Set<String> = []) -> [DemoStep] {
        steps(m, folder: folder).filter { step in
            guard let id = addedID(step) else { return true }
            return !removed.contains(id)
        }
    }

    public static func steps(_ m: DemoStudioManifest, folder: URL) -> [DemoStep] {
        var out: [DemoStep] = []
        func path(_ rel: String) -> String { folder.appendingPathComponent(rel).path }
        for p in m.pictureSources() {
            out.append(.press("source_add", ["id": .string(p.id), "name": .string(p.name), "scene": .bool(false),
                                              "kind": .object(["type": .string("phone"), "peer": .string(p.id)])]))
        }
        for g in m.graphics where g.kind == "lower_third" || g.kind == "name_strap" || g.kind == "logo_bug" {
            var a: [String: JSONFree] = ["preset": .string("image-corner"), "id": .string(g.id), "name": .string(g.name), "image": .string(path(g.image)),
                                         "anchor": .string("top_left"), "margin_pct": .number(0), "size_pct": .number(100), "global": .bool(true)]
            if let f = g.fields { a["fields"] = .object(f.mapValues { .string($0) }) }
            out.append(.press("overlay_add", a))
        }
        for c in m.media {
            out.append(.press("media_import", ["path": .string(path(c.path)), "id": .string(c.id), "name": .string(c.name),
                                               "duration_us": .number(c.duration_s * 1_000_000), "has_audio": .bool(false)]))
        }
        for ch in m.mixer {
            var a: [String: JSONFree] = ["id": .string(ch.id), "name": .string(ch.name), "channels": .number(1)]
            if let bed = ch.bed { a["demo"] = .string(bed.contains("music") ? "music" : "voice") }     // the engine plays its own sample sound
            out.append(.press("channel_add", a))
            out.append(.set("gain:" + ch.id, .number(ch.gain_db)))
            out.append(.set("pan:" + ch.id, .number(ch.pan * 100)))          // the pack says -1...1, the fader -100...100
            // the two voices start with clean-up really working
            if let bed = ch.bed, !bed.contains("music") {
                for feature in ["noise", "level", "tone"] { out.append(.press("cleanup_feature", ["id": .string(ch.id), "feature": .string(feature), "on": .bool(true)])) }
            }
        }
        for s in m.scenes {
            if s.layers.count == 1, let only = s.layers.first, m.media.contains(where: { $0.id == only.source }) {
                out.append(.press("media_scene", ["id": .string(only.source)])); continue    // the clip's own scene
            }
            out.append(.press("source_add", ["id": .string(s.id), "name": .string(s.name), "scene": .bool(true),
                                              "kind": .object(["type": .string("phone"), "peer": .string(s.id)])]))
            if s.layers.count > 1 || s.layers.first?.rect != [0, 0, 1, 1] || s.layers.first.map({ $0.source != s.id }) == true {
                out.append(.layers(scene: s.id, tiles: s.layers.enumerated().map { i, l in .init(slot: "s\(i)", source: l.source, rect: l.rect, frame: l.frame ?? false) }))
            }
        }
        // Each cue puts its scene on and leaves exactly its own title up.
        let titles = m.graphics.filter { $0.kind == "lower_third" || $0.kind == "name_strap" }.map(\.id)
        for (i, c) in (m.rundown ?? []).enumerated() {
            // a clip's scene is the engine's own, with the clip's id
            let layer = m.scenes.first { $0.id == c.scene }?.layers.first?.source
            let scene = layer.flatMap { source in m.media.contains { $0.id == source } ? source : nil } ?? c.scene
            var actions: [JSONFree] = [.object(["type": .string("scene"), "scene": .string(scene)])]
            for t in titles { actions.append(.object(["type": .string("overlay"), "overlay": .string(t), "on": .bool(c.title == t)])) }
            out.append(.press("cue_add", ["name": .string(c.name), "id": .string("demo-cue-\(i + 1)"), "actions": .array(actions)]))
        }
        return out
    }

    /// What clearing removes, given the ids the engine currently lists (scenes, sources, overlays, cues, clips, channels, layouts named demo).
    public static func clearSteps(sceneIDs: [String], overlayIDs: [String], cueIDs: [String], channelIDs: [String], mediaIDs: [String], sourceIDs: [String]) -> [DemoStep] {
        var out: [DemoStep] = []
        for id in cueIDs where DemoStudioManifest.isSample(id) { out.append(.press("cue_remove", ["id": .string(id)])) }
        for id in overlayIDs where DemoStudioManifest.isSample(id) { out.append(.press("overlay_delete", ["id": .string(id)])) }
        for id in channelIDs where DemoStudioManifest.isSample(id) { out.append(.press("channel_remove", ["id": .string(id)])) }
        for id in mediaIDs where DemoStudioManifest.isSample(id) { out.append(.press("media_remove", ["id": .string(id)])) }
        for id in sceneIDs where DemoStudioManifest.isSample(id) { out.append(.press("source_remove", ["id": .string(id)])) }
        for id in sourceIDs where DemoStudioManifest.isSample(id) && !sceneIDs.contains(id) { out.append(.press("source_remove", ["id": .string(id)])) }
        return out
    }
}

/// For store pictures only: the SAMPLE tags and the "sample studio" card are left out when the app is run with
/// SNAPEYE_HIDE_SAMPLE_MARKS=1 (an environment variable or a launch argument). A person never sees this switch.
public enum SampleMarks {
    public static func hidden(environment: [String: String] = ProcessInfo.processInfo.environment, arguments: [String] = ProcessInfo.processInfo.arguments) -> Bool {
        environment["SNAPEYE_HIDE_SAMPLE_MARKS"] == "1" || arguments.contains("SNAPEYE_HIDE_SAMPLE_MARKS") || arguments.contains("SNAPEYE_HIDE_SAMPLE_MARKS=1")
    }
}

/// The slow drift on a camera still: zoom and pan as a smooth function of time.
public enum DemoMotion {
    public static func transform(_ m: DemoStudioManifest.Motion?, at t: Double) -> (scale: Double, dx: Double, dy: Double) {
        guard let m, m.period_s > 0 else { return (1, 0, 0) }
        let p = 2 * Double.pi * t / m.period_s
        return (1 + m.zoom * (0.5 - 0.5 * cos(p)), m.pan * sin(p), m.pan * 0.6 * sin(p * 0.5))
    }
}

/// The sample production's host strap (name and role), read from the pack bundled with the app. Where no pack is bundled (the
/// package's own tests) the same words are used, and a test checks they still match the manifest.
public enum DemoStudioNames {
    public static let fallback = (name: "Alex", role: "Host")
    public static func host(pack: URL? = Bundle.main.url(forResource: "demo-studio", withExtension: nil)) -> (name: String, role: String) {
        guard let pack, let m = try? DemoStudioManifest.load(from: pack),
              let f = m.graphics.first(where: { $0.kind == "lower_third" })?.fields, let name = f["name"], let role = f["role"] else { return fallback }
        return (name, role)
    }
}
