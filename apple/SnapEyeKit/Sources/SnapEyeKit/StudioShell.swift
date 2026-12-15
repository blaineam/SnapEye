import SwiftUI

/// How the Studio is laid out: `wide` (Mac window, iPad) has the icon rail and slide-over panels; `compact` (iPhone) has the
/// picture, the strip, Go Live and a sheet for the panels. Chosen from the platform and size, or forced (tests, screenshots).
public enum StudioLayout: Equatable, Sendable { case wide, compact }

/// What a Go Live press does. The pill and the button follow what the engine reports, whatever was chosen here.
public enum StudioOutputMode: String, CaseIterable, Identifiable, Sendable {
    case stream = "Stream", record = "Record", both = "Stream + Record"
    public var id: String { rawValue }
}

/// The rail's panels, in the order of design/STUDIO-UX.md. Only the ones the engine can drive today are offered.
public enum StudioPanel: String, CaseIterable, Identifiable, Sendable {
    case scenes, titles, audio, media, rundown, destinations, slides
    public var id: String { rawValue }
    public var title: String {
        switch self {
        case .scenes: return tr("Scenes and layouts")
        case .titles: return tr("Titles and overlays")
        case .audio: return tr("Audio mixer")
        case .media: return tr("Media")
        case .rundown: return tr("Rundown")
        case .destinations: return tr("Destinations")
        case .slides: return tr("Slides")
        }
    }
    /// The rail's label under the icon.
    public var short: String {
        switch self {
        case .scenes: return tr("Scenes")
        case .titles: return tr("Titles")
        case .audio: return tr("Audio")
        case .media: return tr("Media")
        case .rundown: return tr("Rundown")
        case .destinations: return tr("Outputs")
        case .slides: return tr("Slides")
        }
    }
    public var symbol: String {
        switch self {
        case .scenes: return "rectangle.3.group"
        case .titles: return "textformat"
        case .audio: return "slider.vertical.3"
        case .media: return "film.stack"
        case .rundown: return "list.number"
        case .destinations: return "dot.radiowaves.left.and.right"
        case .slides: return "play.rectangle.on.rectangle"
        }
    }
}

extension StudioView {
    var resolvedLayout: StudioLayout { layout ?? (wide ? .wide : .compact) }
    var isWide: Bool { resolvedLayout == .wide }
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
    /// Slides are offered only where the host has a deck model to drive.
    var visiblePanels: [StudioPanel] { StudioPanel.allCases.filter { $0 != .slides || slides != nil } }

    /// The whole Studio: the picture fills the window; everything else floats over it, quiet and thin.
    var shell: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if isWide { wideShell } else { compactShell }
        }
        .background(Color.black)
        .overlay { if wantsWelcome { welcome } }
        .confirmationDialog("Delete this scene?", isPresented: Binding(get: { deletingScene != nil }, set: { if !$0 { deletingScene = nil } }), titleVisibility: .visible) {
            Button("Delete scene", role: .destructive) { if let sc = deletingScene { deleteSceneNow(sc) }; deletingScene = nil }
            Button("Cancel", role: .cancel) { deletingScene = nil }
        } message: { Text((deletingScene?.name ?? "") + (sceneDeleteNote.isEmpty ? "" : "\n" + sceneDeleteNote)) }
        .background(Color.clear.accessibilityElement().accessibilityIdentifier("studio-root"))   // a background: an id on the container would override every child's id
        .confirmationDialog("End the show?", isPresented: $confirmEnd, titleVisibility: .visible) {
            Button("End the show", role: .destructive) { Task { await model.press("stream_stop") } }
            Button("Keep going", role: .cancel) {}
        } message: { Text("Every destination will stop. Recording is not affected.") }
        .onChange(of: s.recording) { _, on in recordingSince = on ? Date() : nil }
        .onChange(of: isLive) { _, on in liveSince = on ? Date() : nil }
        #if os(macOS)
        .onExitCommand { panel = nil }
        #endif
    }

    // MARK: wide: Mac window, iPad
    /// The picture is the window. The top bar, the rail, the panel, the controls and the strip float over it on materials.
    var wideShell: some View {
        ZStack {
            LinearGradient(colors: [Color(red: 0.07, green: 0.09, blue: 0.14), Color(red: 0.03, green: 0.04, blue: 0.07)], startPoint: .top, endPoint: .bottom).ignoresSafeArea()
            // The whole program, always: it sits between the bar and the controls (and beside an open panel), never under them,
            // so a strap or a logo at the edge of the picture is seen by the person running the show.
            programPicture(fill: false)
                .padding(.top, 62).padding(.bottom, 158).padding(.leading, SE.s1)
                .padding(.trailing, panel == nil ? railWidth + SE.s2 : railWidth + panelWidth + SE.s3)
            VStack(spacing: SE.s1) {
                topBar.padding(.horizontal, SE.s2).padding(.top, SE.s1)
                Spacer(minLength: 0)
                bottomArea.padding(.trailing, panel == nil ? railWidth + SE.s2 : railWidth + panelWidth + SE.s3)
            }
            HStack(alignment: .top, spacing: SE.s1) {
                Spacer(minLength: 0)
                if let p = panel {
                    // Always the height of the window (never the height of its content), so a tall panel scrolls from its top instead of being
                    // centred and cut off at both ends.
                    panelView(p).frame(width: panelWidth).frame(maxHeight: .infinity, alignment: .top)
                        .transition(.move(edge: .trailing).combined(with: .opacity))
                }
                rail
            }
            .padding(.top, 64).padding(.bottom, SE.s2).padding(.trailing, SE.s1)
        }
        .animation(.easeOut(duration: 0.2), value: panel)
        .overlay(alignment: .top) { if let m = model.message { messageBar(m) } }
    }
    var panelWidth: CGFloat { 392 }
    var railWidth: CGFloat { 72 }

    // MARK: compact: iPhone
    var compactShell: some View {
        GeometryReader { geo in compactColumn(tall: geo.size.height > geo.size.width * 1.4) }
    }

    func compactColumn(tall: Bool) -> some View {
        VStack(spacing: 8) {
            topBar
            // A tall phone has room for the next picture under the program (the lower third of the screen was empty); the two
            // share the height and shrink together. A short window or a landscape phone keeps the program alone.
            if tall && !previewMode {
                VStack(spacing: 8) { compactProgram; nextPicture }.frame(maxHeight: .infinity, alignment: .top).layoutPriority(1)
            } else { compactProgram }
            sourceStrip
            controls
            if !tall || previewMode { Spacer(minLength: 0) }
            compactRail
        }
        .padding(.horizontal, 10)
        .sheet(item: Binding(get: { panel }, set: { panel = $0 })) { p in
            NavigationStack {
                VStack(spacing: 0) {
                    Picker("Panel", selection: Binding(get: { p }, set: { panel = $0 })) {
                        ForEach(visiblePanels) { Text($0.title).tag($0) }
                    }.pickerStyle(.menu).padding(.horizontal)
                    panelBody(p)
                }
                .navigationTitle(p.title)
                #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
                #endif
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { panel = nil } } }
            }
        }
        .overlay(alignment: .top) { if let m = model.message { messageBar(m) } }
    }

    var compactProgram: some View {
        programPicture(fill: false).aspectRatio(16.0 / 9.0, contentMode: .fit).clipShape(RoundedRectangle(cornerRadius: SE.rSm, style: .continuous)).frame(maxWidth: .infinity)
    }

    /// The scene that Take or Cut would put on air, shown under the program on a tall phone.
    var nextPicture: some View {
        ZStack {
            Color.black
            if let image = pictures.preview { Image(decorative: image, scale: 1).resizable().scaledToFit() }
        }
        .aspectRatio(16.0 / 9.0, contentMode: .fit).frame(maxWidth: .infinity)
        .clipShape(RoundedRectangle(cornerRadius: SE.rSm, style: .continuous))
        .overlay(alignment: .topLeading) {
            Text("PREVIEW").font(.caption.weight(.bold)).padding(.horizontal, SE.s1).padding(.vertical, 4)
                .background(SE.ok, in: Capsule()).foregroundStyle(.white).padding(SE.s1)
        }
        .accessibilityElement(children: .ignore).accessibilityLabel("Preview picture").accessibilityIdentifier("studio-next-picture")
    }

    /// iPhone: the rail as a row of one-tap icons; each opens its panel as a sheet.
    var compactRail: some View {
        HStack(spacing: 0) {
            ForEach(visiblePanels) { p in
                Button { panel = p } label: {
                    VStack(spacing: 3) {
                        Image(systemName: p.symbol).font(.system(size: 18, weight: .medium)).frame(height: 22)
                        Text(p.short).font(.caption2).lineLimit(1).minimumScaleFactor(0.8)
                    }.frame(maxWidth: .infinity).frame(height: 48).contentShape(Rectangle())
                }
                .buttonStyle(.plain).foregroundStyle(.white.opacity(0.9)).accessibilityLabel(p.title)
                .accessibilityIdentifier("studio-rail-" + p.rawValue)
            }
        }
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: SE.rLg, style: .continuous))
        .environment(\.colorScheme, .dark).padding(.bottom, SE.s1)
    }

    // MARK: the picture
    func programPicture(fill: Bool) -> some View {
        let image = previewMode ? pictures.preview : pictures.program
        return ZStack {
            LinearGradient(colors: [Color(red: 0.07, green: 0.09, blue: 0.14), Color(red: 0.03, green: 0.04, blue: 0.07)], startPoint: .top, endPoint: .bottom)
            if let image {
                if fill { Color.clear.overlay(Image(decorative: image, scale: 1).resizable().scaledToFill()) }   // overlay: the picture never sizes the window
                else { Image(decorative: image, scale: 1).resizable().scaledToFit() }
            } else { Text("No picture yet").font(.callout).foregroundStyle(.white.opacity(0.55)) }
        }
        .clipped()
        .overlay(alignment: .topLeading) {
            if previewMode { Text("PREVIEW").font(.caption.weight(.bold)).padding(.horizontal, SE.s1).padding(.vertical, 4)
                .background(SE.ok, in: Capsule()).foregroundStyle(.white).padding(isWide ? EdgeInsets(top: SE.s1, leading: SE.s1, bottom: 0, trailing: 0) : EdgeInsets(top: SE.s1, leading: SE.s1, bottom: 0, trailing: 0)) }
        }
        .overlay(alignment: .bottom) { clipBanner.padding(.bottom, SE.s1) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(previewMode ? "Preview picture" : "Program picture")
        .accessibilityIdentifier(previewMode ? "studio-preview-picture" : "studio-program-picture")
    }

    /// The clip on the shown scene: Preparing… while it loads, or why it couldn't play. Never a silent black picture.
    @ViewBuilder var clipBanner: some View {
        let shown = previewMode ? previewScene : onAirScene
        if let sc = shown, let c = s.clips.first(where: { $0.sceneId == sc.itemID || $0.id == sc.itemID }) {
            if c.failed {
                clipProblem(c).frame(maxWidth: 420).accessibilityIdentifier("studio-program-clip-failed").padding(.horizontal, SE.s2)
            } else if c.preparing {
                HStack(spacing: 8) { ProgressView().controlSize(.small); Text("Preparing…").font(.callout.weight(.semibold)) }
                    .foregroundStyle(.white).padding(.horizontal, SE.s2).frame(height: 36)
                    .background(.ultraThinMaterial, in: Capsule()).environment(\.colorScheme, .dark)
                    .accessibilityElement(children: .combine).accessibilityLabel("Preparing the clip").accessibilityIdentifier("studio-program-clip-preparing")
            }
        }
    }

    // MARK: top bar
    @ViewBuilder var topBar: some View { if isWide { wideTopBar } else { compactTopBar } }

    var compactTopBar: some View {
        HStack(spacing: 8) {
            Menu {
                ForEach(s.scenes) { sc in Button(sc.name) { Task { await model.press("preview:" + sc.itemID) } } }
            } label: { Image(systemName: "video") }
                .menuStyle(.borderlessButton).fixedSize().accessibilityLabel("Source").accessibilityIdentifier("studio-source-picker")
            Picker("Output", selection: $outputMode) { ForEach(StudioOutputMode.allCases) { Text(tr($0.rawValue)).tag($0) } }
                .pickerStyle(.menu).labelsHidden().fixedSize().accessibilityIdentifier("studio-output-mode")
            Spacer(minLength: 4)
            pills
            Toggle(isOn: $previewMode) { Image(systemName: "eye") }
                .toggleStyle(.button).controlSize(.small).accessibilityLabel("Preview mode").accessibilityIdentifier("studio-preview-mode")
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
        .background(.ultraThinMaterial)
        .environment(\.colorScheme, .dark)
    }

    var wideTopBar: some View {
        HStack(spacing: 10) {
            Menu {
                ForEach(s.scenes) { sc in Button(sc.name) { Task { await model.press("preview:" + sc.itemID) } } }
            } label: { Label(previewScene?.name ?? onAirScene?.name ?? tr("Source"), systemImage: "video") }
                .menuStyle(.borderlessButton).fixedSize().accessibilityIdentifier("studio-source-picker")
            Picker("Output", selection: $outputMode) { ForEach(StudioOutputMode.allCases) { Text(tr($0.rawValue)).tag($0) } }
                .pickerStyle(.segmented).fixedSize().labelsHidden().accessibilityIdentifier("studio-output-mode")
            Spacer(minLength: SE.s1)
            pills
            Toggle(isOn: $previewMode) { Label("Preview Mode", systemImage: "eye") }
                .toggleStyle(.button).controlSize(.small).accessibilityIdentifier("studio-preview-mode")
        }
        .padding(.horizontal, SE.s2).padding(.vertical, SE.s1)
        .background(.ultraThinMaterial, in: Capsule())
        .environment(\.colorScheme, .dark)
    }

    /// LIVE and REC; the space is kept while idle so the bar does not jump when they appear.
    var pills: some View {
        HStack(spacing: 6) {
            if isLive { pill("LIVE", since: liveSince, color: SE.rec, id: "studio-pill-live") }
            if s.recording { pill("REC", since: recordingSince, color: SE.rec, id: "studio-pill-rec") }
        }
        .frame(minWidth: isWide ? 150 : 0, alignment: .trailing)
    }

    func pill(_ text: String, since: Date?, color: Color, id: String) -> some View {
        TimelineView(.periodic(from: .now, by: 1)) { ctx in
            let secs = since.map { max(0, Int(ctx.date.timeIntervalSince($0))) } ?? 0
            HStack(spacing: 5) {
                Circle().fill(.white).frame(width: 6, height: 6)
                Text(tr(text)).font(.caption.weight(.bold))
                Text(String(format: "%d:%02d", secs / 60, secs % 60)).font(.caption.monospacedDigit())
            }
            .padding(.horizontal, 9).padding(.vertical, 4).background(color, in: Capsule()).foregroundStyle(.white)
        }
        .accessibilityIdentifier(id).accessibilityLabel(tr(text == "LIVE" ? "Live" : "Recording"))
    }

    // MARK: the rail
    var rail: some View {
        VStack(spacing: 4) {
            ForEach(visiblePanels) { p in
                let on = panel == p
                Button { panel = on ? nil : p } label: {
                    VStack(spacing: 3) {
                        Image(systemName: p.symbol).font(.system(size: 18, weight: .medium)).frame(height: 22)
                        Text(p.short).font(.caption2.weight(on ? .semibold : .regular)).lineLimit(1).minimumScaleFactor(0.8)
                    }
                    .frame(width: 56, height: 52)
                    .background(on ? AnyShapeStyle(SE.accent) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: SE.rSm, style: .continuous))
                    .foregroundStyle(on ? .white : .white.opacity(0.88))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain).help(p.title).accessibilityLabel(p.title)
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityIdentifier("studio-rail-" + p.rawValue)
            }
        }
        .padding(.vertical, SE.s1).padding(.horizontal, 8).frame(width: railWidth)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: SE.rLg, style: .continuous))
        .environment(\.colorScheme, .dark)
        .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: panels
    func panelView(_ p: StudioPanel) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: SE.s1) {
                Image(systemName: p.symbol).foregroundStyle(SE.accent)
                Text(p.title).font(.headline).foregroundStyle(SE.text)
                Spacer()
                Button { panel = nil } label: { Image(systemName: "xmark.circle.fill").font(.title3).foregroundStyle(SE.muted) }.buttonStyle(.plain)
                    .accessibilityLabel("Close panel").accessibilityIdentifier("studio-panel-close")
            }
            .padding(.horizontal, SE.s2).frame(height: 48)
            .background(SE.surface)
            Divider().overlay(SE.line)
            panelBody(p)
        }
        .background(SE.bg)
        .clipShape(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous).stroke(SE.line))
        .shadow(color: .black.opacity(0.35), radius: 24, y: 8)
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-panel-" + p.rawValue)
    }

    @ViewBuilder func panelBody(_ p: StudioPanel) -> some View {
        ScrollView {
            VStack(spacing: 14) {
                switch p {
                case .scenes: scenes; cameraCard; PictureCard(model: model); sceneDeleteCard; projectsCard
                case .titles: titles; OverlaysCard(model: model, chooseImage: chooseLogo); brandMarkCard
                case .audio: mixer
                case .media: mediaCard
                case .rundown: cues; autopilot
                case .destinations: destinationsPanel
                case .slides: if let slides { SlidesPanel(model: slides) }
                }
            }.padding(SE.s2)
        }
        // One scroll view per panel: each panel opens at its own top, not at the offset the last (taller) panel was scrolled to.
        .id(p)
        .background(SE.bg)
    }

    func messageBar(_ m: String) -> some View {
        Text(m).font(.footnote).foregroundStyle(.white).padding(.horizontal, 12).padding(.vertical, 8)
            .background(SE.rec.opacity(0.92), in: Capsule()).padding(.top, 52).frame(maxWidth: .infinity)
            .accessibilityIdentifier("studio-message")
    }

    // MARK: the strip of sources
    var stripContent: some View {
        HStack(spacing: SE.s1) {
            ForEach(Array(s.stripScenes.enumerated()), id: \.element.id) { index, sc in tile(sc, key: index < 9 ? "\(index + 1)" : nil) }
            Button { panel = .scenes } label: {
                Image(systemName: "plus").font(.title3).frame(width: 56, height: 56).background(.white.opacity(0.12), in: RoundedRectangle(cornerRadius: SE.rSm, style: .continuous))
            }.buttonStyle(.plain).foregroundStyle(.white).help("Add a source").accessibilityLabel("Add a source").accessibilityIdentifier("studio-strip-add")
        }
        .padding(.horizontal, SE.s2).padding(.vertical, SE.s1)
    }

    var sourceStrip: some View {
        ViewThatFits(in: .horizontal) {
            stripContent
            ScrollView(.horizontal, showsIndicators: false) { stripContent }
        }
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: SE.rLg, style: .continuous))
        .environment(\.colorScheme, .dark)
        .padding(.horizontal, SE.s2)
    }

    /// A scene over a clip shows Preparing… or a warning on its tile.
    @ViewBuilder func tileClipBadge(_ sc: StudioItem) -> some View {
        if let c = s.clips.first(where: { $0.sceneId == sc.itemID || $0.id == sc.itemID }) {
            if c.failed {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.white).padding(6).background(SE.rec, in: Circle())
                    .accessibilityLabel("Couldn't play this clip").accessibilityIdentifier("studio-strip-failed-" + sc.itemID)
            } else if c.preparing {
                ProgressView().controlSize(.small).padding(6).background(.ultraThinMaterial, in: Circle())
                    .accessibilityLabel("Preparing").accessibilityIdentifier("studio-strip-preparing-" + sc.itemID)
            }
        }
    }

    func tile(_ sc: StudioItem, key: String?) -> some View {
        let image = pictures.thumbs[sc.itemID] ?? (sc.program ? pictures.program : sc.preview ? pictures.preview : nil)
        let tally: Color = sc.program ? SE.rec : sc.preview ? SE.ok : .white.opacity(0.2)
        return Button { Task { await model.press("preview:" + sc.itemID); if !previewMode && !sc.program { await model.press("take") } } } label: {
            VStack(spacing: 4) {
                ZStack {
                    Color.black.opacity(0.55)
                    if let image { Image(decorative: image, scale: 1).resizable().scaledToFill() }
                    else { Image(systemName: "video").foregroundStyle(.white.opacity(0.5)) }
                }
                .frame(width: 96, height: 54).clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(tally, lineWidth: sc.program || sc.preview ? 3 : 1))
                .overlay { tileClipBadge(sc) }
                .overlay(alignment: .topLeading) {
                    if sc.itemID.hasPrefix("demo-") && !SampleMarks.hidden() {
                        Text("SAMPLE").font(.system(size: 8, weight: .bold)).padding(.horizontal, 4).padding(.vertical, 1)
                            .background(.black.opacity(0.65), in: Capsule()).foregroundStyle(.white).padding(3)
                            .accessibilityHidden(true)      // the tile's own value says "sample"; a child id would be hidden by the button's anyway
                    }
                }
                HStack(spacing: 4) {
                    if let key { Text(key).font(.caption2.monospaced()).padding(.horizontal, 4).background(.white.opacity(0.2), in: RoundedRectangle(cornerRadius: 4)) }
                    Text(sc.name).font(.caption).lineLimit(1)
                }.foregroundStyle(.white)
            }.frame(width: 96)
        }
        .buttonStyle(.plain)
        .contextMenu { Button("Delete scene", role: .destructive) { askDelete(scene: sc) } }
        .help(key.map { trf("Press %@ to switch", $0) } ?? sc.name)
        .accessibilityLabel(sc.itemID.hasPrefix("demo-") ? sc.name + ", " + tr("SAMPLE").lowercased() : sc.name).accessibilityValue(sc.program ? tr("on air") : sc.preview ? tr("preview") : "")
        .accessibilityIdentifier("studio-strip-" + sc.itemID)
    }

    // MARK: Record, Go Live, and the rest
    @ViewBuilder var controls: some View { if isWide { wideControls } else { compactControls } }

    var compactControls: some View {
        VStack(spacing: 10) {
            goLive.frame(maxWidth: .infinity)
            HStack(spacing: 10) {
                recordButton
                Spacer(minLength: 0)
                takeCut
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
    }

    var recordButton: some View {
        let label = stopping ? "Stopping…" : s.recording ? "Stop" : s.preparingRecording ? "Starting…" : "Record"
        return Button {
            if s.recording {
                stopping = true
                // "Stopping…" never outlasts the engine: after 30 s the button shows what the engine says.
                Task { try? await Task.sleep(for: .seconds(30)); stopping = false }
            }
            Task { await model.press("record") }
        } label: {
            Label(tr(label), systemImage: recordLocked ? "lock.fill" : s.recording || stopping ? "stop.circle.fill" : "record.circle")
                .font(.callout.weight(.semibold)).padding(.horizontal, SE.s2).frame(height: 40)
                .background(s.recording || stopping ? AnyShapeStyle(SE.rec) : AnyShapeStyle(.ultraThinMaterial), in: Capsule()).foregroundStyle(.white)
                .opacity(stopping ? 0.8 : 1)
                .environment(\.colorScheme, .dark)
        }
        .buttonStyle(.plain).disabled(stopping)
        .accessibilityValue(stopping ? "stopping" : s.recordingPhase).accessibilityIdentifier("studio-record")
        .onChange(of: s.recordingPhase) { _, p in if p == "idle" { stopping = false } }
        .onChange(of: s.recording) { _, r in if !r { stopping = false } }
        .onChange(of: model.message) { _, m in if m != nil { stopping = false } }
    }

    /// Cut and Take as one group, right-aligned: Take only when there is a preview to take.
    var takeCut: some View {
        HStack(spacing: 0) {
            Button("Cut") { Task { await model.press("cut") } }.accessibilityIdentifier("studio-cut")
                .padding(.horizontal, 14).frame(minWidth: 64).frame(height: 40).contentShape(Rectangle())
            if previewMode {
                Divider().frame(height: 20).overlay(.white.opacity(0.3))
                Button("Take") { Task { await model.press("take") } }.disabled(s.control("take")?.disabled ?? true).accessibilityIdentifier("studio-take")
                    .padding(.horizontal, 14).frame(minWidth: 64).frame(height: 40).contentShape(Rectangle())
            }
        }
        .buttonStyle(.plain).font(.callout.weight(.semibold)).foregroundStyle(.white)
        .background(.ultraThinMaterial, in: Capsule()).environment(\.colorScheme, .dark)
    }

    var wideControls: some View {
        HStack(spacing: SE.s2) {
            recordButton
            Spacer(minLength: 0)
            goLive
            Spacer(minLength: 0)
            takeCut
        }
        .padding(.horizontal, SE.s2)
    }

    var bottomArea: some View {
        VStack(spacing: SE.s1) { controls; sourceStrip }
            .padding(.bottom, SE.s1)
    }

    /// The button in the middle: Go Live, Starting…, Reconnecting… or End. Teal at rest; red only while live.
    var goLive: some View {
        let busy = streamBusy
        let title = tr(busy ?? (isLive ? "End" : "Go Live"))
        return Button {
            if isLive { confirmEnd = true }
            else if destinations.isEmpty { panel = .destinations; Task { await model.showMessage(tr("Add a destination first, then press Go Live.")) } }
            else { Task { await model.press("stream_start") } }
        } label: {
            HStack(spacing: 6) { if liveLocked && !isLive { StudioLockMark() }; Text(title) }.font(.headline).lineLimit(1).minimumScaleFactor(0.8).frame(minWidth: 128).frame(height: 40).padding(.horizontal, SE.s2)
                .background(isLive ? AnyShapeStyle(SE.rec) : AnyShapeStyle(SE.goLiveGradient), in: Capsule())
                .overlay(Capsule().stroke(.white.opacity(0.25)))
                .foregroundStyle(.white).opacity(busy == nil ? 1 : 0.8)
        }
        .buttonStyle(.plain).disabled(busy == "Starting…")
        .keyboardShortcut("l", modifiers: [.command, .shift])
        .accessibilityIdentifier("studio-go-live").accessibilityLabel(title)
    }
}

// MARK: - Destinations

extension StudioView {
    /// Where the show goes: each destination with its state, a form to add one, the local backup and NDI out.
    @ViewBuilder var destinationsPanel: some View {
        SECard {
            Text("Destinations").font(.headline)
            if destinations.isEmpty { Text(tr(streamItem?["keyStorage"]?.string == "session" ? "Add the address and key your service gives you. The key is kept only until SnapEye closes." : "Add the address and key your service gives you. The key stays in the system's keychain.")).font(.footnote).foregroundStyle(SE.muted) }
            ForEach(Array(destinations.enumerated()), id: \.offset) { _, d in destinationRow(d) }
            if streamItem?["selection"]?["pending"]?.bool == true {
                Text(tr("Your new choice applies from the next Go Live.")).font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("studio-selection-note")
            } else if streamItem?["selection"]?["limited"]?.bool == true {
                HStack {
                    Text(tr("Go Live sends to the chosen places only.")).font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("studio-selection-note")
                    Spacer()
                    Button(tr("Use all of them")) { Task { await model.press("stream_select", arg: [:]) } }
                        .buttonStyle(.bordered).accessibilityIdentifier("studio-select-all")
                }
            }
            if let n = streamItem?["notice"]?.string, !n.isEmpty { Text(tr(n)).font(.footnote).foregroundStyle(SE.rec).accessibilityIdentifier("studio-stream-notice") }
        }
        DestinationForm(model: model)
        if let outputsExtra { outputsExtra }
        SECard {
            Text("Also").font(.headline)
            Toggle("Keep a local copy while streaming", isOn: Binding(get: { streamItem?["backup"]?["on"]?.bool ?? false }, set: { v in Task { await model.press("stream_backup", arg: ["on": v]) } }))
                .accessibilityIdentifier("studio-stream-backup")
            if model.state.ndiShown {
                Toggle("Send the picture out as NDI", isOn: Binding(get: { streamItem?["ndi"]?["on"]?.bool ?? false }, set: { v in Task { await model.press("stream_ndi", arg: ["on": v]) } }))
                    .accessibilityIdentifier("studio-stream-ndi")
                if let note = streamItem?["ndi"]?["note"]?.string, !note.isEmpty { Text(tr(note)).font(.caption).foregroundStyle(SE.muted) }
            }
        }
    }

    func destinationRow(_ d: JSONValue) -> some View {
        let id = d["id"]?.string ?? "", state = d["state"]?.string ?? "idle"
        let color: Color = state == "live" ? SE.ok : state == "error" ? SE.rec : state == "idle" ? SE.muted : SE.accent
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Circle().fill(color).frame(width: 9, height: 9)
                Text(d["name"]?.string ?? id).font(.subheadline.weight(.semibold))
                Text((d["kind"]?.string ?? "").uppercased()).font(.caption2).foregroundStyle(SE.muted)
                Spacer()
                if d["selected"]?.bool == false { Text(tr("Not chosen")).font(.caption).foregroundStyle(SE.muted) }
                Text(tr(["idle": "Ready", "connecting": "Starting…", "live": "Live", "reconnecting": "Reconnecting…", "error": "Problem"][state] ?? state))
                    .font(.caption.weight(.semibold)).foregroundStyle(color).accessibilityIdentifier("studio-dest-state-" + id)
                Button(tr(state == "idle" || state == "error" ? "Start" : "Stop")) {
                    Task { await model.press(state == "idle" || state == "error" ? "stream_start" : "stream_stop", arg: ["id": id]) }
                }.buttonStyle(.bordered).accessibilityIdentifier("studio-dest-toggle-" + id)
                Button(role: .destructive) { Task { await model.press("stream_dest_remove", arg: ["id": id]) } } label: { Image(systemName: "trash") }
                    .accessibilityLabel("Remove destination").accessibilityIdentifier("studio-dest-remove-" + id)
            }
            if let m = d["message"]?.string, !m.isEmpty { Text(tr(m)).font(.caption).foregroundStyle(SE.muted) }
            if d["keySet"]?.bool == false { Text("No key stored yet.").font(.caption).foregroundStyle(SE.muted) }
            if state == "live" { Text("\(Int(d["kbps"]?.double ?? 0)) kbps · \(Int(d["dropped"]?.double ?? 0)) dropped").font(.caption.monospacedDigit()).foregroundStyle(SE.muted) }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-dest-" + id)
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
        SECard {
            if presets.isEmpty || chosen != nil { form } else { picker }
        }
    }

    private var picker: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Where do you want to stream?").font(.headline)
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
        } label: { Text(p["name"]?.string ?? id).frame(maxWidth: .infinity, alignment: .leading) }
            .buttonStyle(.bordered).accessibilityIdentifier("studio-preset-" + id)
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(isService ? (preset?["name"]?.string ?? "") : tr("Add a destination")).font(.headline)
                Spacer()
                if !presets.isEmpty { Button("Back") { chosen = nil }.buttonStyle(.borderless).accessibilityIdentifier("studio-preset-back") }
            }
            if let p = preset {
                Text(Self.localised(p["where_to_find"]) + ((p["url"]?.string ?? "").isEmpty && isService ? " " + Self.localised(model.state.items("stream").first?.raw["pasteAddress"]) : ""))
                    .font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("studio-preset-where")
            }
            if regions.count > 1 {
                Picker("Server", selection: $region) {
                    ForEach(Array(regions.enumerated()), id: \.offset) { _, r in Text(Self.localised(r["name"])).tag(r["id"]?.string ?? "") }
                }.accessibilityIdentifier("studio-preset-region")
                .onChange(of: region) { _, new in if let u = regions.first(where: { $0["id"]?.string == new })?["url"]?.string { url = u } }
            }
            TextField("Name", text: $name).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-dest-name")
            if !isService {
                Picker("Kind", selection: $kind) { Text("RTMP").tag("rtmp"); Text("SRT").tag("srt"); Text("WHIP").tag("whip") }
                    .pickerStyle(.segmented).accessibilityIdentifier("studio-dest-kind")
            }
            TextField("Address (rtmp://…)", text: $url).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-dest-url")
            SecureField("Key", text: $key).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-dest-key")
            Button("Add destination") {
                var arg: [String: Any] = ["name": name, "kind": kind, "url": url]
                if isService, let id = chosen { arg["preset"] = id; if !region.isEmpty { arg["region"] = region } }
                if !key.isEmpty { arg["key"] = key }
                Task { await model.press("stream_dest_save", arg: arg); if model.message == nil { name = ""; url = ""; key = ""; chosen = nil } }
            }.buttonStyle(SEPrimaryButtonStyle()).disabled(name.isEmpty || url.isEmpty).accessibilityIdentifier("studio-dest-add")
        }
    }
}
