import SwiftUI

/// The Effects panel (design/STUDIO-EFFECTS.md): frame a source on its own live picture. Three zones, none of which scrolls for
/// the core task: the sources as picture tiles, the stage (the chosen source's raw picture, turned and mirrored, with the crop
/// box drawn on it: the picture is the control), and the tools (Rotate left, Rotate right, Mirror, Original, Straighten, and a
/// footer with where the source is used and Reset). Portrait is one column; a sheet or panel wider than it is tall puts the
/// stage on the left and the tools in a 280 pt column on the right (landscape is a layout of its own, not portrait squeezed).
/// There is no primary button here (STUDIO-POLISH 1.2): the tools are secondary, Reset is quiet.
struct EffectsPanel: View {
    @ObservedObject var model: StudioModel
    /// Switch the rail to Scenes (the empty state's way out).
    var openScenes: () -> Void
    /// A phone's floating panel: the portrait column is laid out at its natural height inside a scroll view, and that measured
    /// height is reported to the panel (never a guessed one: the guess was 500 pt, and the footer under Straighten, which
    /// wraps to two lines with large text or in German, was cut off at the panel's bottom). iPad and Mac fill the room instead.
    var scrolls = false

    @State private var chosen: String?
    @State private var chosenName = ""
    /// What the finger has done that the engine has not answered yet: the stage follows it at once.
    @State private var draftCrop: EffectsMaths.CropBox?
    @State private var draftFine: Double?
    @State private var draftUntil = Date.distantPast
    @State private var dragging = false
    @State private var original = false
    @State private var stageImage: CGImage?
    @State private var stageImageFor: String?
    @State private var tileImages: [String: CGImage] = [:]
    @State private var notice: String?
    @State private var sender = EffectsSender()
    @Environment(\.dynamicTypeSize) private var typeSize

    private var sources: [EffectsSource] { EffectsSource.all(model.state) }
    private var current: EffectsSource? {
        let all = sources
        return all.first { $0.id == chosen } ?? all.first { $0.id == EffectsSource.defaultSource(all) }
    }

    var body: some View {
        Group {
            if scrolls {
                GeometryReader { geo in
                    ScrollView {
                        Group {
                            if let cur = current { portraitLayout(cur, CGSize(width: geo.size.width, height: 0), natural: true) } else { emptyState }
                        }
                        .frame(width: geo.size.width)
                        .background(GeometryReader { g in Color.clear.preference(key: StudioPanelContentHeight.self, value: g.size.height) })
                    }
                }
            } else {
                GeometryReader { geo in
                    let landscape = geo.size.width > geo.size.height
                    Group {
                        if let cur = current {
                            if landscape { landscapeLayout(cur, geo.size) } else { portraitLayout(cur, geo.size) }
                        } else {
                            emptyState
                        }
                    }
                    .frame(width: geo.size.width, height: geo.size.height, alignment: .top)
                }
            }
        }
        .background(StudioTheme.surface)
        .onAppear { if chosen == nil { chosen = model.effectsSource.flatMap { id in sources.contains { $0.id == id } ? id : nil } } }
        .onChange(of: sources.map(\.id)) { _, ids in sourcesChanged(ids) }
        .task { await pump() }
        .onDisappear { Task { await model.unwatchSourcePictures() } }
        // A drag on the stage is a drag on the picture, never a pull on the sheet.
        .interactiveDismissDisabled(true)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("studio-picture")
    }

    // MARK: layouts

    /// `natural`: the height is the content's own (a phone's scrolling panel): the stage is sized from the width alone and the
    /// tools are not scrolled inside the scroll, so the last line ends the content with room under it.
    private func portraitLayout(_ cur: EffectsSource, _ size: CGSize, natural: Bool = false) -> some View {
        let side = StudioTheme.s2
        let w = max(120, size.width - side * 2)
        let tile = size.width >= 600 ? CGSize(width: 132, height: 74) : size.width < 380 ? CGSize(width: 88, height: 50) : CGSize(width: 96, height: 54)
        // Tiles (a thumbnail and two lines of name), tools, Straighten, footer and the gaps: what is left goes to the stage, from
        // 16:9 up to square. The stage hugs the picture (16:9 with room for the handles) until it is turned on its side, which
        // is what needs the height; whatever is left over then goes to the tools, which grow to use it.
        let others = tile.height + Self.nameRow + 52 + 52 + 44 + StudioTheme.s1 * 4 + StudioTheme.s1 * 2
        let upright = shownTurn(cur).quarter % 180 == 0
        let flat = w * 9 / 16 + 28
        let stageH = natural ? EffectsMaths.naturalStageHeight(width: w, upright: upright)
            : upright ? min(w, flat) : min(w, max(flat, size.height - others))
        let extra = natural ? 0 : max(0, size.height - others - stageH)
        if natural {
            return AnyView(VStack(spacing: StudioTheme.s1) {
                sourceRow(cur, tile: tile)
                stage(cur).frame(width: w, height: stageH)
                tools(cur, grid: typeSize.isAccessibilitySize)
            }
            .padding(.horizontal, side).padding(.top, StudioTheme.s1)
            // End room under Reset: the panel's bottom is rounded and a control within 40 pt of it is not one a person (or a
            // test, PanelReach.bottomClear) counts as in reach. 24 pt left Reset 24 pt above the edge, so the scroll ended with
            // the last line still in that zone and "scrolled to the end" was never enough.
            .padding(.bottom, StudioTheme.s3 + StudioTheme.s3))
        }
        return AnyView(VStack(spacing: StudioTheme.s1 + min(extra / 8, 14)) {
            sourceRow(cur, tile: tile)
            stage(cur).frame(width: w, height: stageH)
            ViewThatFits(in: .vertical) {
                tools(cur, grid: typeSize.isAccessibilitySize, extra: min(extra / 6, 18))
                ScrollView { tools(cur, grid: typeSize.isAccessibilitySize) }
            }
            .frame(maxHeight: .infinity, alignment: .top)
        }
        .padding(.horizontal, side).padding(.vertical, StudioTheme.s1))
    }

    private func landscapeLayout(_ cur: EffectsSource, _ size: CGSize) -> some View {
        let column: CGFloat = 280, gap = StudioTheme.s15, side = StudioTheme.s2
        let h = max(120, size.height - StudioTheme.s1 * 2)
        let w = max(160, min(size.width - side * 2 - column - gap, h * 16 / 9))
        return HStack(alignment: .center, spacing: gap) {
            stage(cur).frame(width: w, height: w * 9 / 16).frame(maxHeight: .infinity)
            VStack(spacing: StudioTheme.s1) {
                sourceRow(cur, tile: CGSize(width: 72, height: 40))
                ViewThatFits(in: .vertical) {
                    tools(cur, grid: true, tight: true)
                    ScrollView { tools(cur, grid: true, tight: true) }
                }
                .frame(maxHeight: .infinity, alignment: .top)
            }
            .frame(width: column)
        }
        .padding(.horizontal, side).padding(.vertical, StudioTheme.s1)
        .frame(maxWidth: .infinity)
    }

    private var emptyState: some View {
        VStack(spacing: StudioTheme.s15) {
            Image(systemName: "video.slash").font(.system(size: 30, weight: .regular)).foregroundStyle(StudioTheme.muted).accessibilityHidden(true)
            Text("There is no video source to adjust yet.").studioHelper().multilineTextAlignment(.center)
                .accessibilityIdentifier("studio-picture-none")
            Button("Open Scenes") { openScenes() }.buttonStyle(StudioButtonStyle(.secondary))
                .accessibilityIdentifier("studio-picture-open-scenes")
        }
        .padding(StudioTheme.s3)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: the source tiles

    /// The room under a tile's picture: the name on up to two lines and the gap above it.
    static let nameRow: CGFloat = 34

    private func sourceRow(_ cur: EffectsSource, tile: CGSize) -> some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: StudioTheme.s1) {
                    ForEach(sources) { s in sourceTile(s, selected: s.id == cur.id, size: tile).id(s.id) }
                }
                .padding(.vertical, 2).padding(.horizontal, 2)
            }
            .onAppear { proxy.scrollTo(cur.id, anchor: .center) }
            .onChange(of: cur.id) { _, id in withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .center) } }
        }
        .frame(height: tile.height + Self.nameRow)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Source")
        .accessibilityIdentifier("studio-picture-source")
    }

    private func sourceTile(_ s: EffectsSource, selected: Bool, size: CGSize) -> some View {
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
        let image = tileImages[s.id] ?? (s.id == stageImageFor ? stageImage : nil)
        var values: [String] = []
        if s.onAir { values.append(tr("on air")) }
        if s.next { values.append(tr("next")) }
        if !s.isDefault { values.append(tr("adjusted")) }
        if image == nil { values.append(tr("no picture yet")) }
        return Button { choose(s) } label: {
            VStack(spacing: StudioTheme.s0) {
                ZStack {
                    StudioTheme.picture
                    if let image { Image(decorative: image, scale: 1).resizable().scaledToFill() }
                    else { Image(systemName: s.glyph).font(.system(size: 15)).foregroundStyle(StudioTheme.muted) }
                }
                .frame(width: size.width, height: size.height).clipShape(shape)
                .overlay(shape.strokeBorder(selected ? StudioTheme.accent : StudioTheme.line, lineWidth: selected ? 2 : 1))
                .overlay(alignment: .topLeading) {
                    // Said in words on the picture, so there is no key to learn.
                    if s.onAir || s.next {
                        Text(s.onAir ? "On air" : "Next").font(.system(size: 9, weight: .bold)).lineLimit(1).minimumScaleFactor(0.7)
                            .foregroundStyle(.white).padding(.horizontal, 5).padding(.vertical, 2)
                            .background(s.onAir ? StudioTheme.liveText : StudioTheme.ok, in: Capsule())
                            .overlay(Capsule().strokeBorder(.black.opacity(0.4), lineWidth: 0.5)).padding(4)
                    }
                }
                .overlay(alignment: .bottomTrailing) {
                    if !s.isDefault {
                        Image(systemName: "crop.rotate").font(.system(size: 9, weight: .bold)).foregroundStyle(.white)
                            .padding(3).background(.black.opacity(0.6), in: Circle()).padding(3)
                    }
                }
                // The name is the label: two lines before it is ever cut, centred under its picture.
                Text(s.name).font(StudioTheme.tiny.weight(selected ? .semibold : .regular)).lineLimit(2).truncationMode(.tail)
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                    .foregroundStyle(selected ? StudioTheme.accent : StudioTheme.text)
                    .padding(.horizontal, StudioTheme.s0 + 2).padding(.vertical, 1)
                    .background(selected ? StudioTheme.accentSoft : .clear, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .frame(maxWidth: size.width, minHeight: Self.nameRow - 14, alignment: .top)
            }
            .frame(width: size.width)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(s.name)
        .accessibilityLabel(s.name)
        .accessibilityValue(values.joined(separator: ", "))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("studio-picture-source-" + s.id)
    }

    // MARK: the stage

    private func shownCrop(_ cur: EffectsSource) -> EffectsMaths.CropBox {
        if let d = draftCrop, dragging || (Date() < draftUntil && !d.near(cur.crop)) { return d }
        return cur.crop
    }
    private func shownTurn(_ cur: EffectsSource) -> (quarter: Int, fine: Double, full: Double) {
        let split = EffectsMaths.splitTurn(cur.turn)
        var fine = split.fine
        if let d = draftFine, dragging || (Date() < draftUntil && abs(d - split.fine) > 0.01) { fine = d }
        return (split.quarter, fine, EffectsMaths.joinTurn(quarter: split.quarter, fine: fine))
    }

    private func stage(_ cur: EffectsSource) -> some View {
        let crop = shownCrop(cur)
        let turn = shownTurn(cur)
        let badge: (String, Color)? = original ? (tr("Original"), StudioTheme.info)
            : cur.onAir ? (tr("On air: changes land when you let go"), StudioTheme.liveText)
            : cur.next ? (tr("Next"), StudioTheme.ok) : nil
        let k = EffectsMaths.keptPercent(crop)
        let readout = !original && (dragging || !crop.isZero)
            ? trf("Keeps %@ wide, %@ high", "\(k.w)%", "\(k.h)%") : nil
        return EffectsStage(source: cur, image: cur.id == stageImageFor ? stageImage : nil, crop: crop, turn: turn.full,
                            quarter: turn.quarter, original: original, dragging: dragging, badge: badge, readout: readout,
                            notice: notice,
                            onDragging: { on in
                                dragging = on
                                if on { original = false }
                            },
                            onCrop: { box, ended in
                                draftCrop = box; draftUntil = Date().addingTimeInterval(1)
                                if ended || !cur.onAir { sendCrop(cur.id, box, final: ended) }
                            })
    }

    // MARK: the tools

    /// `tight`: the landscape column, where a phone has about 320 pt of height: glyph beside the label, rows 40 high.
    private func tools(_ cur: EffectsSource, grid: Bool, tight: Bool = false, extra: CGFloat = 0) -> some View {
        VStack(spacing: StudioTheme.s1 + extra / 2) {
            toolButtons(cur, grid: grid, tight: tight, extra: extra)
            straighten(cur).frame(minHeight: (tight ? 36 : 44) + extra / 2)
            footer(cur).frame(minHeight: tight ? 30 : 36)
        }
    }

    @ViewBuilder private func toolButtons(_ cur: EffectsSource, grid: Bool, tight: Bool, extra: CGFloat = 0) -> some View {
        let left = toolButton("Rotate left", symbol: "rotate.left", id: "studio-picture-left", tight: tight, extra: extra) { original = false; send(cur.id, ["turn_by": -90]) }
        let right = toolButton("Rotate right", symbol: "rotate.right", id: "studio-picture-right", tight: tight, extra: extra) { original = false; send(cur.id, ["turn_by": 90]) }
        let mirror = toolButton("Mirror", symbol: "arrow.left.and.right.righttriangle.left.righttriangle.right", id: "studio-picture-mirror", selected: cur.mirror, tight: tight, extra: extra) {
            original = false; send(cur.id, ["mirror": "toggle"])
        }
        let orig = toolButton("Original", symbol: "eye", id: "studio-picture-original", selected: original, tight: tight, extra: extra) { original.toggle() }
        if grid {
            Grid(horizontalSpacing: StudioTheme.s1, verticalSpacing: StudioTheme.s1) {
                GridRow { left; right }
                GridRow { mirror; orig }
            }
        } else {
            HStack(spacing: StudioTheme.s1) { left; right; mirror; orig }
        }
    }

    private func toolButton(_ title: String, symbol: String, id: String, selected: Bool = false, tight: Bool = false, extra: CGFloat = 0, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            let layout = tight ? AnyLayout(HStackLayout(spacing: 6)) : AnyLayout(VStackLayout(spacing: 3))
            layout {
                Image(systemName: symbol).font(.system(size: tight ? 15 : 17, weight: .medium)).frame(height: 20)
                Text(tr(title)).font((tight ? StudioTheme.helper : StudioTheme.tiny).weight(.semibold)).lineLimit(2)
                    .multilineTextAlignment(.center).minimumScaleFactor(0.8)
            }
            .frame(maxWidth: .infinity, minHeight: typeSize.isAccessibilitySize ? 60 : tight ? 40 : 44 + extra)
            .padding(.vertical, tight ? 0 : StudioTheme.s0)
        }
        .buttonStyle(EffectsToolStyle(selected: selected))
        .help(tr(title))
        .accessibilityLabel(tr(title))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier(id)
    }

    private func straighten(_ cur: EffectsSource) -> some View {
        let turn = shownTurn(cur)
        return HStack(spacing: StudioTheme.s15) {
            Text("Straighten").font(StudioTheme.helperStrong).foregroundStyle(StudioTheme.text).lineLimit(1).fixedSize()
            StraightenDial(value: turn.fine, onChange: { v, ended in
                original = false
                dragging = !ended
                draftFine = v; draftUntil = Date().addingTimeInterval(1)
                if ended || !cur.onAir { sendTurn(cur.id, EffectsMaths.joinTurn(quarter: turn.quarter, fine: v), final: ended) }
            })
            Text(verbatim: EffectsMaths.angleLabel(turn.fine)).font(StudioTheme.helperStrong.monospacedDigit()).foregroundStyle(StudioTheme.text)
                .frame(minWidth: 48, alignment: .trailing).accessibilityHidden(true)
        }
    }

    private func footer(_ cur: EffectsSource) -> some View {
        HStack(spacing: StudioTheme.s1) {
            Text(usedIn(cur)).studioHelper().lineLimit(2).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("studio-picture-used")
            Spacer(minLength: StudioTheme.s1)
            Button { reset(cur) } label: { Label("Reset", systemImage: "arrow.counterclockwise") }
                .buttonStyle(StudioButtonStyle(.quiet))
                .disabled(cur.isDefault && draftCrop == nil && draftFine == nil)
                .help("Reset rotation and crop")
                .accessibilityLabel("Reset rotation and crop")
                .accessibilityIdentifier("studio-picture-reset")
        }
    }

    private func usedIn(_ cur: EffectsSource) -> String {
        let names = cur.scenes
        guard !names.isEmpty else { return tr("Not in any scene yet") }
        // Two names at most, so a scene called "Screen and camera" never runs into a list that is cut off.
        if names.count <= 2 { return trf("Used in %@", names.formatted(.list(type: .and))) }
        return trf("Used in %@", trf("%@ and %@ more", names.prefix(2).joined(separator: ", "), "\(names.count - 2)"))
    }

    // MARK: what is sent

    private func choose(_ s: EffectsSource) {
        guard s.id != chosen else { return }
        clearDraft()
        original = false
        chosen = s.id; chosenName = s.name
        model.effectsSource = s.id
        notice = nil
    }

    private func clearDraft() { draftCrop = nil; draftFine = nil; draftUntil = .distantPast; dragging = false; sender.drop() }

    private func sourcesChanged(_ ids: [String]) {
        guard let c = chosen, !ids.contains(c) else { return }
        // The chosen source went away: drop the drag, send nothing, fall back, and say so for a few seconds.
        clearDraft()
        let name = chosenName.isEmpty ? c : chosenName
        chosen = nil; model.effectsSource = nil
        notice = trf("%@ is no longer available.", name)
        Task { try? await Task.sleep(for: .seconds(4)); if notice == trf("%@ is no longer available.", name) { notice = nil } }
    }

    private func reset(_ cur: EffectsSource) {
        clearDraft(); original = false
        send(cur.id, ["reset": true])
    }

    private func send(_ id: String, _ a: [String: Any]) {
        var arg = a; arg["source"] = id
        Task { await model.press("source_orient", arg: arg) }
    }

    /// During a drag at most one press is in flight and the newest value goes next (about ten a second); the release always sends.
    private func sendCrop(_ id: String, _ box: EffectsMaths.CropBox, final: Bool) {
        sender.queue(["source": id, "crop": box.clamped().press], model: model, final: final)
    }
    private func sendTurn(_ id: String, _ deg: Double, final: Bool) {
        sender.queue(["source": id, "turn_deg": EffectsMaths.clean(deg)], model: model, final: final)
    }

    // MARK: pictures

    /// While the panel is open: the raw pictures of the sources (`source:<id>`), the chosen one at 480 wide about five times a
    /// second, the tiles at 160 wide as they change, only when the engine says a picture is new. The watch is renewed every
    /// 4 s under the client `effects` and dropped when the panel closes.
    private func pump() async {
        var watched = Date.distantPast
        var seen: [String: Int] = [:]
        var round = 0
        while !Task.isCancelled {
            let all = sources
            let sel = current?.id
            if Date().timeIntervalSince(watched) > 4, !all.isEmpty {
                var ids = all.map(\.id)
                if let sel, let i = ids.firstIndex(of: sel), i >= 16 { ids.remove(at: i); ids.insert(sel, at: 0) }
                await model.watchSourcePictures(ids)
                watched = Date()
            }
            if let sel {
                let v = max(model.pictureVersion("source:" + sel), model.pictureVersion(sel))
                if stageImageFor != sel || v != seen["stage:" + sel] || stageImage == nil {
                    let img = await model.sourcePicture(sel, width: 480)
                    if img != nil || stageImageFor != sel { stageImage = img; stageImageFor = sel }
                    if img != nil { seen["stage:" + sel] = v }
                }
            }
            if round % 5 == 0 {
                var fetched = 0
                for s in all where s.id != sel && fetched < 4 {
                    let v = max(model.pictureVersion("source:" + s.id), model.pictureVersion(s.id))
                    guard tileImages[s.id] == nil || v != seen[s.id] else { continue }
                    fetched += 1
                    if let img = await model.sourcePicture(s.id, width: 160) { tileImages[s.id] = img; seen[s.id] = v }
                }
            }
            round += 1
            try? await Task.sleep(for: .milliseconds(200))
        }
    }
}

/// Sends the newest `source_orient` while a finger moves: one press in flight at a time, the latest value next, about ten a
/// second, and the release's value always last.
@MainActor
final class EffectsSender {
    nonisolated init() {}
    private var pending: [String: Any]?
    private var busy = false
    func drop() { pending = nil }
    func queue(_ arg: [String: Any], model: StudioModel, final: Bool) {
        pending = arg
        guard !busy else { return }
        busy = true
        Task { [weak self] in
            while let self, let next = self.pending {
                self.pending = nil
                await model.press("source_orient", arg: next)
                if self.pending != nil { try? await Task.sleep(for: .milliseconds(100)) }
            }
            self?.busy = false
        }
    }
}

/// The tools' buttons: the secondary tier's colours (the selected state for Mirror and Original), glyph above a short label,
/// on the tiles' rounded shape.
struct EffectsToolStyle: ButtonStyle {
    var selected: Bool
    func makeBody(configuration: Configuration) -> some View { Drawn(selected: selected, configuration: configuration) }
    private struct Drawn: View {
        let selected: Bool
        let configuration: Configuration
        @Environment(\.isEnabled) private var enabled
        var body: some View {
            let look = StudioButtonStyle.look(.secondary, selected: selected, onAir: false, filled: false)
            let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
            configuration.label
                .foregroundStyle(look.label)
                .padding(.horizontal, StudioTheme.s0)
                .background(look.fill, in: shape)
                .overlay(shape.strokeBorder(look.edge, lineWidth: 1))
                .contentShape(shape)
                .opacity(enabled ? (configuration.isPressed ? 0.8 : 1) : StudioTheme.disabledOpacity)
        }
    }
}

/// The stage: the source's raw picture, mirrored then turned, fitted so it never clips, with the crop box drawn on it. The box
/// turns with the picture; its handles are where they are seen, and a drag is read on the untransformed stage and mapped back
/// to the source's own sides, so the handle under the finger moves with the finger at any turn.
struct EffectsStage: View {
    let source: EffectsSource
    let image: CGImage?
    let crop: EffectsMaths.CropBox
    let turn: Double
    let quarter: Int
    let original: Bool
    let dragging: Bool
    let badge: (String, Color)?
    let readout: String?
    let notice: String?
    var onDragging: (Bool) -> Void
    var onCrop: (EffectsMaths.CropBox, Bool) -> Void

    @State private var start: EffectsMaths.CropBox?
    @State private var spin: Double = 0
    @State private var spinFor: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let space = "effects-stage"

    var body: some View {
        GeometryReader { g in
            let stage = g.size
            let t = original ? 0 : turn
            let m = original ? false : source.mirror
            let c = original ? EffectsMaths.CropBox() : crop
            let aspect = image.map { Double($0.width) / Double(max(1, $0.height)) } ?? 16.0 / 9.0
            let shown = EffectsMaths.fit(aspect: aspect, turnDeg: t, stage: stage)
            ZStack {
                StudioTheme.picture
                picture(shown: shown, crop: c)
                    .scaleEffect(x: m ? -1 : 1, y: 1)
                    .rotationEffect(.degrees(original ? 0 : spin))
                    .position(x: stage.width / 2, y: stage.height / 2)
                if !original {
                    if !c.isZero { boxMover(shown: shown, stage: stage, turn: t, mirror: m) }
                    ForEach(EffectsMaths.Side.allCases, id: \.self) { side in edge(side, shown: shown, stage: stage, turn: t, mirror: m) }
                    ForEach(["tl", "tr", "bl", "br"], id: \.self) { corner in cornerHandle(corner, shown: shown, stage: stage, turn: t, mirror: m) }
                }
                summary
            }
            .coordinateSpace(name: Self.space)
            .overlay(alignment: .topLeading) { chips }
            // Bottom left, clear of the bottom edge's handle in the middle. Until something is cropped it says how.
            .overlay(alignment: .bottomLeading) {
                if let readout {
                    Text(readout).font(StudioTheme.pill.monospacedDigit()).foregroundStyle(StudioTheme.text)
                        .padding(.horizontal, StudioTheme.s1).padding(.vertical, StudioTheme.s0)
                        .studioGlassCapsule().padding(StudioTheme.s1)
                        .accessibilityIdentifier("studio-picture-readout")
                        .allowsHitTesting(false)
                } else if !original && !dragging && crop.isZero {
                    Text("Drag the corners to crop").font(StudioTheme.pill).foregroundStyle(StudioTheme.text).lineLimit(1)
                        .padding(.horizontal, StudioTheme.s1).padding(.vertical, StudioTheme.s0)
                        .studioGlassCapsule().padding(StudioTheme.s1)
                        .accessibilityHidden(true)
                        .accessibilityIdentifier("studio-picture-hint")
                        .allowsHitTesting(false)
                }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
        .onAppear { spin = turn; spinFor = source.id }
        .onChange(of: source.id) { _, id in spin = turn; spinFor = id }
        .onChange(of: turn) { old, new in
            var d = (new - old).truncatingRemainder(dividingBy: 360)
            if d > 180 { d -= 360 } else if d < -180 { d += 360 }
            if spinFor != source.id { spin = new; spinFor = source.id; return }
            // A quarter turn animates the short way round; a drag of the dial follows the finger.
            if reduceMotion || dragging || abs(d) < 45 { spin += d } else { withAnimation(.easeOut(duration: 0.2)) { spin += d } }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(trf("Picture of %@", source.name))
        .accessibilityIdentifier("studio-picture-stage")
    }

    /// The picture with the crop drawn on it, in the source's own (unturned) frame.
    private func picture(shown: CGSize, crop c: EffectsMaths.CropBox) -> some View {
        ZStack {
            if let image {
                Image(decorative: image, scale: 1).resizable().interpolation(.medium)
            } else {
                ZStack {
                    Rectangle().fill(StudioTheme.surface2)
                    VStack(spacing: StudioTheme.s0) {
                        Image(systemName: source.glyph).font(.system(size: 20))
                        Text("No picture from this source yet").font(StudioTheme.tiny).multilineTextAlignment(.center)
                    }
                    .foregroundStyle(StudioTheme.muted).padding(StudioTheme.s1)
                }
            }
            if !original { CropDrawing(crop: c, grid: dragging) }
        }
        .frame(width: shown.width, height: shown.height)
        .accessibilityHidden(true)
    }

    // MARK: handles

    private func point(_ u: Double, _ v: Double, shown: CGSize, stage: CGSize, turn: Double, mirror: Bool) -> CGPoint {
        EffectsMaths.toStage(u: u, v: v, turnDeg: turn, mirror: mirror, shown: shown, stage: stage)
    }

    private func drag(_ handle: EffectsMaths.Handle, shown: CGSize, turn: Double, mirror: Bool) -> some Gesture {
        DragGesture(minimumDistance: 0, coordinateSpace: .named(Self.space))
            .onChanged { v in
                if start == nil { start = crop; onDragging(true) }
                let d = EffectsMaths.toSource(dx: v.translation.width, dy: v.translation.height, turnDeg: turn, mirror: mirror, shown: shown)
                onCrop(EffectsMaths.moved(start ?? crop, handle, d), false)
            }
            .onEnded { v in
                let d = EffectsMaths.toSource(dx: v.translation.width, dy: v.translation.height, turnDeg: turn, mirror: mirror, shown: shown)
                let box = EffectsMaths.moved(start ?? crop, handle, d)
                start = nil
                onDragging(false)
                onCrop(box, true)
            }
    }

    /// One edge, named as it is seen. 44 pt to grab; adjustable for VoiceOver (1% a swipe) and the arrow keys (Shift: 5%).
    private func edge(_ side: EffectsMaths.Side, shown: CGSize, stage: CGSize, turn: Double, mirror: Bool) -> some View {
        let (u, v): (Double, Double) = {
            switch side {
            case .left: return (crop.l, (crop.t + 1 - crop.b) / 2)
            case .right: return (1 - crop.r, (crop.t + 1 - crop.b) / 2)
            case .top: return ((crop.l + 1 - crop.r) / 2, crop.t)
            case .bottom: return ((crop.l + 1 - crop.r) / 2, 1 - crop.b)
            }
        }()
        let p = point(u, v, shown: shown, stage: stage, turn: turn, mirror: mirror)
        let seen = EffectsMaths.seenSide(side, quarter: quarter, mirror: mirror)
        let value = Int((crop.value(side) * 100).rounded())
        return Color.clear
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
            .highPriorityGesture(drag(.side(side), shown: shown, turn: turn, mirror: mirror))
            .accessibilityElement()
            .accessibilityLabel(tr(Self.edgeLabel[seen] ?? ""))
            .accessibilityValue(trf("%@ percent", "\(value)"))
            .accessibilityAdjustableAction { dir in nudge(side, by: dir == .increment ? 0.01 : -0.01) }
            .accessibilityIdentifier("studio-picture-edge-" + seen.rawValue)
            .focusable()
            .onKeyPress(keys: [.leftArrow, .rightArrow, .upArrow, .downArrow]) { press in
                let step = press.modifiers.contains(.shift) ? 0.05 : 0.01
                // Like a slider, and like the web Studio: right and up crop this edge more, left and down less.
                nudge(side, by: (press.key == .rightArrow || press.key == .upArrow ? 1 : -1) * step)
                return .handled
            }
            // Last, so the element's frame (for touch, assistive tools and tests) is the 44 pt handle, not the whole stage.
            .position(p)
    }

    static let edgeLabel: [EffectsMaths.Side: String] = [.left: "Crop left edge", .top: "Crop top edge", .right: "Crop right edge", .bottom: "Crop bottom edge"]

    /// Crop a source side by `amount` more (or less).
    private func nudge(_ side: EffectsMaths.Side, by amount: Double) {
        let d: (Double, Double) = side == .left ? (amount, 0) : side == .right ? (-amount, 0) : side == .top ? (0, amount) : (0, -amount)
        onCrop(EffectsMaths.moved(crop, .side(side), d), true)
    }

    private func cornerHandle(_ corner: String, shown: CGSize, stage: CGSize, turn: Double, mirror: Bool) -> some View {
        let u = corner.hasSuffix("l") ? crop.l : 1 - crop.r
        let v = corner.hasPrefix("t") ? crop.t : 1 - crop.b
        let p = point(u, v, shown: shown, stage: stage, turn: turn, mirror: mirror)
        return Color.clear
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
            .highPriorityGesture(drag(EffectsMaths.Handle(corner) ?? .box, shown: shown, turn: turn, mirror: mirror))
            // The edges cover the corners for assistive tools.
            .accessibilityHidden(true)
            .accessibilityIdentifier("studio-picture-corner-" + EffectsMaths.seenCorner(corner, quarter: quarter, mirror: mirror))
            .position(p)
    }

    /// Inside a cropped box: drag it to move it.
    private func boxMover(shown: CGSize, stage: CGSize, turn: Double, mirror: Bool) -> some View {
        let corners = [(crop.l, crop.t), (1 - crop.r, crop.t), (1 - crop.r, 1 - crop.b), (crop.l, 1 - crop.b)].map {
            point($0.0, $0.1, shown: shown, stage: stage, turn: turn, mirror: mirror)
        }
        let quad = Path { p in p.addLines(corners); p.closeSubpath() }
        return Color.clear
            .frame(width: stage.width, height: stage.height)
            .contentShape(quad)
            .highPriorityGesture(drag(.box, shown: shown, turn: turn, mirror: mirror))
            .accessibilityHidden(true)
    }

    // MARK: chips and the summary

    @ViewBuilder private var chips: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s0) {
            if let badge {
                HStack(spacing: StudioTheme.s0 + 2) {
                    Circle().fill(badge.1).frame(width: 6, height: 6)
                    Text(badge.0).font(StudioTheme.pill).foregroundStyle(StudioTheme.text).lineLimit(2)
                }
                .padding(.horizontal, StudioTheme.s1).padding(.vertical, StudioTheme.s0)
                .studioGlassCapsule()
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("studio-picture-badge")
            }
            if let notice {
                Text(notice).font(StudioTheme.pill).foregroundStyle(StudioTheme.text).lineLimit(2)
                    .padding(.horizontal, StudioTheme.s1).padding(.vertical, StudioTheme.s0)
                    .studioGlassCapsule()
                    .accessibilityIdentifier("studio-picture-notice")
            }
        }
        .padding(StudioTheme.s1)
        .allowsHitTesting(false)
    }

    /// What assistive tools (and the tests) read: the engine's state in a sentence, never the unsent draft. Sighted people get the picture.
    private var summary: some View {
        Text(source.summary).font(.system(size: 1)).foregroundStyle(.clear).lineLimit(1)
            .frame(width: 1, height: 1).clipped()
            .allowsHitTesting(false)
            .accessibilityIdentifier("studio-picture-summary")
    }
}

/// The crop drawn in the source's own frame: the cut-away parts dimmed, a 2 pt accent box, white corner brackets and edge pills,
/// and the thirds while something is being dragged.
struct CropDrawing: View {
    var crop: EffectsMaths.CropBox
    var grid: Bool
    var body: some View {
        Canvas { ctx, size in
            let r = CGRect(x: size.width * crop.l, y: size.height * crop.t,
                           width: size.width * (1 - crop.l - crop.r), height: size.height * (1 - crop.t - crop.b))
            var outside = Path(CGRect(origin: .zero, size: size))
            outside.addRect(r)
            ctx.fill(outside, with: .color(.black.opacity(0.55)), style: FillStyle(eoFill: true))
            if grid {
                var thirds = Path()
                for i in 1...2 {
                    let x = r.minX + r.width * CGFloat(i) / 3, y = r.minY + r.height * CGFloat(i) / 3
                    thirds.move(to: CGPoint(x: x, y: r.minY)); thirds.addLine(to: CGPoint(x: x, y: r.maxY))
                    thirds.move(to: CGPoint(x: r.minX, y: y)); thirds.addLine(to: CGPoint(x: r.maxX, y: y))
                }
                ctx.stroke(thirds, with: .color(.white.opacity(0.45)), lineWidth: 1)
            }
            ctx.stroke(Path(r), with: .color(StudioTheme.accent), lineWidth: 2)
            let idle = crop.isZero
            let arm = min(idle ? 24 : 18, r.width / 3, r.height / 3)
            var brackets = Path()
            for (x, y, dx, dy) in [(r.minX, r.minY, 1.0, 1.0), (r.maxX, r.minY, -1.0, 1.0), (r.minX, r.maxY, 1.0, -1.0), (r.maxX, r.maxY, -1.0, -1.0)] {
                brackets.move(to: CGPoint(x: x + dx * arm, y: y)); brackets.addLine(to: CGPoint(x: x, y: y)); brackets.addLine(to: CGPoint(x: x, y: y + dy * arm))
            }
            ctx.stroke(brackets, with: .color(.white), style: StrokeStyle(lineWidth: idle ? 5 : 4, lineCap: .round, lineJoin: .round))
            let pill: CGFloat = min(idle ? 36 : 28, r.width / 3), pillH: CGFloat = idle ? 5 : 4
            let pills = [CGRect(x: r.midX - pill / 2, y: r.minY - pillH / 2, width: pill, height: pillH),
                         CGRect(x: r.midX - pill / 2, y: r.maxY - pillH / 2, width: pill, height: pillH),
                         CGRect(x: r.minX - pillH / 2, y: r.midY - min(pill, r.height / 3) / 2, width: pillH, height: min(pill, r.height / 3)),
                         CGRect(x: r.maxX - pillH / 2, y: r.midY - min(pill, r.height / 3) / 2, width: pillH, height: min(pill, r.height / 3))]
            for p in pills { ctx.fill(Path(roundedRect: p, cornerRadius: pillH / 2), with: .color(.white)) }
        }
        .allowsHitTesting(false)
    }
}

/// Straighten: a ruler from -45° to +45° with a tick every 5° and a heavier one at 0, and a teal needle at the angle. Drag to
/// turn in half degrees; it snaps to 0 within a degree (with a tick of feedback on a phone); a double tap levels it.
struct StraightenDial: View {
    var value: Double
    var onChange: (Double, Bool) -> Void
    @State private var start: Double?
    @State private var snapped = 0

    var body: some View {
        GeometryReader { g in
            let w = g.size.width, h = g.size.height
            let x = (value + 45) / 90 * w
            ZStack(alignment: .topLeading) {
                Canvas { ctx, size in
                    for deg in stride(from: -45, through: 45, by: 5) {
                        let tx = CGFloat(deg + 45) / 90 * size.width
                        let major = deg == 0
                        let th: CGFloat = major ? size.height * 0.8 : deg % 15 == 0 ? size.height * 0.5 : size.height * 0.32
                        var p = Path(); p.move(to: CGPoint(x: tx, y: (size.height - th) / 2)); p.addLine(to: CGPoint(x: tx, y: (size.height + th) / 2))
                        ctx.stroke(p, with: .color(major ? StudioTheme.text : StudioTheme.muted.opacity(0.7)), lineWidth: major ? 2 : 1)
                    }
                }
                Capsule().fill(StudioTheme.accent).frame(width: 4, height: h).position(x: min(max(2, x), w - 2), y: h / 2)
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 2)
                    .onChanged { d in
                        if start == nil { start = value }
                        let v = EffectsMaths.dialValue((start ?? value) + d.translation.width / max(1, w) * 90)
                        if v == 0 && value != 0 { snapped += 1 }
                        onChange(v, false)
                    }
                    .onEnded { d in
                        let v = EffectsMaths.dialValue((start ?? value) + d.translation.width / max(1, w) * 90)
                        start = nil
                        onChange(v, true)
                    }
            )
            .simultaneousGesture(TapGesture(count: 2).onEnded { onChange(0, true) })
        }
        .frame(height: 32)
        .sensoryFeedback(.selection, trigger: snapped)
        .accessibilityElement()
        .accessibilityLabel("Straighten")
        .accessibilityValue(trf("%@ degrees", EffectsMaths.number(value)))
        .accessibilityAdjustableAction { dir in onChange(min(45, max(-45, value + (dir == .increment ? 0.5 : -0.5))), true) }
        .accessibilityIdentifier("studio-picture-straighten")
    }
}
