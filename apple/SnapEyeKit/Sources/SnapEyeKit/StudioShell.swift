import SwiftUI

/// How the Studio is laid out: `wide` (Mac window, iPad) has the icon rail and slide-over panels; `compact` (iPhone upright) has
/// the picture, the strip, Go Live and the rail in one column, with a panel floating under the picture; `landscape` (iPhone on
/// its side) has the picture at the top leading corner, the bars under it, a two-column icon rail and the panel beside the
/// picture (design/STUDIO-PHONE-PANELS.md). Chosen from the platform and size, or forced (tests, screenshots).
public enum StudioLayout: Equatable, Sendable { case wide, compact, landscape }

/// The rail's panels, in the one order every platform uses (design/STUDIO-POLISH.md C15). A panel the platform has nothing
/// for is left out of the rail, not shown empty.
public enum StudioPanel: String, CaseIterable, Identifiable, Sendable {
    case scenes, titles, audio, effects, media, slides, rundown, destinations, settings
    public var id: String { rawValue }
    public var title: String {
        switch self {
        case .scenes: return tr("Scenes and layouts")
        case .titles: return tr("Titles and overlays")
        case .audio: return tr("Audio mixer")
        case .effects: return tr("Effects")
        case .media: return tr("Media")
        case .slides: return tr("Slides")
        case .rundown: return tr("Rundown")
        case .destinations: return tr("Outputs")
        case .settings: return tr("Settings")
        }
    }
    /// The rail's label under the icon.
    public var short: String {
        switch self {
        case .scenes: return tr("Scenes")
        case .titles: return tr("Titles")
        case .audio: return tr("Audio")
        case .effects: return tr("Effects")
        case .media: return tr("Media")
        case .slides: return tr("Slides")
        case .rundown: return tr("Rundown")
        case .destinations: return tr("Outputs")
        case .settings: return tr("Settings")
        }
    }
    public var symbol: String {
        switch self {
        case .scenes: return "rectangle.3.group"
        case .titles: return "textformat"
        case .audio: return "slider.vertical.3"
        case .effects: return "crop.rotate"
        case .media: return "film.stack"
        case .slides: return "play.rectangle.on.rectangle"
        case .rundown: return "list.number"
        case .destinations: return "dot.radiowaves.left.and.right"
        case .settings: return "gearshape"
        }
    }
}

/// Where the wide layout (Mac window, iPad) puts its parts in a window of a given size. The picture fills the room between the
/// persistent bars (the top bar, the rail, the controls and the strip) and that room never changes: an open panel floats over
/// the picture and takes none of it (owner decision 2026-12-17, design/STUDIO-POLISH.md 7).
public enum StudioStage {
    public static let panelWidth: CGFloat = 392
    public static let topBarHeight: CGFloat = 44, stripHeight: CGFloat = 100
    public static var railWidth: CGFloat { StudioTheme.railButton.width + StudioTheme.s2 }
    /// The room the persistent bars take around the picture, so a strap at the picture's edge is never under one of them.
    public static var top: CGFloat { StudioTheme.s1 + topBarHeight + StudioTheme.s1 }
    public static var bottom: CGFloat { StudioTheme.s1 + StudioTheme.goLiveHeight + StudioTheme.s1 + stripHeight + StudioTheme.s1 }
    public static var leading: CGFloat { StudioTheme.s1 }
    /// Beside the rail. The same with a panel open and with none.
    public static var trailing: CGFloat { railWidth + StudioTheme.s2 }
    /// What Record, Go Live, Take, Cut and the strip keep clear on the right: the rail, and an open panel too. They move beside
    /// the panel (they are bars, not the picture), so none of them is ever under it and out of reach.
    public static func barsTrailing(panelOpen: Bool) -> CGFloat {
        panelOpen ? StudioTheme.s1 + railWidth + StudioTheme.s1 + panelWidth + StudioTheme.s1 : trailing
    }

    /// The room the picture (or the two pictures, with Preview first on) is fitted into.
    public static func pictureArea(in window: CGSize) -> CGRect {
        CGRect(x: leading, y: top, width: max(0, window.width - leading - trailing), height: max(0, window.height - top - bottom))
    }
    /// Where an open panel floats: the height of the window under the top bar, left of the rail, over the picture.
    public static func panelFrame(in window: CGSize) -> CGRect {
        CGRect(x: window.width - StudioTheme.s1 - railWidth - StudioTheme.s1 - panelWidth, y: top,
               width: panelWidth, height: max(0, window.height - top - StudioTheme.s1))
    }
    /// The room the controls and the strip have.
    public static func barsArea(in window: CGSize, panelOpen: Bool) -> CGRect {
        let trailing = barsTrailing(panelOpen: panelOpen)
        return CGRect(x: leading, y: window.height - bottom, width: max(0, window.width - leading - trailing), height: bottom)
    }
}

extension StudioView {
    /// A phone on its side gets the landscape layout before the width is asked (a Plus or Max phone is regular width there).
    var resolvedLayout: StudioLayout { layout ?? (phoneLandscape ? .landscape : wide ? .wide : .compact) }
    var isWide: Bool { resolvedLayout == .wide }
    var isLandscape: Bool { resolvedLayout == .landscape }
    var streamItem: JSONValue? { s.items("stream").first?.raw }
    var isLive: Bool { streamItem?["live"]?.bool ?? false }
    var destinations: [JSONValue] { streamItem?["destinations"]?.array ?? [] }
    /// Starting…, Reconnecting… or nil.
    var streamBusy: String? {
        let states = destinations.compactMap { $0["state"]?.string }
        if states.contains("connecting") { return "Starting…" }
        if states.contains("reconnecting") { return "Reconnecting…" }
        return nil
    }
    var onAirScene: StudioItem? { s.scenes.first { $0.program } }
    var previewScene: StudioItem? { s.scenes.first { $0.preview } }
    /// The rail: Slides only where the host has a deck model to drive, Media only where there is a way to add a clip or one in
    /// the pool.
    var visiblePanels: [StudioPanel] {
        StudioPanel.allCases.filter { p in
            switch p {
            case .slides: return slides != nil
            case .media: return mediaImport != nil || !s.mediaPool.isEmpty || !s.clips.isEmpty
            default: return true
            }
        }
    }
    /// Something is locked and this app sells the plan: the "Free preview" mark shows in the top bar, unless the Plans button does.
    var freePreview: Bool { plan != nil && s.entitlement?.locked.isEmpty == false }
    /// This app sells through the App Store: the Plans button is in the top bar (StudioPlansButton.swift).
    var showsPlansButton: Bool { StudioPlansLook.isShown(for: plan) }
    /// Live or recording, or about to be: the Plans button holds still.
    var showUnderWay: Bool { isLive || streamBusy != nil || s.recording || s.preparingRecording }
    static var lockedHelp: String { tr("Recording and going live need the Studio plan. You can try everything else.") }

    /// The whole Studio: the picture fills the window; everything else floats over it, quiet and thin.
    var shell: some View {
        ZStack {
            StudioTheme.bg.ignoresSafeArea()
            switch resolvedLayout {
            case .wide: wideShell
            case .compact: compactShell
            case .landscape: landscapeShell
            }
        }
        .background(StudioTheme.bg)
        .overlay { if wantsWelcome { welcome } }
        .confirmationDialog("Delete this scene?", isPresented: Binding(get: { deletingScene != nil }, set: { if !$0 { deletingScene = nil } }), titleVisibility: .visible) {
            Button("Delete scene", role: .destructive) { if let sc = deletingScene { deleteSceneNow(sc) }; deletingScene = nil }
            Button("Cancel", role: .cancel) { deletingScene = nil }
        } message: { Text((deletingScene?.name ?? "") + (sceneDeleteNote.isEmpty ? "" : "\n" + sceneDeleteNote)) }
        .background(Color.clear.accessibilityElement().accessibilityIdentifier("studio-root"))   // a background: an id on the container would override every child's id
        .confirmationDialog(tr("This recording is heavy"), isPresented: Binding(get: { heavyNotice != nil }, set: { if !$0 { heavyNotice = nil } }), titleVisibility: .visible) {
            Button(tr("Record anyway")) { heavyAcknowledged = heavyNotice; heavyNotice = nil; Task { await model.press("record") } }.accessibilityIdentifier("studio-heavy-record-anyway")
            Button(tr("Turn off separate files and record")) { qualityModel?.chooseEachSource(false); heavyNotice = nil; Task { await model.press("record") } }.accessibilityIdentifier("studio-heavy-turn-off")
            Button(tr("Cancel"), role: .cancel) { heavyNotice = nil }
        } message: { Text(heavyNotice ?? "") }
        .confirmationDialog("End the show?", isPresented: $confirmEnd, titleVisibility: .visible) {
            Button("End stream", role: .destructive) { Task { await model.press("stream_stop") } }
            Button("Keep going", role: .cancel) {}
        } message: { Text("Every destination will stop. Recording is not affected.") }
        // A panel is never a sheet (it floats in the shell on every layout), so the root presents help, the plan and the paywall.
        .sheet(isPresented: $showHow) { howSheet.studioSheet() }
        .sheet(isPresented: $showQuality) { if let qualityModel { StudioQualitySheet(model: qualityModel).studioSheet() } }
        .sheet(isPresented: $showRecordings) { StudioRecordingsSheet() }
        .sheet(item: $watching) { e in StudioRecordingPlayer(entry: e).studioSheet() }
        // "Recording saved": floats over the picture the moment a recording ends (never takes room), until it is closed.
        .overlay(alignment: .top) {
            if let e = savedRecording {
                StudioRecordingSavedCard(entry: e, open: { watching = e }, showInFiles: { StudioRecordings.showInFiles(e.folder) },
                                         allRecordings: { showRecordings = true; savedRecording = nil }, dismiss: { savedRecording = nil })
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .onChange(of: s.items("output").first?.raw) { _, o in
            guard let o, let m = qualityModel, let h = o["height"]?.double, let f = o["fps"]?.double else { return }
            let fb = o["fallback"].flatMap { f -> (chosen: String, running: String, reason: String)? in
                guard let fh = f["from"]?["height"]?.double, let ff = f["from"]?["fps"]?.double, let th = f["to"]?["height"]?.double, let tf = f["to"]?["fps"]?.double else { return nil }
                return ("\(Int(fh))p \(Int(ff))", "\(Int(th))p \(Int(tf))", f["reason"]?.string ?? "")
            }
            m.applyEngine(lines: Int(h), fps: Int(f), waiting: o["waiting"]?.string, fallback: fb)
        }
        .onChange(of: s.items("recording").first?.raw["last"]?["seq"]?.double) { _, seq in
            guard let seq, Int(seq) != lastRecordingSeq, let last = s.items("recording").first?.raw["last"] else { return }
            lastRecordingSeq = Int(seq)
            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) { savedRecording = StudioRecordings.entry(fromLast: last) }
        }
        .onChange(of: s.recording) { _, on in recordingSince = on ? Date() : nil }
        .onChange(of: isLive) { _, on in liveSince = on ? Date() : nil }
        // The edit canvas belongs to the Titles panel: closing the panel or opening another one takes it away.
        .onChange(of: panel) { _, p in if p != .titles { closeTitleEditor() } }
        #if os(macOS)
        .onExitCommand { if titleSession != nil { closeTitleEditor() } else { panel = nil } }
        #endif
        .studioDark()
    }

    /// Done, Esc, closing the panel, opening another panel, deleting the item: the editor and its canvas go away.
    func closeTitleEditor() {
        guard let session = titleSession else { return }
        titleSession = nil
        Task { await session.close() }
    }

    // MARK: wide: Mac window, iPad
    var panelWidth: CGFloat { StudioStage.panelWidth }
    var railWidth: CGFloat { StudioStage.railWidth }
    var stageTop: CGFloat { StudioStage.top }

    /// The picture is the window. The top bar, the rail, the controls and the strip are the persistent bars around it; a panel
    /// floats over it.
    var wideShell: some View {
        // The layers are overlays of an empty base that is exactly the window, not siblings in a ZStack. A ZStack is as big as its
        // biggest child, so a bar that needed more than the room it was given (the controls beside an open panel on an iPad in
        // portrait) made the whole stack wider than the window and re-centred every layer: the picture moved 52 pt to the left when
        // a panel opened (CI, iPad). Now whatever a layer needs, no other layer can move.
        Color.clear
            // The whole program between the persistent bars, and the same size whether a panel is open or not: a panel floats
            // over the picture's right side and takes no room from it. A strap or a logo at the picture's edge is never under a bar.
            .overlay {
                wideStage
                    .padding(.top, StudioStage.top).padding(.bottom, StudioStage.bottom).padding(.leading, StudioStage.leading)
                    .padding(.trailing, StudioStage.trailing)
            }
            .overlay {
                VStack(spacing: StudioTheme.s1) {
                    topBar.padding(.horizontal, StudioTheme.s1).padding(.top, StudioTheme.s1)
                    Spacer(minLength: 0)
                    // Record, Go Live, Take, Cut and the strip move beside an open panel: none of them is ever under it.
                    bottomArea.padding(.leading, StudioStage.leading).padding(.trailing, StudioStage.barsTrailing(panelOpen: panel != nil))
                }
            }
            // Only the panel's and the rail's own frames take clicks here (a Spacer takes none): the picture beside the panel,
            // and the edit canvas on it, stay live.
            .overlay {
                HStack(alignment: .top, spacing: StudioTheme.s1) {
                    Spacer(minLength: 0)
                    if let p = panel {
                        // Always the height of the window (never the height of its content), so a tall panel scrolls from its top instead of being
                        // centred and cut off at both ends.
                        panelView(p).frame(width: panelWidth).frame(maxHeight: .infinity, alignment: .top)
                            .transition(.move(edge: .trailing).combined(with: .opacity))
                    }
                    rail
                }
                .padding(.top, stageTop).padding(.bottom, StudioTheme.s1).padding(.trailing, StudioTheme.s1)
            }
        .animation(.easeOut(duration: 0.2), value: panel)
        .overlay(alignment: .top) { if let m = model.message { messageBar(m) } }
    }

    /// One picture, or with Preview first on two side by side: what is on air and what is next.
    @ViewBuilder var wideStage: some View {
        if previewMode {
            HStack(spacing: StudioTheme.s15) { onAirPicture(labelled: true); nextPicture }
        } else {
            onAirPicture(labelled: false)
        }
    }

    // MARK: compact: iPhone upright
    /// The column, and over it the floating panel (StudioPhoneLayout.swift). The column ignores the keyboard (nothing behind the
    /// panel shrinks); the layer the panel is placed in does not, so the panel can rest above the keyboard.
    var compactShell: some View {
        ZStack {
            GeometryReader { geo in compactColumn(tall: geo.size.height > geo.size.width * 1.3) }
                .ignoresSafeArea(.keyboard, edges: .bottom)
        }
        .overlayPreferenceValue(StudioPhoneAnchors.self) { anchors in phonePanelLayer(anchors) }
        .onPreferenceChange(StudioPanelContentHeight.self) { h in phonePanelContent = h }
        .onChange(of: panel) { old, new in if old != new { phonePanelExpanded = false } }
    }

    func compactColumn(tall: Bool) -> some View {
        VStack(spacing: StudioTheme.s1) {
            topBar.anchorPreference(key: StudioPhoneAnchors.self, value: .bounds) { ["topBar": $0] }
            // A tall phone has room for the next picture under the program (the lower third of the screen was empty); the two
            // share the height and shrink together. A short window shows the next one only with Preview first on.
            if tall {
                VStack(spacing: StudioTheme.s1) { onAirPicture(labelled: previewMode); nextPicture }.frame(maxHeight: .infinity, alignment: .top).layoutPriority(1)
            } else if previewMode {
                HStack(spacing: StudioTheme.s1) { onAirPicture(labelled: true); nextPicture }
            } else { onAirPicture(labelled: false) }
            sourceStrip
                .anchorPreference(key: StudioPhoneAnchors.self, value: .bounds) { ["strip": $0] }
                .accessibilityHidden(panel != nil && phoneCovered.contains("strip"))
            controls.anchorPreference(key: StudioPhoneAnchors.self, value: .bounds) { ["controls": $0] }
            if !tall { Spacer(minLength: 0) }
            compactRail
        }
        .padding(.horizontal, StudioTheme.s1)
        .overlay(alignment: .top) { if let m = model.message { messageBar(m) } }
    }

    /// iPhone: the rail as a row of one-tap icons. The open panel's button is drawn selected and closes it; another one swaps the
    /// panel's content in place.
    var compactRail: some View {
        HStack(spacing: 0) {
            ForEach(visiblePanels) { p in
                let on = panel == p
                Button { panel = on ? nil : p } label: {
                    VStack(spacing: StudioTheme.s0) {
                        Image(systemName: p.symbol).font(.system(size: StudioTheme.railIcon, weight: .medium)).frame(height: 22)
                        Text(p.short).font(StudioTheme.tiny.weight(on ? .semibold : .regular)).lineLimit(1).minimumScaleFactor(0.6)
                    }
                    .frame(maxWidth: .infinity).frame(height: StudioTheme.railButton.height)
                    .background(on ? StudioTheme.accentSoft : .clear, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
                    .foregroundStyle(on ? StudioTheme.accent : StudioTheme.text)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain).accessibilityLabel(p.title)
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityIdentifier("studio-rail-" + p.rawValue)
            }
        }
        .padding(.horizontal, StudioTheme.s0)
        .studioGlass().padding(.bottom, StudioTheme.s1)
    }

    // MARK: the pictures
    /// A picture in a box of its own shape, so an outline, a chip or the edit canvas laid over it covers exactly the picture.
    func pictureBox(_ image: CGImage?) -> some View {
        ZStack {
            StudioTheme.picture
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFit() }
            else { Text("No picture yet").font(StudioTheme.body).foregroundStyle(StudioTheme.muted) }
        }
        .aspectRatio(image.map { CGFloat($0.width) / CGFloat(max($0.height, 1)) } ?? 16.0 / 9.0, contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
    }

    /// A small glass chip in the corner of a picture saying which one it is.
    func pictureChip(_ text: String, tone: Color) -> some View {
        HStack(spacing: StudioTheme.s0 + 2) {
            Circle().fill(tone).frame(width: 6, height: 6)
            Text(text).font(StudioTheme.pill).foregroundStyle(StudioTheme.text)
        }
        .padding(.horizontal, StudioTheme.s1).padding(.vertical, StudioTheme.s0)
        .studioGlassCapsule().padding(StudioTheme.s15).accessibilityHidden(true)
    }

    /// What viewers, the recording and the stream get. While a title is being edited in the wide layout the edit canvas lies
    /// exactly over this picture: nothing new takes room. The picture keeps its size while the Titles panel floats over its
    /// right side, so the canvas maps to the whole picture; its badge is at the left, away from the panel.
    func onAirPicture(labelled: Bool) -> some View {
        pictureBox(pictures.program)
            .overlay { if labelled { RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous).strokeBorder(StudioTheme.liveText, lineWidth: 2) } }
            .overlay(alignment: .topLeading) { if labelled && titleSession == nil { pictureChip(tr("On air"), tone: StudioTheme.liveText) } }
            // With a panel floating over the picture's right side, the banner (it has buttons) sits at the left, clear of the panel.
            .overlay(alignment: isWide && panel != nil ? .bottomLeading : .bottom) { clipBanner(for: onAirScene).padding(.bottom, StudioTheme.s1) }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Program picture")
            .accessibilityIdentifier("studio-program-picture")
            // Clear of a floating panel, like the clip banner: at the left while a panel covers the right side.
            .overlay(alignment: isWide && panel != nil ? .leading : .center) { if let cam = heldCamera(scene: onAirScene?.itemID), let hold = cam.hold { CameraHoldBanner(name: cam.name, hold: hold).accessibilityIdentifier("studio-program-camera-held") } }
            // The edit canvas lies exactly over the program picture on every layout: one program picture on screen, not two.
            .overlay {
                if let session = titleSession { TitleEditCanvas(session: session, model: model, backdrop: nil, onPicture: true) }
            }
            // Where the phone's floating panel rests: 8 pt under this picture, never over it (StudioPhoneLayout.swift).
            .anchorPreference(key: StudioPhoneAnchors.self, value: .bounds) { ["program": $0] }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// The scene that Take or Cut would put on air.
    var nextPicture: some View {
        pictureBox(pictures.preview)
            .overlay { RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous).strokeBorder(StudioTheme.ok, lineWidth: 2) }
            .overlay(alignment: .topLeading) { pictureChip(tr("Next"), tone: StudioTheme.ok) }
            .overlay(alignment: .bottom) { clipBanner(for: previewScene).padding(.bottom, StudioTheme.s1) }
            .accessibilityElement(children: .ignore).accessibilityLabel("Preview picture").accessibilityIdentifier("studio-next-picture")
            .overlay { if let cam = heldCamera(scene: previewScene?.itemID), let hold = cam.hold { CameraHoldBanner(name: cam.name, hold: hold).accessibilityIdentifier("studio-next-camera-held") } }
            // Under the phone's panel it is out of sight, so it is out of VoiceOver's reach too.
            .accessibilityHidden(!isWide && panel != nil && (isLandscape || phoneCovered.contains("next")))
            .anchorPreference(key: StudioPhoneAnchors.self, value: .bounds) { ["next": $0] }
            .frame(maxWidth: .infinity, maxHeight: isWide ? .infinity : nil)
    }

    /// The clip on a shown scene: Preparing… while it loads, or why it couldn't play. Never a silent black picture.
    @ViewBuilder func clipBanner(for shown: StudioItem?) -> some View {
        if let sc = shown, let c = s.clips.first(where: { $0.sceneId == sc.itemID || $0.id == sc.itemID }) {
            if c.failed {
                clipProblem(c).frame(maxWidth: 420).accessibilityIdentifier("studio-program-clip-failed").padding(.horizontal, StudioTheme.s2)
            } else if c.preparing {
                HStack(spacing: StudioTheme.s1) { ProgressView().controlSize(.small); Text("Preparing…").font(StudioTheme.button) }
                    .foregroundStyle(StudioTheme.text).padding(.horizontal, StudioTheme.s2).frame(height: StudioTheme.inputHeight)
                    .studioGlassCapsule()
                    .accessibilityElement(children: .combine).accessibilityLabel("Preparing the clip").accessibilityIdentifier("studio-program-clip-preparing")
            }
        }
    }

    // MARK: top bar
    /// Left: Preview first. Right: the way to the plans, the states, Help. One glass bar, inset 8. Where room is short the idle states
    /// go first, then the words of the "Free preview" mark; on air or recording the plans mark itself makes way for the states.
    var topBar: some View {
        ViewThatFits(in: .horizontal) {
            topBarRow(idle: isWide, iconOnly: false)
            topBarRow(idle: false, iconOnly: false)
            topBarRow(idle: false, iconOnly: true)
            if isLive || s.recording { topBarRow(idle: false, iconOnly: true, plans: false) }
        }
        .padding(.horizontal, isWide ? StudioTheme.s2 : StudioTheme.s15).frame(minHeight: 44)
        .studioGlass()
    }

    func topBarRow(idle: Bool, iconOnly: Bool, plans: Bool = true) -> some View {
        HStack(spacing: isWide ? StudioTheme.s2 : StudioTheme.s1) {
            previewFirstSwitch
            Spacer(minLength: StudioTheme.s1)
            if plans { plansMark(iconOnly: iconOnly) }
            pills(idle: idle)
            helpButton
        }
    }

    /// The Plans button where the App Store sells, whether a plan is held or not; the "Free preview" mark, while something is locked,
    /// where the licence does (the download Mac build). Never both: they open the same sheet. `iconOnly` is for the mark: the Plans
    /// button never has a word.
    @ViewBuilder func plansMark(iconOnly: Bool) -> some View {
        if let plan, showsPlansButton {
            studioPlansButton(plan, onAir: showUnderWay) { showPlan = true }
        } else if freePreview {
            StudioFreePreviewMark(iconOnly: iconOnly) { showPlan = true }
        }
    }

    /// Preview first: tiles pick the next scene and Take puts it on air. Off: a tile goes straight on air.
    var previewFirstSwitch: some View {
        Toggle(isOn: $previewMode) {
            Label("Preview first", systemImage: "rectangle.on.rectangle").font(StudioTheme.button).foregroundStyle(StudioTheme.text).lineLimit(1)
        }
        .toggleStyle(.switch).tint(StudioTheme.accent).fixedSize()
        #if os(macOS)
        .controlSize(.small)
        #endif
        .help("Tiles pick the next scene. Press Take to put it on air.")
        .accessibilityHint("Tiles pick the next scene. Press Take to put it on air.")
        .accessibilityIdentifier("studio-preview-mode")
    }

    /// Help: how Studio works, and the keys.
    var helpButton: some View {
        Button { openGuide(.resume) } label: {
            if isWide { Label("Help", systemImage: "questionmark.circle") } else { Image(systemName: "questionmark") }
        }
        .buttonStyle(StudioButtonStyle(.quiet, height: isWide ? 32 : StudioTheme.iconButton))
        .help("How Studio works and keyboard shortcuts").accessibilityLabel("Help")
        .accessibilityHint("How Studio works and keyboard shortcuts")
        .accessibilityIdentifier("studio-how-open")
    }

    /// The states: a dot and plain words while idle (never something that looks like a button), the live capsule with the time
    /// while on air or recording. A narrow bar shows only the active ones.
    func pills(idle: Bool) -> some View {
        HStack(spacing: StudioTheme.s15) {
            if isLive { timedPill("Live", since: liveSince, id: "studio-pill-live") }
            else if idle { StudioStatePill(tr("Off air")).accessibilityIdentifier("studio-pill-offair") }
            if s.recording { timedPill("Recording", since: recordingSince, id: "studio-pill-rec") }
            else if idle { StudioStatePill(tr("Not recording")).accessibilityIdentifier("studio-pill-notrec") }
        }
    }

    func timedPill(_ text: String, since: Date?, id: String) -> some View {
        TimelineView(.periodic(from: .now, by: 1)) { ctx in
            let secs = since.map { max(0, Int(ctx.date.timeIntervalSince($0))) } ?? 0
            HStack(spacing: StudioTheme.s0 + 2) {
                Circle().fill(StudioTheme.liveText).frame(width: 6, height: 6)
                Text(tr(text)).font(StudioTheme.pill)
                Text(String(format: "%d:%02d", secs / 60, secs % 60)).font(StudioTheme.pill.monospacedDigit())
            }
            .foregroundStyle(StudioTheme.liveText).lineLimit(1)
            .padding(.horizontal, StudioTheme.s1).padding(.vertical, StudioTheme.s0).background(StudioTheme.liveSoft, in: Capsule())
        }
        .accessibilityElement(children: .ignore).accessibilityIdentifier(id).accessibilityLabel(tr(text))
    }

    // MARK: the rail
    var rail: some View {
        VStack(spacing: StudioTheme.s0) {
            ForEach(visiblePanels) { p in
                let on = panel == p
                let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
                Button { panel = on ? nil : p } label: {
                    VStack(spacing: StudioTheme.s0) {
                        Image(systemName: p.symbol).font(.system(size: StudioTheme.railIcon, weight: .medium)).frame(height: 22)
                        Text(p.short).font(StudioTheme.tiny.weight(on ? .semibold : .regular)).lineLimit(1).minimumScaleFactor(0.75)
                    }
                    .frame(width: StudioTheme.railButton.width, height: StudioTheme.railButton.height)
                    .background(on ? StudioTheme.accentSoft : .clear, in: shape)
                    .overlay(shape.strokeBorder(on ? StudioTheme.accent : .clear, lineWidth: 1))
                    .foregroundStyle(on ? StudioTheme.accent : StudioTheme.text)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain).help(p.title).accessibilityLabel(p.title)
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityIdentifier("studio-rail-" + p.rawValue)
            }
        }
        .padding(StudioTheme.s1).frame(width: railWidth)
        .studioGlass()
        .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: panels
    /// One panel and one header on every device: the panel's name and the close cross. On a phone (`phone` set) the header also
    /// carries the grabber when the panel can be taller, and is itself the drag handle (StudioPhoneLayout.swift).
    func panelView(_ p: StudioPanel, phone: StudioPhonePanelControl? = nil) -> some View {
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous)
        return VStack(spacing: 0) {
            HStack(spacing: StudioTheme.s1) {
                Image(systemName: p.symbol).foregroundStyle(StudioTheme.muted).accessibilityHidden(true)
                Text(p.title).font(StudioTheme.panelTitle).foregroundStyle(StudioTheme.text).lineLimit(1).minimumScaleFactor(0.8)
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                panelHelpButton(p)
                closePanelButton(phone: phone != nil)
            }
            .padding(.horizontal, StudioTheme.s2).frame(height: StudioTheme.panelHeaderHeight)
            .modifier(StudioPhonePanelHeader(control: phone))
            Divider().overlay(StudioTheme.line)
            panelBody(p)
        }
        .background(StudioTheme.surface)
        .clipShape(shape)
        .overlay(shape.strokeBorder(StudioTheme.line, lineWidth: 1))
        // It floats over the picture: solid, with the panel shadow, and its own shape is all it takes from the pointer (a click
        // on an empty part of the panel does not reach the picture or the edit canvas under it).
        .contentShape(shape)
        .shadow(color: StudioTheme.shadow, radius: 12, y: 8)
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-panel-" + p.rawValue)
        // The panel is in front of the picture, so it comes first for accessibility too. Without this, on the Mac, asking
        // accessibility what is at the place of a control in the panel (VoiceOver following the pointer, a UI test's click) gave
        // what lies under the panel instead, wherever the panel is over the picture: the control was there to see and to click
        // but could not be found at its own place.
        .accessibilitySortPriority(1)
    }

    @ViewBuilder func panelBody(_ p: StudioPanel) -> some View {
        if p == .effects {
            // The Effects panel lays itself out to the room it has (portrait column or landscape two columns). On iPad and Mac
            // the room is the panel's own and nothing scrolls for the core task (design/STUDIO-EFFECTS.md 5). On a phone the panel
            // floats and is only as tall as the room it has: the portrait column (a phone on its side holds it too, in 248 to
            // 340 pt) scrolls at its measured natural height, which it reports to the panel itself (StudioPicture.swift).
            EffectsPanel(model: model, openScenes: { panel = .scenes }, scrolls: !isWide)
                .id(p)
                .toggleStyle(.switch).tint(StudioTheme.accent)
                .font(StudioTheme.body).foregroundStyle(StudioTheme.text)
        } else {
            scrollingPanelBody(p)
        }
    }

    @ViewBuilder func scrollingPanelBody(_ p: StudioPanel) -> some View {
        ScrollView {
            VStack(spacing: StudioTheme.s2) {
                switch p {
                case .scenes: cameraCard; scenes
                case .titles: titles
                case .audio: mixer
                case .effects: EmptyView()
                case .media: mediaCard
                case .slides: if let slides { SlidesPanel(model: slides, openDeck: openSlides, form: isWide ? .card : isLandscape ? .landscape : .compact, accessory: slidesAccessory) }
                case .rundown: cues; followSpeech
                case .destinations: destinationsPanel
                case .settings: settingsPanel
                }
            }.padding(StudioTheme.s2)
            // End room on a phone's scrolling panels: the panel's bottom is rounded, and the last control (About and support, the
            // plan button) sat 28 pt above it when scrolled to the end, inside the 40 pt a control must clear to be in reach
            // (PanelReach.bottomClear). Slides is short by design (no scrolling at rest) and keeps its snug height.
            .padding(.bottom, !isWide && p != .slides ? StudioTheme.s3 : 0)
            // How tall the content is, so a phone's panel can be just that tall (StudioPhoneLayout.swift).
            .background(GeometryReader { g in Color.clear.preference(key: StudioPanelContentHeight.self, value: g.size.height) })
        }
        // One scroll view per panel: each panel opens at its own top, not at the offset the last (taller) panel was scrolled to.
        .id(p)
        .background(StudioTheme.surface)
        // One language for every control in a panel: switches for on/off, the secondary tier for a button that names no tier.
        .toggleStyle(.switch).buttonStyle(StudioButtonStyle(.secondary)).tint(StudioTheme.accent)
        .font(StudioTheme.body).foregroundStyle(StudioTheme.text)
    }

    /// A message on the picture: glass with an info mark for guidance, the live fill only when something went wrong.
    func messageBar(_ m: String) -> some View {
        let error = model.messageKind == .error
        return HStack(spacing: StudioTheme.s1) {
            Image(systemName: error ? "exclamationmark.triangle.fill" : "info.circle.fill").foregroundStyle(error ? Color.white : StudioTheme.info).accessibilityHidden(true)
            Text(m).font(StudioTheme.helper).foregroundStyle(error ? Color.white : StudioTheme.text).accessibilityIdentifier("studio-message")
                .accessibilityValue(model.messageKind.rawValue)
            Button { model.clearMessage() } label: { Image(systemName: "xmark").font(.system(size: 11, weight: .semibold)).foregroundStyle(error ? Color.white : StudioTheme.muted).frame(width: 24, height: 24).contentShape(Rectangle()) }
                .buttonStyle(.plain).accessibilityLabel("Close").accessibilityIdentifier("studio-message-close")
        }
        .padding(.leading, StudioTheme.s15).padding(.trailing, StudioTheme.s0).padding(.vertical, StudioTheme.s0)
        .background { if error { Capsule().fill(StudioTheme.live) } else { Capsule().fill(.ultraThinMaterial).overlay(Capsule().strokeBorder(StudioTheme.glassLine, lineWidth: 1)) } }
        .padding(.top, stageTop).padding(.horizontal, StudioTheme.s2).frame(maxWidth: .infinity)
    }

    // MARK: the strip of scenes
    var stripContent: some View {
        HStack(spacing: StudioTheme.s1) {
            ForEach(Array(s.stripScenes.enumerated()), id: \.element.id) { index, sc in tile(sc, key: index < 9 ? "\(index + 1)" : nil) }
            if !cameras.isEmpty {
                Button { panel = .scenes } label: {
                    VStack(spacing: StudioTheme.s0) {
                        Image(systemName: "plus").font(.system(size: StudioTheme.railIcon, weight: .medium))
                            .frame(width: 96, height: 54)
                            .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
                        Text("Add a camera").font(StudioTheme.tiny).lineLimit(1).minimumScaleFactor(0.7)
                    }.frame(width: 96)
                }.buttonStyle(.plain).foregroundStyle(StudioTheme.text).help("Add a camera").accessibilityLabel("Add a camera").accessibilityIdentifier("studio-strip-add")
            }
        }
        .padding(.horizontal, StudioTheme.s15).padding(.vertical, StudioTheme.s1)
    }

    var sourceStrip: some View {
        ViewThatFits(in: .horizontal) {
            stripContent
            ScrollView(.horizontal, showsIndicators: false) { stripContent }
        }
        // The strip is narrower beside an open panel (the scrolling form) and whole again when it closes; a fresh view each time,
        // or the tiles stay drawn where the narrow strip had them, off the glass and off their own touch areas.
        .id(panel == nil)
        .studioGlass()
        .accessibilityElement(children: .contain).accessibilityLabel("Scenes").accessibilityIdentifier("studio-scenes-strip")
    }

    /// A scene over a clip shows Preparing… or a warning on its tile.
    @ViewBuilder func tileClipBadge(_ sc: StudioItem) -> some View {
        if let c = s.clips.first(where: { $0.sceneId == sc.itemID || $0.id == sc.itemID }) {
            if c.failed {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.white).padding(StudioTheme.s0 + 2).background(StudioTheme.live, in: Circle())
                    .accessibilityLabel("Couldn't play this clip").accessibilityIdentifier("studio-strip-failed-" + sc.itemID)
            } else if c.preparing {
                ProgressView().controlSize(.small).padding(StudioTheme.s0 + 2).background(.ultraThinMaterial, in: Circle())
                    .accessibilityLabel("Preparing").accessibilityIdentifier("studio-strip-preparing-" + sc.itemID)
            }
        }
    }

    /// What can be done with a scene besides switching to it: the same two items on a right-click, a long press and the "…".
    @ViewBuilder func sceneMenu(_ sc: StudioItem) -> some View {
        Button { editScene(sc) } label: { Label("Edit scene", systemImage: "slider.horizontal.3") }
        Button(role: .destructive) { askDelete(scene: sc) } label: { Label("Delete scene…", systemImage: "trash") }
    }

    /// The same items for the "…" on a tile, which is kept while the strip is redrawn: the scene is looked up when an item is pressed.
    func sceneItems(id: String) -> [StudioMenuItem] {
        [StudioMenuItem("Edit scene", systemImage: "slider.horizontal.3") { if let sc = model.state.stripScenes.first(where: { $0.itemID == id }) { editScene(sc) } },
         StudioMenuItem("Delete scene…", systemImage: "trash", destructive: true) { if let sc = model.state.stripScenes.first(where: { $0.itemID == id }) { askDelete(scene: sc) } }]
    }

    /// Open the Scenes panel on this scene. With Preview first on it also becomes the next scene, so it is the one being looked at.
    func editScene(_ sc: StudioItem) {
        panel = .scenes
        if previewMode && !sc.preview { Task { await model.press("preview:" + sc.itemID) } }
    }

    func tile(_ sc: StudioItem, key: String?) -> some View {
        let image = pictures.thumbs[sc.itemID] ?? (sc.program ? pictures.program : sc.preview ? pictures.preview : nil)
        let tally: Color = sc.program ? StudioTheme.liveText : sc.preview ? StudioTheme.ok : StudioTheme.line
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
        return ZStack(alignment: .topTrailing) {
            Button { Task { await model.press("preview:" + sc.itemID); if !previewMode && !sc.program { await model.press("take") } } } label: {
                VStack(spacing: StudioTheme.s0) {
                    ZStack {
                        StudioTheme.picture
                        if let image { Image(decorative: image, scale: 1).resizable().scaledToFill() }
                        else { Image(systemName: "video").foregroundStyle(StudioTheme.muted) }
                    }
                    .frame(width: 96, height: 54).clipShape(shape)
                    .overlay(shape.strokeBorder(tally, lineWidth: sc.program || sc.preview ? 3 : 1))
                    .overlay { tileClipBadge(sc) }
                    .overlay { if let hold = heldCamera(scene: sc.itemID)?.hold { CameraHoldTileBadge(hold: hold).clipShape(shape) } }
                    .overlay(alignment: .topLeading) {
                        if DemoStudioManifest.isSample(sc.itemID) && !SampleMarks.hidden() {
                            Text("SAMPLE").font(.system(size: 8, weight: .bold)).padding(.horizontal, StudioTheme.s0).padding(.vertical, 1)
                                .background(.black.opacity(0.65), in: Capsule()).foregroundStyle(.white).padding(3)
                                .accessibilityHidden(true)      // the tile's own value says "sample"; a child id would be hidden by the button's anyway
                        }
                    }
                    HStack(spacing: StudioTheme.s0) {
                        if let key { Text(key).font(StudioTheme.tiny.monospaced()).padding(.horizontal, StudioTheme.s0).background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.s0)) }
                        Text(sc.name).font(StudioTheme.tiny).lineLimit(1)
                    }.foregroundStyle(StudioTheme.text)
                }.frame(width: 96)
            }
            .buttonStyle(.plain)
            .contextMenu { sceneMenu(sc) }
            .help(key.map { trf("Press %@ to switch", $0) } ?? sc.name)
            .accessibilityLabel(DemoStudioManifest.isSample(sc.itemID) ? sc.name + ", " + tr("SAMPLE").lowercased() : sc.name).accessibilityValue([sc.program ? tr("on air") : sc.preview ? tr("preview") : "", heldCamera(scene: sc.itemID)?.hold?.words ?? ""].filter { !$0.isEmpty }.joined(separator: ". "))
            .accessibilityIdentifier("studio-strip-" + sc.itemID)
            // A finger has no right-click: the scene that is on air or next carries the "…" itself.
            if StudioTheme.touch && (sc.program || sc.preview) {
                // The tile is redrawn with every new thumbnail; the menu is not (see StudioStableMenu), so it holds still while open.
                // Its items find the scene again when pressed, so they act on it as it is then.
                StudioStableMenu(label: trf("More for %@", sc.name), id: "studio-scene-more-" + sc.itemID, items: sceneItems(id: sc.itemID)) {
                    Image(systemName: "ellipsis").font(.system(size: 12, weight: .bold)).foregroundStyle(StudioTheme.text)
                        .frame(width: 28, height: 22).studioGlassCapsule().padding(StudioTheme.s0)
                }
                .equatable()
            }
        }
    }

    // MARK: Record, Go Live, and the rest
    @ViewBuilder var controls: some View { if isWide { wideControls } else { compactControls } }

    /// Upright phone: Record and Go Live side by side in ONE row, equal widths (never one over the other). They stack only at
    /// accessibility text sizes, where two labels cannot share a phone's width. Cut and Take are a second row while Preview first
    /// is on. Both buttons keep their lock marks and, locked, still open the plan.
    var compactControls: some View {
        VStack(spacing: StudioTheme.s1) {
            if typeSize.isAccessibilitySize {
                VStack(spacing: StudioTheme.s1) {
                    goLive(wide: true, minWidth: 0)
                    recordButton(iconOnly: false, fill: true)
                }
            } else {
                HStack(spacing: StudioTheme.s1) {
                    recordButton(iconOnly: false, fill: true).frame(maxWidth: .infinity)
                    goLive(wide: true, minWidth: 0).frame(maxWidth: .infinity)
                }
            }
            if previewMode || qualityModel != nil { HStack(spacing: StudioTheme.s1) { qualityChip; Spacer(minLength: 0); takeCut } }
        }
        .padding(.horizontal, StudioTheme.s0)
    }

    /// "Output 1080p 30": the size and rate of what is recorded and streamed, and the way to the quality choices, beside Record and
    /// Go Live where the owner looks first. Nothing where a host has no quality setting (the Mac).
    @ViewBuilder var qualityChip: some View { qualityChip(compact: false) }
    @ViewBuilder func qualityChip(compact: Bool) -> some View {
        if let m = qualityModel { StudioQualityChip(model: m, compact: compact) { showQuality = true } }
    }

    var recordButton: some View { recordButton(iconOnly: false) }

    /// `iconOnly`: the symbol alone where a phone's landscape row is too narrow (its words stay the VoiceOver label).
    /// `fill`: the upright row, where it shares the width equally with Go Live: as tall as Go Live, its words scale before they are cut.
    func recordButton(iconOnly: Bool, fill: Bool = false) -> some View {
        let label = stopping ? "Stopping…" : s.recording ? "Stop recording" : s.preparingRecording ? "Starting…" : "Record"
        let red = s.recording || stopping
        return Button {
            if s.recording {
                stopping = true
                // "Stopping…" never outlasts the engine: after 30 s the button shows what the engine says.
                Task { try? await Task.sleep(for: .seconds(30)); stopping = false }
            }
            if !s.recording, !s.preparingRecording, let m = qualityModel,
               let note = QualityGuard.recordingNotice(output: m.runningOutput, fps: m.runningFPS, separateFiles: m.recordEachSource, cameras: cameras.count), heavyAcknowledged != note {
                heavyNotice = note
                return
            }
            Task { await model.press("record") }
        } label: {
            if iconOnly { Label(tr(label), systemImage: recordLocked ? "lock.fill" : red ? "stop.circle.fill" : "record.circle").labelStyle(.iconOnly) }
            else if fill { Label(tr(label), systemImage: recordLocked ? "lock.fill" : red ? "stop.circle.fill" : "record.circle").minimumScaleFactor(0.7) }
            else { Label(tr(label), systemImage: recordLocked ? "lock.fill" : red ? "stop.circle.fill" : "record.circle") }
        }
        .buttonStyle(StudioButtonStyle(red ? .destructive : .secondary, filled: red, height: fill ? StudioTheme.goLiveHeight : StudioTheme.barButtonHeight, wide: fill)).disabled(stopping)
        .help(recordLocked ? Self.lockedHelp : "")
        .accessibilityHint(recordLocked ? Self.lockedHelp : "")
        .accessibilityValue(stopping ? "stopping" : s.recordingPhase).accessibilityIdentifier("studio-record")
        .onChange(of: s.recordingPhase) { _, p in if p == "idle" { stopping = false } }
        .onChange(of: s.recording) { _, r in if !r { stopping = false } }
        .onChange(of: model.message) { _, m in if m != nil { stopping = false } }
    }

    /// Take and Cut, shown only while Preview first is on (without it a tile goes straight on air and they would do nothing new).
    @ViewBuilder var takeCut: some View {
        if previewMode {
            HStack(spacing: StudioTheme.s1) {
                Button("Cut") { Task { await model.press("cut") } }
                    .buttonStyle(StudioButtonStyle(.secondary, height: StudioTheme.barButtonHeight))
                    .help("Put the next scene on air instantly").accessibilityHint("Put the next scene on air instantly")
                    .accessibilityIdentifier("studio-cut")
                Button("Take") { Task { await model.press("take") } }.disabled(s.control("take")?.disabled ?? true)
                    .buttonStyle(StudioButtonStyle(.primary, height: StudioTheme.barButtonHeight))
                    .help("Put the next scene on air with the transition").accessibilityHint("Put the next scene on air with the transition")
                    .accessibilityIdentifier("studio-take")
            }
        }
    }

    /// Record on the left, Go Live in the middle of the bar's width, Take and Cut on the right.
    /// The two sides take equal shares of the room, so Go Live is in the middle whenever both fit; in a narrow bar (an iPad in
    /// portrait with a panel open) it sits between them instead of lying over Record.
    var wideControls: some View {
        // The bar beside an open panel on an iPad in portrait is about 340 pt wide: Record, the Output chip with its word, Go Live
        // and Cut and Take do not fit in a row there. Each form is tried in turn and the first that fits the room is used, so the
        // bar is never wider than its room (it used to push the whole shell sideways).
        ViewThatFits(in: .horizontal) {
            wideControlsRow(compactChip: false)
            wideControlsRow(compactChip: true)
            compactControls
        }
    }

    func wideControlsRow(compactChip: Bool) -> some View {
        HStack(spacing: StudioTheme.s1) {
            HStack(spacing: StudioTheme.s1) { recordButton; qualityChip(compact: compactChip); Spacer(minLength: 0) }.frame(maxWidth: .infinity)
            goLive(wide: false).layoutPriority(1)
            HStack(spacing: 0) { Spacer(minLength: 0); takeCut }.frame(maxWidth: .infinity)
        }
        .padding(.horizontal, StudioTheme.s1)
    }

    var bottomArea: some View {
        VStack(spacing: StudioTheme.s1) { controls; sourceStrip }
            .padding(.bottom, StudioTheme.s1)
    }

    /// The one loud button: Go Live, Starting…, Reconnecting… or End stream. Teal at rest; red only while live.
    func goLive(wide: Bool, minWidth: CGFloat = StudioTheme.goLiveMinWidth) -> some View {
        let busy = streamBusy
        let title = tr(busy ?? (isLive ? "End stream" : "Go Live"))
        let locked = liveLocked && !isLive
        return Button {
            if isLive { confirmEnd = true }
            else if destinations.isEmpty { panel = .destinations; Task { await model.showMessage(tr("Add a destination first, then press Go Live."), kind: .hint) } }
            else { Task { await model.press("stream_start") } }
        } label: {
            HStack(spacing: StudioTheme.s1) { if locked { StudioLockMark() }; Text(title) }.frame(maxWidth: wide ? .infinity : nil)
        }
        .buttonStyle(StudioGoLiveButtonStyle(live: isLive, minWidth: minWidth)).disabled(busy == "Starting…")
        .keyboardShortcut("l", modifiers: [.command, .shift])
        .help(locked ? Self.lockedHelp : "").accessibilityHint(locked ? Self.lockedHelp : "")
        .accessibilityIdentifier("studio-go-live").accessibilityLabel(title)
    }
}

// MARK: - Outputs

/// One streaming destination as its row shows it (design/STUDIO-POLISH.md C18): whether Go Live includes it, its state in the
/// five shared words, and what its controls send.
public struct StudioDestinationRow: Identifiable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var kind: String
    /// idle, connecting, live, reconnecting or error.
    public var state: String
    public var selected: Bool
    public var message: String
    public var keySet: Bool
    public var kbps: Int, dropped: Int

    public init(_ d: JSONValue) {
        id = d["id"]?.string ?? ""; name = d["name"]?.string ?? id; kind = d["kind"]?.string ?? ""
        state = d["state"]?.string ?? "idle"; selected = d["selected"]?.bool ?? true
        message = d["message"]?.string ?? ""; keySet = d["keySet"]?.bool ?? true
        kbps = Int(d["kbps"]?.double ?? 0); dropped = Int(d["dropped"]?.double ?? 0)
    }

    /// The state in the words every platform uses: Ready, Starting…, On air, Reconnecting…, Problem (an English key).
    public var stateLabel: String {
        ["idle": "Ready", "connecting": "Starting…", "live": "On air", "reconnecting": "Reconnecting…", "error": "Problem"][state] ?? state
    }
    /// It is sending, or trying to: "Stop this one" shows and Remove waits.
    public var isLive: Bool { ["connecting", "live", "reconnecting"].contains(state) }
    public var canRemove: Bool { !isLive }

    /// What the "Include in Go Live" switch sends: the new selection as `stream_select {ids}`, or no ids when that is everything.
    public static func selectPress(_ id: String, on: Bool, among rows: [StudioDestinationRow]) -> (id: String, arg: [String: Any]) {
        let ids = rows.filter { $0.id == id ? on : $0.selected }.map(\.id)
        return ("stream_select", ids.count == rows.count ? [:] : ["ids": ids])
    }
    public var stopPress: (id: String, arg: [String: Any]) { ("stream_stop", ["id": id]) }
    public var removePress: (id: String, arg: [String: Any]) { ("stream_dest_remove", ["id": id]) }
}

extension StudioView {
    var destinationRows: [StudioDestinationRow] { destinations.map(StudioDestinationRow.init) }

    /// Where the show goes: the streaming destinations, a form to add one, recording, the device's other outputs, and the backup
    /// and network switches. Record and Go Live themselves are under the picture, once.
    @ViewBuilder var destinationsPanel: some View {
        StudioCard(tr("Streaming destinations")) {
            if destinations.isEmpty { Text(tr(streamItem?["keyStorage"]?.string == "session" ? "Add the address and key your service gives you. The key is kept only until SnapEye closes." : "Add the address and key your service gives you. The key stays in the system's keychain.")).studioHelper() }
            let rows = destinationRows
            ForEach(rows) { d in destinationRow(d, among: rows) }
            if streamItem?["selection"]?["pending"]?.bool == true {
                Text(tr("Your new choice applies from the next Go Live.")).studioHelper().accessibilityIdentifier("studio-selection-note")
            }
            if let n = streamItem?["notice"]?.string, !n.isEmpty { Text(tr(n)).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText).accessibilityIdentifier("studio-stream-notice") }
        }
        .confirmationDialog(trf("Remove \"%@\"? Its stream key is deleted.", removingDestination?.name ?? ""), isPresented: Binding(get: { removingDestination != nil }, set: { if !$0 { removingDestination = nil } }), titleVisibility: .visible) {
            Button("Remove", role: .destructive) {
                if let d = removingDestination { Task { await model.press(d.removePress.id, arg: d.removePress.arg) } }
                removingDestination = nil
            }
            Button("Cancel", role: .cancel) { removingDestination = nil }
        }
        DestinationForm(model: model)
        StudioCard(tr("Recording")) {
            StudioStatePill(tr(s.recording ? "Recording" : s.preparingRecording ? "Starting…" : "Not recording"), live: s.recording)
                .accessibilityIdentifier("studio-recording-state")
            Text("Record and Go Live are under the picture.").studioHelper()
            Button { showRecordings = true } label: { Label(tr("Studio recordings"), systemImage: "film.stack") }
                .buttonStyle(StudioButtonStyle(.secondary, wide: true)).accessibilityIdentifier("studio-outputs-recordings")
            if let qualityModel {
                Text(trf("Recorded and streamed at %@.", qualityModel.outputSummary)).studioHelper().accessibilityIdentifier("studio-recording-output")
                Button { showQuality = true } label: { Label(tr("Size, frame rate and quality"), systemImage: "slider.horizontal.3") }
                    .buttonStyle(StudioButtonStyle(.secondary, wide: true)).accessibilityIdentifier("studio-outputs-quality")
                StudioRecordingFilesToggle(model: qualityModel)
            }
        }
        if let outputsExtra { outputsExtra }
        StudioCard(tr("Backup and network")) {
            Toggle("Keep a copy on this device while streaming", isOn: Binding(get: { streamItem?["backup"]?["on"]?.bool ?? false }, set: { v in Task { await model.press("stream_backup", arg: ["on": v]) } }))
                .accessibilityIdentifier("studio-stream-backup")
            if model.state.ndiShown {
                Toggle("Send the picture to other apps on this network", isOn: Binding(get: { streamItem?["ndi"]?["on"]?.bool ?? false }, set: { v in Task { await model.press("stream_ndi", arg: ["on": v]) } }))
                    .accessibilityIdentifier("studio-stream-ndi")
                if let note = streamItem?["ndi"]?["note"]?.string, !note.isEmpty { Text(tr(note)).studioHelper() }
            }
        }
    }

    func destinationRow(_ d: StudioDestinationRow, among rows: [StudioDestinationRow]) -> some View {
        let tone: Color = d.state == "live" ? StudioTheme.liveText : d.state == "error" ? StudioTheme.liveText : d.state == "idle" ? StudioTheme.muted : StudioTheme.info
        return VStack(alignment: .leading, spacing: StudioTheme.s1) {
            HStack(spacing: StudioTheme.s1) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(d.name).font(StudioTheme.bodyStrong).lineLimit(1)
                    Text(d.kind.uppercased()).studioHelper()
                }
                Spacer(minLength: StudioTheme.s1)
                StudioStatePill(tr(d.stateLabel), live: d.state == "live", tone: tone).accessibilityIdentifier("studio-dest-state-" + d.id)
                StudioMoreMenu(label: trf("More for %@", d.name), id: "studio-dest-more-" + d.id, items: [
                    StudioMenuItem("Remove…", destructive: true, enabled: d.canRemove) { removingDestination = d },
                ])
            }
            Toggle("Include in Go Live", isOn: Binding(get: { d.selected }, set: { on in
                let p = StudioDestinationRow.selectPress(d.id, on: on, among: rows)
                Task { await model.press(p.id, arg: p.arg) }
            })).accessibilityIdentifier("studio-dest-include-" + d.id)
            if d.isLive {
                Button("Stop this one") { Task { await model.press(d.stopPress.id, arg: d.stopPress.arg) } }
                    .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-dest-stop-" + d.id)
            }
            if !d.message.isEmpty { Text(tr(d.message)).studioHelper() }
            if !d.keySet { Text("No key stored yet.").studioHelper() }
            if d.state == "live" { Text("\(d.kbps) kbps · \(d.dropped) dropped").font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted) }
        }
        .studioGroup()
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-dest-" + d.id)
    }

    // MARK: Settings

    /// Projects, how Studio works, and the plan.
    @ViewBuilder var settingsPanel: some View {
        projectsCard
        StudioCard(tr("Help")) {
            Text("Every panel explained, with worked examples and what to do when something is wrong.").studioHelper()
            Button { openGuide(.resume) } label: { Label("How Studio works", systemImage: "questionmark.circle") }
                .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-settings-how")
        }
        if let qualityCard { qualityCard }
        if let settingsExtra { StudioCard(tr("About")) { settingsExtra } }
        if plan != nil {
            StudioCard(tr("Studio plan")) {
                let locked = s.entitlement?.locked.isEmpty == false
                Text(locked ? Self.lockedHelp : StudioSupportNote.paidThings).studioHelper()
                Button { showPlan = true } label: {
                    HStack(spacing: StudioTheme.s1) {
                        if locked { StudioLockMark() }
                        Text(tr(locked ? "Free preview" : "Studio plan"))
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(StudioTheme.muted)
                    }
                }
                .buttonStyle(StudioButtonStyle(.secondary, wide: true)).accessibilityIdentifier("studio-plan-open")
            }
        }
    }
}

/// Add a destination. It starts by choosing a service (or Custom): a service fills the name, kind, address and the
/// recommended picture and sound settings, so only the key is left to paste. The key goes to the keychain and never comes
/// back. The services, addresses and their sources come from the engine's one shared table (`stream.presets`).
struct DestinationForm: View {
    @ObservedObject var model: StudioModel
    @State private var name = ""
    @State private var url = ""
    @State private var key = ""
    @State private var kind = "rtmp"
    @State private var chosen: String?
    @State private var region = ""

    private var presets: [JSONValue] { model.state.items("stream").first?.raw["presets"]?.array ?? [] }
    private var preset: JSONValue? { presets.first { $0["id"]?.string == chosen } }
    private var isService: Bool { !(preset?["sources"]?.array ?? []).isEmpty }
    private var regions: [JSONValue] { preset?["regions"]?.array ?? [] }

    /// The sentence for the person's language from a `{en, de, …, "pt-BR", "zh-Hans"}` object.
    static func localised(_ v: JSONValue?, languages: [String] = Locale.preferredLanguages) -> String {
        guard let o = v?.object else { return v?.string ?? "" }
        let tag = (languages.first ?? "en").replacingOccurrences(of: "_", with: "-").lowercased()
        let key = tag.hasPrefix("pt") ? "pt-BR" : tag.hasPrefix("zh") ? "zh-Hans" : String(tag.split(separator: "-").first ?? "en")
        return o[key]?.string ?? o["en"]?.string ?? ""
    }

    var body: some View {
        if presets.isEmpty || chosen != nil { form } else { picker }
    }

    private var picker: some View {
        StudioCard(tr("Add a destination")) {
            Text("Where do you want to stream?").studioHelper()
            ForEach(Array(presets.enumerated()), id: \.offset) { _, p in
                if !(p["sources"]?.array ?? []).isEmpty { pickButton(p) }
            }
            ForEach(Array(presets.enumerated()), id: \.offset) { _, p in
                if (p["sources"]?.array ?? []).isEmpty { pickButton(p) }
            }
        }
    }

    private func pickButton(_ p: JSONValue) -> some View {
        let id = p["id"]?.string ?? ""
        return Button {
            chosen = id; key = ""
            name = (p["sources"]?.array ?? []).isEmpty ? "" : (p["name"]?.string ?? "")
            kind = p["kind"]?.string ?? "rtmp"
            url = p["url"]?.string ?? ""
            region = p["regions"]?.array?.first?["id"]?.string ?? ""
        } label: {
            HStack { Text(p["name"]?.string ?? id); Spacer(minLength: 0); Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(StudioTheme.muted) }
        }
        .buttonStyle(StudioButtonStyle(.secondary, wide: true)).accessibilityIdentifier("studio-preset-" + id)
    }

    private var form: some View {
        StudioCard(isService ? (preset?["name"]?.string ?? "") : tr("Add a destination"),
                   trailing: Group { if !presets.isEmpty { Button("Back") { chosen = nil }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-preset-back") } }) {
            if let p = preset {
                Text(Self.localised(p["where_to_find"]) + ((p["url"]?.string ?? "").isEmpty && isService ? " " + Self.localised(model.state.items("stream").first?.raw["pasteAddress"]) : ""))
                    .studioHelper().accessibilityIdentifier("studio-preset-where")
            }
            if regions.count > 1 {
                Picker("Server", selection: $region) {
                    ForEach(Array(regions.enumerated()), id: \.offset) { _, r in Text(Self.localised(r["name"])).tag(r["id"]?.string ?? "") }
                }.accessibilityIdentifier("studio-preset-region")
                .onChange(of: region) { _, new in if let u = regions.first(where: { $0["id"]?.string == new })?["url"]?.string { url = u } }
            }
            TextField("Name", text: $name).studioField().accessibilityIdentifier("studio-dest-name")
            if !isService {
                Picker("Kind", selection: $kind) { Text("RTMP").tag("rtmp"); Text("SRT").tag("srt"); Text("WHIP").tag("whip") }
                    .pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("studio-dest-kind")
            }
            TextField("Address (rtmp://…)", text: $url).studioField().accessibilityIdentifier("studio-dest-url")
            SecureField("Key", text: $key).studioField().accessibilityIdentifier("studio-dest-key")
            // The one primary of this surface.
            Button("Save") {
                var arg: [String: Any] = ["name": name, "kind": kind, "url": url]
                if isService, let id = chosen { arg["preset"] = id; if !region.isEmpty { arg["region"] = region } }
                if !key.isEmpty { arg["key"] = key }
                Task { await model.press("stream_dest_save", arg: arg); if model.message == nil { name = ""; url = ""; key = ""; chosen = nil } }
            }.buttonStyle(StudioButtonStyle(.primary, wide: StudioTheme.touch)).disabled(name.isEmpty || url.isEmpty).accessibilityIdentifier("studio-dest-add")
        }
    }
}
