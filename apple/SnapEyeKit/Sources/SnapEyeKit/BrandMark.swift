import SwiftUI

/// A corner brand mark ("bug") as the engine sends it (`kind: "bug"`, design/STUDIO-PROTOCOL.md "Brand mark").
public struct BugMark: Identifiable, Equatable, Sendable {
    public var id: String
    public var image: String
    public var anchor: String          // top_left, top_center, top_right, bottom_left, bottom_center, bottom_right
    public var marginPct: Double, sizePct: Double, opacity: Double
    public var fadeInMs: Double, fadeOutMs: Double
    public var onlyWhileLive: Bool
    public var outputs: [String: Bool]
    public var enabled: Bool, visible: Bool

    public init?(_ item: StudioItem) {
        guard item.kind == "bug" else { return nil }
        let r = item.raw
        id = item.itemID; image = r["image"]?.string ?? ""; anchor = r["anchor"]?.string ?? "bottom_right"
        marginPct = r["margin_pct"]?.double ?? 3; sizePct = r["size_pct"]?.double ?? 12; opacity = r["opacity"]?.double ?? 1
        fadeInMs = r["fade_in_ms"]?.double ?? 0; fadeOutMs = r["fade_out_ms"]?.double ?? 0
        onlyWhileLive = r["only_while_live"]?.bool ?? false
        outputs = (r["outputs"]?.object ?? [:]).compactMapValues { $0.bool }
        enabled = r["enabled"]?.bool ?? false; visible = r["visible"]?.bool ?? false
    }

    public static let anchors: [(id: String, label: String)] = [
        ("top_left", "Top left"), ("top_center", "Top centre"), ("top_right", "Top right"),
        ("bottom_left", "Bottom left"), ("bottom_center", "Bottom centre"), ("bottom_right", "Bottom right"),
    ]
    public static let outputNames: [(id: String, label: String)] = [
        ("stream", "Stream"), ("recording", "Recording"), ("virtual_camera", "Virtual camera"), ("ndi", "NDI"), ("srt", "SRT"), ("preview", "Preview"),
    ]
    /// The file name of the picture, for the card.
    public var imageName: String { URL(fileURLWithPath: image).lastPathComponent }
}

extension StudioState {
    public var bugMarks: [BugMark] { items.compactMap(BugMark.init) }
}

extension StudioModel {
    /// Set one or more fields of a brand mark (adds the mark when there is none and an image is given).
    public func setBug(_ fields: [String: Any]) async { await press("bug_set", arg: fields) }
    public func setBugOutput(_ output: String, _ on: Bool) async { await press("bug_set", arg: ["outputs": [output: on]]) }
    /// Put the mark up or down with its fade.
    public func showBug(_ on: Bool) async { await press("bug_enable", arg: ["on": on]) }
    public func removeBug() async { await press("bug_clear", arg: [String: Any]()) }
}

/// The "Brand mark" card: choose a picture, pick its corner, size, margin, opacity and fades, choose which outputs carry
/// it, and put it up or down. The engine draws it over the program, so the program tile shows it as it fades.
public struct BrandMarkCard: View {
    @ObservedObject var model: StudioModel
    var chooseLogo: () async -> URL?
    public init(model: StudioModel, chooseLogo: @escaping () async -> URL?) { self.model = model; self.chooseLogo = chooseLogo }

    private var mark: BugMark? { model.state.bugMarks.first }

    public var body: some View {
        SECard {
            HStack { Text("Brand mark").font(.headline); Spacer()
                if let m = mark {
                    Button(m.enabled ? tr("Hide") : tr("Show")) { Task { await model.showBug(!m.enabled) } }
                        .buttonStyle(SEPrimaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-bug-toggle")
                }
            }
            HStack {
                Button(mark == nil ? tr("Choose logo…") : tr("Change logo…")) {
                    Task { if let url = await chooseLogo() { await model.setBug(["image": url.path]) } }
                }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-bug-choose")
                if let m = mark { Text(m.imageName).font(.caption).foregroundStyle(SE.muted).lineLimit(1).accessibilityIdentifier("studio-bug-image") }
                Spacer()
                if mark != nil { Button("Remove") { Task { await model.removeBug() } }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-bug-remove") }
            }
            if mark == nil {
                Text("A logo or tag in a corner of the picture. PNG, SVG or WebP with a transparent background.").font(.footnote).foregroundStyle(SE.muted)
            }
            if let m = mark { controls(m) }
        }
        .accessibilityIdentifier("studio-bug")
    }

    @ViewBuilder private func controls(_ m: BugMark) -> some View {
        // The corner, as a picture of the frame.
        VStack(alignment: .leading, spacing: 4) {
            Text("Corner").font(.caption).foregroundStyle(SE.muted)
            LazyVGrid(columns: Array(repeating: GridItem(.fixed(44), spacing: 6), count: 3), alignment: .leading, spacing: 6) {
                ForEach(BugMark.anchors, id: \.id) { a in
                    Button { Task { await model.setBug(["anchor": a.id]) } } label: {
                        RoundedRectangle(cornerRadius: 6).fill(m.anchor == a.id ? SE.accent : SE.surface2).frame(height: 28)
                    }
                    .buttonStyle(.plain).accessibilityLabel(tr(a.label)).accessibilityAddTraits(m.anchor == a.id ? .isSelected : [])
                    .accessibilityIdentifier("studio-bug-corner-" + a.id)
                }
            }
        }
        slider("Size", value: m.sizePct, range: 1...50, unit: "%", key: "size_pct", id: "size")
        slider("Margin", value: m.marginPct, range: 0...20, unit: "%", key: "margin_pct", id: "margin")
        slider("Opacity", value: m.opacity * 100, range: 0...100, unit: "%", key: "opacity", id: "opacity", scale: 0.01)
        slider("Fade in", value: m.fadeInMs / 1000, range: 0...5, unit: " s", key: "fade_in_ms", id: "fadein", scale: 1000, decimals: 1)
        slider("Fade out", value: m.fadeOutMs / 1000, range: 0...5, unit: " s", key: "fade_out_ms", id: "fadeout", scale: 1000, decimals: 1)
        VStack(alignment: .leading, spacing: 2) {
            Text("Shown on").font(.caption).foregroundStyle(SE.muted)
            ForEach(BugMark.outputNames.filter { $0.id != "ndi" || model.state.ndiShown }, id: \.id) { o in
                Toggle(tr(o.label), isOn: Binding(get: { m.outputs[o.id] ?? true }, set: { v in Task { await model.setBugOutput(o.id, v) } }))
                    .accessibilityIdentifier("studio-bug-output-" + o.id)
            }
            Toggle("Only while live", isOn: Binding(get: { m.onlyWhileLive }, set: { v in Task { await model.setBug(["only_while_live": v]) } }))
                .accessibilityIdentifier("studio-bug-onlylive")
        }.font(.callout)
    }

    private func slider(_ title: LocalizedStringKey, value: Double, range: ClosedRange<Double>, unit: String, key: String, id: String, scale: Double = 1, decimals: Int = 0) -> some View {
        SliderRow(title: title, value: value, range: range, unit: unit, decimals: decimals, id: id) { v in
            let sent: Any = key.hasSuffix("_ms") ? Int((v * scale).rounded()) : v * scale
            Task { await model.setBug([key: sent]) }
        }
    }
}

/// A slider that shows the value while it moves and sends it when the finger or pointer lets go.
struct SliderRow: View {
    let title: LocalizedStringKey, value: Double, range: ClosedRange<Double>, unit: String, decimals: Int, id: String
    let commit: (Double) -> Void
    @State private var live: Double?
    var body: some View {
        HStack {
            Text(title).font(.caption).foregroundStyle(SE.muted).lineLimit(1).minimumScaleFactor(0.7).frame(width: 64, alignment: .leading)
            Slider(value: Binding(get: { live ?? value }, set: { live = $0 }), in: range) { editing in
                if !editing, let v = live { commit(v); live = nil }
            }.accessibilityIdentifier("studio-bug-" + id).accessibilityLabel(title)
            Text(String(format: "%.\(decimals)f", live ?? value) + unit).font(.caption.monospacedDigit()).frame(width: 52, alignment: .trailing)
        }
    }
}
