import SwiftUI

/// Banners, news tickers, countdowns, pictures and handles: each one added has its own settings, goes on and off air, and can be
/// deleted (`overlay_edit`, `overlay_show`, `overlay_delete`, `countdown_*`; design/STUDIO-PROTOCOL.md "Overlays").
struct OverlaysCard: View {
    @ObservedObject var model: StudioModel
    var chooseImage: (() async -> URL?)?
    @State private var deleting: StudioItem?

    private var overlays: [StudioItem] { model.state.items("overlay").filter { $0.raw["overlay_kind"]?.string != "design" } }
    private var presets: [JSONValue] { (model.state.items("titles").first?.raw["gallery"]?.array ?? []).filter { $0["source"]?.string == "overlay_preset" } }

    var body: some View {
        if !presets.isEmpty || !overlays.isEmpty {
            SECard {
                Text("Overlays").font(.headline)
                if overlays.isEmpty { Text("No overlays yet. Add a ticker, a countdown or a banner below.").font(.caption).foregroundStyle(SE.muted).accessibilityIdentifier("studio-overlay-none") }
                ForEach(overlays) { o in OverlayEditor(model: model, item: o, chooseImage: chooseImage, askDelete: { deleting = o }) }
                AddOverlay(model: model, presets: presets, existing: Set(overlays.map(\.itemID)))
            }
            .confirmationDialog("Delete this overlay?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible) {
                Button("Delete overlay", role: .destructive) { if let o = deleting { Task { await model.press("overlay_delete", arg: ["id": o.itemID]) } }; deleting = nil }
                Button("Cancel", role: .cancel) { deleting = nil }
            } message: { Text(deleting?.name ?? "") }
        }
    }
}

private struct AddOverlay: View {
    @ObservedObject var model: StudioModel
    var presets: [JSONValue]
    var existing: Set<String>
    @State private var choice = ""
    var body: some View {
        HStack {
            Picker("Add an overlay", selection: Binding(get: { choice.isEmpty ? (presets.first?["id"]?.string ?? "") : choice }, set: { choice = $0 })) {
                ForEach(Array(presets.enumerated()), id: \.offset) { _, p in Text(tr(p["name"]?.string ?? "")).tag(p["id"]?.string ?? "") }
            }.accessibilityIdentifier("studio-overlay-kind")
            Button("Add") {
                let preset = choice.isEmpty ? (presets.first?["id"]?.string ?? "") : choice
                guard !preset.isEmpty else { return }
                var n = 1; while existing.contains("\(preset)-\(n)") { n += 1 }
                Task { await model.press("overlay_add", arg: ["preset": preset, "id": "\(preset)-\(n)"]) }
            }.buttonStyle(SEPrimaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-overlay-add")
        }
    }
}

private struct OverlayEditor: View {
    @ObservedObject var model: StudioModel
    var item: StudioItem
    var chooseImage: (() async -> URL?)?
    var askDelete: () -> Void
    @State private var name = ""
    @State private var text = ""
    @State private var label = ""
    @State private var items = ""
    @State private var time = ""
    @State private var zero = ""
    @State private var speed = 12.0
    @State private var scale = 1.0
    @State private var size = 40.0
    @State private var loaded = false
    @FocusState private var itemsFocused: Bool

    private var r: JSONValue { item.raw }
    private var kind: String { r["overlay_kind"]?.string ?? "" }
    private var on: Bool { r["on"]?.bool ?? false }
    private var id: String { item.itemID }
    private var toggleID: String { var p = "overlay_show"; if on { p = "overlay_hide" }; return p }
    private func edit(_ a: [String: Any]) { var arg = a; arg["id"] = id; Task { await model.press("overlay_edit", arg: arg) } }

    static let anchors: [(String, String)] = [("top_left", "Top left"), ("top_center", "Top centre"), ("top_right", "Top right"), ("center", "Centre"), ("bottom_left", "Bottom left"), ("bottom_center", "Bottom centre"), ("bottom_right", "Bottom right")]
    static func kindName(_ k: String) -> String {
        ["banner": "Banner", "ticker": "News ticker", "countdown": "Countdown", "image": "Image or animation", "comment": "Viewer comment", "lower_third": "Lower third", "social": "Social handle"][k].map(tr) ?? k
    }
    /// "2:30", "90" (seconds) and "1:02:03" are all understood.
    static func seconds(_ t: String) -> Int { t.trimmingCharacters(in: .whitespaces).split(separator: ":", omittingEmptySubsequences: false).reduce(0) { $0 * 60 + (Int($1) ?? 0) } }
    static func clock(_ left_us: Double) -> String { let t = max(0, Int((left_us / 1_000_000).rounded(.up))); return String(format: "%02d:%02d", t / 60, t % 60) }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(Self.kindName(kind)).font(.caption).foregroundStyle(SE.muted)
                Spacer()
                Text(on ? "On air" : "Off").font(.caption.weight(.semibold)).padding(.horizontal, 8).padding(.vertical, 2)
                    .background(on ? SE.rec : SE.surface2, in: Capsule()).foregroundStyle(on ? .white : SE.muted)
            }
            TextField("Name", text: $name).textFieldStyle(.roundedBorder).onSubmit { if !name.trimmingCharacters(in: .whitespaces).isEmpty { edit(["name": name]) } }
                .accessibilityIdentifier("studio-overlay-name-" + id)
            switch kind {
            case "banner": field(key: "text", binding: $text, label: "Text")
            case "countdown": countdown
            case "ticker": ticker
            case "image":
                Button("Choose a picture") { Task { if let url = await chooseImage?() { edit(["image": url.path]) } } }
                    .buttonStyle(SESecondaryButtonStyle()).disabled(chooseImage == nil)
                if let img = r["image"]?.string { Text((img as NSString).lastPathComponent).font(.caption).foregroundStyle(SE.muted) }
            default: EmptyView()
            }
            if ["banner", "ticker", "countdown", "lower_third", "social", "comment"].contains(kind) { look }
            HStack {
                Picker("Position", selection: Binding(get: { r["anchor"]?.string ?? "bottom_left" }, set: { edit(["anchor": $0]) })) {
                    ForEach(Self.anchors, id: \.0) { Text(tr($0.1)).tag($0.0) }
                }
                Spacer()
            }
            HStack {
                Text("Size").font(.caption)
                Slider(value: $size, in: 5...100, step: 1) { if !$0 { edit(["size_pct": size]) } }.accessibilityLabel("Size")
            }
            HStack {
                Button(tr(on ? "Take off air" : "Show on air")) { Task { await model.press(toggleID, arg: ["id": id]) } }
                    .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("studio-overlay-toggle-" + id)
                Button("Delete") { askDelete() }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-overlay-delete-" + id)
            }
        }
        .padding(SE.s1).background(SE.surface, in: RoundedRectangle(cornerRadius: SE.rSm, style: .continuous))
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-overlay-" + id)
        .onAppear(perform: load)
        .onChange(of: item) { _, _ in if !itemsFocused { loadValues() } }
    }

    private func load() { if !loaded { loaded = true; loadValues() } }
    private func loadValues() {
        name = item.name
        text = r["fields"]?["text"]?.string ?? ""
        label = r["fields"]?["label"]?.string ?? ""
        items = (r["ticker"]?["items"]?.array ?? []).compactMap(\.string).joined(separator: "\n")
        speed = r["ticker"]?["speed_pct"]?.double ?? 12
        scale = r["text_scale"]?.double ?? 1
        size = r["size_pct"]?.double ?? 40
        let ms = Int((r["countdown"]?["duration_us"]?.double ?? 300_000_000) / 1000)
        time = "\(ms / 60000):" + String(format: "%02d", Int((Double(ms % 60000) / 1000).rounded()))
        zero = r["countdown"]?["zero_text"]?.string ?? ""
    }

    private func field(key: String, binding: Binding<String>, label: String) -> some View {
        TextField(tr(label), text: binding).textFieldStyle(.roundedBorder).onSubmit { edit(["fields": [key: binding.wrappedValue]]) }
            .accessibilityIdentifier("studio-overlay-" + key + "-" + id)
    }

    @ViewBuilder private var countdown: some View {
        field(key: "label", binding: $label, label: "Label")
        LabeledContent("Time (minutes:seconds)") {
            TextField("5:00", text: $time).multilineTextAlignment(.trailing).frame(width: 90)
                .onSubmit { edit(["countdown": ["duration_ms": Self.seconds(time) * 1000, "hide_at_zero": r["countdown"]?["hide_at_zero"]?.bool ?? false]]) }
                .accessibilityIdentifier("studio-overlay-time-" + id)
        }
        Toggle("Take it down at zero", isOn: Binding(get: { r["countdown"]?["hide_at_zero"]?.bool ?? false }, set: { edit(["countdown": ["duration_ms": Self.seconds(time) * 1000, "hide_at_zero": $0]]) }))
        TextField("We are live", text: $zero).textFieldStyle(.roundedBorder)
            .onSubmit { let z = zero.trimmingCharacters(in: .whitespaces); let value: Any = z.isEmpty ? NSNull() : z; edit(["countdown": ["zero_text": value]]) }
            .accessibilityLabel("Words at zero").accessibilityIdentifier("studio-overlay-zero-" + id)
        Toggle("Wait for Start when it goes up", isOn: Binding(get: { r["countdown"]?["manual_start"]?.bool ?? false }, set: { edit(["countdown": ["manual_start": $0]]) }))
        let c = r["countdown_clock"]
        HStack {
            Text(verbatim: Self.clock(c?["left_us"]?.double ?? 0)).font(.title3.monospacedDigit().weight(.semibold)).accessibilityIdentifier("studio-overlay-left-" + id)
            Text(tr(c?["paused"]?.bool == true ? "Paused" : c?["at_zero"]?.bool == true ? "At zero" : c?["running"]?.bool == true ? "Running" : "Stopped")).font(.caption).foregroundStyle(SE.muted)
        }
        HStack {
            ForEach([("countdown_start", "Start"), ("countdown_pause", "Pause"), ("countdown_reset", "Reset"), ("countdown_restart", "Restart")], id: \.0) { press, label in
                Button(tr(label)) { Task { await model.press(press, arg: ["id": id]) } }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-overlay-" + press + "-" + id)
            }
        }
        Text("Starts counting when you show it, unless it waits for Start. Hide it to reset.").font(.caption2).foregroundStyle(SE.muted)
    }

    @ViewBuilder private var ticker: some View {
        Text("Items, one per line").font(.caption).foregroundStyle(SE.muted)
        TextEditor(text: $items).frame(minHeight: 80).focused($itemsFocused).scrollContentBackground(.hidden)
            .background(SE.surface2, in: RoundedRectangle(cornerRadius: 6)).accessibilityIdentifier("studio-overlay-items-" + id)
            .onChange(of: itemsFocused) { _, f in if !f { commitTicker() } }
        HStack { Text("Speed").font(.caption); Slider(value: $speed, in: 2...40, step: 1) { if !$0 { commitTicker() } }.accessibilityLabel("Speed") }
        Picker("Direction", selection: Binding(get: { r["ticker"]?["direction"]?.string ?? "left" }, set: { commitTicker(direction: $0) })) {
            Text("Right to left").tag("left"); Text("Left to right").tag("right")
        }
    }
    private func commitTicker(direction: String? = nil) {
        edit(["ticker": ["items": items.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }, "speed_pct": speed, "direction": direction ?? r["ticker"]?["direction"]?.string ?? "left"] as [String: Any]])
    }

    @ViewBuilder private var look: some View {
        HStack {
            ColorPicker("Text colour", selection: Binding(get: { Color(hex: r["text_color"]?.string) ?? .white }, set: { edit(["text_color": $0.hex]) }))
            ColorPicker("Background colour", selection: Binding(get: { Color(hex: r["bg_color"]?.string) ?? Color(hex: "#14182e")! }, set: { edit(["bg_color": $0.hex]) }))
        }
        HStack { Text("Text size").font(.caption); Slider(value: $scale, in: 0.5...2, step: 0.05) { if !$0 { edit(["text_scale": scale]) } }.accessibilityLabel("Text size") }
        Button("Original look") { scale = 1; edit(["text_color": NSNull(), "bg_color": NSNull(), "text_scale": NSNull()]) }.buttonStyle(SESecondaryButtonStyle()).fixedSize()
            .disabled(r["text_color"]?.string == nil && r["bg_color"]?.string == nil && (r["text_scale"]?.double ?? 1) == 1)
    }
}

extension Color {
    init?(hex: String?) {
        guard var h = hex?.trimmingCharacters(in: .whitespaces), h.hasPrefix("#") else { return nil }
        h.removeFirst(); guard h.count == 6, let v = UInt32(h, radix: 16) else { return nil }
        self.init(red: Double((v >> 16) & 255) / 255, green: Double((v >> 8) & 255) / 255, blue: Double(v & 255) / 255)
    }
    /// "#rrggbb" of the colour in sRGB.
    var hex: String {
        let c = resolve(in: EnvironmentValues())
        func b(_ x: Float) -> Int { max(0, min(255, Int((x * 255).rounded()))) }
        return String(format: "#%02x%02x%02x", b(c.red), b(c.green), b(c.blue))
    }
}
