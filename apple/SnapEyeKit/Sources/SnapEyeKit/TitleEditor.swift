import SwiftUI

/// The Titles panel: everything a person can put on screen in one list, a way to start a design from a preset, and the editor.
struct TitlesPanel: View {
    @ObservedObject var model: StudioModel
    var chooseImage: (() async -> URL?)?
    var backdrop: CGImage?
    var quick: AnyView
    /// A title to open in the designer straight away (screenshots; a deep link).
    var initialEditing: String? = nil
    @State private var editing: String?
    @State private var presetName = ""
    @State private var deleting: (id: String, name: String, press: String)?
    var s: StudioState { model.state }
    private var gallery: [JSONValue] { s.items("titles").first?.raw["gallery"]?.array ?? [] }
    private func entries(_ source: String) -> [JSONValue] { gallery.filter { $0["source"]?.string == source } }

    var body: some View {
        content.onAppear { if editing == nil, let initialEditing { editing = initialEditing } }
    }

    @ViewBuilder private var content: some View {
        if let id = editing, let item = s.items("overlay").first(where: { $0.itemID == id }), TitleOverlay(item) != nil {
            TitleEditor(model: model, overlayID: id, chooseImage: chooseImage, done: { editing = nil }, open: { editing = $0 }, backdrop: backdrop)
        } else {
            VStack(spacing: SE.s2) {
                SECard {
                    Text("Titles").font(.headline)
                    Text("Start from a design, then change anything: words, fonts, colours, how it comes in and goes out.").font(.caption).foregroundStyle(SE.muted)
                    let ownPresets = entries("design_preset").filter { $0["own"]?.bool == true }
                    let shipped = entries("design_preset").filter { $0["own"]?.bool != true }
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: SE.s1) { ForEach(Array((ownPresets + shipped).enumerated()), id: \.offset) { _, e in presetChip(e) } }
                    }.accessibilityIdentifier("studio-title-presets")
                }
                let inShow = entries("design") + entries("overlay") + entries("template") + entries("bug")
                if !inShow.isEmpty {
                    SECard {
                        Text("In this show").font(.headline)
                        ForEach(Array(inShow.enumerated()), id: \.offset) { _, e in showRow(e) }
                        Button("Hide all titles") { Task { await model.press("design_hide") } }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-title-hide-all")
                    }
                }
                let more = entries("overlay_preset")
                if !more.isEmpty {
                    SECard {
                        Text("More").font(.headline)
                        ForEach(Array(more.enumerated()), id: \.offset) { _, e in
                            HStack {
                                Text(tr(e["name"]?.string ?? ""))
                                Spacer()
                                Button("Add") { Task { await press(e["add"]) } }.buttonStyle(SESecondaryButtonStyle()).fixedSize()
                                    .accessibilityIdentifier("studio-title-add-" + (e["id"]?.string ?? ""))
                            }
                        }
                    }
                }
                DisclosureGroup("Quick titles") { quick }.padding(.horizontal, 4).accessibilityIdentifier("studio-title-quick")
            }
            .accessibilityElement(children: .contain)
            .confirmationDialog("Delete this title?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible) {
                Button("Delete title", role: .destructive) { if let d = deleting { Task { await model.press(d.press, arg: ["id": d.id]) } }; deleting = nil }
                Button("Cancel", role: .cancel) { deleting = nil }
            } message: { Text(deleting?.name ?? "") }
        }
    }

    private func press(_ action: JSONValue?) async {
        guard let p = action?["press"]?.string else { return }
        await model.press(p, arg: action?["arg"]?.foundation)
    }

    private func presetChip(_ e: JSONValue) -> some View {
        let id = e["id"]?.string ?? ""
        return Button {
            Task {
                let before = Set(s.items("overlay").map(\.itemID))
                await press(e["add"])
                if let new = model.state.items("overlay").first(where: { !before.contains($0.itemID) && TitleOverlay($0) != nil }) { editing = new.itemID }
            }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                if let request = e["thumbnail"] { PresetPreview(model: model, request: request, id: id) }
                Text(e["own"]?.bool == true ? (e["name"]?.string ?? id) : tr(e["name"]?.string ?? id)).font(.subheadline.weight(.semibold)).lineLimit(1)
                Text(e["own"]?.bool == true ? tr("Yours") : tr((e["type"]?.string ?? "").replacingOccurrences(of: "_", with: " ").capitalized)).font(.caption2).foregroundStyle(SE.muted)
            }
            .padding(.horizontal, 12).padding(.vertical, 8)
            .background(RoundedRectangle(cornerRadius: SE.rSm, style: .continuous).fill(SE.surface).overlay(RoundedRectangle(cornerRadius: SE.rSm, style: .continuous).stroke(SE.line)))
        }
        .buttonStyle(.plain).accessibilityIdentifier("studio-title-use-" + id)
        .contextMenu {
            if e["delete"] != nil { Button("Delete this preset", role: .destructive) { Task { await press(e["delete"]) } } }
        }
    }

    private func showRow(_ e: JSONValue) -> some View {
        let id = e["id"]?.string ?? ""
        let on = e["on"]?.bool ?? false
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Circle().fill(on ? SE.rec : SE.line).frame(width: 8, height: 8)
                Text(tr(e["name"]?.string ?? id)).lineLimit(2).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                if e["source"]?.string == "design" {
                    Button { editing = id } label: { Image(systemName: "slider.horizontal.3") }
                        .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityLabel("Edit").accessibilityIdentifier("studio-title-edit-" + id)
                }
                Button { deleting = (id, e["name"]?.string ?? id, e["source"]?.string == "design" ? "design_delete" : "overlay_delete") } label: { Image(systemName: "trash") }
                    .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityLabel("Delete").accessibilityIdentifier("studio-title-delete-" + id)
                Button(on ? "Hide" : "Show") { Task { await press(on ? e["hide"] : e["show"]) } }
                    .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-title-show-" + id)
                    .accessibilityValue(on ? tr("on air") : tr("off"))
                if let outs = e["outputs"]?.object {
                    Menu {
                        ForEach(Self.outputKeys.filter { outs[$0.0] != nil && ($0.0 != "ndi" || NDIPlatform.allowed) }, id: \.0) { key, label in
                            Toggle(tr(label), isOn: Binding(get: { outs[key]?.bool ?? true }, set: { v in Task { await model.press("overlay_edit", arg: ["id": id, "outputs": [key: v]]) } }))
                        }
                    } label: { Image(systemName: "rectangle.on.rectangle") }
                    .fixedSize().accessibilityLabel("Where it shows").accessibilityIdentifier("studio-title-outputs-" + id)
                }
            }
        }
    }

    static let outputKeys: [(String, String)] = [("stream", "Stream"), ("recording", "Recording"), ("virtual_camera", "Virtual camera"), ("ndi", "NDI"), ("srt", "SRT"), ("preview", "Preview")]
}

/// The designer: a live picture of the title, a layer on it to move, and an inspector under it.
struct TitleEditor: View {
    @ObservedObject var model: StudioModel
    var overlayID: String
    var chooseImage: (() async -> URL?)?
    var done: () -> Void
    var open: (String) -> Void = { _ in }
    /// A picture to start with (so a screenshot or a test does not wait for the first draw).
    var initialPreview: CGImage?
    /// The program picture the title sits over (the title itself is drawn on a clear background); flat colour when there is none.
    var backdrop: CGImage?
    init(model: StudioModel, overlayID: String, chooseImage: (() async -> URL?)?, done: @escaping () -> Void, open: @escaping (String) -> Void = { _ in }, initialPreview: CGImage? = nil, backdrop: CGImage? = nil) {
        self.model = model; self.overlayID = overlayID; self.chooseImage = chooseImage; self.done = done; self.open = open; self.backdrop = backdrop
        self.initialPreview = initialPreview; _preview = State(initialValue: initialPreview)
    }

    enum Tab: String, CaseIterable { case layer = "Part", box = "Position", motion = "Animation", words = "Text", layers = "Parts" }
    @State private var tab: Tab = .layer
    @State private var selected: String?
    @State private var preview: CGImage?
    @State private var previewFailed = false
    @State private var t = 0                       // play position, ms
    @State private var playing = false
    @State private var savingPreset = false
    @State private var presetName = ""
    @State private var dragStart: CGRect?
    @State private var holdMs = 900

    var s: StudioState { model.state }
    /// The project's safe area ("off", "action", "title"): titles are placed inside it on air.
    var safeArea: String { s.items("bug_settings").first?.raw["safe_area"]?.string ?? "off" }
    var title: TitleOverlay? { s.items("overlay").first { $0.itemID == overlayID }.flatMap(TitleOverlay.init) }

    var body: some View {
        if let ov = title {
            LazyVStack(spacing: SE.s2, pinnedViews: [.sectionHeaders]) {
                Section {
                    SECard {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 6) {
                                ForEach(Tab.allCases, id: \.self) { t in
                                    Button { tab = t } label: {
                                        Text(LocalizedStringKey(t.rawValue)).font(.subheadline.weight(tab == t ? .semibold : .regular))
                                            .padding(.horizontal, 12).padding(.vertical, 7)
                                            .background(Capsule().fill(tab == t ? SE.accent.opacity(0.2) : SE.surface).overlay(Capsule().stroke(tab == t ? SE.accent : SE.line)))
                                    }.buttonStyle(.plain).accessibilityAddTraits(tab == t ? .isSelected : []).accessibilityIdentifier("studio-title-tab-" + t.rawValue.lowercased())
                                }
                            }
                        }
                        switch tab {
                        case .layer: layerInspector(ov)
                        case .box: boxInspector(ov)
                        case .motion: motionInspector(ov)
                        case .words: wordsInspector(ov)
                        case .layers: layersInspector(ov)
                        }
                    }
                    SECard {
                        // One row when the words fit, one under another when a language needs more room (never cut short).
                        ViewThatFits(in: .horizontal) {
                            HStack { footerButtons(ov) }
                            VStack(alignment: .leading) { footerButtons(ov) }
                        }.lineLimit(1).minimumScaleFactor(0.8)
                        if savingPreset {
                            HStack {
                                TextField("Preset name", text: $presetName).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-title-preset-name")
                                Button("Save") { Task { await model.press("design_save_preset", arg: ["id": ov.id, "name": presetName]); savingPreset = false } }
                                    .buttonStyle(SEPrimaryButtonStyle()).fixedSize().disabled(presetName.trimmingCharacters(in: .whitespaces).isEmpty)
                                    .accessibilityIdentifier("studio-title-preset-save")
                            }
                        }
                    }
                } header: {
                    // The picture stays at the top while the settings scroll under it.
                    SECard {
                        HStack {
                            Text(tr(ov.name)).font(.headline).lineLimit(1)
                            Spacer()
                            Button("Done") { playing = false; done() }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-title-done")
                        }
                        canvas(ov)
                        playbar(ov)
                        layerChips(ov)
                    }
                    .padding(.bottom, 4).background(SE.bg)
                }
            }
            .accessibilityElement(children: .contain)
            .task(id: previewKey(ov)) { await refreshPreview(ov) }
            .onAppear { if selected == nil { selected = ov.layers.first?["id"]?.string } }
        } else {
            SECard { Text("This title is no longer in the show.").foregroundStyle(SE.muted); Button("Back") { done() }.buttonStyle(SESecondaryButtonStyle()) }
        }
    }

    // MARK: preview and canvas

    @ViewBuilder private func footerButtons(_ ov: TitleOverlay) -> some View {
        Button("Save as preset") { presetName = ov.name; savingPreset = true }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-title-save-preset")
        Button("Duplicate") { Task { await duplicate(ov) } }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-title-duplicate")
        Button("Delete", role: .destructive) { Task { await model.press("design_delete", arg: ["id": ov.id]); done() } }
            .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-title-delete")
    }

    private func previewKey(_ ov: TitleOverlay) -> String {
        let (m, at) = momentNow(ov)
        return "\(m)-\(at)-\(String(describing: ov.item.raw).hashValue)"
    }
    private func momentNow(_ ov: TitleOverlay) -> (String, Int) {
        let i = ov.anim("anim_in"), o = ov.anim("anim_out")
        let inMs = TitleTimeline.total(durationMs: i.ms, staggerMs: i.staggerMs, steps: ov.steps)
        let outMs = TitleTimeline.total(durationMs: o.ms, staggerMs: o.staggerMs, steps: ov.steps)
        if !playing && t == 0 { return ("hold", 0) }
        let r = TitleTimeline.moment(at: t, inMs: inMs, holdMs: holdMs, outMs: outMs); return (r.moment, r.atMs)
    }
    private func refreshPreview(_ ov: TitleOverlay) async {
        try? await Task.sleep(nanoseconds: 60_000_000)          // let a fast drag settle
        guard !Task.isCancelled, let obj = ov.item.raw.foundation as? [String: Any] else { return }
        let (m, at) = momentNow(ov)
        let img = await model.designPreview(overlay: obj, width: 960, moment: m, atMs: at, safeArea: safeArea, transparent: true)
        if Task.isCancelled { return }
        preview = img; previewFailed = img == nil
    }

    private func canvas(_ ov: TitleOverlay) -> some View {
        // The engine says where the box is (anchored or dragged); an engine that does not is computed the way it places it.
        let box = ov.placeBox ?? TitleGeometry.box(anchor: ov.anchor, marginPct: ov.marginPct, sizePct: ov.sizePct, aspect: ov.aspect, safeArea: safeArea)
        return ZStack {
            Color(red: 0.17, green: 0.18, blue: 0.23)
            if let backdrop { Image(decorative: backdrop, scale: 1).resizable().scaledToFill().accessibilityHidden(true) }
            if let preview { Image(decorative: preview, scale: 1).resizable().scaledToFit() }
            else { Text(previewFailed ? tr("Preview is not available here.") : tr("Drawing…")).font(.footnote).foregroundStyle(.white.opacity(0.6)) }
            GeometryReader { geo in
                if tab == .box {
                    // On the Position tab the whole title is dragged, not one of its parts.
                    let f = CGRect(x: box.minX * geo.size.width, y: box.minY * geo.size.height, width: box.width * geo.size.width, height: box.height * geo.size.height)
                    Rectangle().strokeBorder(SE.accent, lineWidth: 2).background(SE.accent.opacity(0.1))
                        .frame(width: f.width, height: f.height).position(x: f.midX + moveBy.width, y: f.midY + moveBy.height)
                        .contentShape(Rectangle())
                        .gesture(DragGesture().onChanged { g in moveBy = g.translation }.onEnded { g in
                            moveBy = .zero
                            let d = CGSize(width: g.translation.width / geo.size.width, height: g.translation.height / geo.size.height)
                            switch TitlePlacement.moved(box: box, by: d, anchors: ov.anchorPoints, safeInset: TitleGeometry.inset(safeArea)) {
                            case .anchor(let a): edit(ov, ["anchor": a])
                            case .free(let x, let y): edit(ov, ["x": x, "y": y])
                            }
                        })
                        .accessibilityIdentifier("studio-title-move")
                } else if let id = selected, let layer = ov.layer(id), let r = rect(of: layer) {
                    let frame = CGRect(x: (box.minX + r.minX * box.width) * geo.size.width, y: (box.minY + r.minY * box.height) * geo.size.height,
                                       width: r.width * box.width * geo.size.width, height: r.height * box.height * geo.size.height)
                    ZStack(alignment: .bottomTrailing) {
                        Rectangle().strokeBorder(SE.accent, style: StrokeStyle(lineWidth: 1.5, dash: [5, 3])).background(SE.accent.opacity(0.08))
                        Circle().fill(SE.accent).frame(width: 14, height: 14).offset(x: 7, y: 7)
                            .gesture(DragGesture().onChanged { g in
                                if dragStart == nil { dragStart = r }
                                resizeLive = resized(dragStart ?? r, by: g.translation, box: box, size: geo.size)
                            }.onEnded { _ in commitRect(ov, id: id, rect: resizeLive); dragStart = nil; resizeLive = nil })
                    }
                    .frame(width: frame.width, height: frame.height).position(x: frame.midX, y: frame.midY)
                    .contentShape(Rectangle())
                    .gesture(DragGesture().onChanged { g in
                        if dragStart == nil { dragStart = r }
                        let st = dragStart ?? r
                        let moved = CGRect(x: st.minX + g.translation.width / (box.width * geo.size.width), y: st.minY + g.translation.height / (box.height * geo.size.height), width: st.width, height: st.height)
                        resizeLive = TitleGeometry.snapped(moved)
                    }.onEnded { _ in commitRect(ov, id: id, rect: resizeLive); dragStart = nil; resizeLive = nil })
                    .accessibilityIdentifier("studio-title-selection")
                }
                if let live = resizeLive, let id = selected, let layer = ov.layer(id), rect(of: layer) != nil {
                    Rectangle().strokeBorder(.white.opacity(0.9), lineWidth: 1)
                        .frame(width: live.width * box.width * geo.size.width, height: live.height * box.height * geo.size.height)
                        .position(x: (box.minX + live.midX * box.width) * geo.size.width, y: (box.minY + live.midY * box.height) * geo.size.height)
                        .allowsHitTesting(false)
                }
            }
        }
        .aspectRatio(16.0 / 9.0, contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: SE.rSm, style: .continuous))
        .accessibilityIdentifier("studio-title-preview")
    }
    @State private var resizeLive: CGRect?
    @State private var moveBy: CGSize = .zero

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
    private func commitRect(_ ov: TitleOverlay, id: String, rect: CGRect?) {
        guard let r = rect else { return }
        Task { await model.press("design_layer_edit", arg: ["id": ov.id, "layer": id, "patch": ["rect": ["x": r.minX, "y": r.minY, "w": r.width, "h": r.height]]]) }
    }

    private func playbar(_ ov: TitleOverlay) -> some View {
        let i = ov.anim("anim_in"), o = ov.anim("anim_out")
        let inMs = TitleTimeline.total(durationMs: i.ms, staggerMs: i.staggerMs, steps: ov.steps)
        let outMs = TitleTimeline.total(durationMs: o.ms, staggerMs: o.staggerMs, steps: ov.steps)
        let length = max(TitleTimeline.length(inMs: inMs, holdMs: holdMs, outMs: outMs), 1)
        return HStack {
            Button { playing ? stop() : play(length: length) } label: { Image(systemName: playing ? "stop.fill" : "play.fill") }
                .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityLabel(playing ? tr("Stop") : tr("Play the animation")).accessibilityIdentifier("studio-title-play")
            Slider(value: Binding(get: { Double(t) }, set: { playing = false; t = Int($0) }), in: 0...Double(length))
                .accessibilityIdentifier("studio-title-scrub").accessibilityLabel("Scrub the animation")
        }
    }
    private func play(length: Int) {
        playing = true; t = 0
        Task { @MainActor in
            let start = Date()
            while playing && !Task.isCancelled {
                let ms = Int(Date().timeIntervalSince(start) * 1000)
                if ms >= length { t = 0; playing = false; break }
                t = ms
                try? await Task.sleep(nanoseconds: 70_000_000)
            }
        }
    }
    private func stop() { playing = false; t = 0 }

    private func layerChips(_ ov: TitleOverlay) -> some View {
        let names = Self.layerNames(ov)
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(Array(ov.layers.enumerated()), id: \.offset) { _, l in
                    let id = l["id"]?.string ?? ""
                    Button { selected = id; if tab == .words || tab == .box || tab == .motion { tab = .layer } } label: {
                        Label(names[id] ?? id, systemImage: Self.icon(l["type"]?.string)).font(.caption).lineLimit(1)
                            .padding(.horizontal, 10).padding(.vertical, 6)
                            .background(Capsule().fill(selected == id ? SE.accent.opacity(0.2) : SE.surface).overlay(Capsule().stroke(selected == id ? SE.accent : SE.line)))
                    }.buttonStyle(.plain).accessibilityIdentifier("studio-title-layer-" + id)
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
            return String(localized: "Text")
        case "image": return id.contains("logo") ? String(localized: "Logo") : String(localized: "Picture")
        default:
            if ["panel", "bg", "back", "background", "bar", "box", "card", "glass"].contains(where: { id.contains($0) }) { return String(localized: "Background") }
            if ["accent", "stripe", "line", "rule", "underline"].contains(where: { id.contains($0) }) { return String(localized: "Accent stripe") }
            return String(localized: "Shape")
        }
    }
    /// Layer names with a number added where two parts would read the same.
    static func layerNames(_ ov: TitleOverlay) -> [String: String] {
        var count: [String: Int] = [:], out: [String: String] = [:]
        let base = ov.layers.map { ($0["id"]?.string ?? "", layerName($0, in: ov)) }
        for (_, n) in base { count[n, default: 0] += 1 }
        var seen: [String: Int] = [:]
        for (id, n) in base { if count[n]! > 1 { seen[n, default: 0] += 1; out[id] = "\(n) \(seen[n]!)" } else { out[id] = n } }
        return out
    }

    // MARK: layer inspector

    private func patch(_ ov: TitleOverlay, _ layer: String, _ p: [String: Any]) {
        Task { await model.press("design_layer_edit", arg: ["id": ov.id, "layer": layer, "patch": p]) }
    }

    @ViewBuilder private func layerInspector(_ ov: TitleOverlay) -> some View {
        if let id = selected, let l = ov.layer(id) {
            VStack(alignment: .leading, spacing: 8) {
                switch l["type"]?.string {
                case "text": textInspector(ov, id, l)
                case "shape": shapeInspector(ov, id, l)
                case "image": imageInspector(ov, id, l)
                default: Text("This layer has nothing to change.").foregroundStyle(SE.muted)
                }
                LiveSlider(title: "Opacity", value: l["opacity"]?.double ?? 1, range: 0...1, format: { "\(Int($0 * 100))%" }, id: "studio-title-layer-opacity") { patch(ov, id, ["opacity": $0]) }
                Stepper("Animates in: \(Self.ordinal(Int(l["step"]?.double ?? 0) + 1))", value: Binding(get: { Int(l["step"]?.double ?? 0) }, set: { patch(ov, id, ["step": max(0, $0)]) }), in: 0...6)
                    .font(.footnote).accessibilityIdentifier("studio-title-layer-step")
                Text("Parts with the same number animate together; each later number follows after a short delay.").font(.caption).foregroundStyle(SE.muted)
            }
        } else { Text("Choose a layer above, or add one in Layers.").font(.footnote).foregroundStyle(SE.muted) }
    }

    private var fonts: [String] { s.items("design_font").compactMap { $0.raw["family"]?.string } }

    @ViewBuilder private func textInspector(_ ov: TitleOverlay, _ id: String, _ l: JSONValue) -> some View {
        let fieldIDs = ov.fieldDefs.map(\.id)
        Picker("Text from", selection: Binding(get: { l["field"]?.string ?? "" }, set: { v in patch(ov, id, v.isEmpty ? ["field": NSNull()] : ["field": v]) })) {
            Text("Fixed text").tag(""); ForEach(fieldIDs, id: \.self) { f in Text(tr(ov.fieldDefs.first { $0.id == f }?.label ?? f)).tag(f) }
        }.accessibilityIdentifier("studio-title-text-field")
        if (l["field"]?.string ?? "").isEmpty {
            let current = l["text"]?.string ?? ""
            TextField("Text", text: Binding(get: { current }, set: { patch(ov, id, ["text": $0]) })).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-title-text")
            if UnshapedScript.contains(current) { unshapedNote }
        }
        Picker("Font", selection: Binding(get: { l["family"]?.string ?? "Inter" }, set: { patch(ov, id, ["family": $0]) })) {
            ForEach(fonts.isEmpty ? ["Inter"] : fonts, id: \.self) { Text($0).tag($0) }
        }.accessibilityIdentifier("studio-title-font")
        HStack {
            let font = s.items("design_font").first { $0.raw["family"]?.string == (l["family"]?.string ?? "Inter") }
            let hasBold = font?.raw["weights"]?.array.map { $0.contains { ($0.double ?? 0) >= 600 } } ?? font?.raw["bold"]?.bool ?? true
            Toggle("Bold", isOn: Binding(get: { l["bold"]?.bool ?? false }, set: { patch(ov, id, ["bold": $0]) })).toggleStyle(.button).disabled(!hasBold).accessibilityIdentifier("studio-title-bold")
            Toggle("Italic", isOn: Binding(get: { l["italic"]?.bool ?? false }, set: { patch(ov, id, ["italic": $0]) })).toggleStyle(.button).accessibilityIdentifier("studio-title-italic")
            Toggle("CAPS", isOn: Binding(get: { l["uppercase"]?.bool ?? false }, set: { patch(ov, id, ["uppercase": $0]) })).toggleStyle(.button).accessibilityIdentifier("studio-title-caps")
        }
        Picker("Align", selection: Binding(get: { l["align"]?.string ?? "left" }, set: { patch(ov, id, ["align": $0]) })) {
            Text("Left").tag("left"); Text("Centre").tag("center"); Text("Right").tag("right")
        }.pickerStyle(.segmented).accessibilityIdentifier("studio-title-align")
        LiveSlider(title: "Size", value: l["size"]?.double ?? 0.3, range: 0.05...1, format: { "\(Int($0 * 100))%" }, id: "studio-title-size") { patch(ov, id, ["size": $0]) }
        LiveSlider(title: "Letter spacing", value: l["letter_spacing"]?.double ?? 0, range: -0.1...0.5, id: "studio-title-spacing") { patch(ov, id, ["letter_spacing": $0]) }
        ColorRow(title: "Colour", hex: l["color"]?.string ?? "#ffffff", id: "studio-title-color") { patch(ov, id, ["color": $0]) }
        Toggle("Shrink to fit", isOn: Binding(get: { (l["fit"]?.string ?? "none") == "shrink" }, set: { patch(ov, id, ["fit": $0 ? "shrink" : "none"]) })).accessibilityIdentifier("studio-title-fit")
        let shadow = l["shadow"]
        Toggle("Shadow", isOn: Binding(get: { shadow?.object != nil }, set: { on in patch(ov, id, ["shadow": on ? ["dx": 0.02, "dy": 0.04, "blur": 0.05, "color": "#000000aa"] : NSNull()]) })).accessibilityIdentifier("studio-title-shadow")
        let outline = l["outline"]
        Toggle("Outline", isOn: Binding(get: { outline?.object != nil }, set: { on in patch(ov, id, ["outline": on ? ["width": 0.03, "color": "#000000"] : NSNull()]) })).accessibilityIdentifier("studio-title-outline")
        if outline?.object != nil {
            LiveSlider(title: "Outline width", value: outline?["width"]?.double ?? 0.03, range: 0...0.15, id: "studio-title-outline-width") { patch(ov, id, ["outline": ["width": $0]]) }
            ColorRow(title: "Outline colour", hex: outline?["color"]?.string ?? "#000000", id: "studio-title-outline-color") { patch(ov, id, ["outline": ["color": $0]]) }
        }
    }

    private var unshapedNote: some View {
        Label("Arabic, Indic and Thai writing is not drawn correctly in titles yet. Letters may appear unjoined or in the wrong order.", systemImage: "exclamationmark.triangle")
            .font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("studio-title-script-note")
    }

    @ViewBuilder private func shapeInspector(_ ov: TitleOverlay, _ id: String, _ l: JSONValue) -> some View {
        let fill = l["fill"]
        let kind = fill?["kind"]?.string ?? "solid"
        Picker("Shape", selection: Binding(get: { l["shape"]?.string ?? "rect" }, set: { patch(ov, id, ["shape": $0]) })) {
            Text("Box").tag("rect"); Text("Circle").tag("circle"); Text("Oval").tag("ellipse"); Text("Line").tag("line")
        }.accessibilityIdentifier("studio-title-shape")
        Picker("Background", selection: Binding(get: { kind }, set: { k in
            if k == "solid" { patch(ov, id, ["fill": ["kind": "solid", "color": fill?["color"]?.string ?? fill?["stops"]?.array?.first?.array?.last?.string ?? "#0f172a"]]) }
            else { let c = fill?["color"]?.string ?? "#0f172a"; patch(ov, id, ["fill": ["kind": "gradient", "angle": 90, "stops": [[0, c], [1, "#38bdf8"]]]]) }
        })) { Text("Solid").tag("solid"); Text("Gradient").tag("gradient") }
            .pickerStyle(.segmented).accessibilityIdentifier("studio-title-fill-kind")
        if kind == "solid" {
            ColorRow(title: "Colour", hex: fill?["color"]?.string ?? "#0f172a", id: "studio-title-fill-color") { patch(ov, id, ["fill": ["kind": "solid", "color": $0]]) }
        } else {
            let stops = fill?["stops"]?.array ?? []
            let c0 = stops.first?.array?.last?.string ?? "#0f172a", c1 = stops.last?.array?.last?.string ?? "#38bdf8"
            ColorRow(title: "From", hex: c0, id: "studio-title-grad-from") { patch(ov, id, ["fill": ["kind": "gradient", "stops": [[0, $0], [1, c1]]]]) }
            ColorRow(title: "To", hex: c1, id: "studio-title-grad-to") { patch(ov, id, ["fill": ["kind": "gradient", "stops": [[0, c0], [1, $0]]]]) }
            LiveSlider(title: "Angle", value: fill?["angle"]?.double ?? 90, range: 0...360, format: { "\(Int($0))°" }, id: "studio-title-grad-angle") { patch(ov, id, ["fill": ["kind": "gradient", "angle": $0]]) }
        }
        LiveSlider(title: "Rounded corners", value: l["radius"]?.double ?? 0, range: 0...0.5, format: { $0 >= 0.499 ? tr("Pill") : "\(Int($0 * 200))%" }, id: "studio-title-radius") { patch(ov, id, ["radius": $0]) }
        let border = l["border"]
        Toggle("Border", isOn: Binding(get: { border?.object != nil }, set: { on in patch(ov, id, ["border": on ? ["width": 0.02, "color": "#ffffff"] : NSNull()]) })).accessibilityIdentifier("studio-title-border")
        if border?.object != nil {
            LiveSlider(title: "Border width", value: border?["width"]?.double ?? 0.02, range: 0...0.15, id: "studio-title-border-width") { patch(ov, id, ["border": ["width": $0]]) }
            ColorRow(title: "Border colour", hex: border?["color"]?.string ?? "#ffffff", id: "studio-title-border-color") { patch(ov, id, ["border": ["color": $0]]) }
        }
    }

    @ViewBuilder private func imageInspector(_ ov: TitleOverlay, _ id: String, _ l: JSONValue) -> some View {
        Text((l["path"]?.string).map { URL(fileURLWithPath: $0).lastPathComponent } ?? tr("No picture chosen")).font(.footnote).foregroundStyle(SE.muted)
        if let chooseImage {
            Button("Choose a picture…") { Task { if let url = await chooseImage() { patch(ov, id, ["path": url.path]) } } }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-title-image-choose")
        }
        Picker("Fit", selection: Binding(get: { l["fit"]?.string ?? "contain" }, set: { patch(ov, id, ["fit": $0]) })) { Text("Whole picture").tag("contain"); Text("Fill the box").tag("cover") }
            .pickerStyle(.segmented).accessibilityIdentifier("studio-title-image-fit")
        LiveSlider(title: "Rounded corners", value: l["radius"]?.double ?? 0, range: 0...0.5, id: "studio-title-image-radius") { patch(ov, id, ["radius": $0]) }
    }

    // MARK: box, motion, words, layers

    private func edit(_ ov: TitleOverlay, _ p: [String: Any]) { var a = p; a["id"] = ov.id; Task { await model.press("design_edit", arg: a) } }

    @ViewBuilder private func boxInspector(_ ov: TitleOverlay) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("Name", text: Binding(get: { ov.name }, set: { edit(ov, ["name": $0]) })).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-title-name")
            Picker("Where", selection: Binding(get: { ov.freePosition == nil ? ov.anchor : "" }, set: { if !$0.isEmpty { edit(ov, ["anchor": $0]) } })) {
                if ov.freePosition != nil { Text("Placed by hand").tag("") }
                ForEach(Self.anchors, id: \.0) { Text(tr($0.1)).tag($0.0) }
            }.accessibilityIdentifier("studio-title-anchor")
            Text("Drag the title on the picture above to put it anywhere.").font(.caption).foregroundStyle(SE.muted)
            LiveSlider(title: "Size", value: ov.sizePct, range: 10...100, format: { "\(Int($0))%" }, id: "studio-title-box-size") { edit(ov, ["size_pct": $0]) }
            LiveSlider(title: "Distance from the edge", value: ov.marginPct, range: 0...20, format: { "\(Int($0))%" }, id: "studio-title-box-margin") { edit(ov, ["margin_pct": $0]) }
            LiveSlider(title: "Opacity", value: ov.opacity, range: 0...1, format: { "\(Int($0 * 100))%" }, id: "studio-title-box-opacity") { edit(ov, ["opacity": $0]) }
            Text("Shows on").font(.footnote).foregroundStyle(SE.muted)
            ForEach(TitlesPanel.outputKeys.filter { $0.0 != "ndi" || NDIPlatform.allowed }, id: \.0) { key, label in
                Toggle(tr(label), isOn: Binding(get: { ov.output(key) }, set: { edit(ov, ["outputs": [key: $0]]) })).font(.footnote).accessibilityIdentifier("studio-title-out-" + key)
            }
        }
    }
    static let anchors: [(String, String)] = [("top_left", "Top left"), ("top_center", "Top centre"), ("top_right", "Top right"), ("center", "Centre"),
                                              ("bottom_left", "Bottom left"), ("bottom_center", "Bottom centre"), ("bottom_right", "Bottom right")]

    @ViewBuilder private func motionInspector(_ ov: TitleOverlay) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            animBlock(ov, "anim_in", "Coming in")
            Divider()
            animBlock(ov, "anim_out", "Going out")
            LiveSlider(title: "Stays on screen (for the preview)", value: Double(holdMs), range: 300...4000, format: { String(format: "%.1f s", $0 / 1000) }, id: "studio-title-hold") { holdMs = Int($0) }
        }
    }
    private func animBlock(_ ov: TitleOverlay, _ which: String, _ title: LocalizedStringKey) -> some View {
        let a = ov.anim(which)
        let kinds = s.items("design_anim").first?.raw["anims"]?.array ?? [], easings = s.items("design_anim").first?.raw["easings"]?.array ?? []
        func send(_ p: [String: Any]) { edit(ov, [which: p]) }
        return VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.subheadline.weight(.semibold))
            Picker("Style", selection: Binding(get: { a.kind }, set: { send(["kind": $0, "duration_ms": a.ms, "easing": a.easing, "stagger_ms": a.staggerMs]) })) {
                ForEach(Array(kinds.enumerated()), id: \.offset) { _, k in Text(tr(k["label"]?.string ?? "")).tag(k["id"]?.string ?? "") }
            }.accessibilityIdentifier("studio-title-\(which)-kind")
            LiveSlider(title: "Time", value: Double(a.ms), range: 0...2000, format: { "\(Int($0)) ms" }, id: "studio-title-\(which)-time") { send(["kind": a.kind, "duration_ms": Int($0), "easing": a.easing, "stagger_ms": a.staggerMs]) }
            Picker("Easing", selection: Binding(get: { a.easing }, set: { send(["kind": a.kind, "duration_ms": a.ms, "easing": $0, "stagger_ms": a.staggerMs]) })) {
                ForEach(Array(easings.enumerated()), id: \.offset) { _, k in Text(tr(k["label"]?.string ?? "")).tag(k["id"]?.string ?? "") }
            }.accessibilityIdentifier("studio-title-\(which)-easing")
            LiveSlider(title: "One after another", value: Double(a.staggerMs), range: 0...500, format: { "\(Int($0)) ms" }, id: "studio-title-\(which)-stagger") { send(["kind": a.kind, "duration_ms": a.ms, "easing": a.easing, "stagger_ms": Int($0)]) }
        }
    }

    @ViewBuilder private func wordsInspector(_ ov: TitleOverlay) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("The text you retype each time. Changing it here changes it on the picture above.").font(.footnote).foregroundStyle(SE.muted)
            ForEach(ov.fieldDefs, id: \.id) { f in
                let v = ov.value(f.id)
                TextField(tr(f.label), text: Binding(get: { v }, set: { edit(ov, ["fields": [f.id: $0]]) })).textFieldStyle(.roundedBorder)
                    .accessibilityIdentifier("studio-title-word-" + f.id)
                if UnshapedScript.contains(v) { unshapedNote }
            }
        }
    }

    @ViewBuilder private func layersInspector(_ ov: TitleOverlay) -> some View {
        let names = Self.layerNames(ov)
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                let kinds = s.items("design_layer_kind")
// Buttons in a row, not a pop-up menu: a menu's items are only reachable while it is open (and not at all by some assistive tools).
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        if kinds.isEmpty {
                            Button("Add text") { addLayer(ov, Self.newText(ov)) }.accessibilityIdentifier("studio-title-layer-add")
                            Button("Add box") { addLayer(ov, Self.newShape(ov)) }
                            Button("Add picture") { addLayer(ov, Self.newImage(ov)) }
                        } else {
                            ForEach(kinds) { k in
                                Button(Self.addLabel(k.itemID, k.name)) { addKind(ov, k) }.accessibilityIdentifier("studio-title-layer-kind-" + k.itemID)
                            }
                        }
                    }.buttonStyle(.bordered).controlSize(.small)
                }
                Spacer()
            }
            ForEach(Array(ov.layers.enumerated()), id: \.offset) { i, l in
                let id = l["id"]?.string ?? ""
                HStack {
                    Label(names[id] ?? id, systemImage: Self.icon(l["type"]?.string)).font(.footnote)
                    Spacer()
                    Button { Task { await model.press("design_layer_move", arg: ["id": ov.id, "layer": id, "to": i + 1]) } } label: { Image(systemName: "arrow.up") }
                        .disabled(i == ov.layers.count - 1).buttonStyle(.borderless).accessibilityLabel("Bring forward").accessibilityIdentifier("studio-title-layer-up-" + id)
                    Button { Task { await model.press("design_layer_move", arg: ["id": ov.id, "layer": id, "to": max(i - 1, 0)]) } } label: { Image(systemName: "arrow.down") }
                        .disabled(i == 0).buttonStyle(.borderless).accessibilityLabel("Send back").accessibilityIdentifier("studio-title-layer-down-" + id)
                    Button(role: .destructive) { Task { await model.press("design_layer_delete", arg: ["id": ov.id, "layer": id]); if selected == id { selected = nil } } } label: { Image(systemName: "trash") }
                        .buttonStyle(.borderless).accessibilityLabel("Delete layer").accessibilityIdentifier("studio-title-layer-delete-" + id)
                }
            }
        }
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
    /// A part from the engine's own list (text, box, circle, line, picture...): the engine numbers it and the new one is selected.
    private func addKind(_ ov: TitleOverlay, _ kind: StudioItem) {
        guard let layer = kind.raw["add"]?["layer"]?.foundation else { return }
        let before = Set(ov.layers.compactMap { $0["id"]?.string })
        Task {
            await model.press("design_layer_add", arg: ["id": ov.id, "layer": layer])
            if let now = model.state.items("overlay").first(where: { $0.itemID == ov.id }).flatMap(TitleOverlay.init),
               let new = now.layers.compactMap({ $0["id"]?.string }).first(where: { !before.contains($0) }) { selected = new; tab = .layer }
        }
    }
    private func addLayer(_ ov: TitleOverlay, _ layer: [String: Any]) {
        Task { await model.press("design_layer_add", arg: ["id": ov.id, "layer": layer]); selected = layer["id"] as? String; tab = .layer }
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

    private func duplicate(_ ov: TitleOverlay) async {
        let name = ov.name + " copy"
        await model.press("design_save_preset", arg: ["id": ov.id, "name": name])
        let preset = name.lowercased().map { $0.isLetter || $0.isNumber ? String($0) : "-" }.joined()
        let before = Set(model.state.items("overlay").map(\.itemID))
        await model.press("design_add", arg: ["preset": preset, "name": name])
        if let new = model.state.items("overlay").first(where: { !before.contains($0.itemID) && TitleOverlay($0) != nil }) { open(new.itemID) }
    }
}

/// The live picture of a preset on its card: the engine draws it from the request the card carries.
private struct PresetPreview: View {
    @ObservedObject var model: StudioModel
    var request: JSONValue
    var id: String
    @State private var image: CGImage?
    private static var cache: [String: CGImage] = [:]
    var body: some View {
        let key = String(describing: request)
        ZStack {
            Color.black.opacity(0.35)
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFit() }
        }
        .frame(width: 150, height: 56).clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .accessibilityHidden(true)
        .task(id: key) {
            if let hit = Self.cache[key] { image = hit; return }
            if let img = await model.galleryPreview(request) { Self.cache[key] = img; image = img }
        }
    }
}
