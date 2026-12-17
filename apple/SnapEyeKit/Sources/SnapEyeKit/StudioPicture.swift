import SwiftUI

/// Turn, mirror and crop one video source before it is placed in a scene (`source_orient`, design/STUDIO-PROTOCOL.md).
struct PictureCard: View {
    @ObservedObject var model: StudioModel
    @State private var selected: String?
    @State private var angle: Double = 0
    @State private var editingAngle = false
    @State private var crop: [String: Double] = [:]
    @State private var cropping: String?

    private var items: [StudioItem] { model.state.items("source_orient") }
    private var current: StudioItem? { items.first { $0.itemID == selected } ?? items.first }

    private struct Orient { var id: String; var turn: Double; var mirror: Bool; var crop: [String: Double] }
    private func orient(_ i: StudioItem) -> Orient {
        let c = i.raw["crop"]
        let sides = ["left", "top", "right", "bottom"].reduce(into: [String: Double]()) { $0[$1] = c?[$1]?.double ?? 0 }
        return Orient(id: i.itemID, turn: i.raw["turn_deg"]?.double ?? 0, mirror: i.raw["mirror"]?.bool ?? false, crop: sides)
    }
    private func send(_ id: String, _ a: [String: Any]) {
        var arg = a; arg["source"] = id
        Task { await model.press("source_orient", arg: arg) }
    }

    var body: some View {
        StudioCard(tr("Rotate and crop a source")) {
            if let cur = current {
                let o = orient(cur)
                Text("Source").studioHelper()
                Picker("Source", selection: Binding(get: { cur.itemID }, set: { selected = $0 })) {
                    ForEach(items) { Text($0.name).tag($0.itemID) }
                }.labelsHidden().accessibilityLabel("Source").accessibilityIdentifier("studio-picture-source")
                Text("Turn, mirror or crop this source. It applies wherever the source is used and is saved with the project.").studioHelper()
                HStack(spacing: StudioTheme.s1) {
                    Button { send(o.id, ["turn_by": -90]) } label: { Label("Rotate left", systemImage: "rotate.left") }
                        .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-picture-left")
                    Button { send(o.id, ["turn_by": 90]) } label: { Label("Rotate right", systemImage: "rotate.right") }
                        .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-picture-right")
                }
                Toggle("Mirror", isOn: Binding(get: { o.mirror }, set: { _ in send(o.id, ["mirror": "toggle"]) }))
                    .accessibilityIdentifier("studio-picture-mirror")
                HStack(spacing: StudioTheme.s1) {
                    Text("Angle").studioHelper()
                    Slider(value: Binding(get: { editingAngle ? angle : ((o.turn + 540).truncatingRemainder(dividingBy: 360)) - 180 }, set: { angle = $0 }), in: -180...180, step: 1) { on in
                        editingAngle = on
                        if !on { send(o.id, ["turn_deg": ((angle.truncatingRemainder(dividingBy: 360)) + 360).truncatingRemainder(dividingBy: 360)]) }
                    }
                    .accessibilityLabel("Angle in degrees").accessibilityIdentifier("studio-picture-angle")
                    Text(verbatim: "\(Int((editingAngle ? angle : ((o.turn + 540).truncatingRemainder(dividingBy: 360)) - 180).rounded()))°").font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted).frame(width: 44, alignment: .trailing)
                }
                ForEach([("left", "Crop left (%)", "Crop left in percent"), ("top", "Crop top (%)", "Crop top in percent"),
                         ("right", "Crop right (%)", "Crop right in percent"), ("bottom", "Crop bottom (%)", "Crop bottom in percent")], id: \.0) { side, label, a11y in
                    let shown = (cropping == side ? crop[side] : nil) ?? o.crop[side] ?? 0
                    HStack(spacing: StudioTheme.s1) {
                        Text(tr(label)).studioHelper().frame(width: 110, alignment: .leading)
                        Slider(value: Binding(get: { shown * 100 }, set: { crop[side] = $0 / 100 }), in: 0...90, step: 1) { on in
                            cropping = on ? side : nil
                            if !on, let v = crop[side] { send(o.id, ["crop": [side: v]]) }
                        }
                        .accessibilityLabel(tr(a11y)).accessibilityIdentifier("studio-picture-crop-" + side)
                        Text(verbatim: "\(Int((shown * 100).rounded()))").font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted).frame(width: 28, alignment: .trailing)
                    }
                }
                Button("Reset rotation and crop") { send(o.id, ["reset": true]) }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-picture-reset")
                preview(o)
            } else {
                Text("There is no video source to adjust yet.").studioHelper().accessibilityIdentifier("studio-picture-none")
            }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-picture")
    }

    /// A test card drawn with the same turn, mirror and crop, so a change shows at once.
    private func preview(_ o: Orient) -> some View {
        let l = (o.crop["left"] ?? 0), t = (o.crop["top"] ?? 0), r = (o.crop["right"] ?? 0), b = (o.crop["bottom"] ?? 0)
        let w = Int(((1 - l - r) * 100).rounded()), h = Int(((1 - t - b) * 100).rounded())
        let turn = Int((((o.turn.truncatingRemainder(dividingBy: 360)) + 360).truncatingRemainder(dividingBy: 360)).rounded())
        return VStack(alignment: .leading, spacing: StudioTheme.s0 + 2) {
            Text("How it will be turned").studioHelper()
            ZStack {
                StudioTheme.picture
                GeometryReader { g in
                    let size = min(g.size.width, g.size.height) * 0.8
                    ZStack(alignment: .topLeading) {
                        Rectangle().fill(StudioTheme.accent.opacity(0.55))
                        VStack(alignment: .leading) { Text(verbatim: "F").font(.system(size: size * 0.5, weight: .black)); Text("Top").font(StudioTheme.pill) }.padding(StudioTheme.s1).foregroundStyle(.white)
                    }
                    .frame(width: size * 16 / 9 * 0.62, height: size * 0.62)
                    .mask(CropShape(l: l, t: t, r: r, b: b))
                    .scaleEffect(x: o.mirror ? -1 : 1, y: 1)
                    .rotationEffect(.degrees(o.turn))
                    .frame(width: g.size.width, height: g.size.height)
                }
            }
            .frame(height: 140).clipShape(RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)).accessibilityHidden(true)
            Text(o.mirror ? trf("Showing %@ by %@ percent of the picture, turned %@°, mirrored.", "\(w)", "\(h)", "\(turn)") : trf("Showing %@ by %@ percent of the picture, turned %@°.", "\(w)", "\(h)", "\(turn)"))
                .studioHelper().accessibilityIdentifier("studio-picture-summary")
        }
    }
}

/// The part of a rectangle that is kept after cropping `l`, `t`, `r`, `b` (fractions of its sides).
private struct CropShape: Shape {
    var l: Double, t: Double, r: Double, b: Double
    func path(in rect: CGRect) -> Path {
        Path(CGRect(x: rect.minX + rect.width * l, y: rect.minY + rect.height * t, width: rect.width * (1 - l - r), height: rect.height * (1 - t - b)))
    }
}
