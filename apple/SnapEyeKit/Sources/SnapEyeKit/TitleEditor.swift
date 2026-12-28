import SwiftUI

// MARK: - The list's row (pure, tested)

/// One row of "In this show": any overlay the show has, whatever its kind. Every row can be edited, shown or hidden, and
/// deleted (design/STUDIO-POLISH.md 2.1).
public struct StudioTitleRow: Identifiable, Equatable, Sendable {
    public var id: String
    public var name: String
    /// design, lower_third, banner, ticker, countdown, image, social or comment.
    public var kind: String
    public var on: Bool
    /// The stage (scene) it belongs to; nil when it shows on every stage. An engine that has no stages for titles sends neither
    /// key, and then every title is on every stage, as it always was.
    public var scene: String?
    public var isGlobal: Bool { scene == nil }

    public init?(_ item: StudioItem) {
        guard item.kind == "overlay" else { return nil }
        id = item.itemID; name = item.name
        kind = item.raw["overlay_kind"]?.string ?? (item.raw["design"] != nil ? "design" : "")
        on = item.raw["on"]?.bool ?? false
        scene = (item.raw["global"]?.bool ?? true) ? nil : item.raw["scene"]?.string
    }
    /// Every title and overlay of the show, whatever stage it belongs to.
    public static func allRows(_ state: StudioState) -> [StudioTitleRow] { state.items("overlay").compactMap(StudioTitleRow.init) }
    /// What the Titles panel lists: those of the stage on air and those shown on every stage. The others are on their own stages
    /// (`elsewhere` counts them) and appear when that stage is on air.
    public static func rows(_ state: StudioState) -> [StudioTitleRow] { allRows(state).filter { $0.belongs(to: state.programScene) } }
    public static func elsewhere(_ state: StudioState) -> Int { allRows(state).count - rows(state).count }
    /// Whether it is listed with `stage` on air: shown on every stage, or this stage's own. With no stage on air only the global ones.
    public func belongs(to stage: String?) -> Bool { scene == nil || scene == stage }
    /// Where a row says it is: "Every stage", or the stage's name.
    public func stageLabel(_ state: StudioState) -> String {
        guard let scene else { return tr("Every stage") }
        return state.scenes.first { $0.itemID == scene }?.name ?? scene
    }

    public var isDesign: Bool { kind == "design" }
    /// The kind in helper text, as an English key.
    public var kindLabel: String { StudioOverlayKind.label(kind) }
    /// Every row has Edit.
    public var editID: String { "studio-title-edit-" + id }
    public var togglePress: (id: String, arg: [String: Any]) { (on ? "overlay_hide" : "overlay_show", ["id": id]) }
    public var deletePress: (id: String, arg: [String: Any]) { (isDesign ? "design_delete" : "overlay_delete", ["id": id]) }
    public var canDuplicate: Bool { isDesign }
}

extension StudioItem {
    /// An item made from its JSON (the editor's local draft).
    init(raw v: JSONValue) {
        raw = v
        kind = v["kind"]?.string ?? ""
        itemID = v["id"]?.string ?? v["channel"]?.string ?? v["kind"]?.string ?? ""
        name = v["name"]?.string ?? itemID
    }
}

extension JSONValue {
    /// From Foundation objects (a request, a draft).
    init(any v: Any) {
        switch v {
        case let d as [String: Any]: self = .object(d.mapValues { JSONValue(any: $0) })
        case let a as [Any]: self = .array(a.map { JSONValue(any: $0) })
        case let s as String: self = .string(s)
        case let n as NSNumber: self = CFGetTypeID(n) == CFBooleanGetTypeID() ? .bool(n.boolValue) : .number(n.doubleValue)
        default: self = .null
        }
    }
}

// MARK: - The editor's view model

/// One open editor: which item, which group is showing, the play position, and the local draft. A change is applied to the
/// draft first (the edit canvas redraws from it at once) and then sent: text after 150 ms without typing and on blur or Return,
/// a slider on release.
@MainActor
public final class TitleEditSession: ObservableObject {
    public enum Tab: String, CaseIterable, Sendable {
        case text, look, position, timing, layers
        /// The group's name, as an English key.
        public var title: String { ["text": "Text", "look": "Look", "position": "Position", "timing": "Timing", "layers": "Layers"][rawValue] ?? rawValue }
    }
    /// What happens to a change after the draft has it: nothing yet (a slider still moving), sent after the pause, sent now.
    public enum Send: Sendable { case preview, soon, now }

    public let model: StudioModel
    public let overlayID: String
    @Published public var tab: Tab = .text
    /// The selected layer of a designed title.
    @Published public var selected: String?
    /// The play position, ms.
    @Published public var t = 0
    @Published public var playing = false
    /// Changes the engine has not confirmed yet, in the shape they are sent.
    @Published public private(set) var local: [String: Any] = [:]
    @Published public private(set) var localLayers: [String: [String: Any]] = [:]
    @Published public private(set) var generation = 0
    public var debounce: Duration = .milliseconds(150)
    /// A picture to start with (a screenshot or a test does not wait for the first draw).
    public let initialPreview: CGImage?

    private var pending: [String: Any] = [:]
    private var pendingLayers: [String: [String: Any]] = [:]
    private var timer: Task<Void, Never>?
    private var sending = false
    private var edits = 0

    public init(model: StudioModel, overlayID: String, initialPreview: CGImage? = nil, begin: Bool = true) {
        self.model = model; self.overlayID = overlayID; self.initialPreview = initialPreview
        if begin { self.begin() }
    }

    /// Tell the model an editor is open (nothing goes on air).
    public func begin() {
        if model.editPreview?.overlayID != overlayID { model.beginEditPreview(overlayID: overlayID, image: initialPreview) }
        if selected == nil { selected = item.flatMap(TitleOverlay.init)?.layers.first?["id"]?.string }
    }

    public var item: StudioItem? { model.state.items("overlay").first { $0.itemID == overlayID } }
    public var kind: String { item.flatMap(StudioTitleRow.init)?.kind ?? "" }
    public var isDesign: Bool { kind == "design" }
    public var isOn: Bool { item?.raw["on"]?.bool ?? false }
    /// The project's safe area ("off", "action", "title"): titles are placed inside it on air.
    public var safeArea: String { model.state.items("bug_settings").first?.raw["safe_area"]?.string ?? "off" }
    public var tabs: [Tab] { isDesign ? Tab.allCases : Tab.allCases.filter { $0 != .layers } }

    /// The state item with the unsent changes applied: what the canvas draws and the fields show.
    public var draftObject: [String: Any]? {
        guard let base = item?.raw.foundation as? [String: Any] else { return nil }
        return Self.applied(local, layers: localLayers, to: base)
    }
    public var draft: StudioItem? { draftObject.map { StudioItem(raw: JSONValue(any: $0)) } }

    // MARK: changes

    /// Change the item: `patch` is in the shape `overlay_edit` and `design_edit` take.
    public func edit(_ patch: [String: Any], _ how: Send = .now) {
        local = Self.merged(patch, into: local); generation += 1; edits += 1
        guard how != .preview else { return }
        pending = Self.merged(patch, into: pending)
        schedule(how)
    }
    /// Change one layer of a designed title (`design_layer_edit`'s patch).
    public func editLayer(_ layer: String, _ patch: [String: Any], _ how: Send = .now) {
        localLayers[layer] = Self.merged(patch, into: localLayers[layer] ?? [:]); generation += 1; edits += 1
        guard how != .preview else { return }
        pendingLayers[layer] = Self.merged(patch, into: pendingLayers[layer] ?? [:])
        schedule(how)
    }
    private func schedule(_ how: Send) {
        timer?.cancel()
        let wait = how == .soon ? debounce : .zero
        timer = Task { [weak self] in
            if wait > .zero { try? await Task.sleep(for: wait) }
            guard !Task.isCancelled, let self else { return }
            self.timer = nil
            await self.flush()
        }
    }
    /// Send what is waiting now (blur, Return, Done, Show, before a structural change).
    public func commit() { Task { await flush() } }

    /// Send every waiting change, in order. One sender at a time: a change made while one is in flight goes out after it, so the
    /// engine never ends on an older value.
    public func flush() async {
        timer?.cancel(); timer = nil
        guard !sending else { return }
        sending = true; defer { sending = false }
        var mark = edits
        while !pending.isEmpty || !pendingLayers.isEmpty {
            let top = pending, layers = pendingLayers
            pending = [:]; pendingLayers = [:]; mark = edits
            let design = isDesign
            if !top.isEmpty { var a = top; a["id"] = overlayID; await model.press(design ? "design_edit" : "overlay_edit", arg: a) }
            for (layer, p) in layers { await model.press("design_layer_edit", arg: ["id": overlayID, "layer": layer, "patch": p]) }
        }
        // The engine's state now has everything (or refused it): the draft goes, unless something newer is still only local.
        if mark == edits { local = [:]; localLayers = [:] }
    }

    /// Done, Esc, the panel closed, another panel opened, the item deleted.
    public func close() async {
        playing = false
        await flush()
        if model.editPreview?.overlayID == overlayID { model.endEditPreview() }
    }

    // MARK: the play row

    /// Entrance, time on air and exit in ms. The real "Time on air" is the hold; 2 s when it is "Until hidden".
    public var timeline: (inMs: Int, holdMs: Int, outMs: Int) {
        guard let d = draft else { return (0, 2000, 0) }
        let hold = d.raw["hold_ms"]?.double.map { Int($0) } ?? 0
        let holdMs = hold > 0 ? hold : 2000
        if let ov = TitleOverlay(d) {
            let i = ov.anim("anim_in"), o = ov.anim("anim_out")
            return (TitleTimeline.total(durationMs: i.ms, staggerMs: i.staggerMs, steps: ov.steps), holdMs, TitleTimeline.total(durationMs: o.ms, staggerMs: o.staggerMs, steps: ov.steps))
        }
        return (Int(d.raw["anim_in"]?["duration_ms"]?.double ?? 0), holdMs, Int(d.raw["anim_out"]?["duration_ms"]?.double ?? 0))
    }
    public var length: Int { let l = timeline; return max(TitleTimeline.length(inMs: l.inMs, holdMs: l.holdMs, outMs: l.outMs), 1) }
    /// The moment the canvas draws: the hold while nothing is playing; in the hold `at_ms` moves a ticker along and runs a countdown.
    public var moment: (moment: String, atMs: Int) {
        if !playing && t == 0 { return ("hold", 0) }
        let l = timeline
        let r = TitleTimeline.moment(at: t, inMs: l.inMs, holdMs: l.holdMs, outMs: l.outMs)
        return r.moment == "hold" ? ("hold", max(t - l.inMs, 0)) : r
    }
    public func play() {
        let length = length
        playing = true; t = 0
        Task { @MainActor [weak self] in
            let start = Date()
            while let self, self.playing, !Task.isCancelled {
                let ms = Int(Date().timeIntervalSince(start) * 1000)
                if ms >= length { self.t = 0; self.playing = false; break }
                self.t = ms
                try? await Task.sleep(nanoseconds: 70_000_000)
            }
        }
    }
    public func stop() { playing = false; t = 0 }

    // MARK: the canvas

    /// Changes whenever the canvas should be drawn again: the draft, the play position, or the engine's own copy of the item
    /// (not the parts that move by themselves while it is on air).
    public var previewKey: String {
        var stable = item?.raw.object ?? [:]
        for k in ["countdown_clock", "alpha", "lines", "place_box"] { stable.removeValue(forKey: k) }
        let m = moment
        return "\(generation)|\(m.moment)|\(m.atMs)|\(String(describing: stable).hashValue)"
    }
    /// Ask the engine for the picture of the draft at the play position.
    public func refresh(width: Int) async {
        guard let obj = draftObject else { return }
        let m = moment
        await model.refreshEditPreview(overlay: obj, width: width, moment: m.moment, atMs: m.atMs, safeArea: safeArea)
    }

    // MARK: the draft (pure, tested)

    /// `patch` laid over `base`: objects merge key by key, everything else replaces. A null stays a null (it is how a value is cleared).
    public static func merged(_ patch: [String: Any], into base: [String: Any]) -> [String: Any] {
        var out = base
        for (k, v) in patch {
            if let p = v as? [String: Any], let b = out[k] as? [String: Any] { out[k] = merged(p, into: b) } else { out[k] = v }
        }
        return out
    }
    private static func number(_ v: Any?) -> Double? { (v as? NSNumber)?.doubleValue }

    /// The state item as it will be once the engine has the changes: an `overlay_edit` / `design_edit` patch and layer patches
    /// applied to it, keeping the state item's own names (`duration_ms` for an overlay's entrance, `duration_us` inside a design).
    public static func applied(_ patch: [String: Any], layers: [String: [String: Any]] = [:], to item: [String: Any]) -> [String: Any] {
        var o = item
        let design = (item["overlay_kind"] as? String) == "design"
        for (k, v) in patch {
            switch k {
            case "anim_in", "anim_out":
                guard let p = v as? [String: Any] else { continue }
                if design, var d = o["design"] as? [String: Any] {
                    var a = d[k] as? [String: Any] ?? [:]
                    if let kind = p["kind"] { a["kind"] = kind }
                    if let e = p["easing"] { a["easing"] = e }
                    if let ms = number(p["duration_ms"]) { a["duration_us"] = Int(ms * 1000) }
                    if let ms = number(p["stagger_ms"]) { a["stagger_us"] = Int(ms * 1000) }
                    d[k] = a; o["design"] = d
                } else {
                    var a = merged(p, into: o[k] as? [String: Any] ?? [:])
                    a.removeValue(forKey: "duration_us")       // the state item speaks ms; a stale us value must not win
                    o[k] = a
                }
            case "countdown":
                guard let p = v as? [String: Any] else { o[k] = v; continue }
                var c = merged(p, into: o[k] as? [String: Any] ?? [:])
                if let ms = number(p["duration_ms"]) { c["duration_us"] = Int(ms * 1000); c.removeValue(forKey: "duration_ms") }
                o[k] = c
            case "hold_ms":
                o[k] = v; o.removeValue(forKey: "hold_us")
            case "global":
                o[k] = v
                // Off with no stage yet: the engine gives it the stage on air, which the draft does not know; it is replaced by the
                // engine's own answer. On: it belongs to no stage.
                if (v as? Bool) == true { o["scene"] = NSNull() }
            case "anchor":
                o[k] = v
                for gone in ["x", "y", "place_box"] { o.removeValue(forKey: gone) }
            case "x", "y":
                o[k] = v
                if var box = o["place_box"] as? [String: Any] { box[k] = v; o["place_box"] = box }
            case "size_pct", "margin_pct":
                o[k] = v; o.removeValue(forKey: "place_box")
            default:
                if let p = v as? [String: Any], let b = o[k] as? [String: Any] { o[k] = merged(p, into: b) } else { o[k] = v }
            }
        }
        if !layers.isEmpty, var d = o["design"] as? [String: Any], var ls = d["layers"] as? [[String: Any]] {
            for i in ls.indices { if let id = ls[i]["id"] as? String, let p = layers[id] { ls[i] = merged(p, into: ls[i]) } }
            d["layers"] = ls; o["design"] = d
        }
        return o
    }
}

// MARK: - The Titles panel

/// The Titles panel: everything the show can put on screen in one list, a way to add more, the brand mark; or, while a row's
/// Edit is open, that item's options. The edit canvas is not here: it is on the picture (wide) or pinned above (compact).
struct TitlesPanel: View {
    @ObservedObject var model: StudioModel
    @Binding var session: TitleEditSession?
    var chooseImage: (() async -> URL?)?
    var quick: AnyView
    var brandMark: AnyView
    /// A title to open in the editor straight away (screenshots; a deep link).
    var initialEditing: String? = nil
    /// Close the editor (the shell owns it).
    var done: () -> Void
    @State private var deleting: StudioTitleRow?
    /// The person's own preset they asked to delete (a gallery entry): confirmed first, a saved preset cannot be brought back.
    @State private var deletingPreset: JSONValue?
    var s: StudioState { model.state }
    private var gallery: [JSONValue] { s.items("titles").first?.raw["gallery"]?.array ?? [] }
    private func entries(_ source: String) -> [JSONValue] { gallery.filter { $0["source"]?.string == source } }

    var body: some View {
        Group {
            if let session { TitleEditorBody(session: session, model: model, chooseImage: chooseImage, done: done, askDelete: { deleting = $0 }) }
            else { list }
        }
        .accessibilityElement(children: .contain)
        .onAppear { if session == nil, let initialEditing, s.items("overlay").contains(where: { $0.itemID == initialEditing }) { open(initialEditing) } }
        .confirmationDialog(trf("Delete \"%@\"?", deletingPreset?["name"]?.string ?? ""), isPresented: Binding(get: { deletingPreset != nil }, set: { if !$0 { deletingPreset = nil } }), titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                if let e = deletingPreset { Task { await press(e["delete"]) } }
                deletingPreset = nil
            }.accessibilityIdentifier("studio-title-preset-delete-confirm")
            Button("Cancel", role: .cancel) { deletingPreset = nil }
        }
        .confirmationDialog(trf("Delete \"%@\"?", tr(deleting?.name ?? "")), isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                if let d = deleting {
                    if session?.overlayID == d.id { done() }
                    Task { await model.press(d.deletePress.id, arg: d.deletePress.arg) }
                }
                deleting = nil
            }
            Button("Cancel", role: .cancel) { deleting = nil }
        }
    }

    /// Edit on a row: the editor opens on it (and leaves the one that was open).
    private func open(_ id: String) {
        if let old = session { Task { await old.close() } }
        session = TitleEditSession(model: model, overlayID: id)
    }

    private var list: some View {
        let rows = StudioTitleRow.rows(s)
        let designs = entries("design_preset").filter { $0["own"]?.bool == true } + entries("design_preset").filter { $0["own"]?.bool != true }
        let overlays = entries("overlay_preset")
        return VStack(spacing: StudioTheme.s2) {
            StudioCard(tr("In this show"), trailing: Group {
                if rows.contains(where: \.on) {
                    Button("Hide all") { Task { for r in rows where r.on { await model.press("overlay_hide", arg: ["id": r.id]) } } }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-title-hide-all")
                }
            }) {
                if rows.isEmpty { Text("Nothing here yet. Add a title or overlay below.").studioHelper().accessibilityIdentifier("studio-title-none") }
                ForEach(rows) { row in showRow(row) }
                let elsewhere = StudioTitleRow.elsewhere(s)
                if elsewhere > 0 {
                    Text(trf("%lld on other stages. Each shows when its stage is on air.", elsewhere)).studioHelper().accessibilityIdentifier("studio-title-elsewhere")
                }
            }
            if !designs.isEmpty || !overlays.isEmpty {
                StudioCard(tr("Add a title or overlay")) {
                    // Every chip is laid out at once, in one list with one numbering. The grid that built its chips as they
                    // scrolled into view (two lists, each numbered from 0) left room for the overlays and never drew them: the
                    // countdown, the banner and the rest could not be added on iPhone or iPad.
                    StudioAdaptiveGrid(minimum: 140) {
                        let offered = designs.map { (prefix: "studio-title-use-", entry: $0) } + overlays.map { (prefix: "studio-title-add-", entry: $0) }
                        ForEach(Array(offered.enumerated()), id: \.offset) { _, o in chip(o.entry, idPrefix: o.prefix) }
                    }
                    .accessibilityElement(children: .contain).accessibilityIdentifier("studio-title-presets")
                }
            }
            // The older fixed titles: only an engine that has no designs lists them.
            if !s.titleControls.isEmpty && designs.isEmpty {
                StudioCard(tr("Quick titles")) { quick }.accessibilityIdentifier("studio-title-quick")
            }
            brandMark
        }
    }

    private func press(_ action: JSONValue?) async {
        guard let p = action?["press"]?.string else { return }
        await model.press(p, arg: action?["arg"]?.foundation)
    }

    /// One thing that can be added: its picture when the engine draws one, a small plus and its name. Adding opens its editor.
    private func chip(_ e: JSONValue, idPrefix: String) -> some View {
        let id = e["id"]?.string ?? ""
        let own = e["own"]?.bool == true
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
        return Button {
            Task {
                let before = Set(s.items("overlay").map(\.itemID))
                await press(e["add"])
                if let new = model.state.items("overlay").first(where: { !before.contains($0.itemID) }) { open(new.itemID) }
            }
        } label: {
            VStack(alignment: .leading, spacing: StudioTheme.s0) {
                if let request = e["thumbnail"] { PresetPreview(model: model, request: request, id: id) }
                HStack(spacing: StudioTheme.s0) {
                    Image(systemName: "plus").font(.system(size: 11, weight: .semibold)).foregroundStyle(StudioTheme.muted)
                    Text(own ? (e["name"]?.string ?? id) : tr(e["name"]?.string ?? id)).font(StudioTheme.helperStrong).foregroundStyle(StudioTheme.text).lineLimit(1).minimumScaleFactor(0.8)
                    Spacer(minLength: 0)
                }
            }
            .padding(StudioTheme.s1).frame(maxWidth: .infinity, alignment: .leading)
            .background(StudioTheme.surface2, in: shape).overlay(shape.strokeBorder(StudioTheme.line, lineWidth: 1))
            .contentShape(shape)
        }
        .buttonStyle(.plain).accessibilityLabel(own ? (e["name"]?.string ?? id) : tr(e["name"]?.string ?? id)).accessibilityIdentifier(idPrefix + id)
        .overlay(alignment: .topTrailing) {
            if e["delete"] != nil {
                StudioMoreMenu(label: trf("More for %@", e["name"]?.string ?? id), id: "studio-title-preset-more-" + id, items: [
                    StudioMenuItem("Delete this preset", destructive: true) { deletingPreset = e },
                ])
            }
        }
    }

    /// State dot, name and kind, Edit, Show or Hide, and the "…" menu: the same for every kind.
    private func showRow(_ row: StudioTitleRow) -> some View {
        let name = VStack(alignment: .leading, spacing: 2) {
            Text(tr(row.name)).font(StudioTheme.bodyStrong).foregroundStyle(StudioTheme.text).lineLimit(2).fixedSize(horizontal: false, vertical: true)
            Text(tr(row.kindLabel) + " · " + row.stageLabel(s)).studioHelper()
        }
        let dot = Circle().fill(row.on ? StudioTheme.liveText : StudioTheme.line).frame(width: 8, height: 8).accessibilityHidden(true)
        // Always the name on its line and the buttons on the next. The panel is about as wide on a phone, an iPad and a Mac, and
        // a name with its three buttons was a few points too wide for one line or a few points narrower: rows of one list came
        // out in two shapes, and a row at the edge could change shape under its own open "…" menu, which then took no tap.
        return VStack(alignment: .leading, spacing: StudioTheme.s1) {
            HStack(spacing: StudioTheme.s1) { dot; name; Spacer(minLength: 0) }
            HStack(spacing: StudioTheme.s1) { Spacer(minLength: 0); rowButtons(row) }
        }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private func rowButtons(_ row: StudioTitleRow) -> some View {
        Button { open(row.id) } label: { Label("Edit", systemImage: "pencil") }
            .buttonStyle(StudioButtonStyle(.secondary)).fixedSize()
            .help("Change the words, look and position").accessibilityHint("Change the words, look and position")
            .accessibilityIdentifier(row.editID)
        Button(tr(row.on ? "Hide" : "Show")) { Task { await model.press(row.togglePress.id, arg: row.togglePress.arg) } }
            .buttonStyle(StudioButtonStyle(.secondary, onAir: row.on)).fixedSize()
            .accessibilityValue(row.on ? tr("on air") : tr("off"))
            .accessibilityIdentifier("studio-title-show-" + row.id)
        StudioMoreMenu(label: trf("More for %@", tr(row.name)), id: "studio-title-more-" + row.id, items:
            (row.canDuplicate ? [StudioMenuItem("Duplicate") { Task { await Self.duplicate(row, model: model, open: open) } }] : [])
            + [StudioMenuItem("Delete…", destructive: true) { deleting = row }])
    }

    /// A copy of a designed title: its look is saved as a preset of the person's own and a new title is made from it.
    static func duplicate(_ row: StudioTitleRow, model: StudioModel, open: (String) -> Void) async {
        let name = row.name + " copy"
        await model.press("design_save_preset", arg: ["id": row.id, "name": name])
        let preset = name.lowercased().map { $0.isLetter || $0.isNumber ? String($0) : "-" }.joined()
        let before = Set(model.state.items("overlay").map(\.itemID))
        // The copy stays with the stage of the one it was made from (or on every stage, as that one is).
        var add: [String: Any] = ["preset": preset, "name": name]
        if let scene = row.scene { add["scene"] = scene } else { add["global"] = true }
        await model.press("design_add", arg: add)
        if let new = model.state.items("overlay").first(where: { !before.contains($0.itemID) }) { open(new.itemID) }
    }
}

// MARK: - The edit canvas

/// The WYSIWYG picture of the item being edited: the engine's own drawing of it on a clear background, over the live program
/// picture, with a badge that says it is not on air and, for a designed title, the box to drag. On the wide layout it lies
/// exactly over the on-air picture (`onPicture`); on a phone it is pinned at the top of the sheet with the program under it.
/// Every box is placed from the canvas's own size (the whole picture), never from the window or the panel beside it.
struct TitleEditCanvas: View {
    @ObservedObject var session: TitleEditSession
    @ObservedObject var model: StudioModel
    /// The program picture to draw under the title where the canvas is not already on it.
    var backdrop: CGImage?
    var onPicture: Bool
    @State private var dragStart: CGRect?
    @State private var resizeLive: CGRect?
    @State private var moveBy: CGSize = .zero

    private var state: StudioEditPreview? { model.editPreview?.overlayID == session.overlayID ? model.editPreview : nil }
    private var onAir: Bool { state?.onAir ?? session.isOn }
    private var unavailable: Bool { !onAir && (state?.unavailable ?? false) }
    /// The engine's picture. An item that is on air is already in the program picture: nothing is laid over it (no doubled title).
    private var image: CGImage? { onAir ? nil : (state?.image ?? session.initialPreview) }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
        ZStack {
            if !onPicture {
                StudioTheme.picture
                if let backdrop { Image(decorative: backdrop, scale: 1).resizable().scaledToFill().accessibilityHidden(true) }
            }
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFit().allowsHitTesting(false).accessibilityHidden(true) }
            if let ov = session.draft.flatMap(TitleOverlay.init) { GeometryReader { geo in boxes(ov, in: geo.size) } }
        }
        .frame(maxWidth: .infinity, maxHeight: onPicture ? .infinity : nil)
        .aspectRatio(onPicture ? nil : TitleGeometry.canvasAspect, contentMode: .fit)
        .clipShape(shape)
        .background(Color.clear.accessibilityElement().accessibilityLabel("Preview").accessibilityIdentifier("studio-title-preview"))
        // Top-left: on the wide layout the Titles panel floats over the picture's right side, so the badge is never under it.
        .overlay(alignment: .topLeading) { badge.padding(StudioTheme.s15) }
        .task(id: session.previewKey) {
            try? await Task.sleep(nanoseconds: 60_000_000)          // let a fast drag settle
            guard !Task.isCancelled else { return }
            session.begin()
            await session.refresh(width: onPicture ? 1280 : 640)
        }
    }

    /// "Preview: not on air", "On air", or "Preview not available" when the engine cannot draw this item.
    private var badge: some View {
        let text = tr(onAir ? "On air" : unavailable ? "Preview not available" : "Preview: not on air")
        // For tests, whatever the language.
        var state = "preview"
        if onAir { state = "on-air" } else if unavailable { state = "unavailable" }
        return HStack(spacing: StudioTheme.s0 + 2) {
            Circle().fill(onAir ? StudioTheme.liveText : unavailable ? StudioTheme.muted : StudioTheme.info).frame(width: 6, height: 6)
            Text(text).font(StudioTheme.pill).foregroundStyle(onAir ? StudioTheme.liveText : StudioTheme.text).lineLimit(1)
        }
        .padding(.horizontal, StudioTheme.s1).padding(.vertical, StudioTheme.s0)
        .studioGlassCapsule()
        .accessibilityElement(children: .ignore).accessibilityLabel(text).accessibilityValue(Text(verbatim: state))
        .accessibilityIdentifier("studio-title-preview-badge")
    }

    private func rect(of layer: JSONValue) -> CGRect? {
        guard let r = layer["rect"], let x = r["x"]?.double, let y = r["y"]?.double, let w = r["w"]?.double, let h = r["h"]?.double else { return nil }
        return CGRect(x: x, y: y, width: w, height: h)
    }
    private func resized(_ r: CGRect, by d: CGSize, box: CGRect, size: CGSize) -> CGRect {
        let w = max(0.05, min(1 - r.minX, r.width + d.width / (box.width * size.width)))
        let h = max(0.05, min(1 - r.minY, r.height + d.height / (box.height * size.height)))
        let snappedW = TitleGeometry.snap(r.minX + w) - r.minX, snappedH = TitleGeometry.snap(r.minY + h) - r.minY
        return CGRect(x: r.minX, y: r.minY, width: max(0.05, snappedW), height: max(0.05, snappedH))
    }
    private func commitRect(id: String, rect: CGRect?) {
        guard let r = rect else { return }
        session.editLayer(id, ["rect": ["x": r.minX, "y": r.minY, "w": r.width, "h": r.height]], .now)
    }

    /// The whole title's box on the Position group; otherwise the selected layer's box with its resize grip.
    @ViewBuilder private func boxes(_ ov: TitleOverlay, in size: CGSize) -> some View {
        // The engine says where the box is (anchored or dragged); a draft that moved it is computed the way the engine places it.
        let box = ov.placeBox ?? TitleGeometry.box(anchor: ov.anchor, marginPct: ov.marginPct, sizePct: ov.sizePct, aspect: ov.aspect, safeArea: session.safeArea)
        if session.tab == .position {
            let f = CGRect(x: box.minX * size.width, y: box.minY * size.height, width: box.width * size.width, height: box.height * size.height)
            Rectangle().strokeBorder(StudioTheme.accent, lineWidth: 2).background(StudioTheme.accentSoft)
                .frame(width: f.width, height: f.height).position(x: f.midX + moveBy.width, y: f.midY + moveBy.height)
                .contentShape(Rectangle())
                .gesture(DragGesture().onChanged { g in moveBy = g.translation }.onEnded { g in
                    moveBy = .zero
                    let d = CGSize(width: g.translation.width / size.width, height: g.translation.height / size.height)
                    switch TitlePlacement.moved(box: box, by: d, anchors: ov.anchorPoints, safeInset: TitleGeometry.inset(session.safeArea)) {
                    case .anchor(let a): session.edit(["anchor": a], .now)
                    case .free(let x, let y): session.edit(["x": x, "y": y], .now)
                    }
                })
                .accessibilityIdentifier("studio-title-move")
        } else if session.tab == .look || session.tab == .layers, let id = session.selected, let layer = ov.layer(id), let r = rect(of: layer) {
            let frame = CGRect(x: (box.minX + r.minX * box.width) * size.width, y: (box.minY + r.minY * box.height) * size.height,
                               width: r.width * box.width * size.width, height: r.height * box.height * size.height)
            ZStack(alignment: .bottomTrailing) {
                Rectangle().strokeBorder(StudioTheme.accent, style: StrokeStyle(lineWidth: 1.5, dash: [5, 3])).background(StudioTheme.accent.opacity(0.08))
                Circle().fill(StudioTheme.accent).frame(width: 14, height: 14).offset(x: 7, y: 7)
                    .gesture(DragGesture().onChanged { g in
                        if dragStart == nil { dragStart = r }
                        resizeLive = resized(dragStart ?? r, by: g.translation, box: box, size: size)
                    }.onEnded { _ in commitRect(id: id, rect: resizeLive); dragStart = nil; resizeLive = nil })
            }
            .frame(width: frame.width, height: frame.height).position(x: frame.midX, y: frame.midY)
            .contentShape(Rectangle())
            .gesture(DragGesture().onChanged { g in
                if dragStart == nil { dragStart = r }
                let st = dragStart ?? r
                let moved = CGRect(x: st.minX + g.translation.width / (box.width * size.width), y: st.minY + g.translation.height / (box.height * size.height), width: st.width, height: st.height)
                resizeLive = TitleGeometry.snapped(moved)
            }.onEnded { _ in commitRect(id: id, rect: resizeLive); dragStart = nil; resizeLive = nil })
            .accessibilityIdentifier("studio-title-selection")
            if let live = resizeLive {
                Rectangle().strokeBorder(.white.opacity(0.9), lineWidth: 1)
                    .frame(width: live.width * box.width * size.width, height: live.height * box.height * size.height)
                    .position(x: (box.minX + live.midX * box.width) * size.width, y: (box.minY + live.midY * box.height) * size.height)
                    .allowsHitTesting(false)
            }
        }
    }
}

// MARK: - The inspector

/// A labelled text input of the editor. What is typed is shown as typed while the field has the focus (the engine's answer does
/// not rewrite it under the cursor); `change` gets every keystroke (the draft), `commit` runs on Return and when the focus leaves.
struct StudioEditField: View {
    var label: String
    var value: String
    var id: String
    var prompt: String? = nil
    var change: (String) -> Void
    var commit: () -> Void
    @State private var typed: String?
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s0) {
            Text(label).studioHelper()
            TextField(prompt ?? label, text: Binding(get: { typed ?? value }, set: { typed = $0; change($0) }))
                .studioField().focused($focused)
                .onSubmit(commit)
                .onChange(of: focused) { _, f in if !f { commit(); typed = nil } }
                .onChange(of: value) { _, _ in if !focused { typed = nil } }
                .accessibilityLabel(label).accessibilityIdentifier(id)
        }
    }
}

/// The options of the item being edited: header, the on-air note, the play row, the groups as tabs, and the footer.
struct TitleEditorBody: View {
    @ObservedObject var session: TitleEditSession
    @ObservedObject var model: StudioModel
    var chooseImage: (() async -> URL?)?
    var done: () -> Void
    var askDelete: (StudioTitleRow) -> Void
    @State private var savingPreset = false
    @State private var presetName = ""

    var s: StudioState { model.state }

    var body: some View {
        if let d = session.draft, let row = session.item.flatMap(StudioTitleRow.init) {
            let r = d.raw
            let ov = TitleOverlay(d)
            VStack(spacing: StudioTheme.s2) {
                header(r, row)
                if row.on { liveNote(row) }
                playRow
                tabs
                StudioCard {
                    switch session.tabs.contains(session.tab) ? session.tab : .text {
                    case .text: textGroup(r, ov)
                    case .look: lookGroup(r, ov)
                    case .position: positionGroup(r, ov)
                    case .timing: timingGroup(r, ov)
                    case .layers: if let ov { layersGroup(ov) }
                    }
                }
                footer(row, ov)
            }
            .accessibilityElement(children: .contain)
        } else {
            StudioCard {
                Text("This title is no longer in the show.").studioHelper()
                Button("Back") { done() }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-title-done")
            }
        }
    }

    // MARK: header, note, play row, tabs, footer

    private func toggle(_ row: StudioTitleRow) {
        Task { await session.flush(); await model.press(row.togglePress.id, arg: row.togglePress.arg) }
    }

    private func header(_ r: JSONValue, _ row: StudioTitleRow) -> some View {
        HStack(spacing: StudioTheme.s1) {
            Button { done() } label: { Label("Done", systemImage: "chevron.left") }
                .buttonStyle(StudioButtonStyle(.quiet)).fixedSize().accessibilityIdentifier("studio-title-done")
            TextField(tr("Name"), text: Binding(get: { r["name"]?.string ?? row.name }, set: { v in
                // An empty name is never sent; the field can be emptied to type a new one.
                session.edit(["name": v], v.trimmingCharacters(in: .whitespaces).isEmpty ? .preview : .soon)
            }))
            .studioField().onSubmit { session.commit() }
            .accessibilityLabel("Name").accessibilityIdentifier("studio-title-name")
            Button(tr(row.on ? "Hide" : "Show")) { toggle(row) }
                .buttonStyle(StudioButtonStyle(.secondary, onAir: row.on)).fixedSize()
                .accessibilityValue(row.on ? tr("on air") : tr("off")).accessibilityIdentifier("studio-title-toggle")
        }
    }

    private func liveNote(_ row: StudioTitleRow) -> some View {
        HStack(spacing: StudioTheme.s1) {
            Circle().fill(StudioTheme.liveText).frame(width: 6, height: 6).accessibilityHidden(true)
            Text("On air now: changes show to viewers as you make them.").font(StudioTheme.helper).foregroundStyle(StudioTheme.text)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Button("Hide") { toggle(row) }.buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-title-live-hide")
        }
        .padding(StudioTheme.s15)
        .background(StudioTheme.liveSoft, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-title-live-note")
    }

    /// Play and a scrubber across entrance, time on air and exit. It moves the edit canvas only.
    private var playRow: some View {
        HStack(spacing: StudioTheme.s1) {
            Button { session.playing ? session.stop() : session.play() } label: { Image(systemName: session.playing ? "pause.fill" : "play.fill") }
                .buttonStyle(StudioIconButtonStyle(selected: session.playing))
                .help(session.playing ? tr("Pause") : tr("Play the animation"))
                .accessibilityLabel(session.playing ? tr("Pause") : tr("Play the animation")).accessibilityIdentifier("studio-title-play")
            Slider(value: Binding(get: { Double(min(session.t, session.length)) }, set: { session.playing = false; session.t = Int($0) }), in: 0...Double(session.length))
                .accessibilityIdentifier("studio-title-scrub").accessibilityLabel("Scrub the animation")
        }
    }

    private var tabs: some View {
        HStack(spacing: StudioTheme.s0) {
            ForEach(session.tabs, id: \.self) { t in
                let on = session.tab == t
                Button { session.commit(); session.tab = t } label: { Text(tr(t.title)).minimumScaleFactor(0.7).frame(maxWidth: .infinity) }
                    .buttonStyle(StudioButtonStyle(.quiet, selected: on, height: 32))
                    .accessibilityAddTraits(on ? .isSelected : []).accessibilityIdentifier("studio-title-tab-" + t.rawValue)
            }
        }
        .padding(StudioTheme.s0)
        .background(StudioTheme.surface2, in: Capsule())
    }

    @ViewBuilder private func footer(_ row: StudioTitleRow, _ ov: TitleOverlay?) -> some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            HStack(spacing: StudioTheme.s1) {
                if ov != nil {
                    Button("Save as my preset") { presetName = row.name; savingPreset.toggle() }.buttonStyle(StudioButtonStyle(.quiet, selected: savingPreset))
                        .accessibilityIdentifier("studio-title-save-preset")
                }
                Spacer(minLength: 0)
                Button("Delete…") { askDelete(row) }.buttonStyle(StudioButtonStyle(.destructive)).accessibilityIdentifier("studio-title-delete")
            }
            if savingPreset {
                HStack(spacing: StudioTheme.s1) {
                    TextField("Preset name", text: $presetName).studioField().accessibilityIdentifier("studio-title-preset-name")
                    Button("Save") { Task { await session.flush(); await model.press("design_save_preset", arg: ["id": row.id, "name": presetName]); savingPreset = false } }
                        .buttonStyle(StudioButtonStyle(.secondary)).fixedSize().disabled(presetName.trimmingCharacters(in: .whitespaces).isEmpty)
                        .accessibilityIdentifier("studio-title-preset-save")
                }
            }
        }
    }

    private var unshapedNote: some View {
        Label("Arabic, Indic and Thai writing is not drawn correctly in titles yet. Letters may appear unjoined or in the wrong order.", systemImage: "exclamationmark.triangle")
            .studioHelper().accessibilityIdentifier("studio-title-script-note")
    }

    // MARK: Text

    @ViewBuilder private func textGroup(_ r: JSONValue, _ ov: TitleOverlay?) -> some View {
        let kind = session.kind
        if let ov {
            if ov.fieldDefs.isEmpty { Text("This title has no words to retype. Its text is on its layers, in Look.").studioHelper() }
            ForEach(ov.fieldDefs, id: \.id) { f in
                let v = ov.value(f.id)
                StudioEditField(label: tr(f.label), value: v, id: "studio-title-word-" + f.id, change: { session.edit(["fields": [f.id: $0]], .soon) }, commit: { session.commit() })
                if UnshapedScript.contains(v) { unshapedNote }
            }
        } else {
            let fields = r["fields"]?.object ?? [:]
            let keys = StudioOverlayKind.fieldOrder.filter { fields[$0] != nil } + fields.keys.filter { !StudioOverlayKind.fieldOrder.contains($0) }.sorted()
            ForEach(keys, id: \.self) { key in
                let v = fields[key]?.string ?? ""
                StudioEditField(label: tr(StudioOverlayKind.fieldLabel(key, kind: kind)), value: v, id: "studio-title-word-" + key, change: { session.edit(["fields": [key: $0]], .soon) }, commit: { session.commit() })
                if UnshapedScript.contains(v) { unshapedNote }
            }
            if kind == "ticker" { tickerText(r) }
            if kind == "countdown" { countdownText(r) }
            if keys.isEmpty && kind == "image" { Text("A picture has no words. Choose the picture in Look.").studioHelper() }
        }
    }

    @ViewBuilder private func tickerText(_ r: JSONValue) -> some View {
        TickerItemsField(items: (r["ticker"]?["items"]?.array ?? []).compactMap(\.string),
                         change: { session.edit(["ticker": ["items": $0]], .soon) }, commit: { session.commit() })
        LiveSlider(title: "Speed", value: r["ticker"]?["speed_pct"]?.double ?? 12, range: 2...40, format: { "\(Int($0))" }, id: "studio-title-ticker-speed",
                   preview: { session.edit(["ticker": ["speed_pct": $0.rounded()]], .preview) }) { session.edit(["ticker": ["speed_pct": $0.rounded()]], .now) }
        Text("Direction").studioHelper()
        Picker("Direction", selection: Binding(get: { r["ticker"]?["direction"]?.string ?? "left" }, set: { session.edit(["ticker": ["direction": $0]], .now) })) {
            Text("Right to left").tag("left"); Text("Left to right").tag("right")
        }.pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("studio-title-ticker-direction")
    }

    @ViewBuilder private func countdownText(_ r: JSONValue) -> some View {
        CountdownTimeField(durationUs: r["countdown"]?["duration_us"]?.double ?? 300_000_000,
                           change: { session.edit(["countdown": ["duration_ms": $0 * 1000]], .soon) }, commit: { session.commit() })
        StudioEditField(label: tr("Words shown at zero"), value: r["countdown"]?["zero_text"]?.string ?? "", id: "studio-title-countdown-zero", prompt: tr("We are live"),
                        change: { v in
                            let z = v.trimmingCharacters(in: .whitespaces)
                            let value: Any = z.isEmpty ? NSNull() : v
                            session.edit(["countdown": ["zero_text": value]], .soon)
                        }, commit: { session.commit() })
    }

    // MARK: Look

    @ViewBuilder private func lookGroup(_ r: JSONValue, _ ov: TitleOverlay?) -> some View {
        if let ov {
            Text("Select a layer to style").studioHelper()
            layerChips(ov)
            layerInspector(ov)
        } else if session.kind == "image" {
            Text((r["image"]?.string).map { URL(fileURLWithPath: $0).lastPathComponent } ?? tr("No picture chosen")).studioHelper()
            Button("Choose a picture…") { Task { if let url = await chooseImage?() { session.edit(["image": url.path], .now) } } }
                .buttonStyle(StudioButtonStyle(.secondary)).disabled(chooseImage == nil).accessibilityIdentifier("studio-title-picture-choose")
        } else {
            ColorRow(title: "Text colour", hex: r["text_color"]?.string ?? "#ffffff", id: "studio-title-text-color") { c, final in session.edit(["text_color": String(c.prefix(7))], final ? .now : .soon) }
            ColorRow(title: "Background colour", hex: r["bg_color"]?.string ?? "#14182e", id: "studio-title-bg-color") { c, final in session.edit(["bg_color": String(c.prefix(7))], final ? .now : .soon) }
            LiveSlider(title: "Text size", value: r["text_scale"]?.double ?? 1, range: 0.5...2, format: { "\(Int(($0 * 100).rounded()))%" }, id: "studio-title-text-size",
                       preview: { session.edit(["text_scale": $0], .preview) }) { session.edit(["text_scale": $0], .now) }
            Button("Reset look") { session.edit(["text_color": NSNull(), "bg_color": NSNull(), "text_scale": NSNull()], .now) }
                .buttonStyle(StudioButtonStyle(.quiet))
                .disabled(r["text_color"]?.string == nil && r["bg_color"]?.string == nil && (r["text_scale"]?.double ?? 1) == 1)
                .accessibilityIdentifier("studio-title-reset-look")
        }
    }

    private func layerChips(_ ov: TitleOverlay) -> some View {
        let names = Self.layerNames(ov)
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: StudioTheme.s0 + 2) {
                ForEach(Array(ov.layers.enumerated()), id: \.offset) { _, l in
                    let id = l["id"]?.string ?? ""
                    Button { session.commit(); session.selected = id } label: { Label(names[id] ?? id, systemImage: Self.icon(l["type"]?.string)) }
                        .buttonStyle(StudioButtonStyle(.secondary, selected: session.selected == id, height: 32))
                        .accessibilityAddTraits(session.selected == id ? .isSelected : []).accessibilityIdentifier("studio-title-layer-" + id)
                }
            }
        }
    }

    static func ordinal(_ n: Int) -> String {
        let f = NumberFormatter(); f.numberStyle = .ordinal; return f.string(from: NSNumber(value: n)) ?? "\(n)"
    }
    static func icon(_ type: String?) -> String { type == "text" ? "textformat" : type == "image" ? "photo" : "square.fill" }
    /// A name a person understands for a layer: the field's label for text, a plain role for shapes ("Background", "Accent stripe").
    static func layerName(_ l: JSONValue, in ov: TitleOverlay? = nil) -> String {
        let id = (l["id"]?.string ?? "layer").lowercased()
        switch l["type"]?.string {
        case "text":
            if let f = l["field"]?.string, !f.isEmpty { return tr(ov?.fieldDefs.first { $0.id == f }?.label ?? f.capitalized) }
            return tr("Text")
        case "image": return id.contains("logo") ? tr("Logo") : tr("Picture")
        default:
            if ["panel", "bg", "back", "background", "bar", "box", "card", "glass"].contains(where: { id.contains($0) }) { return tr("Background") }
            if ["accent", "stripe", "line", "rule", "underline"].contains(where: { id.contains($0) }) { return tr("Accent stripe") }
            return tr("Shape")
        }
    }
    /// Layer names with a number added where two layers would read the same.
    static func layerNames(_ ov: TitleOverlay) -> [String: String] {
        var count: [String: Int] = [:], out: [String: String] = [:]
        let base = ov.layers.map { ($0["id"]?.string ?? "", layerName($0, in: ov)) }
        for (_, n) in base { count[n, default: 0] += 1 }
        var seen: [String: Int] = [:]
        for (id, n) in base { if count[n]! > 1 { seen[n, default: 0] += 1; out[id] = "\(n) \(seen[n]!)" } else { out[id] = n } }
        return out
    }

    /// A slider for one number of a layer: the canvas follows the drag, the engine gets the value on release.
    private func layerSlider(_ title: LocalizedStringKey, _ id: String, value: Double, range: ClosedRange<Double>, format: @escaping (Double) -> String = { String(format: "%.2f", $0) },
                             tag: String, patch: @escaping (Double) -> [String: Any]) -> some View {
        LiveSlider(title: title, value: value, range: range, format: format, id: tag, preview: { session.editLayer(id, patch($0), .preview) }) { session.editLayer(id, patch($0), .now) }
    }
    private func layerColor(_ title: LocalizedStringKey, _ id: String, hex: String, tag: String, patch: @escaping (String) -> [String: Any]) -> some View {
        ColorRow(title: title, hex: hex, id: tag) { c, final in session.editLayer(id, patch(c), final ? .now : .soon) }
    }
    private func patch(_ id: String, _ p: [String: Any]) { session.editLayer(id, p, .now) }

    @ViewBuilder private func layerInspector(_ ov: TitleOverlay) -> some View {
        if let id = session.selected, let l = ov.layer(id) {
            switch l["type"]?.string {
            case "text": textInspector(ov, id, l)
            case "shape": shapeInspector(id, l)
            case "image": imageInspector(id, l)
            default: Text("This layer has nothing to change.").studioHelper()
            }
            // The same two numbers the grip on the picture changes. On the wide layout the Titles panel floats over the picture's
            // right side, so a layer there can have its grip under the panel: these are the way to size it that is always in reach.
            if let r = l["rect"], let x = r["x"]?.double, let y = r["y"]?.double, let w = r["w"]?.double, let h = r["h"]?.double {
                let maxW = max(0.06, 1 - x), maxH = max(0.06, 1 - y)
                layerSlider("Width", id, value: min(max(w, 0.05), maxW), range: 0.05...maxW, format: { "\(Int(($0 * 100).rounded()))%" }, tag: "studio-title-layer-width") {
                    ["rect": ["x": x, "y": y, "w": $0, "h": h]]
                }
                layerSlider("Height", id, value: min(max(h, 0.05), maxH), range: 0.05...maxH, format: { "\(Int(($0 * 100).rounded()))%" }, tag: "studio-title-layer-height") {
                    ["rect": ["x": x, "y": y, "w": w, "h": $0]]
                }
            }
            layerSlider("Opacity", id, value: l["opacity"]?.double ?? 1, range: 0...1, format: { "\(Int($0 * 100))%" }, tag: "studio-title-layer-opacity") { ["opacity": $0] }
            Stepper("Animates in: \(Self.ordinal(Int(l["step"]?.double ?? 0) + 1))", value: Binding(get: { Int(l["step"]?.double ?? 0) }, set: { patch(id, ["step": max(0, $0)]) }), in: 0...6)
                .accessibilityIdentifier("studio-title-layer-step")
            Text("Layers with the same number animate together; each later number follows after a short delay.").studioHelper()
        } else { Text("Choose a layer above, or add one in Layers.").studioHelper() }
    }

    private var fonts: [String] { s.items("design_font").compactMap { $0.raw["family"]?.string } }

    @ViewBuilder private func textInspector(_ ov: TitleOverlay, _ id: String, _ l: JSONValue) -> some View {
        let fieldIDs = ov.fieldDefs.map(\.id)
        Picker("Text from", selection: Binding(get: { l["field"]?.string ?? "" }, set: { v in patch(id, v.isEmpty ? ["field": NSNull()] : ["field": v]) })) {
            Text("Fixed text").tag(""); ForEach(fieldIDs, id: \.self) { f in Text(tr(ov.fieldDefs.first { $0.id == f }?.label ?? f)).tag(f) }
        }.accessibilityIdentifier("studio-title-text-field")
        if (l["field"]?.string ?? "").isEmpty {
            let current = l["text"]?.string ?? ""
            StudioEditField(label: tr("Text"), value: current, id: "studio-title-text", change: { session.editLayer(id, ["text": $0], .soon) }, commit: { session.commit() })
            if UnshapedScript.contains(current) { unshapedNote }
        }
        Picker("Font", selection: Binding(get: { l["family"]?.string ?? "Inter" }, set: { patch(id, ["family": $0]) })) {
            ForEach(fonts.isEmpty ? ["Inter"] : fonts, id: \.self) { Text($0).tag($0) }
        }.accessibilityIdentifier("studio-title-font")
        let font = s.items("design_font").first { $0.raw["family"]?.string == (l["family"]?.string ?? "Inter") }
        let hasBold = font?.raw["weights"]?.array.map { $0.contains { ($0.double ?? 0) >= 600 } } ?? font?.raw["bold"]?.bool ?? true
        Toggle("Bold", isOn: Binding(get: { l["bold"]?.bool ?? false }, set: { patch(id, ["bold": $0]) })).disabled(!hasBold).accessibilityIdentifier("studio-title-bold")
        Toggle("Italic", isOn: Binding(get: { l["italic"]?.bool ?? false }, set: { patch(id, ["italic": $0]) })).accessibilityIdentifier("studio-title-italic")
        Toggle("CAPS", isOn: Binding(get: { l["uppercase"]?.bool ?? false }, set: { patch(id, ["uppercase": $0]) })).accessibilityIdentifier("studio-title-caps")
        Picker("Align", selection: Binding(get: { l["align"]?.string ?? "left" }, set: { patch(id, ["align": $0]) })) {
            Text("Left").tag("left"); Text("Centre").tag("center"); Text("Right").tag("right")
        }.pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("studio-title-align")
        layerSlider("Size", id, value: l["size"]?.double ?? 0.3, range: 0.05...1, format: { "\(Int($0 * 100))%" }, tag: "studio-title-size") { ["size": $0] }
        layerSlider("Letter spacing", id, value: l["letter_spacing"]?.double ?? 0, range: -0.1...0.5, tag: "studio-title-spacing") { ["letter_spacing": $0] }
        layerColor("Colour", id, hex: l["color"]?.string ?? "#ffffff", tag: "studio-title-color") { ["color": $0] }
        Toggle("Shrink to fit", isOn: Binding(get: { (l["fit"]?.string ?? "none") == "shrink" }, set: { patch(id, ["fit": $0 ? "shrink" : "none"]) })).accessibilityIdentifier("studio-title-fit")
        let shadow = l["shadow"]
        Toggle("Shadow", isOn: Binding(get: { shadow?.object != nil }, set: { on in patch(id, ["shadow": on ? ["dx": 0.02, "dy": 0.04, "blur": 0.05, "color": "#000000aa"] as [String: Any] : NSNull()]) })).accessibilityIdentifier("studio-title-shadow")
        let outline = l["outline"]
        Toggle("Outline", isOn: Binding(get: { outline?.object != nil }, set: { on in patch(id, ["outline": on ? ["width": 0.03, "color": "#000000"] as [String: Any] : NSNull()]) })).accessibilityIdentifier("studio-title-outline")
        if outline?.object != nil {
            layerSlider("Outline width", id, value: outline?["width"]?.double ?? 0.03, range: 0...0.15, tag: "studio-title-outline-width") { ["outline": ["width": $0]] }
            layerColor("Outline colour", id, hex: outline?["color"]?.string ?? "#000000", tag: "studio-title-outline-color") { ["outline": ["color": $0]] }
        }
    }

    @ViewBuilder private func shapeInspector(_ id: String, _ l: JSONValue) -> some View {
        let fill = l["fill"]
        let kind = fill?["kind"]?.string ?? "solid"
        Picker("Shape", selection: Binding(get: { l["shape"]?.string ?? "rect" }, set: { patch(id, ["shape": $0]) })) {
            Text("Box").tag("rect"); Text("Circle").tag("circle"); Text("Oval").tag("ellipse"); Text("Line").tag("line")
        }.accessibilityIdentifier("studio-title-shape")
        Text("Background").studioHelper()
        Picker("Background", selection: Binding(get: { kind }, set: { k in
            if k == "solid" { patch(id, ["fill": ["kind": "solid", "color": fill?["color"]?.string ?? fill?["stops"]?.array?.first?.array?.last?.string ?? "#0f172a"]]) }
            else { let c = fill?["color"]?.string ?? "#0f172a"; patch(id, ["fill": ["kind": "gradient", "angle": 90, "stops": [[0, c], [1, "#38bdf8"]]] as [String: Any]]) }
        })) { Text("Solid").tag("solid"); Text("Gradient").tag("gradient") }
            .pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("studio-title-fill-kind")
        if kind == "solid" {
            layerColor("Colour", id, hex: fill?["color"]?.string ?? "#0f172a", tag: "studio-title-fill-color") { ["fill": ["kind": "solid", "color": $0]] }
        } else {
            let stops = fill?["stops"]?.array ?? []
            let c0 = stops.first?.array?.last?.string ?? "#0f172a", c1 = stops.last?.array?.last?.string ?? "#38bdf8"
            layerColor("From", id, hex: c0, tag: "studio-title-grad-from") { ["fill": ["kind": "gradient", "stops": [[0, $0], [1, c1]]] as [String: Any]] }
            layerColor("To", id, hex: c1, tag: "studio-title-grad-to") { ["fill": ["kind": "gradient", "stops": [[0, c0], [1, $0]]] as [String: Any]] }
            layerSlider("Angle", id, value: fill?["angle"]?.double ?? 90, range: 0...360, format: { "\(Int($0))°" }, tag: "studio-title-grad-angle") { ["fill": ["kind": "gradient", "angle": $0] as [String: Any]] }
        }
        layerSlider("Rounded corners", id, value: l["radius"]?.double ?? 0, range: 0...0.5, format: { $0 >= 0.499 ? tr("Pill") : "\(Int($0 * 200))%" }, tag: "studio-title-radius") { ["radius": $0] }
        let border = l["border"]
        Toggle("Border", isOn: Binding(get: { border?.object != nil }, set: { on in patch(id, ["border": on ? ["width": 0.02, "color": "#ffffff"] as [String: Any] : NSNull()]) })).accessibilityIdentifier("studio-title-border")
        if border?.object != nil {
            layerSlider("Border width", id, value: border?["width"]?.double ?? 0.02, range: 0...0.15, tag: "studio-title-border-width") { ["border": ["width": $0]] }
            layerColor("Border colour", id, hex: border?["color"]?.string ?? "#ffffff", tag: "studio-title-border-color") { ["border": ["color": $0]] }
        }
    }

    @ViewBuilder private func imageInspector(_ id: String, _ l: JSONValue) -> some View {
        Text((l["path"]?.string).flatMap { $0.isEmpty ? nil : URL(fileURLWithPath: $0).lastPathComponent } ?? tr("No picture chosen")).studioHelper()
        if let chooseImage {
            Button("Choose a picture…") { Task { if let url = await chooseImage() { patch(id, ["path": url.path]) } } }
                .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-title-image-choose")
        }
        Picker("Fit", selection: Binding(get: { l["fit"]?.string ?? "contain" }, set: { patch(id, ["fit": $0]) })) { Text("Whole picture").tag("contain"); Text("Fill the box").tag("cover") }
            .pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("studio-title-image-fit")
        layerSlider("Rounded corners", id, value: l["radius"]?.double ?? 0, range: 0...0.5, tag: "studio-title-image-radius") { ["radius": $0] }
    }

    // MARK: Position

    @ViewBuilder private func positionGroup(_ r: JSONValue, _ ov: TitleOverlay?) -> some View {
        let free = r["x"]?.double != nil && r["y"]?.double != nil
        let anchor = r["anchor"]?.string ?? "bottom_left"
        Text("Position").studioHelper()
        // Where it sits, as the picture's own corners and middles.
        Grid(horizontalSpacing: StudioTheme.s0, verticalSpacing: StudioTheme.s0) {
            ForEach([["top_left", "top_center", "top_right"], ["", "center", ""], ["bottom_left", "bottom_center", "bottom_right"]], id: \.self) { line in
                GridRow {
                    ForEach(Array(line.enumerated()), id: \.offset) { _, a in
                        if a.isEmpty { Color.clear.frame(width: 44, height: 28) } else {
                            let on = !free && anchor == a
                            let shape = RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous)
                            Button { session.edit(["anchor": a], .now) } label: {
                                Circle().fill(on ? StudioTheme.accent : StudioTheme.muted).frame(width: 6, height: 6)
                                    .frame(width: 44, height: 28)
                                    .background(on ? StudioTheme.accentSoft : StudioTheme.surface2, in: shape)
                                    .overlay(shape.strokeBorder(on ? StudioTheme.accent : StudioTheme.line, lineWidth: 1))
                                    .contentShape(shape)
                            }
                            .buttonStyle(.plain).help(tr(Self.anchorName(a))).accessibilityLabel(tr(Self.anchorName(a)))
                            .accessibilityAddTraits(on ? .isSelected : []).accessibilityIdentifier("studio-title-anchor-" + a)
                        }
                    }
                }
            }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-title-anchor")
        if ov != nil { Text(tr(free ? "Placed by hand" : "Drag the title on the picture to put it anywhere.")).studioHelper() }
        LiveSlider(title: "Size", value: r["size_pct"]?.double ?? 40, range: (ov != nil ? 10 : 5)...100, format: { "\(Int($0))%" }, id: "studio-title-box-size",
                   preview: { session.edit(["size_pct": $0], .preview) }) { session.edit(["size_pct": $0], .now) }
        LiveSlider(title: "Distance from the edge", value: r["margin_pct"]?.double ?? 4, range: 0...20, format: { "\(Int($0))%" }, id: "studio-title-box-margin",
                   preview: { session.edit(["margin_pct": $0], .preview) }) { session.edit(["margin_pct": $0], .now) }
        LiveSlider(title: "Opacity", value: r["opacity"]?.double ?? 1, range: 0...1, format: { "\(Int($0 * 100))%" }, id: "studio-title-box-opacity",
                   preview: { session.edit(["opacity": $0], .preview) }) { session.edit(["opacity": $0], .now) }
        stageToggle(r)
        Text("Shows on").studioHelper()
        let outs = r["outputs"]?.object
        ForEach(StudioOverlayKind.outputKeys.filter { ($0.0 != "ndi" || NDIPlatform.allowed) && (outs == nil || outs?[$0.0] != nil) }, id: \.0) { key, label in
            Toggle(tr(label), isOn: Binding(get: { outs?[key]?.bool ?? true }, set: { session.edit(["outputs": [key: $0]], .now) })).accessibilityIdentifier("studio-title-out-" + key)
        }
    }
    /// A title belongs to the stage it was added on, so it never meets another stage's picture in picture. This switch makes it
    /// one of the titles every stage shows (a name, a logo, a clock).
    @ViewBuilder private func stageToggle(_ r: JSONValue) -> some View {
        let global = r["global"]?.bool ?? true
        Toggle("Show on every stage", isOn: Binding(get: { global }, set: { session.edit(["global": $0], .now) }))
            .accessibilityIdentifier("studio-title-every-stage")
        Text(global ? tr("On every stage. Switch off to keep it with the stage on air only.")
                    : trf("Only on %@. Switch on to show it on every stage.", stageName(r))).studioHelper()
            .accessibilityIdentifier("studio-title-stage-note")
    }
    private func stageName(_ r: JSONValue) -> String {
        guard let id = r["scene"]?.string else { return tr("this stage") }
        return s.scenes.first { $0.itemID == id }?.name ?? id
    }
    static func anchorName(_ a: String) -> String { StudioOverlayKind.anchors.first { $0.0 == a }?.1 ?? a }

    // MARK: Timing

    @ViewBuilder private func timingGroup(_ r: JSONValue, _ ov: TitleOverlay?) -> some View {
        animBlock(r, ov, "anim_in", "Coming in")
        Divider().overlay(StudioTheme.line)
        animBlock(r, ov, "anim_out", "Going out")
        Divider().overlay(StudioTheme.line)
        LiveSlider(title: "Time on air", value: (r["hold_ms"]?.double ?? 0) / 1000, range: 0...60, format: { $0 < 0.25 ? tr("Until hidden") : String(format: "%.1f s", $0) }, id: "studio-title-hold",
                   preview: { session.edit(["hold_ms": Self.hold($0)], .preview) }) { session.edit(["hold_ms": Self.hold($0)], .now) }
        if session.kind == "countdown" { countdownTiming(r) }
    }
    /// Seconds from the slider as `hold_ms`; under a quarter of a second means it stays until it is hidden.
    static func hold(_ seconds: Double) -> Any { seconds < 0.25 ? NSNull() : Int((seconds * 2).rounded() * 500) }

    private func animBlock(_ r: JSONValue, _ ov: TitleOverlay?, _ which: String, _ title: String) -> some View {
        let a: (kind: String, ms: Int, easing: String, staggerMs: Int) = ov?.anim(which) ?? (r[which]?["kind"]?.string ?? "none", Int(r[which]?["duration_ms"]?.double ?? 0), "", 0)
        let design = s.items("design_anim").first?.raw
        let kinds: [(String, String)] = ov == nil ? StudioOverlayKind.anims : (design?["anims"]?.array ?? []).map { ($0["id"]?.string ?? "", $0["label"]?.string ?? "") }
        let easings = design?["easings"]?.array ?? []
        func value(kind: String? = nil, ms: Int? = nil, easing: String? = nil, stagger: Int? = nil) -> [String: Any] {
            var p: [String: Any] = ["kind": kind ?? a.kind, "duration_ms": ms ?? a.ms]
            if ov != nil { p["easing"] = easing ?? a.easing; p["stagger_ms"] = stagger ?? a.staggerMs }
            return [which: p]
        }
        return VStack(alignment: .leading, spacing: StudioTheme.s1) {
            HStack {
                Text(tr(title)).font(StudioTheme.bodyStrong)
                Spacer(minLength: StudioTheme.s1)
                Picker(tr(title), selection: Binding(get: { a.kind }, set: { session.edit(value(kind: $0), .now) })) {
                    ForEach(kinds, id: \.0) { k in Text(tr(k.1)).tag(k.0) }
                }.labelsHidden().fixedSize().accessibilityLabel(tr(title)).accessibilityIdentifier("studio-title-\(which)-kind")
            }
            if a.kind != "none" {
                LiveSlider(title: "Length", value: Double(a.ms), range: 0...2000, format: { String(format: "%.2f s", $0 / 1000) }, id: "studio-title-\(which)-time",
                           preview: { session.edit(value(ms: Int($0)), .preview) }) { session.edit(value(ms: Int($0)), .now) }
                if ov != nil {
                    if !easings.isEmpty {
                        Picker("Easing", selection: Binding(get: { a.easing }, set: { session.edit(value(easing: $0), .now) })) {
                            ForEach(Array(easings.enumerated()), id: \.offset) { _, k in Text(tr(k["label"]?.string ?? "")).tag(k["id"]?.string ?? "") }
                        }.accessibilityIdentifier("studio-title-\(which)-easing")
                    }
                    LiveSlider(title: "One after another", value: Double(a.staggerMs), range: 0...500, format: { String(format: "%.2f s", $0 / 1000) }, id: "studio-title-\(which)-stagger",
                               preview: { session.edit(value(stagger: Int($0)), .preview) }) { session.edit(value(stagger: Int($0)), .now) }
                }
            }
        }
    }

    @ViewBuilder private func countdownTiming(_ r: JSONValue) -> some View {
        Divider().overlay(StudioTheme.line)
        Toggle("Hide when it reaches zero", isOn: Binding(get: { r["countdown"]?["hide_at_zero"]?.bool ?? false }, set: { session.edit(["countdown": ["hide_at_zero": $0]], .now) }))
            .accessibilityIdentifier("studio-title-countdown-hide")
        Toggle("Start counting only when I press Start", isOn: Binding(get: { r["countdown"]?["manual_start"]?.bool ?? false }, set: { session.edit(["countdown": ["manual_start": $0]], .now) }))
            .accessibilityIdentifier("studio-title-countdown-manual")
        let c = session.item?.raw["countdown_clock"]
        let running = c?["running"]?.bool == true && c?["paused"]?.bool != true
        HStack(spacing: StudioTheme.s1) {
            Text(verbatim: StudioOverlayKind.clock(c?["left_us"]?.double ?? 0)).font(StudioTheme.panelTitle.monospacedDigit()).accessibilityIdentifier("studio-title-countdown-left")
            Text(tr(c?["paused"]?.bool == true ? "Paused" : c?["at_zero"]?.bool == true ? "At zero" : c?["running"]?.bool == true ? "Running" : "Stopped")).studioHelper()
            Spacer(minLength: 0)
            let op = running ? "countdown_pause" : "countdown_start"
            Button(tr(running ? "Pause" : "Start")) { Task { await session.flush(); await model.press(op, arg: ["id": session.overlayID]) } }
                .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-title-countdown-toggle")
            Button("Reset") { Task { await session.flush(); await model.press("countdown_reset", arg: ["id": session.overlayID]) } }
                .buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-title-countdown-reset")
        }
    }

    // MARK: Layers

    @ViewBuilder private func layersGroup(_ ov: TitleOverlay) -> some View {
        let names = Self.layerNames(ov)
        let kinds = s.items("design_layer_kind")
        // Buttons in a row, not a pop-up menu: a menu's items are only reachable while it is open (and not at all by some assistive tools).
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: StudioTheme.s0 + 2) {
                if kinds.isEmpty {
                    Button("Add text") { addLayer(ov, Self.newText(ov)) }.accessibilityIdentifier("studio-title-layer-add")
                    Button("Add box") { addLayer(ov, Self.newShape(ov)) }
                    Button("Add picture") { addLayer(ov, Self.newImage(ov)) }
                } else {
                    ForEach(kinds) { k in
                        Button(Self.addLabel(k.itemID, k.name)) { addKind(ov, k) }.accessibilityIdentifier("studio-title-layer-kind-" + k.itemID)
                    }
                }
            }.buttonStyle(StudioButtonStyle(.secondary, height: 32))
        }
        ForEach(Array(ov.layers.enumerated()), id: \.offset) { i, l in
            let id = l["id"]?.string ?? ""
            HStack(spacing: StudioTheme.s0) {
                Button { session.selected = id; session.tab = .look } label: { Label(names[id] ?? id, systemImage: Self.icon(l["type"]?.string)).frame(maxWidth: .infinity, alignment: .leading) }
                    .buttonStyle(StudioButtonStyle(.quiet, selected: session.selected == id, wide: true)).accessibilityIdentifier("studio-title-layer-row-" + id)
                Button { structural("design_layer_move", ["layer": id, "to": i + 1]) } label: { Image(systemName: "arrow.up") }
                    .disabled(i == ov.layers.count - 1).buttonStyle(StudioIconButtonStyle()).help("Bring forward").accessibilityLabel("Bring forward").accessibilityIdentifier("studio-title-layer-up-" + id)
                Button { structural("design_layer_move", ["layer": id, "to": max(i - 1, 0)]) } label: { Image(systemName: "arrow.down") }
                    .disabled(i == 0).buttonStyle(StudioIconButtonStyle()).help("Send back").accessibilityLabel("Send back").accessibilityIdentifier("studio-title-layer-down-" + id)
                Button { structural("design_layer_delete", ["layer": id]); if session.selected == id { session.selected = nil } } label: { Image(systemName: "trash") }
                    .buttonStyle(StudioIconButtonStyle(destructive: true)).help("Delete layer").accessibilityLabel("Delete layer").accessibilityIdentifier("studio-title-layer-delete-" + id)
            }
        }
    }

    /// A change to which layers there are: what is waiting is sent first, so it is not applied to the wrong layer.
    private func structural(_ press: String, _ arg: [String: Any]) {
        var a = arg; a["id"] = session.overlayID
        Task { await session.flush(); await model.press(press, arg: a) }
    }

    static func addLabel(_ id: String, _ name: String) -> String {
        switch id {
        case "text": return tr("Add text")
        case "box": return tr("Add box")
        case "rounded-box": return tr("Add rounded box")
        case "circle": return tr("Add circle")
        case "line": return tr("Add line")
        case "image": return tr("Add picture")
        default: return name
        }
    }
    /// A layer from the engine's own list (text, box, circle, line, picture...): the engine numbers it and the new one is selected.
    private func addKind(_ ov: TitleOverlay, _ kind: StudioItem) {
        guard let layer = kind.raw["add"]?["layer"]?.foundation else { return }
        let before = Set(ov.layers.compactMap { $0["id"]?.string })
        Task {
            await session.flush()
            await model.press("design_layer_add", arg: ["id": ov.id, "layer": layer])
            if let now = model.state.items("overlay").first(where: { $0.itemID == ov.id }).flatMap(TitleOverlay.init),
               let new = now.layers.compactMap({ $0["id"]?.string }).first(where: { !before.contains($0) }) { session.selected = new; session.tab = .look }
        }
    }
    private func addLayer(_ ov: TitleOverlay, _ layer: [String: Any]) {
        let id = layer["id"] as? String
        Task { await session.flush(); await model.press("design_layer_add", arg: ["id": ov.id, "layer": layer]); session.selected = id; session.tab = .look }
    }
    static func uid(_ base: String, _ ov: TitleOverlay) -> String { var n = 1; while ov.layer("\(base)-\(n)") != nil { n += 1 }; return "\(base)-\(n)" }
    static func newText(_ ov: TitleOverlay) -> [String: Any] {
        ["id": uid("text", ov), "type": "text", "rect": ["x": 0.1, "y": 0.25, "w": 0.8, "h": 0.5], "opacity": 1, "step": 1, "text": tr("New text"), "family": "Inter", "bold": true, "italic": false,
         "size": 0.4, "color": "#ffffff", "align": "left", "letter_spacing": 0, "line_height": 1.15, "uppercase": false, "fit": "shrink"]
    }
    static func newShape(_ ov: TitleOverlay) -> [String: Any] {
        ["id": uid("shape", ov), "type": "shape", "rect": ["x": 0, "y": 0, "w": 1, "h": 1], "opacity": 1, "step": 0, "fill": ["kind": "solid", "color": "#0f172a"], "radius": 0.1]
    }
    static func newImage(_ ov: TitleOverlay) -> [String: Any] {
        ["id": uid("image", ov), "type": "image", "rect": ["x": 0.05, "y": 0.1, "w": 0.2, "h": 0.8], "opacity": 1, "step": 0, "path": "", "fit": "contain", "radius": 0]
    }
}

/// A news ticker's items, one per line. What is typed stays as typed while the field has the focus.
private struct TickerItemsField: View {
    var items: [String]
    var change: ([String]) -> Void
    var commit: () -> Void
    @State private var typed: String?
    @FocusState private var focused: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s0) {
            Text("Items, one per line").studioHelper()
            TextEditor(text: Binding(get: { typed ?? items.joined(separator: "\n") }, set: { v in
                typed = v
                change(v.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty })
            }))
            .font(StudioTheme.body).frame(minHeight: 88).focused($focused).scrollContentBackground(.hidden)
            .padding(StudioTheme.s0)
            .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
            .onChange(of: focused) { _, f in if !f { commit(); typed = nil } }
            .accessibilityLabel("Items, one per line").accessibilityIdentifier("studio-title-ticker-items")
        }
    }
}

/// A countdown's length, typed as minutes:seconds.
private struct CountdownTimeField: View {
    var durationUs: Double
    /// The new length in seconds.
    var change: (Int) -> Void
    var commit: () -> Void
    @State private var typed: String?
    @FocusState private var focused: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s0) {
            Text("Time (minutes:seconds)").studioHelper()
            TextField("5:00", text: Binding(get: { typed ?? StudioOverlayKind.typed(durationUs: durationUs) }, set: { v in
                typed = v
                let secs = StudioOverlayKind.seconds(v)
                if secs > 0 { change(secs) }
            }))
            .studioField().focused($focused).onSubmit(commit)
            .onChange(of: focused) { _, f in if !f { commit(); typed = nil } }
            .accessibilityLabel("Time (minutes:seconds)").accessibilityIdentifier("studio-title-countdown-time")
        }
    }
}

// MARK: - The editor on its own (screenshots, tests)

/// The canvas and the options in one column, with a session of its own: what a phone's sheet shows.
struct TitleEditor: View {
    @ObservedObject var model: StudioModel
    var chooseImage: (() async -> URL?)?
    var done: () -> Void
    var open: (String) -> Void
    /// The program picture the title sits over (the title itself is drawn on a clear background); flat colour when there is none.
    var backdrop: CGImage?
    @StateObject private var session: TitleEditSession
    @State private var deleting: StudioTitleRow?

    init(model: StudioModel, overlayID: String, chooseImage: (() async -> URL?)?, done: @escaping () -> Void, open: @escaping (String) -> Void = { _ in }, initialPreview: CGImage? = nil, backdrop: CGImage? = nil) {
        self.model = model; self.chooseImage = chooseImage; self.done = done; self.open = open; self.backdrop = backdrop
        _session = StateObject(wrappedValue: TitleEditSession(model: model, overlayID: overlayID, initialPreview: initialPreview, begin: false))
    }

    var body: some View {
        VStack(spacing: StudioTheme.s2) {
            TitleEditCanvas(session: session, model: model, backdrop: backdrop, onPicture: false)
            TitleEditorBody(session: session, model: model, chooseImage: chooseImage, done: { Task { await session.close() }; done() }, askDelete: { deleting = $0 })
        }
        .toggleStyle(.switch).buttonStyle(StudioButtonStyle(.secondary)).tint(StudioTheme.accent)
        .font(StudioTheme.body).foregroundStyle(StudioTheme.text)
        .confirmationDialog(trf("Delete \"%@\"?", tr(deleting?.name ?? "")), isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                if let d = deleting { Task { await session.close(); await model.press(d.deletePress.id, arg: d.deletePress.arg); done() } }
                deleting = nil
            }
            Button("Cancel", role: .cancel) { deleting = nil }
        }
        .studioDark()
    }
}

/// The live picture of a preset on its chip: the engine draws it from the request the chip carries.
private struct PresetPreview: View {
    @ObservedObject var model: StudioModel
    var request: JSONValue
    var id: String
    @State private var image: CGImage?
    @MainActor private static var cache: [String: CGImage] = [:]
    var body: some View {
        let key = String(describing: request)
        ZStack {
            StudioTheme.picture
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFit() }
        }
        .frame(maxWidth: .infinity).frame(height: 56).clipShape(RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous))
        .accessibilityHidden(true)
        .task(id: key) {
            if let hit = Self.cache[key] { image = hit; return }
            if let img = await model.galleryPreview(request) { Self.cache[key] = img; image = img }
        }
    }
}
