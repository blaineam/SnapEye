import Foundation

/// A JSON value, for the parts of Studio's state whose shape belongs to the engine (items carry different
/// fields per kind). Typed accessors below read what the views need.
public enum JSONValue: Equatable, Sendable, Codable {
    case null, bool(Bool), number(Double), string(String), array([JSONValue]), object([String: JSONValue])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let b = try? c.decode(Bool.self) { self = .bool(b) }
        else if let n = try? c.decode(Double.self) { self = .number(n) }
        else if let s = try? c.decode(String.self) { self = .string(s) }
        else if let a = try? c.decode([JSONValue].self) { self = .array(a) }
        else { self = .object(try c.decode([String: JSONValue].self)) }
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let b): try c.encode(b)
        case .number(let n): try c.encode(n)
        case .string(let s): try c.encode(s)
        case .array(let a): try c.encode(a)
        case .object(let o): try c.encode(o)
        }
    }
    public subscript(key: String) -> JSONValue? { if case .object(let o) = self { return o[key] }; return nil }
    public var string: String? { if case .string(let s) = self { return s }; return nil }
    public var double: Double? { if case .number(let n) = self { return n }; return nil }
    public var bool: Bool? { if case .bool(let b) = self { return b }; return nil }
    public var array: [JSONValue]? { if case .array(let a) = self { return a }; return nil }
    public var object: [String: JSONValue]? { if case .object(let o) = self { return o }; return nil }
}

/// What a request goes through: the engine's C function on a device, a fake in tests. One request, one reply,
/// both JSON text (design/STUDIO-PROTOCOL.md). It may block, so callers use it off the main thread.
public protocol StudioTransport: AnyObject, Sendable {
    func send(_ request: String) -> String?
    /// A designed title drawn for the editor (the engine's `snapeye_studio_design_preview`): RGBA, top row first. Hosts that
    /// cannot draw one return nil and the editor says the preview is not available.
    func designPreview(_ request: String) -> (width: Int, height: Int, rgba: Data)?
}

public extension StudioTransport {
    func designPreview(_ request: String) -> (width: Int, height: Int, rgba: Data)? { nil }
}

public struct StudioControl: Equatable, Sendable, Decodable, Identifiable {
    public var id: String
    public var label: String
    public var active: Bool
    public var primary: Bool
    public var disabled: Bool
}

public struct StudioOption: Equatable, Sendable, Decodable, Identifiable {
    public var id: String
    public var label: String
    public var type: String           // toggle, select, range, note
    public var value: JSONValue?
    public var min: Double?
    public var max: Double?
    public var choices: [[String]]?
    public var hint: String?
    public var number: Double { value?.double ?? 0 }
    public var text: String { value?.string ?? "" }
}

/// One list entry. The kind decides which fields are meaningful; the rest stay in `raw`.
public struct StudioItem: Equatable, Sendable, Decodable, Identifiable {
    public var kind: String
    public var itemID: String
    public var name: String
    public var raw: JSONValue
    public var id: String { kind + ":" + itemID }
    public init(from decoder: Decoder) throws {
        let v = try JSONValue(from: decoder)
        raw = v
        kind = v["kind"]?.string ?? ""
        itemID = v["id"]?.string ?? v["channel"]?.string ?? v["kind"]?.string ?? ""
        name = v["name"]?.string ?? itemID
    }
    /// The same entry with a made-up name (a clip from an older build is called `picked-<UUID>`) shown as "Video" and its date.
    func displayed(dates: [String: Date]) -> StudioItem {
        guard name.hasPrefix("picked-"), ClipNames.isMachineName(name) else { return self }
        var i = self
        i.name = ClipNames.videoName(date: dates[itemID] ?? dates[name])
        return i
    }
    public var program: Bool { raw["program"]?.bool ?? false }
    public var preview: Bool { raw["preview"]?.bool ?? false }
    public var mute: Bool { raw["mute"]?.bool ?? false }
    public var peakDB: Double { raw["peak_db"]?.double ?? -100 }
    public var current: Bool { raw["current"]?.bool ?? false }
}

public struct StudioState: Equatable, Sendable, Decodable {
    public var title: String
    public var status: String
    public var live: Bool
    public var controls: [StudioControl]
    public var options: [StudioOption]
    public var items: [StudioItem]
    public var preview: JSONValue

    public static let empty = StudioState(title: "", status: "", live: false, controls: [], options: [], items: [], preview: .null)
    public init(title: String, status: String, live: Bool, controls: [StudioControl], options: [StudioOption], items: [StudioItem], preview: JSONValue) {
        self.title = title; self.status = status; self.live = live; self.controls = controls; self.options = options; self.items = items; self.preview = preview
    }

    /// Clips an older build named `picked-<UUID>` are shown as "Video" and the day they were brought in (display only: ids stay).
    func readableNames() -> StudioState {
        guard items.contains(where: { $0.name.hasPrefix("picked-") }) else { return self }
        var dates: [String: Date] = [:]
        for i in items where i.kind == "clip" || i.kind == "media_item" {
            if let path = i.raw["path"]?.string, let d = ClipNames.fileDate(path) { dates[i.itemID] = d }
        }
        var s = self
        s.items = items.map { $0.displayed(dates: dates) }
        return s
    }

    public func control(_ id: String) -> StudioControl? { controls.first { $0.id == id } }
    public func option(_ id: String) -> StudioOption? { options.first { $0.id == id } }
    public func items(_ kind: String) -> [StudioItem] { items.filter { $0.kind == kind } }
    public var scenes: [StudioItem] { items("scene") }
    /// The scenes a strip shows: the engine's holding card and audio-only scene stay out until they are used (`hidden`).
    public var stripScenes: [StudioItem] { scenes.filter { $0.raw["hidden"]?.bool != true } }
    public var cues: [StudioItem] { items("cue") }
    public var channels: [StudioItem] { items("channel") }
    public var buses: [StudioItem] { items("bus") }
    public var follow: StudioItem? { items("follow").first }
    public var titleControls: [StudioControl] { controls.filter { $0.id.hasPrefix("title:") } }
    /// idle, preparing (the recording is starting; pressing record again cancels) or recording.
    public var recordingPhase: String {
        if let p = items("recording").first?.raw["phase"]?.string { return p }
        return (control("record")?.active ?? false) ? "recording" : "idle"
    }
    public var recording: Bool { recordingPhase == "recording" }
    public var preparingRecording: Bool { recordingPhase == "preparing" }
    /// What the engine says about the paid plan (design/studio-paid.md, "The state item"); nil from an engine that has no gate.
    public var entitlement: StudioEntitlementState? {
        guard let e = items("entitlement").first else { return nil }
        return StudioEntitlementState(plan: e.raw["plan"]?.string ?? "free", locked: (e.raw["locked"]?.array ?? []).compactMap(\.string), enforced: e.raw["enforced"]?.bool ?? false)
    }
    public var programScene: String? { preview["program"]?.string }
    public var previewScene: String? { preview["preview"]?.string }
    /// The clean-up block for one mixer channel, if the engine offers it.
    public func cleanup(for channel: String) -> StudioItem? { items("cleanup").first { $0.raw["channel"]?.string == channel } }
}

/// A video file in the media pool.
public struct MediaItem: Equatable, Sendable, Identifiable {
    public var id: String, name: String, path: String
    public var durationUs: Int64, sizeBytes: Int64
    public var hasAudio: Bool, inUse: Bool
    public var width: Int, height: Int
    public var thumbnail: String?
    public var durationSeconds: Double { Double(durationUs) / 1e6 }
}

/// A clip: a pool file played as a source on a scene, with a transport.
public struct MediaClip: Equatable, Sendable, Identifiable {
    public var id: String, name: String
    /// idle, playing, paused or ended.
    public var state: String
    public var positionUs: Int64, durationUs: Int64
    public var volume: Double
    public var loop: Bool, audio: Bool, black: Bool
    public var playOnTake: Bool = true
    public var sceneId: String?
    /// The pool file this clip plays (the id `media_remove` takes), the file's path, and why the engine would refuse to remove it
    /// right now (`media_on_air`, `media_in_preview`, `media_playing`, `media_recorded`), nil when it can go.
    public var mediaID: String?
    public var path: String = ""
    public var removeBlocked: String?
    /// Decoder health (design/STUDIO-PROTOCOL.md "Decoder health"): loading, or could not play, with the reason in words.
    public var preparing: Bool = false, failed: Bool = false
    public var reason: String?
    public var playing: Bool { state == "playing" }
    public var progress: Double { durationUs > 0 ? min(1, max(0, Double(positionUs) / Double(durationUs))) : 0 }
}

extension StudioState {
    public var mediaPool: [MediaItem] {
        items("media_item").map { i in
            let r = i.raw
            return MediaItem(id: i.itemID, name: i.name, path: r["path"]?.string ?? "", durationUs: Int64(r["duration_us"]?.double ?? 0),
                             sizeBytes: Int64(r["size_bytes"]?.double ?? 0), hasAudio: r["has_audio"]?.bool ?? false, inUse: r["in_use"]?.bool ?? false,
                             width: Int(r["width"]?.double ?? 0), height: Int(r["height"]?.double ?? 0), thumbnail: r["thumbnail"]?.string)
        }
    }
    /// The clips, as the engine sends them (`kind: "clip"`, design/STUDIO-PROTOCOL.md "Media clips": `position_us` and
    /// `duration_us` in microseconds, `hasAudio`, `loop`, `volume`, `playOnTake`, `sceneId`, `black`).
    public var clips: [MediaClip] {
        items("clip").map { i in
            let r = i.raw
            var c = MediaClip(id: i.itemID, name: i.name, state: r["state"]?.string ?? "idle",
                               positionUs: Int64(r["position_us"]?.double ?? ((r["positionMs"]?.double ?? 0) * 1000)),
                               durationUs: Int64(r["duration_us"]?.double ?? ((r["durationMs"]?.double ?? 0) * 1000)),
                               volume: r["volume"]?.double ?? 1, loop: r["loop"]?.bool ?? false,
                               audio: r["hasAudio"]?.bool ?? false, black: r["black"]?.bool ?? false)
            c.playOnTake = r["playOnTake"]?.bool ?? true
            c.sceneId = r["sceneId"]?.string
            c.mediaID = r["media"]?.string
            c.path = r["path"]?.string ?? ""
            c.removeBlocked = r["remove_blocked"]?.string
            c.preparing = r["preparing"]?.bool ?? (c.state == "preparing")
            c.failed = r["failed"]?.bool ?? (c.state == "error")
            c.reason = r["reason"]?.string ?? r["error"]?.string
            return c
        }
    }
}

public struct StudioError: Error, LocalizedError, Equatable {
    public var message: String
    /// The engine's refusal code (`paid_feature` when recording or going live needs the plan), `feature` is `recording` or `live`.
    public var code: String?
    public var feature: String?
    public var plan: String?
    public var errorDescription: String? { message }
    public init(message: String, code: String? = nil, feature: String? = nil, plan: String? = nil) { self.message = message; self.code = code; self.feature = feature; self.plan = plan }
}

/// Typed face on the JSON protocol: `state`, `press` and `set_option`, each returning the new state.
public struct StudioClient: Sendable {
    public let transport: StudioTransport
    private let catalogs = StudioCatalogs()
    public init(transport: StudioTransport) { self.transport = transport }

    public func state() throws -> StudioState { try call(["op": "state"]) }
    @discardableResult
    public func press(_ id: String, arg: Any? = nil) throws -> StudioState {
        var r: [String: Any] = ["op": "press", "id": id]
        if let arg { r["arg"] = arg }
        return try call(r)
    }
    @discardableResult
    public func set(option id: String, value: Any) throws -> StudioState { try call(["op": "set_option", "id": id, "value": value]) }

    func call(_ request: [String: Any]) throws -> StudioState {
        var slim = request
        slim["slim"] = true       // the live part only; catalogs are fetched when their revision changes (an engine without this ignores it)
        let data = try JSONSerialization.data(withJSONObject: slim)
        guard var reply = transport.send(String(decoding: data, as: UTF8.self)) else { throw StudioError(message: tr("Studio did not answer.")) }
        reply = catalogs.expand(reply: reply, using: transport)
        struct Reply: Decodable {
            var ok: Bool; var error: String?; var code: String?; var feature: String?; var plan: String?; var state: StudioState?
            private enum Keys: String, CodingKey { case ok, error, code, feature, plan, state }
            // The words around a refusal are read one by one: an odd one of them never hides the answer.
            init(from decoder: Decoder) throws {
                let c = try decoder.container(keyedBy: Keys.self)
                ok = try c.decode(Bool.self, forKey: .ok)
                error = (try? c.decodeIfPresent(String.self, forKey: .error)) ?? nil
                code = (try? c.decodeIfPresent(String.self, forKey: .code)) ?? nil
                feature = (try? c.decodeIfPresent(String.self, forKey: .feature)) ?? nil
                plan = (try? c.decodeIfPresent(String.self, forKey: .plan)) ?? nil
                state = try c.decodeIfPresent(StudioState.self, forKey: .state)?.readableNames()
            }
        }
        let r: Reply
        do { r = try JSONDecoder().decode(Reply.self, from: Data(reply.utf8)) }
        catch {
            WireDiary.note(error, reply: reply, request: slim)
            throw StudioError(message: tr("Studio sent something this app does not understand."))
        }
        guard r.ok else { throw StudioError(message: StudioRefusal.words(code: r.code) ?? r.error.map { tr($0) } ?? tr("Studio refused that."), code: r.code, feature: r.feature, plan: r.plan) }
        guard let s = r.state else { throw StudioError(message: tr("Studio sent no state.")) }
        return s
    }
}

/// Plain words for the engine's refusal codes (design/STUDIO-PROTOCOL.md): the engine's own sentence is English for logs only.
public enum StudioRefusal {
    public static func words(code: String?) -> String? {
        switch code {
        case "unknown_scene": return String(localized: "That scene is not in this show any more.")
        case "unknown_layout": return String(localized: "That layout is not available.")
        case "unknown_source": return String(localized: "That source is not in this show any more.")
        case "layout_no_slots": return String(localized: "This scene has nothing placed in it yet, so it cannot take a layout.")
        case "layout_nothing_to_show": return String(localized: "Add a camera or a source first, then choose a layout.")
        case "bad_slots": return String(localized: "Those positions do not fit this layout.")
        case "paid_feature": return tr("Recording and going live need SnapEye Studio. You can try everything else.")
        case "computer_only": return String(localized: "Set that up on the computer. From here you can run the show.")   // a paired computer refuses set-up from a phone
        default: return nil
        }
    }
}

/// The catalogs of a slim state (design/STUDIO-PROTOCOL.md "Slim state and catalogs"), kept by revision and merged back so the
/// views see the full shape and need no other change.
final class StudioCatalogs: @unchecked Sendable {
    private let lock = NSLock()
    private var held: [String: (rev: String, catalog: [String: Any])] = [:]

    /// The reply with its catalog items replaced by the catalogs themselves. A reply with none (a full state) is returned as it is.
    func expand(reply: String, using transport: StudioTransport) -> String {
        guard reply.contains("\"catalog\""),
              var top = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any],
              var state = top["state"] as? [String: Any], let items = state["items"] as? [[String: Any]] else { return reply }
        let refs = items.filter { $0["kind"] as? String == "catalog" }
        guard !refs.isEmpty else { return reply }
        var live = items.filter { $0["kind"] as? String != "catalog" }
        var usual: [String: Any] = [:]
        for ref in refs {
            guard let name = ref["name"] as? String else { continue }
            let rev = Self.revision(ref["rev"])
            lock.lock(); let have = held[name]; lock.unlock()
            var catalog = have?.rev == rev ? have?.catalog : nil
            if catalog == nil { catalog = fetch(name, using: transport) }
            guard let catalog else { continue }
            lock.lock(); held[name] = (rev, catalog); lock.unlock()
            Self.merge(name, catalog, into: &live)
            if name == "static", let d = catalog["defaults"] as? [String: Any] { usual = d }
        }
        // What a slim state leaves out because it is the usual value.
        if let byKind = usual["items"] as? [String: Any] {
            live = live.map { item in (byKind[item["kind"] as? String ?? ""] as? [String: Any]).map { Self.putBack(item, $0) } ?? item }
        }
        if let d = usual["controls"] as? [String: Any], let controls = state["controls"] as? [[String: Any]] {
            state["controls"] = controls.map { Self.putBack($0, d) }
        }
        state["items"] = live
        top["state"] = state
        guard let out = try? JSONSerialization.data(withJSONObject: top) else { return reply }
        return String(decoding: out, as: UTF8.self)
    }

    /// Missing plain values and lists are filled from `usual`; objects are gone into, never added.
    static func putBack(_ thing: [String: Any], _ usual: [String: Any]) -> [String: Any] {
        var out = thing
        for (key, d) in usual {
            if let d = d as? [String: Any] {
                if let inner = out[key] as? [String: Any] { out[key] = putBack(inner, d) }
            } else if out[key] == nil { out[key] = d }
        }
        return out
    }

    private static func revision(_ value: Any?) -> String { value.map { "\($0)" } ?? "" }

    private func fetch(_ name: String, using transport: StudioTransport) -> [String: Any]? {
        guard let data = try? JSONSerialization.data(withJSONObject: ["op": "catalog", "name": name]),
              let reply = transport.send(String(decoding: data, as: UTF8.self)),
              let o = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any], o["ok"] as? Bool == true else { return nil }
        return o["catalog"] as? [String: Any]
    }

    static func merge(_ name: String, _ catalog: [String: Any], into items: inout [[String: Any]]) {
        switch name {
        case "layouts":
            for i in items.indices where items[i]["kind"] as? String == "layout" {
                if let id = items[i]["id"] as? String, let tiles = catalog[id] { items[i]["tiles"] = tiles }
            }
        case "titles":
            let gallery = catalog["gallery"] as? [Any] ?? []
            for i in items.indices where items[i]["kind"] as? String == "titles" {
                items[i]["gallery"] = gallery + (items[i]["gallery"] as? [Any] ?? [])
            }
            items.append(contentsOf: catalog["items"] as? [[String: Any]] ?? [])
        default:
            for (key, value) in catalog {
                if key == "stream_presets" {
                    for i in items.indices where items[i]["kind"] as? String == "stream" { items[i]["presets"] = value }
                } else if key == "plugin_catalog", let item = value as? [String: Any] {
                    items.append(item)
                } else if let dot = key.firstIndex(of: ".") {
                    let kind = String(key[..<dot]), field = String(key[key.index(after: dot)...])
                    for i in items.indices where items[i]["kind"] as? String == kind { items[i][field] = value }
                }
            }
        }
    }
}

/// The `entitlement` item of the state: which plan the engine runs, and which features it has locked (`recording`, `live`).
public struct StudioEntitlementState: Equatable, Sendable {
    public var plan: String
    public var locked: [String]
    public var enforced: Bool
    public init(plan: String, locked: [String], enforced: Bool) { self.plan = plan; self.locked = locked; self.enforced = enforced }
    public func isLocked(_ feature: String) -> Bool { enforced && locked.contains(feature) }
}

/// An element of a list that may be unreadable: it comes back nil and the rest of the list is kept, so one bad control, option or
/// item can never blank the whole Studio.
struct Lossy<T: Decodable>: Decodable {
    var value: T?
    init(from decoder: Decoder) throws { value = try? T(from: decoder) }
}

extension StudioControl {
    private enum Keys: String, CodingKey { case id, label, active, primary, disabled }
    /// Only the id is needed; a control that leaves the rest out has the usual values (a slim state leaves them out).
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        label = (try? c.decodeIfPresent(String.self, forKey: .label)) ?? id
        active = (try? c.decodeIfPresent(Bool.self, forKey: .active)) ?? false
        primary = (try? c.decodeIfPresent(Bool.self, forKey: .primary)) ?? false
        disabled = (try? c.decodeIfPresent(Bool.self, forKey: .disabled)) ?? false
    }
}

extension StudioOption {
    private enum Keys: String, CodingKey { case id, label, type, value, min, max, choices, hint }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        label = (try? c.decodeIfPresent(String.self, forKey: .label)) ?? id
        type = (try? c.decodeIfPresent(String.self, forKey: .type)) ?? "note"
        value = try? c.decodeIfPresent(JSONValue.self, forKey: .value)
        min = try? c.decodeIfPresent(Double.self, forKey: .min)
        max = try? c.decodeIfPresent(Double.self, forKey: .max)
        choices = try? c.decodeIfPresent([[String]].self, forKey: .choices)
        hint = try? c.decodeIfPresent(String.self, forKey: .hint)
    }
}

extension StudioState {
    private enum Keys: String, CodingKey { case title, status, live, controls, options, items, preview }
    /// Every part is read on its own: a part or an element that cannot be read is left out, the rest of the state is kept.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        title = (try? c.decodeIfPresent(String.self, forKey: .title)) ?? ""
        status = (try? c.decodeIfPresent(String.self, forKey: .status)) ?? ""
        live = (try? c.decodeIfPresent(Bool.self, forKey: .live)) ?? false
        controls = ((try? c.decodeIfPresent([Lossy<StudioControl>].self, forKey: .controls)) ?? nil)?.compactMap(\.value) ?? []
        options = ((try? c.decodeIfPresent([Lossy<StudioOption>].self, forKey: .options)) ?? nil)?.compactMap(\.value) ?? []
        items = ((try? c.decodeIfPresent([Lossy<StudioItem>].self, forKey: .items)) ?? nil)?.compactMap(\.value) ?? []
        preview = ((try? c.decodeIfPresent(JSONValue.self, forKey: .preview)) ?? nil) ?? .null
    }
}

/// What the app could not read from the engine, kept where it can be found afterwards: the reason, and the start of the reply.
/// (The banner says it in plain words; this is the part for finding the cause.)
public enum WireDiary {
    public static let fileName = "studio-wire-errors.log"
    nonisolated(unsafe) public static var directory: URL? = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?.appendingPathComponent("Studio projects")
    private static let lock = NSLock()

    public static func note(_ error: Error, reply: String, request: [String: Any]) {
        let op = (request["op"] as? String ?? "?") + ((request["id"] as? String).map { " " + $0 } ?? "")
        let why: String
        if let e = error as? DecodingError {
            switch e {
            case .typeMismatch(let t, let c): why = "type mismatch \(t) at \(path(c))"
            case .valueNotFound(let t, let c): why = "value not found \(t) at \(path(c))"
            case .keyNotFound(let k, let c): why = "key not found \(k.stringValue) at \(path(c))"
            case .dataCorrupted(let c): why = "data corrupted at \(path(c)): \(c.debugDescription)"
            @unknown default: why = "\(e)"
            }
        } else { why = "\(error)" }
        let line = "\(Date()) \(op): \(why) | \(reply.count) bytes | \(reply.prefix(240))\n"
        NSLog("SnapEye wire: %@", line)
        guard let dir = directory else { return }
        lock.lock(); defer { lock.unlock() }
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(fileName)
        var text = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
        text += line
        if text.count > 20_000 { text = String(text.suffix(10_000)) }
        try? text.write(to: url, atomically: true, encoding: .utf8)
    }
    private static func path(_ c: DecodingError.Context) -> String { c.codingPath.map(\.stringValue).joined(separator: ".") }
}
