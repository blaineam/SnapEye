import SwiftUI

// The card under the layout picker that sets up the layout on air (design/STUDIO-LAYOUTS-PHONE.md). It lives in the Scenes panel,
// which scrolls on a phone (StudioShell.scrollingPanelBody), so every control is whole, 44 pt high and as wide as the card needs;
// a label wraps to a second line instead of being cut.

/// A choice drawn as a chip whose words wrap: the layout cards and the transition names must never end in "…".
struct StudioChoiceChip: View {
    let title: String
    let selected: Bool
    var body: some View {
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
        Text(title)
            .font(StudioTheme.button).multilineTextAlignment(.center)
            .lineLimit(3).fixedSize(horizontal: false, vertical: true)
            .foregroundStyle(selected ? StudioTheme.accent : StudioTheme.text)
            .padding(.horizontal, StudioTheme.s1).padding(.vertical, StudioTheme.s1)
            .frame(maxWidth: .infinity, minHeight: 44)
            .background(selected ? StudioTheme.accentSoft : StudioTheme.surface2, in: shape)
            .overlay(shape.strokeBorder(selected ? StudioTheme.accent : StudioTheme.line, lineWidth: 1))
            .contentShape(shape)
    }
}

/// A slider that follows the engine until it is touched and tells the engine once, when the finger lifts (a layout is saved each
/// time, so a drag is one save, not sixty).
struct StudioLayoutSlider: View {
    let title: String
    let value: Double
    let range: ClosedRange<Double>
    let format: (Double) -> String
    let id: String
    let commit: (Double) -> Void
    @State private var local: Double = 0
    @State private var editing = false

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).studioHelper().fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: StudioTheme.s1)
                Text(format(editing ? local : value)).font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.text)
            }
            Slider(value: Binding(get: { editing ? local : value }, set: { local = $0 }), in: range) { began in
                if began { local = value }
                editing = began
                if !began { commit(local) }
            }
            .frame(minHeight: 44)
            .accessibilityIdentifier(id).accessibilityLabel(title).accessibilityValue(format(editing ? local : value))
        }
    }
}

struct StudioLayoutSetupCard: View {
    @ObservedObject var model: StudioModel
    /// Which pane the crop and position controls are for (a slot).
    @State private var framing = ""

    var body: some View {
        if let setup = StudioLayoutSetup(model.state) {
            card(setup)
        }
    }

    static func title(_ kind: StudioLayoutKind) -> String {
        switch kind {
        case .sideBySide: return tr("Set up Side by side")
        case .pictureInPicture: return tr("Set up Picture in picture")
        case .fourAcross: return tr("Set up Four across")
        }
    }

    func card(_ setup: StudioLayoutSetup) -> some View {
        StudioCard(Self.title(setup.kind)) {
            Text("These changes are made to the scene on air.").studioHelper().fixedSize(horizontal: false, vertical: true)
            sources(setup)
            switch setup.kind {
            case .sideBySide: split(setup)
            case .pictureInPicture: pip(setup)
            case .fourAcross: EmptyView()
            }
            picture(setup)
            Button { Task { await model.resetLayout(setup.kind) } } label: {
                Text("Back to the standard layout").fixedSize(horizontal: false, vertical: true).multilineTextAlignment(.center).frame(maxWidth: .infinity)
            }.buttonStyle(StudioButtonStyle(.quiet, wide: true)).disabled(!setup.isCustom && setup.layoutID == setup.kind.presetID)
                .accessibilityIdentifier("studio-layout-reset")
        }
        // A container that is its own element: an identifier put on a plain container is put on every control inside it, over their own
        // (the first CI run found the sources, swap, sliders and reset all named "studio-layout-setup").
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-layout-setup")
    }

    // MARK: who goes where
    func sources(_ setup: StudioLayoutSetup) -> some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            ForEach(setup.panes, id: \.slot) { t in
                let name = setup.paneName(t)
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).studioHelper().fixedSize(horizontal: false, vertical: true)
                    Picker(name, selection: Binding(
                        get: { setup.slots[t.slot].flatMap { id in setup.sources.contains { $0.id == id } ? id : nil } ?? "" },
                        set: { id in Task { await model.setLayoutSlots(StudioLayoutMaths.assigning(setup.slots, slot: t.slot, source: id.isEmpty ? nil : id)) } }
                    )) {
                        Text("Nothing").tag("")
                        ForEach(setup.sources, id: \.id) { Text($0.name).tag($0.id) }
                    }
                    .pickerStyle(.menu).labelsHidden().tint(StudioTheme.accent)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .padding(.horizontal, StudioTheme.s1)
                    .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
                    .accessibilityLabel(name).accessibilityIdentifier("studio-pane-source-" + t.slot)
                }
            }
            if setup.kind != .fourAcross {
                Button {
                    guard let a = setup.panes.first?.slot, let b = setup.panes.last?.slot else { return }
                    Task { await model.setLayoutSlots(StudioLayoutMaths.swapped(setup.slots, a, b)) }
                } label: {
                    Label { Text("Swap pictures").fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: "arrow.left.arrow.right") }
                        .frame(maxWidth: .infinity)
                }.buttonStyle(StudioButtonStyle(.secondary, wide: true)).accessibilityIdentifier("studio-layout-swap")
            }
        }
    }

    // MARK: the split
    func split(_ setup: StudioLayoutSetup) -> some View {
        StudioLayoutSlider(title: tr("Left picture width"), value: StudioLayoutMaths.split(of: setup.tiles), range: StudioLayoutMaths.splitRange,
                           format: { "\(Int(($0 * 100).rounded())) %" }, id: "studio-layout-split") { v in
            Task { await model.editLayoutTiles { StudioLayoutMaths.sideBySide($0, split: v) } }
        }
    }

    // MARK: picture in picture
    func pip(_ setup: StudioLayoutSetup) -> some View {
        let small = setup.tile("cam1")
        let corner = small.map(StudioLayoutMaths.pipCorner) ?? .bottomRight
        let shape = small.map(StudioLayoutMaths.pipShape) ?? StudioLayoutMaths.pipAspect
        let size = small.map(StudioLayoutMaths.pipFraction) ?? StudioLayoutMaths.pipDefaultFraction
        return VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text("Corner").studioHelper()
            LazyVGrid(columns: [GridItem(.flexible(), spacing: StudioTheme.s1), GridItem(.flexible(), spacing: StudioTheme.s1)], spacing: StudioTheme.s1) {
                ForEach([StudioPipCorner.topLeft, .topRight, .bottomLeft, .bottomRight], id: \.code) { c in
                    Button { Task { await model.editLayoutTiles { StudioLayoutMaths.pip($0, corner: c, fraction: size, aspect: shape) } } } label: {
                        StudioChoiceChip(title: Self.cornerName(c), selected: c == corner)
                    }.buttonStyle(.plain).accessibilityLabel(Self.cornerName(c)).accessibilityAddTraits(c == corner ? .isSelected : [])
                        .accessibilityIdentifier("studio-pip-corner-" + c.code)
                }
            }
            StudioLayoutSlider(title: tr("Small picture size"), value: size, range: StudioLayoutMaths.pipSizeRange,
                               format: { "\(Int(($0 * 100).rounded())) %" }, id: "studio-pip-size") { v in
                Task { await model.editLayoutTiles { StudioLayoutMaths.pip($0, corner: corner, fraction: v, aspect: shape) } }
            }
            Text("Shape").studioHelper()
            LazyVGrid(columns: [GridItem(.flexible(), spacing: StudioTheme.s1), GridItem(.flexible(), spacing: StudioTheme.s1), GridItem(.flexible(), spacing: StudioTheme.s1)], spacing: StudioTheme.s1) {
                ForEach(Array(StudioLayoutMaths.pipShapes.enumerated()), id: \.offset) { i, a in
                    Button { Task { await model.editLayoutTiles { StudioLayoutMaths.pip($0, corner: corner, fraction: size, aspect: a) } } } label: {
                        StudioChoiceChip(title: Self.shapeName(i), selected: a == shape)
                    }.buttonStyle(.plain).accessibilityLabel(Self.shapeName(i)).accessibilityAddTraits(a == shape ? .isSelected : [])
                        .accessibilityIdentifier("studio-pip-shape-\(i)")
                }
            }
        }
    }

    static func shapeName(_ i: Int) -> String {
        switch i {
        case 0: return tr("Wide 16:9")
        case 1: return tr("Standard 4:3")
        default: return tr("Square")
        }
    }

    static func cornerName(_ c: StudioPipCorner) -> String {
        switch c {
        case .topLeft: return tr("Top left")
        case .topRight: return tr("Top right")
        case .bottomLeft: return tr("Bottom left")
        case .bottomRight: return tr("Bottom right")
        }
    }

    // MARK: crop and position
    func picture(_ setup: StudioLayoutSetup) -> some View {
        let panes = setup.panes
        let slot = panes.contains { $0.slot == framing } ? framing : (panes.first?.slot ?? "")
        let tile = setup.tile(slot)
        return VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text("Crop and position").studioCardTitle()
            if panes.count > 1 {
                Text("Picture to adjust").studioHelper()
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 120), spacing: StudioTheme.s1)], spacing: StudioTheme.s1) {
                    ForEach(panes, id: \.slot) { t in
                        Button { framing = t.slot } label: { StudioChoiceChip(title: setup.paneName(t), selected: t.slot == slot) }
                            .buttonStyle(.plain).accessibilityLabel(setup.paneName(t)).accessibilityAddTraits(t.slot == slot ? .isSelected : [])
                            .accessibilityIdentifier("studio-frame-pane-" + t.slot)
                    }
                }
            }
            if let tile {
                let pct: (Double) -> String = { "\(Int(($0 * 100).rounded())) %" }
                StudioLayoutSlider(title: tr("Zoom"), value: tile.zoom, range: StudioLayoutMaths.zoomRange, format: { String(format: "%.1f×", $0) }, id: "studio-frame-zoom") { v in
                    Task { await model.editLayoutTiles { Self.update($0, slot) { $0.zoom = StudioLayoutMaths.clampZoom(v) } } }
                }
                StudioLayoutSlider(title: tr("Side to side"), value: tile.zoomAt[0], range: 0...1, format: pct, id: "studio-frame-x") { v in
                    Task { await model.editLayoutTiles { Self.update($0, slot) { $0.zoomAt = [StudioLayoutMaths.clampPosition(v), $0.zoomAt[1]] } } }
                }
                StudioLayoutSlider(title: tr("Up and down"), value: tile.zoomAt[1], range: 0...1, format: pct, id: "studio-frame-y") { v in
                    Task { await model.editLayoutTiles { Self.update($0, slot) { $0.zoomAt = [$0.zoomAt[0], StudioLayoutMaths.clampPosition(v)] } } }
                }
                DisclosureGroup(tr("Trim edges")) {
                    VStack(alignment: .leading, spacing: StudioTheme.s1) {
                        ForEach(Array([tr("Left"), tr("Top"), tr("Right"), tr("Bottom")].enumerated()), id: \.offset) { i, name in
                            StudioLayoutSlider(title: name, value: tile.crop[i], range: 0...StudioLayoutMaths.cropSideMax, format: pct, id: "studio-frame-trim-\(i)") { v in
                                Task { await model.editLayoutTiles { Self.update($0, slot) { $0.crop = StudioLayoutMaths.crop($0.crop, side: i, to: v) } } }
                            }
                        }
                    }.padding(.top, StudioTheme.s1)
                }
                Button {
                    Task { await model.editLayoutTiles { Self.update($0, slot) { $0.zoom = 1; $0.zoomAt = [0.5, 0.5]; $0.crop = [0, 0, 0, 0] } } }
                } label: { Text("Reset this picture").frame(maxWidth: .infinity) }
                    .buttonStyle(StudioButtonStyle(.secondary, wide: true)).disabled(!tile.isFramed).accessibilityIdentifier("studio-frame-reset")
            }
        }
    }

    static func update(_ tiles: [StudioLayoutTile], _ slot: String, _ change: (inout StudioLayoutTile) -> Void) -> [StudioLayoutTile] {
        tiles.map { t in var t = t; if t.slot == slot { change(&t) }; return t }
    }
}
