import SwiftUI

// How a rail panel is presented on a phone, and the phone's landscape Studio (design/STUDIO-PHONE-PANELS.md).
//
// Upright: the panel is the same floating panel as on the iPad and the Mac, drawn over the column. It rests 8 pt under the
// program picture and grows downward (over the Next picture first, then the scene strip), never over the program, the controls
// or the rail. A long panel can be made taller by the person (the grabber), from under the top bar to above the controls.
// On its side: the picture at the top leading corner, the controls and the strip under it, a two-column icon rail on the
// trailing edge, and the panel beside the picture.

/// The frames the phone's panel is placed by: the program picture, the top bar, the controls, the strip and the Next picture.
struct StudioPhoneAnchors: PreferenceKey {
    static let defaultValue: [String: Anchor<CGRect>] = [:]
    static func reduce(value: inout [String: Anchor<CGRect>], nextValue: () -> [String: Anchor<CGRect>]) {
        value.merge(nextValue()) { $1 }
    }
}

/// The height of the open panel's content (inside its scroll view), so a short panel is only as tall as what it holds.
struct StudioPanelContentHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

/// What a phone's panel header can do besides closing: grow and shrink (when the content is taller than the resting room).
struct StudioPhonePanelControl {
    var canExpand: Bool
    var expanded: Bool
    /// The panel's height now, for "drag down by more than a third closes it".
    var height: CGFloat
    var setExpanded: (Bool) -> Void
    var close: () -> Void
}

/// The phone header: the grabber (a button, "Expand panel" / "Shrink panel") at the top centre when the panel can be taller, and
/// the whole header as its drag handle: up or a tap on the grabber expands, down shrinks, down from rest by more than a third of
/// the panel closes it.
struct StudioPhonePanelHeader: ViewModifier {
    var control: StudioPhonePanelControl?
    func body(content: Content) -> some View {
        if let c = control {
            content
                .overlay(alignment: .top) {
                    if c.canExpand {
                        Button { c.setExpanded(!c.expanded) } label: {
                            Capsule().fill(StudioTheme.muted.opacity(0.6)).frame(width: 36, height: 5)
                                .frame(width: 64, height: 16).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(tr(c.expanded ? "Shrink panel" : "Expand panel"))
                        .accessibilityIdentifier("studio-panel-grabber")
                    }
                }
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 12).onEnded { v in
                    let dy = v.translation.height
                    if dy < -24 { if c.canExpand { c.setExpanded(true) } }
                    else if dy > 24 {
                        if c.expanded { c.setExpanded(false) } else if dy > c.height / 3 { c.close() }
                    }
                })
        } else {
            content
        }
    }
}

// MARK: - Geometry (pure, unit tested)

/// Where the parts of the phone's landscape Studio go, in the content rectangle (the safe area less 8 on every side).
public struct StudioLandscapeFrames: Equatable, Sendable {
    public var picture: CGRect
    /// The Next picture beside the program (Preview first on, no panel).
    public var next: CGRect
    public var controls: CGRect
    public var strip: CGRect
    public var panel: CGRect
    public var rail: CGRect
}

extension StudioStage {
    /// The panel's header and its rule.
    public static var phonePanelHeader: CGFloat { StudioTheme.panelHeaderHeight + 1 }
    /// With the keyboard up, less room than this under the program picture sends the panel to its expanded top edge.
    public static let phoneKeyboardMinimum: CGFloat = 140

    static func phonePanelBottom(controlsTop: CGFloat, keyboardTop: CGFloat?) -> CGFloat {
        min(controlsTop, keyboardTop ?? .greatestFiniteMagnitude) - StudioTheme.s1
    }

    /// The room a resting panel has: from 8 under the program picture to 8 above the controls (or the keyboard).
    public static func phonePanelRestRoom(program: CGRect, controlsTop: CGFloat, keyboardTop: CGFloat? = nil) -> CGFloat {
        max(0, phonePanelBottom(controlsTop: controlsTop, keyboardTop: keyboardTop) - (program.maxY + StudioTheme.s1))
    }

    /// Whether the content is taller than the resting room: only then is the taller height offered (the grabber).
    public static func phonePanelCanExpand(program: CGRect, controlsTop: CGFloat, contentHeight: CGFloat) -> Bool {
        phonePanelHeader + contentHeight > phonePanelRestRoom(program: program, controlsTop: controlsTop) + 0.5
    }

    /// The upright phone's panel. `width` is the column's container width (the panel is 8 from each edge). At rest its top edge
    /// is 8 under the program picture and it is as tall as its header and content, at most the rest room; expanded it runs from
    /// 8 under the top bar to 8 above the controls. With the keyboard up its bottom edge is 8 above the keyboard, and where that
    /// leaves under 140 pt under the program it takes the expanded top edge.
    public static func phonePanel(width: CGFloat, program: CGRect, controlsTop: CGFloat, topBarBottom: CGFloat, keyboardTop: CGFloat? = nil,
                                  contentHeight: CGFloat, expanded: Bool) -> CGRect {
        let x = StudioTheme.s1, w = max(0, width - 2 * StudioTheme.s1)
        let bottom = phonePanelBottom(controlsTop: controlsTop, keyboardTop: keyboardTop)
        let restTop = program.maxY + StudioTheme.s1
        let highTop = topBarBottom + StudioTheme.s1
        let squeezed = keyboardTop != nil && bottom - restTop < phoneKeyboardMinimum
        if expanded || squeezed {
            return CGRect(x: x, y: highTop, width: w, height: max(0, bottom - highTop))
        }
        let h = min(phonePanelHeader + max(0, contentHeight), max(0, bottom - restTop))
        return CGRect(x: x, y: restTop, width: w, height: h)
    }

    // MARK: landscape

    /// A rail button on a phone on its side: icon only.
    public static let landscapeRailButton = CGSize(width: 48, height: 44)
    /// Two columns of 48 with a 4 gap, and 2 on each side.
    public static let landscapeRailWidth: CGFloat = 104
    public static let landscapeRailPadding: CGFloat = 4
    /// One row of Record, Go Live, Cut and Take.
    public static let landscapeControlsRow: CGFloat = 48
    /// The panel beside the picture is at least this wide (below it the picture gives way on the smallest phones), at most 340.
    public static let landscapePanelWidth: ClosedRange<CGFloat> = 248...340
    /// Go Live's narrowest in the landscape row.
    public static let landscapeGoLiveMinWidth: CGFloat = 136
    /// Narrower bars than this put Cut and Take on a second row (Preview first on): Record's symbol, Go Live, Cut and Take.
    public static let landscapeOneRowWidth: CGFloat = 340
    /// With the Output chip (148 wide, whole: it says the size and rate): Record's symbol (48.5), Go Live (136) and the chip with
    /// 8 between them, and with Preview first on Cut (52) and Take (62) too. Narrower bars take two rows, the chip on the second.
    public static let landscapeOneRowWidthWithChip: CGFloat = 352
    public static let landscapeOneRowWidthWithChipAndTake: CGFloat = 484

    /// The rail's rows: the Studio menu and Help, then the panels two by two.
    public static func landscapeRailRows(panels: Int) -> Int { 1 + (panels + 1) / 2 }
    public static func landscapeRailHeight(rows: Int) -> CGFloat {
        2 * landscapeRailPadding + CGFloat(rows) * landscapeRailButton.height + CGFloat(max(0, rows - 1)) * StudioTheme.s0
    }

    /// The landscape layout in a content rectangle of `content` (origin 0,0). The program picture is 16:9 at the top leading corner,
    /// as tall as the room above the controls and the strip allows; the panel is beside it, from top to bottom, 248 to 340 wide;
    /// with too little room beside the picture (the 667 x 375 class) the picture alone gives way. The controls and the strip run
    /// under the picture from the leading edge to the panel (or to the rail with no panel), the strip on the bottom edge.
    /// `panelMinWidth`: a panel whose content needs more than 248 (up to 340) gets it, and the picture gives way the same way.
    public static func landscape(content: CGSize, panelOpen: Bool, controlsRows: Int, panels: Int = StudioPanel.allCases.count,
                                 panelMinWidth: CGFloat = 0) -> StudioLandscapeFrames {
        let g = StudioTheme.s1
        let least = min(max(landscapePanelWidth.lowerBound, panelMinWidth.rounded(.up)), landscapePanelWidth.upperBound)
        let rows = max(1, controlsRows)
        let rail = CGRect(x: content.width - landscapeRailWidth, y: 0, width: landscapeRailWidth,
                          height: min(content.height, landscapeRailHeight(rows: landscapeRailRows(panels: panels))))
        let stageW = max(0, content.width - landscapeRailWidth - g)
        let rowsH = CGFloat(rows) * landscapeControlsRow + CGFloat(rows - 1) * g
        var picH = max(0, content.height - stripHeight - rowsH - 2 * g)
        var picW = (picH * 16 / 9).rounded()
        if picW > stageW { picW = stageW; picH = (picW * 9 / 16).rounded() }
        if panelOpen && stageW - picW - g < least {
            picW = max(0, stageW - g - least)
            picH = (picW * 9 / 16).rounded()
        }
        let panelW = min(max(stageW - picW - g, least), landscapePanelWidth.upperBound)
        let panel = CGRect(x: stageW - panelW, y: 0, width: panelW, height: content.height)
        let barsW = panelOpen ? max(0, panel.minX - g) : stageW
        let strip = CGRect(x: 0, y: content.height - stripHeight, width: barsW, height: stripHeight)
        let controls = CGRect(x: 0, y: strip.minY - g - rowsH, width: barsW, height: rowsH)
        let nextW = max(0, min(picW / 2, stageW - picW - g))
        let next = CGRect(x: picW + g, y: 0, width: nextW, height: (nextW * 9 / 16).rounded())
        return StudioLandscapeFrames(picture: CGRect(x: 0, y: 0, width: picW, height: picH), next: next, controls: controls,
                                     strip: strip, panel: panel, rail: rail)
    }

    /// One row, or two where the bars are too narrow for Record's symbol, Go Live, Cut and Take side by side (Preview first on).
    /// `chip`: the Output chip is in the row (a host with a quality setting), so the row also has to hold it whole.
    public static func landscapeControlsRows(content: CGSize, panelOpen: Bool, previewMode: Bool, panels: Int = StudioPanel.allCases.count,
                                             panelMinWidth: CGFloat = 0, chip: Bool = false) -> Int {
        guard previewMode || chip else { return 1 }
        let one = landscape(content: content, panelOpen: panelOpen, controlsRows: 1, panels: panels, panelMinWidth: panelMinWidth)
        let need = chip ? (previewMode ? landscapeOneRowWidthWithChipAndTake : landscapeOneRowWidthWithChip) : landscapeOneRowWidth
        return one.controls.width < need ? 2 : 1
    }
}

// MARK: - Views

extension StudioView {
    // MARK: upright: the floating panel

    /// The layer over the column that holds the open panel, placed from the column's own frames. This layer follows the
    /// keyboard (the column under it does not), so its height says where the keyboard begins.
    func phonePanelLayer(_ anchors: [String: Anchor<CGRect>]) -> some View {
        GeometryReader { g in
            if let p = panel, let programAnchor = anchors["program"], let controlsAnchor = anchors["controls"] {
                let program = g[programAnchor]
                let controlsTop = g[controlsAnchor].minY
                let topBarBottom = anchors["topBar"].map { g[$0].maxY } ?? max(0, program.minY - StudioTheme.s1)
                let keyboardTop: CGFloat? = g.size.height + 1 < controlsTop ? g.size.height : nil
                let canExpand = StudioStage.phonePanelCanExpand(program: program, controlsTop: controlsTop, contentHeight: phonePanelContent)
                let expanded = phonePanelExpanded && canExpand
                let f = StudioStage.phonePanel(width: g.size.width, program: program, controlsTop: controlsTop, topBarBottom: topBarBottom,
                                               keyboardTop: keyboardTop, contentHeight: phonePanelContent, expanded: expanded)
                let covered = Set(["next", "strip"].filter { id in anchors[id].map { f.minY <= g[$0].minY + 1 && f.maxY >= g[$0].maxY - 1 } ?? false })
                phoneFloatingPanel(p, frame: f, control: StudioPhonePanelControl(
                    canExpand: canExpand, expanded: expanded, height: f.height,
                    setExpanded: { phonePanelExpanded = $0 }, close: { panel = nil }))
                    .onChange(of: covered, initial: true) { _, c in phoneCovered = c }
            }
        }
        .animation(phoneMotion, value: panel)
        .animation(phoneMotion, value: phonePanelExpanded)
    }

    /// 0.2 s, or none with Reduce Motion (then the panel only fades and heights change at once).
    var phoneMotion: Animation? { reduceMotion ? nil : .easeOut(duration: 0.2) }

    func phoneFloatingPanel(_ p: StudioPanel, frame f: CGRect, control: StudioPhonePanelControl) -> some View {
        panelView(p, phone: control)
            .frame(width: f.width, height: f.height)
            .animation(phoneMotion, value: f.height)
            .offset(x: f.minX, y: f.minY)
            .transition(reduceMotion ? .opacity : .offset(y: 16).combined(with: .opacity))
            .accessibilityAction(.escape) { panel = nil }
    }

    /// The close cross. On a phone, a hardware keyboard's Esc presses it too.
    @ViewBuilder func closePanelButton(phone: Bool) -> some View {
        let button = Button { panel = nil } label: { Image(systemName: "xmark") }.buttonStyle(StudioIconButtonStyle())
            .help("Close panel").accessibilityLabel("Close panel").accessibilityIdentifier("studio-panel-close")
        if phone { button.keyboardShortcut(.cancelAction) } else { button }
    }

    // MARK: on its side

    var landscapeShell: some View {
        ZStack(alignment: .topLeading) {
            GeometryReader { geo in landscapeStage(geo.size) }
                .ignoresSafeArea(.keyboard, edges: .bottom)
        }
        // The keyboard's top: this layer follows the keyboard, the stage under it does not.
        .overlay { GeometryReader { g in Color.clear.onChange(of: g.size.height, initial: true) { _, h in phoneVisibleHeight = h } }.allowsHitTesting(false) }
        .onPreferenceChange(StudioPanelContentHeight.self) { h in phonePanelContent = h }
        .onChange(of: panel) { old, new in if old != new { phonePanelMinWidth = 0 } }
        .overlay(alignment: .top) { if let m = model.message { messageBar(m) } }
    }

    func landscapeStage(_ size: CGSize) -> some View {
        let g = StudioTheme.s1
        let content = CGSize(width: max(0, size.width - 2 * g), height: max(0, size.height - 2 * g))
        let panels = visiblePanels.count
        let least = panel == nil ? 0 : phonePanelMinWidth
        let rows = StudioStage.landscapeControlsRows(content: content, panelOpen: panel != nil, previewMode: previewMode, panels: panels, panelMinWidth: least, chip: qualityModel != nil)
        let f = StudioStage.landscape(content: content, panelOpen: panel != nil, controlsRows: rows, panels: panels, panelMinWidth: least)
        // A short panel (Slides) is its content's height from the top; with the keyboard up it ends 8 above the keyboard.
        let visible = phoneVisibleHeight > 0 ? phoneVisibleHeight - 2 * g : content.height
        let panelH = min(f.panel.height, StudioStage.phonePanelHeader + phonePanelContent, max(StudioStage.phonePanelHeader, visible))
        return ZStack(alignment: .topLeading) {
            place(landscapePicture, f.picture)
            if previewMode && f.next.width > 0 { place(nextPicture, f.next) }
            place(landscapeControls(rows: rows), f.controls)
            place(landscapeStrip, f.strip)
            if let p = panel {
                panelView(p, phone: StudioPhonePanelControl(canExpand: false, expanded: false, height: panelH, setExpanded: { _ in }, close: { panel = nil }))
                    // Content wider than the panel (fixed-size buttons in a row) would spill over the picture: the panel takes
                    // that width instead, kept until another panel opens.
                    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { w in
                        if w > f.panel.width + 0.5 { phonePanelMinWidth = max(phonePanelMinWidth, w) }
                    }
                    .frame(width: f.panel.width, height: panelH)
                    .animation(phoneMotion, value: panelH)
                    // Until its content has been measured (the first open) the panel would be header-high for a frame: not shown yet.
                    .opacity(phonePanelContent > 0 ? 1 : 0)
                    .offset(x: f.panel.minX, y: f.panel.minY)
                    .transition(reduceMotion ? .opacity : .offset(x: 16).combined(with: .opacity))
                    .accessibilityAction(.escape) { panel = nil }
            }
            place(landscapeRail, f.rail)
        }
        .frame(width: content.width, height: content.height, alignment: .topLeading)
        .padding(g)
        .animation(phoneMotion, value: panel)
        .animation(phoneMotion, value: rows)
    }

    func place<V: View>(_ v: V, _ r: CGRect) -> some View {
        v.frame(width: r.width, height: r.height).offset(x: r.minX, y: r.minY)
    }

    /// The program picture; the Live and Recording pills (only while active) and the Plans button sit in its top trailing
    /// corner as glass chips. There is no top bar in landscape.
    var landscapePicture: some View {
        onAirPicture(labelled: previewMode)
            .overlay(alignment: .topTrailing) {
                if isLive || s.recording || freePreview || showsPlansButton {
                    HStack(spacing: StudioTheme.s0) {
                        // The gem's 44 for a finger reaches past the chip, which stays as thin as its 32 pt tile.
                        plansMark(iconOnly: true).padding((StudioGemMark.tile - StudioTheme.iconButton) / 2)
                        pills(idle: false)
                    }
                    .padding(.horizontal, StudioTheme.s0).padding(.vertical, 2)
                    .studioGlassCapsule().padding(StudioTheme.s1)
                }
            }
    }

    /// Record, Go Live (136 at the least here) and, with Preview first on, Cut and Take. Record shows its symbol alone where its
    /// words do not fit; on two rows Cut and Take are on the second.
    @ViewBuilder func landscapeControls(rows: Int) -> some View {
        let goLive = goLive(wide: false, minWidth: StudioStage.landscapeGoLiveMinWidth)
        if rows > 1 {
            // Two rows: Record and Go Live on the first; the Output chip (whole, with its size and rate) on the second with Cut and Take.
            VStack(spacing: StudioTheme.s1) {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: StudioTheme.s1) { recordButton(iconOnly: false); goLive; Spacer(minLength: 0) }
                    HStack(spacing: StudioTheme.s1) { recordButton(iconOnly: true); goLive; Spacer(minLength: 0) }
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: StudioTheme.s1) { qualityChip(compact: false); Spacer(minLength: 0); takeCut }
                    HStack(spacing: StudioTheme.s1) { qualityChip(compact: true); Spacer(minLength: 0); takeCut }
                }
            }
        } else {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: StudioTheme.s1) { recordButton(iconOnly: false); goLive; qualityChip(compact: false); Spacer(minLength: 0); takeCut }
                HStack(spacing: StudioTheme.s1) { recordButton(iconOnly: true); goLive; qualityChip(compact: false); Spacer(minLength: 0); takeCut }
                HStack(spacing: StudioTheme.s1) { recordButton(iconOnly: true); goLive; qualityChip(compact: true); Spacer(minLength: 0); takeCut }
            }
        }
    }

    /// The scene strip, with Preview first at its leading end (the words over the switch), next to the tiles it changes.
    var landscapeStrip: some View {
        HStack(spacing: 0) {
            VStack(spacing: StudioTheme.s0) {
                Text("Preview first").font(StudioTheme.tiny.weight(.semibold)).foregroundStyle(StudioTheme.text)
                    .multilineTextAlignment(.center).lineLimit(2).minimumScaleFactor(0.8).accessibilityHidden(true)
                Toggle(isOn: $previewMode) { Text("Preview first") }
                    .labelsHidden().toggleStyle(.switch).tint(StudioTheme.accent)
                    .accessibilityHint("Tiles pick the next scene. Press Take to put it on air.")
                    .accessibilityIdentifier("studio-preview-mode")
            }
            .frame(width: 72)
            Divider().overlay(StudioTheme.line).padding(.vertical, StudioTheme.s15)
            ScrollView(.horizontal, showsIndicators: false) { stripContent }
        }
        .studioGlass()
        .accessibilityElement(children: .contain).accessibilityLabel("Scenes").accessibilityIdentifier("studio-scenes-strip")
    }

    /// Two columns of icon buttons that always fit whole: the Studio menu ("Go to") and Help, then the panels in rail order. A
    /// button's name is its VoiceOver label; the open panel's header names it on screen. Selected = teal; tapping it closes.
    var landscapeRail: some View {
        let cell = StudioStage.landscapeRailButton
        let pairs = stride(from: 0, to: visiblePanels.count, by: 2).map { Array(visiblePanels[$0..<min($0 + 2, visiblePanels.count)]) }
        return VStack(spacing: StudioTheme.s0) {
            HStack(spacing: StudioTheme.s0) {
                if hostMenu.isEmpty { Color.clear.frame(width: cell.width, height: cell.height) }
                else {
                    StudioStableMenu(label: tr("Go to"), id: "studio-goto", items: hostMenu) {
                        Image(systemName: "square.grid.2x2").font(.system(size: StudioTheme.railIcon, weight: .medium))
                            .foregroundStyle(StudioTheme.text).frame(width: cell.width, height: cell.height).contentShape(Rectangle())
                    }
                    .equatable()
                }
                // The whole guide. A book, not a question mark: an open panel's own header carries the "?" for that
                // panel's topic, and the two must never look like one control drawn twice.
                Button { openGuide(.resume) } label: {
                    Image(systemName: "book.closed").font(.system(size: StudioTheme.railIcon, weight: .medium))
                        .frame(width: cell.width, height: cell.height).contentShape(Rectangle())
                }
                .buttonStyle(.plain).foregroundStyle(StudioTheme.text)
                .accessibilityLabel("Help").accessibilityHint("How Studio works and keyboard shortcuts").accessibilityIdentifier("studio-how-open")
            }
            ForEach(pairs, id: \.first) { pair in
                HStack(spacing: StudioTheme.s0) {
                    ForEach(pair) { p in landscapeRailButton(p) }
                    if pair.count == 1 { Color.clear.frame(width: cell.width, height: cell.height) }
                }
            }
        }
        .padding(StudioStage.landscapeRailPadding)
        .frame(width: StudioStage.landscapeRailWidth, alignment: .top)
        .studioGlass()
    }

    func landscapeRailButton(_ p: StudioPanel) -> some View {
        let on = panel == p
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
        return Button { panel = on ? nil : p } label: {
            Image(systemName: p.symbol).font(.system(size: StudioTheme.railIcon, weight: .medium))
                .frame(width: StudioStage.landscapeRailButton.width, height: StudioStage.landscapeRailButton.height)
                .background(on ? StudioTheme.accentSoft : .clear, in: shape)
                .overlay(shape.strokeBorder(on ? StudioTheme.accent : .clear, lineWidth: 1))
                .foregroundStyle(on ? StudioTheme.accent : StudioTheme.text)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityLabel(p.title)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier("studio-rail-" + p.rawValue)
    }
}
