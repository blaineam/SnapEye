import Foundation
import CoreGraphics

/// What the Studio views watch. Every request goes to the engine off the main thread; the reply becomes the new
/// state, a refusal becomes a message in plain words and leaves the state as it was.
@MainActor
public final class StudioModel: ObservableObject {
    @Published public private(set) var state = StudioState.empty
    @Published public private(set) var message: String?
    /// What the message is: guidance the view raised itself (`hint`), or a refusal or failure (`error`).
    @Published public private(set) var messageKind: StudioMessageKind = .error
    /// The title or overlay being edited, as the edit canvas shows it; nil while no editor is open.
    @Published public private(set) var editPreview: StudioEditPreview?
    @Published public private(set) var connected = false
    /// Set when the engine refused recording or going live because the plan is missing; the view that sells the plan shows the paywall.
    @Published public var paywall: StudioPaywallRequest?
    /// When the state last arrived, so a playing clip's position can be extrapolated between polls.
    @Published public private(set) var stateStamp = Date()
    private let client: StudioClient
    /// The folder where the app keeps its own copies of the videos people add (iPhone and iPad). Removing a video from the project
    /// deletes its copy there and nothing else; nil where the app does not copy (the Mac plays the file where it is).
    public var ownedMediaFolder: URL?
    /// The engine draws one design picture at a time: the editor's own, the gallery's cards and the screenshots all take turns,
    /// instead of several threads rendering at once (which also starves the engine's tick on a slow machine).
    private let previewGate = PreviewGate()
    private var poll: Task<Void, Never>?

    public init(transport: StudioTransport) { client = StudioClient(transport: transport) }

    /// Reading the state does not clear a refusal the person has not yet seen; their next action does.
    public func refresh() async { let client = client; await run(keepsMessage: true) { try client.state() } }
    public func press(_ id: String, arg: Any? = nil) async {
        let client = client
        let arg = arg.map { UncheckedBox($0) }
        await run { try client.press(id, arg: arg?.value) }
    }
    public func set(_ id: String, _ value: Double) async { let client = client; await run { try client.set(option: id, value: value) } }
    public func set(_ id: String, _ value: String) async { let client = client; await run { try client.set(option: id, value: value) } }

    /// Tell the engine the host does the listening (Apple's on-device speech), so no speech engine is installed.
    /// Returns false (and shows nothing) when the engine does not know this mode.
    @discardableResult
    public func useExternalSpeech(_ on: Bool = true) async -> Bool {
        let client = client
        let result: StudioState? = await Task.detached { try? client.press("follow_external_speech", arg: ["on": on]) }.value
        if let result { state = result; connected = true }
        return result != nil
    }

    /// Words a recogniser heard, for the autopilot. Partial results (`final == false`) may be revised.
    public func hear(_ words: [SpokenWord]) async {
        guard !words.isEmpty else { return }
        let client = client
        let payload = UncheckedBox(["words": words.map { $0.json }] as [String: Any])
        await run { try client.press("follow_words", arg: payload.value) }
    }

    public func clearMessage() { message = nil }

    /// Show a message the app itself produced. Guidance ("Add a destination first") is a `hint`; something that went wrong
    /// (a file that could not be read) is an `error`, drawn the way a refusal from the engine is.
    public func showMessage(_ text: String, kind: StudioMessageKind = .hint) async { messageKind = kind; message = text }

    /// Put a probed file in the pool and make a clip (and its scene) from it. The file must already be inside the app's folder.
    public func addClip(_ m: MediaInfo, loop: Bool = false) async {
        let before = Set(state.clips.map(\.id))
        var arg = m.importArgument; arg.removeValue(forKey: "id")   // the engine makes the id from the file name
        await press("media_import", arg: arg)
        guard message == nil else { return }
        // The engine made the clip; give it a scene so it can be taken.
        if let c = state.clips.first(where: { !before.contains($0.id) }), c.sceneId == nil {
            await press("media_scene", arg: ["id": c.id])
        }
        if loop, let c = state.clips.first(where: { !before.contains($0.id) }) { await press("media_set", arg: ["id": c.id, "loop": true]) }
    }
    /// The latest seek wanted per clip while one is in flight: a slider drag fires many seeks, and unordered tasks could land the
    /// engine on an earlier position than the one the finger ended on.
    private var pendingSeek: [String: [String: Any]] = [:]
    private var seeking: Set<String> = []
    public func transport(_ command: String, clip: String, _ extra: [String: Any] = [:]) async {
        var arg: [String: Any] = ["clip": clip]; for (k, v) in extra { arg[k] = v }
        guard command == "media_seek" else { await press(command, arg: arg); return }
        pendingSeek[clip] = arg   // latest wins, in the order the finger moved
        guard !seeking.contains(clip) else { return }
        seeking.insert(clip); defer { seeking.remove(clip) }
        while let next = pendingSeek.removeValue(forKey: clip) { await press(command, arg: next) }
    }

    // MARK: rundown authoring (design/STUDIO-PROTOCOL.md "Authoring the rundown")
    /// Add a step (protocol: cue) after `after` (a step id or index; the end when nil) that takes `scene`, and optionally runs more actions.
    public func addCue(name: String, scene: String?, after: Any? = nil, extra: [[String: Any]] = []) async {
        var actions = extra
        if let scene { actions.insert(["type": "scene", "scene": scene], at: 0) }
        var arg: [String: Any] = ["name": name, "actions": actions]
        if let after { arg["after"] = after }
        await press("cue_add", arg: arg)
    }
    public func removeCue(_ id: String) async { await press("cue_remove", arg: ["id": id]) }
    public func moveCue(_ id: String, to index: Int) async { await press("cue_move", arg: ["id": id, "to": index]) }
    public func renameCue(_ id: String, to name: String) async { await press("cue_rename", arg: ["id": id, "name": name]) }
    /// The words typed into Follow speech's set-up, kept here so a panel that is closed and opened again still has them.
    @Published public var followDraft = ""
    /// Choose the step Next will run without running anything (`cue_arm`); nil is the plain order again.
    public func armCue(_ id: String?) async { await press("cue_arm", arg: id.map { ["id": $0] as Any } ?? NSNull()) }
    /// Replace what a step does (`cue_set_actions`); its time is kept.
    public func setCueActions(_ id: String, _ actions: [JSONValue]) async { await press("cue_set_actions", arg: ["id": id, "actions": actions.map(\.foundation)]) }
    /// Set or take away the time after which the show goes on from this step by itself; what the step does is sent back as it is.
    public func setCueTimer(_ id: String, actions: [JSONValue], seconds: Int?) async {
        await press("cue_set_actions", arg: ["id": id, "actions": actions.map(\.foundation), "timer_us": seconds.map { $0 * 1_000_000 as Any } ?? NSNull()])
    }
    /// Add steps at the end (or after `after`, a step id). `together` sends them as one edit, so one undo takes them all away
    /// (`cue_add_many`, design/STUDIO-PROTOCOL.md); an engine without it gets them one by one.
    public func addCues(_ cues: [(name: String, actions: [JSONValue], timerUs: Int64?)], after: String? = nil, together: Bool) async {
        func one(_ c: (name: String, actions: [JSONValue], timerUs: Int64?)) -> [String: Any] {
            var o: [String: Any] = ["name": c.name, "actions": c.actions.map(\.foundation)]
            if let t = c.timerUs { o["timer_us"] = t }
            return o
        }
        if together, cues.count > 1 {
            var arg: [String: Any] = ["cues": cues.map(one)]
            if let after { arg["after"] = after }
            await press("cue_add_many", arg: arg)
            return
        }
        var after = after
        for c in cues {
            let before = Set(state.cues.map(\.itemID))
            var arg = one(c)
            if let after { arg["after"] = after }
            await press("cue_add", arg: arg)
            guard message == nil else { return }
            if after != nil { after = state.cues.first { !before.contains($0.itemID) }?.itemID }
        }
    }

    /// Keep the state fresh (meters, program and preview, the autopilot's position).
    public func startPolling(every interval: Duration = .milliseconds(400)) {
        poll?.cancel()
        poll = Task { [weak self] in
            while !Task.isCancelled {
                await self?.refresh()
                try? await Task.sleep(for: interval)
            }
        }
    }
    public func stopPolling() { poll?.cancel(); poll = nil }

    private struct UncheckedBox<T>: @unchecked Sendable { let value: T; init(_ v: T) { value = v } }

    private func run(keepsMessage: Bool = false, _ work: @escaping @Sendable () throws -> StudioState) async {
        let result: Result<StudioState, Error> = await Task.detached { Result { try work() } }.value
        switch result {
        case .success(let s): state = s; stateStamp = Date(); if !keepsMessage { message = nil }; connected = true
        case .failure(let e):
            messageKind = .error
            message = e.localizedDescription
            if let e = e as? StudioError, e.code == "paid_feature" { paywall = StudioPaywallRequest(feature: e.feature ?? "recording", plan: e.plan ?? "free") }
        }
    }

    /// The picture for a ready request the engine put on a gallery card (`{op:"design_preview", preset, width, moment}`), or nil.
    public func galleryPreview(_ request: JSONValue) async -> CGImage? {
        let obj = request.foundation
        guard JSONSerialization.isValidJSONObject(obj) else { return nil }
        let payload = UncheckedBox(obj)
        let transport = client.transport
        await previewGate.enter(); defer { previewGate.leave() }
        let result: (width: Int, height: Int, rgba: Data)? = await Task.detached {
            guard let data = try? JSONSerialization.data(withJSONObject: payload.value) else { return nil }
            return transport.designPreview(String(decoding: data, as: UTF8.self))
        }.value
        guard let result, let provider = CGDataProvider(data: result.rgba as CFData) else { return nil }
        return CGImage(width: result.width, height: result.height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: result.width * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    /// The request the edit canvas sends for a picture of a title or overlay: the state item (with any local edits), the width,
    /// the moment and the project's safe area. Pure, so it can be checked without an engine.
    public nonisolated static func previewRequest(overlay: [String: Any], width: Int = 640, moment: String = "hold", atMs: Int = 0, safeArea: String? = nil, transparent: Bool = false) -> [String: Any] {
        var req = overlay
        req["kind"] = req.removeValue(forKey: "overlay_kind") ?? "design"      // the state item's own `kind` is "overlay"; the overlay's is its type
        for k in ["anim_in", "anim_out"] {
            if var a = req[k] as? [String: Any], a["duration_us"] == nil, let ms = a["duration_ms"] as? Double ?? (a["duration_ms"] as? Int).map(Double.init) {
                a["duration_us"] = Int(ms * 1000); a.removeValue(forKey: "duration_ms"); req[k] = a
            }
        }
        var body: [String: Any] = ["op": "design_preview", "overlay": req, "width": width, "moment": moment, "at_ms": atMs]
        if let safeArea { body["safe_area"] = safeArea }
        if transparent { body["bg"] = "none" }
        return body
    }

    /// The picture of a title or overlay of any kind for the editor, or nil when the host cannot draw one or the request is
    /// refused (an older engine draws designed titles only).
    public func designPreview(overlay: [String: Any], width: Int = 640, moment: String = "hold", atMs: Int = 0, safeArea: String? = nil, transparent: Bool = false) async -> CGImage? {
        let payload = UncheckedBox(Self.previewRequest(overlay: overlay, width: width, moment: moment, atMs: atMs, safeArea: safeArea, transparent: transparent))
        let transport = client.transport
        await previewGate.enter(); defer { previewGate.leave() }
        let result: (width: Int, height: Int, rgba: Data)? = await Task.detached {
            guard let data = try? JSONSerialization.data(withJSONObject: payload.value) else { return nil }
            return transport.designPreview(String(decoding: data, as: UTF8.self))
        }.value
        guard let result else { return nil }
        guard let provider = CGDataProvider(data: result.rgba as CFData) else { return nil }
        return CGImage(width: result.width, height: result.height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: result.width * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    // MARK: source pictures for the Effects panel (design/STUDIO-EFFECTS.md 6)

    /// The source the Effects panel was last on: an operator's pick holds while the panel is closed and opened again.
    public var effectsSource: String?

    /// Ask the engine for raw pictures of these sources (`thumbnails_watch` under the client `effects`, its own request, so the
    /// strip's is untouched). Renew it every few seconds while the panel is open.
    public func watchSourcePictures(_ ids: [String], maxW: Int = 480, fps: Int = 5) async {
        let transport = client.transport
        let ids = Array(ids.prefix(16))
        await Task.detached { StudioPictureRequests.watchThumbnails(transport, client: "effects", sources: ids, maxW: maxW, fps: fps) }.value
    }
    public func unwatchSourcePictures() async {
        let transport = client.transport
        await Task.detached { StudioPictureRequests.unwatchThumbnails(transport, client: "effects") }.value
    }
    /// The newest raw picture of a source (`source:<id>`, not turned, mirrored or cropped), or nil when there is none yet. An
    /// older engine has no `source:` key: then the bare id, which is the source's own picture unless a scene has its id.
    public func sourcePicture(_ id: String, width: Int) async -> CGImage? {
        let transport = client.transport
        return await Task.detached {
            StudioPictureRequests.thumbnail(transport, id: "source:" + id, width: width) ?? StudioPictureRequests.thumbnail(transport, id: id, width: width)
        }.value
    }
    /// The version of a thumbnail (it goes up each time the engine makes a new one), from the `thumbnails` state item.
    public func pictureVersion(_ key: String) -> Int {
        Int(state.items("thumbnails").first?.raw["versions"]?[key]?.double ?? -1)
    }

    // MARK: the edit canvas (design/STUDIO-POLISH.md 2.2)

    /// An editor opened on this title or overlay. Nothing goes on air: the canvas only shows what it would look like.
    public func beginEditPreview(overlayID: String, image: CGImage? = nil) {
        let on = state.items("overlay").first { $0.itemID == overlayID }?.raw["on"]?.bool ?? false
        editPreview = StudioEditPreview(overlayID: overlayID, image: on ? nil : image, onAir: on, unavailable: false)
    }

    /// The editor closed (Done, Esc, the panel closed, another panel opened, the item deleted): the canvas goes away.
    public func endEditPreview() { editPreview = nil }

    /// Draw the edit canvas again from `overlay` (the state item with the editor's unsent changes). An item that is on air is
    /// already in the program picture, so nothing is drawn over it (no doubled title). When the engine cannot draw the item the
    /// canvas says so and the options still work.
    public func refreshEditPreview(overlay: [String: Any], width: Int, moment: String = "hold", atMs: Int = 0, safeArea: String? = nil) async {
        guard let id = overlay["id"] as? String, editPreview?.overlayID == id else { return }
        let on = state.items("overlay").first { $0.itemID == id }?.raw["on"]?.bool ?? (overlay["on"] as? Bool ?? false)
        if on { editPreview = StudioEditPreview(overlayID: id, image: nil, onAir: true, unavailable: false); return }
        let image = await designPreview(overlay: overlay, width: width, moment: moment, atMs: atMs, safeArea: safeArea, transparent: true)
        guard editPreview?.overlayID == id else { return }       // closed, or another item opened, while the engine drew
        editPreview = StudioEditPreview(overlayID: id, image: image, onAir: false, unavailable: image == nil)
    }
}

/// What kind of message the bar on the picture shows.
public enum StudioMessageKind: String, Sendable { case hint, error }

/// The edit canvas: which item is being edited, the engine's picture of it, whether it is on air (then the program picture already
/// shows it and no picture is laid over), and whether the engine could not draw it.
public struct StudioEditPreview: Equatable {
    public var overlayID: String
    public var image: CGImage?
    public var onAir: Bool
    public var unavailable: Bool
    public init(overlayID: String, image: CGImage? = nil, onAir: Bool = false, unavailable: Bool = false) {
        self.overlayID = overlayID; self.image = image; self.onAir = onAir; self.unavailable = unavailable
    }
    public static func == (a: StudioEditPreview, b: StudioEditPreview) -> Bool {
        a.overlayID == b.overlayID && a.onAir == b.onAir && a.unavailable == b.unavailable && a.image === b.image
    }
}


/// A turn-taking gate for design pictures (main actor only).
@MainActor
final class PreviewGate {
    private var busy = false
    private var waiting: [CheckedContinuation<Void, Never>] = []
    func enter() async {
        if !busy { busy = true; return }
        await withCheckedContinuation { waiting.append($0) }
    }
    func leave() {
        if waiting.isEmpty { busy = false } else { waiting.removeFirst().resume() }
    }
}

/// Why the paywall opened: the feature that was refused and the plan the engine was on (`free` or `expired`).
public struct StudioPaywallRequest: Identifiable, Equatable {
    public var id = UUID()
    public var feature: String
    public var plan: String
    public init(feature: String, plan: String) { self.feature = feature; self.plan = plan }
    /// The request for an engine refusal (`{"ok":false,"code":"paid_feature","feature":…,"plan":…}`, as a press answer or
    /// `snapeye_studio_refusal` gives it); nil for anything that is not a paid-feature refusal.
    public init?(refusal json: String) {
        guard let o = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any],
              o["code"] as? String == "paid_feature" else { return nil }
        self.init(feature: o["feature"] as? String ?? "live", plan: o["plan"] as? String ?? "free")
    }
}
