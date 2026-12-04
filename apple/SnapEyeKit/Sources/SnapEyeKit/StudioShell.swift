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
    case scenes, titles, audio, media, rundown, destinations
    public var id: String { rawValue }
    public var title: String {
        switch self {
        case .scenes: return "Scenes and layouts"
        case .titles: return "Titles and overlays"
        case .audio: return "Audio mixer"
        case .media: return "Media"
        case .rundown: return "Rundown"
        case .destinations: return "Destinations"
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
    var visiblePanels: [StudioPanel] { StudioPanel.allCases }

    /// The whole Studio: the picture fills the window; everything else floats over it, quiet and thin.
    var shell: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if isWide { wideShell } else { compactShell }
        }
        .background(Color.black)
        .accessibilityIdentifier("studio-root")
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
    var wideShell: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                topBar
                ZStack(alignment: .bottom) {
                    programPicture
                    bottomArea
                    if let p = panel {
                        HStack(spacing: 0) { Spacer(minLength: 0); panelView(p).frame(width: panelWidth) }
                            .transition(.move(edge: .trailing).combined(with: .opacity))
                    }
                }
                .animation(.easeOut(duration: 0.2), value: panel)
            }
            rail
        }
        .overlay(alignment: .top) { if let m = model.message { messageBar(m) } }
    }
    var panelWidth: CGFloat { 400 }

    // MARK: compact: iPhone
    var compactShell: some View {
        VStack(spacing: 8) {
            topBar
            programPicture.aspectRatio(16.0 / 9.0, contentMode: .fit).frame(maxWidth: .infinity)
            sourceStrip
            controls
            Spacer(minLength: 0)
            Button { panel = panel == nil ? .scenes : nil } label: { Label("Panels", systemImage: "ellipsis.circle") }
                .buttonStyle(.bordered).accessibilityIdentifier("studio-rail-more")
                .padding(.bottom, 8)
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

    // MARK: the picture
    var programPicture: some View {
        let image = previewMode ? pictures.preview : pictures.program
        return ZStack {
            Color.black
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFit() }
            else { Text("No picture yet").font(.callout).foregroundStyle(.white.opacity(0.55)) }
        }
        .overlay(alignment: .topLeading) {
            if previewMode { Text("PREVIEW").font(.caption2.weight(.bold)).padding(.horizontal, 6).padding(.vertical, 3)
                .background(SE.ok, in: Capsule()).foregroundStyle(.white).padding(10) }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(previewMode ? "Preview picture" : "Program picture")
        .accessibilityIdentifier(previewMode ? "studio-preview-picture" : "studio-program-picture")
    }

    // MARK: top bar
    @ViewBuilder var topBar: some View { if isWide { wideTopBar } else { compactTopBar } }

    var compactTopBar: some View {
        HStack(spacing: 8) {
            Menu {
                ForEach(s.scenes) { sc in Button(sc.name) { Task { await model.press("preview:" + sc.itemID) } } }
            } label: { Image(systemName: "video") }
                .menuStyle(.borderlessButton).fixedSize().accessibilityLabel("Source").accessibilityIdentifier("studio-source-picker")
            Picker("Output", selection: $outputMode) { ForEach(StudioOutputMode.allCases) { Text($0.rawValue).tag($0) } }
                .pickerStyle(.menu).labelsHidden().fixedSize().accessibilityIdentifier("studio-output-mode")
            Spacer(minLength: 4)
            if isLive { pill("LIVE", since: liveSince, color: SE.rec, id: "studio-pill-live") }
            if s.recording { pill("REC", since: recordingSince, color: SE.rec, id: "studio-pill-rec") }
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
            } label: { Label(previewScene?.name ?? onAirScene?.name ?? "Source", systemImage: "video") }
                .menuStyle(.borderlessButton).fixedSize().accessibilityIdentifier("studio-source-picker")
            Picker("Output", selection: $outputMode) { ForEach(StudioOutputMode.allCases) { Text($0.rawValue).tag($0) } }
                .pickerStyle(.segmented).fixedSize().labelsHidden().accessibilityIdentifier("studio-output-mode")
            Spacer(minLength: 4)
            if isLive { pill("LIVE", since: liveSince, color: SE.rec, id: "studio-pill-live") }
            if s.recording { pill("REC", since: recordingSince, color: SE.rec, id: "studio-pill-rec") }
            Toggle(isOn: $previewMode) { Label("Preview", systemImage: "eye") }
                .toggleStyle(.button).controlSize(.small).accessibilityIdentifier("studio-preview-mode")
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(.ultraThinMaterial)
        .environment(\.colorScheme, .dark)
    }

    func pill(_ text: String, since: Date?, color: Color, id: String) -> some View {
        TimelineView(.periodic(from: .now, by: 1)) { ctx in
            let secs = since.map { max(0, Int(ctx.date.timeIntervalSince($0))) } ?? 0
            HStack(spacing: 5) {
                Circle().fill(.white).frame(width: 6, height: 6)
                Text(text).font(.caption.weight(.bold))
                Text(String(format: "%d:%02d", secs / 60, secs % 60)).font(.caption.monospacedDigit())
            }
            .padding(.horizontal, 9).padding(.vertical, 4).background(color, in: Capsule()).foregroundStyle(.white)
        }
        .accessibilityIdentifier(id).accessibilityLabel(text == "LIVE" ? "Live" : "Recording")
    }

    // MARK: the rail
    var rail: some View {
        VStack(spacing: 4) {
            ForEach(visiblePanels) { p in
                Button { panel = panel == p ? nil : p } label: {
                    Image(systemName: p.symbol).font(.system(size: 17)).frame(width: 40, height: 40)
                        .background(panel == p ? AnyShapeStyle(SE.accent.opacity(0.9)) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: 10))
                        .foregroundStyle(panel == p ? .white : .white.opacity(0.85))
                }
                .buttonStyle(.plain).help(p.title).accessibilityLabel(p.title)
                .accessibilityAddTraits(panel == p ? .isSelected : [])
                .accessibilityIdentifier("studio-rail-" + p.rawValue)
            }
            Spacer()
        }
        .padding(.top, 8).padding(.horizontal, 8).frame(width: 56).frame(maxHeight: .infinity)
        .background(.ultraThinMaterial).environment(\.colorScheme, .dark)
    }

    // MARK: panels
    func panelView(_ p: StudioPanel) -> some View {
        VStack(spacing: 0) {
            HStack {
                Text(p.title).font(.headline)
                Spacer()
                Button { panel = nil } label: { Image(systemName: "xmark") }.buttonStyle(.plain)
                    .accessibilityLabel("Close panel").accessibilityIdentifier("studio-panel-close")
            }
            .padding(.horizontal, 16).padding(.vertical, 12)
            Divider()
            panelBody(p)
        }
        .background(.regularMaterial)
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-panel-" + p.rawValue)
    }

    @ViewBuilder func panelBody(_ p: StudioPanel) -> some View {
        ScrollView {
            VStack(spacing: 14) {
                switch p {
                case .scenes: scenes; cameraCard
                case .titles: titles; brandMarkCard
                case .audio: mixer
                case .media: mediaCard
                case .rundown: cues; autopilot
                case .destinations: destinationsPanel
                }
            }.padding(14)
        }
    }

    func messageBar(_ m: String) -> some View {
        Text(m).font(.footnote).foregroundStyle(.white).padding(.horizontal, 12).padding(.vertical, 8)
            .background(SE.rec.opacity(0.92), in: Capsule()).padding(.top, 52).frame(maxWidth: .infinity)
            .accessibilityIdentifier("studio-message")
    }

    // MARK: the strip of sources
    var sourceStrip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(Array(s.scenes.enumerated()), id: \.element.id) { index, sc in tile(sc, key: index < 9 ? "\(index + 1)" : nil) }
                Button { panel = .scenes } label: {
                    Image(systemName: "plus").frame(width: 64, height: 66).background(.white.opacity(0.1), in: RoundedRectangle(cornerRadius: 10))
                }.buttonStyle(.plain).foregroundStyle(.white).accessibilityLabel("Add a source").accessibilityIdentifier("studio-strip-add")
            }
            .padding(.horizontal, 12).padding(.vertical, 8)
        }
        .background(.ultraThinMaterial).environment(\.colorScheme, .dark)
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .padding(.horizontal, 12)
    }

    func tile(_ sc: StudioItem, key: String?) -> some View {
        let image = sc.program ? pictures.program : sc.preview ? pictures.preview : nil
        let tally: Color = sc.program ? SE.rec : sc.preview ? SE.ok : .white.opacity(0.18)
        return Button { Task { await model.press(previewMode || sc.program ? "preview:" + sc.itemID : "preview:" + sc.itemID); if !previewMode && !sc.program { await model.press("take") } } } label: {
            VStack(spacing: 3) {
                ZStack {
                    Color.black.opacity(0.55)
                    if let image { Image(decorative: image, scale: 1).resizable().scaledToFill() }
                    else { Image(systemName: "video").foregroundStyle(.white.opacity(0.5)) }
                }
                .frame(width: 96, height: 54).clipShape(RoundedRectangle(cornerRadius: 7))
                .overlay(RoundedRectangle(cornerRadius: 7).stroke(tally, lineWidth: sc.program || sc.preview ? 3 : 1))
                HStack(spacing: 4) {
                    if let key { Text(key).font(.caption2.monospaced()).padding(.horizontal, 3).background(.white.opacity(0.2), in: RoundedRectangle(cornerRadius: 3)) }
                    Text(sc.name).font(.caption).lineLimit(1)
                }.foregroundStyle(.white)
            }.frame(width: 96)
        }
        .buttonStyle(.plain)
        .help(key.map { "Press \($0) to switch" } ?? sc.name)
        .accessibilityLabel(sc.name).accessibilityValue(sc.program ? "on air" : sc.preview ? "preview" : "")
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
                if previewMode {
                    Button("Take") { Task { await model.press("take") } }.buttonStyle(.borderedProminent).tint(SE.accent)
                        .disabled(s.control("take")?.disabled ?? true).accessibilityIdentifier("studio-take")
                }
                Button("Cut") { Task { await model.press("cut") } }.buttonStyle(.bordered).tint(.white).accessibilityIdentifier("studio-cut")
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
    }

    var recordButton: some View {
        Button { Task { await model.press("record") } } label: {
            Label(s.recording ? "Stop" : s.preparingRecording ? "Starting…" : "Record", systemImage: s.recording ? "stop.circle.fill" : "record.circle")
                .font(.callout.weight(.semibold)).padding(.horizontal, 14).padding(.vertical, 10)
                .background(s.recording ? SE.rec : .white.opacity(0.14), in: Capsule()).foregroundStyle(.white)
        }
        .buttonStyle(.plain).accessibilityValue(s.recordingPhase).accessibilityIdentifier("studio-record")
    }

    var wideControls: some View {
        HStack(spacing: 12) {
            recordButton
            Spacer(minLength: 0)
            goLive
            Spacer(minLength: 0)
            if previewMode {
                Button("Take") { Task { await model.press("take") } }.buttonStyle(.borderedProminent).tint(SE.accent)
                    .disabled(s.control("take")?.disabled ?? true).accessibilityIdentifier("studio-take")
            }
            Button("Cut") { Task { await model.press("cut") } }.buttonStyle(.bordered).tint(.white).accessibilityIdentifier("studio-cut")
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
    }

    var bottomArea: some View {
        VStack(spacing: 6) { sourceStrip; controls }
            .padding(.bottom, 4)
    }

    /// The big button in the middle: Go Live, Starting…, Reconnecting… or End.
    var goLive: some View {
        let busy = streamBusy
        let title = busy ?? (isLive ? "End" : "Go Live")
        return Button {
            if isLive { confirmEnd = true }
            else if destinations.isEmpty { panel = .destinations; Task { await model.showMessage("Add a destination first, then press Go Live.") } }
            else { Task { await model.press("stream_start") } }
        } label: {
            Text(title).font(.title3.weight(.bold)).frame(minWidth: 150).padding(.vertical, 12).padding(.horizontal, 24)
                .background(isLive ? AnyShapeStyle(SE.rec) : AnyShapeStyle(SE.accentGradient), in: Capsule())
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
            if destinations.isEmpty { Text("Add the address and key your service gives you. The key stays in the system's keychain.").font(.footnote).foregroundStyle(SE.muted) }
            ForEach(Array(destinations.enumerated()), id: \.offset) { _, d in destinationRow(d) }
            if let n = streamItem?["notice"]?.string, !n.isEmpty { Text(n).font(.footnote).foregroundStyle(SE.rec).accessibilityIdentifier("studio-stream-notice") }
        }
        DestinationForm(model: model)
        if let outputsExtra { outputsExtra }
        SECard {
            Text("Also").font(.headline)
            Toggle("Keep a local copy while streaming", isOn: Binding(get: { streamItem?["backup"]?["on"]?.bool ?? false }, set: { v in Task { await model.press("stream_backup", arg: ["on": v]) } }))
                .accessibilityIdentifier("studio-stream-backup")
            Toggle("Send the picture out as NDI", isOn: Binding(get: { streamItem?["ndi"]?["on"]?.bool ?? false }, set: { v in Task { await model.press("stream_ndi", arg: ["on": v]) } }))
                .accessibilityIdentifier("studio-stream-ndi")
            if let note = streamItem?["ndi"]?["note"]?.string, !note.isEmpty { Text(note).font(.caption).foregroundStyle(SE.muted) }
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
                Text(["idle": "Ready", "connecting": "Starting…", "live": "Live", "reconnecting": "Reconnecting…", "error": "Problem"][state] ?? state)
                    .font(.caption.weight(.semibold)).foregroundStyle(color).accessibilityIdentifier("studio-dest-state-" + id)
                Button(state == "idle" || state == "error" ? "Start" : "Stop") {
                    Task { await model.press(state == "idle" || state == "error" ? "stream_start" : "stream_stop", arg: ["id": id]) }
                }.buttonStyle(.bordered).accessibilityIdentifier("studio-dest-toggle-" + id)
                Button(role: .destructive) { Task { await model.press("stream_dest_remove", arg: ["id": id]) } } label: { Image(systemName: "trash") }
                    .accessibilityLabel("Remove destination").accessibilityIdentifier("studio-dest-remove-" + id)
            }
            if let m = d["message"]?.string, !m.isEmpty { Text(m).font(.caption).foregroundStyle(SE.muted) }
            if d["keySet"]?.bool == false { Text("No key stored yet.").font(.caption).foregroundStyle(SE.muted) }
            if state == "live" { Text("\(Int(d["kbps"]?.double ?? 0)) kbps · \(Int(d["dropped"]?.double ?? 0)) dropped").font(.caption.monospacedDigit()).foregroundStyle(SE.muted) }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-dest-" + id)
    }
}

/// Add a destination: a name, the kind, the address and the key (the key goes to the keychain and never comes back).
struct DestinationForm: View {
    @ObservedObject var model: StudioModel
    @State private var name = ""
    @State private var url = ""
    @State private var key = ""
    @State private var kind = "rtmp"
    var body: some View {
        SECard {
            Text("Add a destination").font(.headline)
            TextField("Name", text: $name).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-dest-name")
            Picker("Kind", selection: $kind) { Text("RTMP").tag("rtmp"); Text("SRT").tag("srt"); Text("WHIP").tag("whip") }
                .pickerStyle(.segmented).accessibilityIdentifier("studio-dest-kind")
            TextField("Address (rtmp://…)", text: $url).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-dest-url")
            SecureField("Key", text: $key).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-dest-key")
            Button("Add destination") {
                var arg: [String: Any] = ["name": name, "kind": kind, "url": url]
                if !key.isEmpty { arg["key"] = key }
                Task { await model.press("stream_dest_save", arg: arg); if model.message == nil { name = ""; url = ""; key = "" } }
            }.buttonStyle(SEPrimaryButtonStyle()).disabled(name.isEmpty || url.isEmpty).accessibilityIdentifier("studio-dest-add")
        }
    }
}
