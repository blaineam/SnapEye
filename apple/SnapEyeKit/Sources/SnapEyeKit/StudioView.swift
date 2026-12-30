import SwiftUI
import ImageIO

/// The pictures the engine is drawing, supplied by the host (the app reads them from the engine's C interface).
public struct StudioPictures {
    public var program: CGImage?
    public var preview: CGImage?
    /// Small pictures of each source or scene by id, for the strip's tiles (the engine's thumbnails; see STUDIO-PROTOCOL).
    public var thumbs: [String: CGImage]
    public init(program: CGImage? = nil, preview: CGImage? = nil, thumbs: [String: CGImage] = [:]) { self.program = program; self.preview = preview; self.thumbs = thumbs }
}

/// A local camera the host can offer as a Studio source.
public struct StudioCamera: Identifiable, Equatable {
    public var id: String
    public var name: String
    public var on: Bool
    /// Why this camera gives no picture right now (switched on but paused or waiting, or could not be switched on), in words
    /// on its switch, its scene's tile and the big picture. Nil: it is live, or simply off.
    public var hold: CameraHold?
    /// The engine's source id, which is also its scene's id (the same as `id` unless the host says otherwise).
    public var sourceID: String
    public init(id: String, name: String, on: Bool = false, hold: CameraHold? = nil, sourceID: String? = nil) {
        self.id = id; self.name = name; self.on = on; self.hold = hold; self.sourceID = sourceID ?? id
    }
}

/// "Light setup" Studio: scenes and transitions, program and preview pictures, mixer with clean-up, record,
/// steps, autopilot, titles. Shared by the iPad/iPhone app and the Mac app; it only speaks the JSON protocol
/// through `StudioModel`.
public struct StudioView: View {
    @ObservedObject var model: StudioModel
    var pictures: StudioPictures
    var cameras: [StudioCamera]
    var onToggleCamera: ((StudioCamera) -> Void)?
    var mediaImport: AnyView?
    var chooseLogo: (() async -> URL?)?
    var outputsExtra: AnyView?
    var audioInputs: (any StudioAudioInputHost)?
    /// Removes the sample production (items whose id starts `demo-`); nil where a host has no samples.
    var clearSamples: (() -> Void)?
    var editingTitle: String?
    /// Loads the sample production (first run's "Load the sample project"); nil where a host has none, which also hides the welcome.
    var loadSamples: (() -> Void)?
    /// A project was opened or a blank one begun: the engine started over, so the host puts its live sources back.
    var projectChanged: (() -> Void)?
    /// The deck the Slides panel drives; nil where a host has none (the rail then has no Slides button).
    var slides: PresentationModel?
    /// Opens a deck for the Slides panel (the Mac's file chooser); nil where slides are opened elsewhere in the app.
    var openSlides: (() -> Void)?
    /// The host's own slide controls under the Slides panel's (the iPhone's AirPlay choice, deck name, full screen, presenter view).
    var slidesAccessory: AnyView?
    /// The host's About, in the Settings panel (the phone and iPad have no title bar to carry it).
    var settingsExtra: AnyView?
    /// The quality setting's cards (the iPhone app), in the Settings panel.
    var qualityCard: AnyView?
    /// The quality setting's model (the iPhone app): the chip beside Record and Go Live and the sheet it opens.
    var qualityModel: CameraQualityModel?
    @State var showQuality = false
    /// The recording that just ended ("Recording saved"), the list of all of them, and the one being watched.
    @State var savedRecording: StudioRecordingEntry?
    /// The "this is heavy" notice shown before a recording starts, and the notice already answered with "Record anyway" this session.
    @State var heavyNotice: String?
    @State var heavyAcknowledged: String?
    @State var showRecordings = false
    @State var watching: StudioRecordingEntry?
    @State var lastRecordingSeq = 0
    /// A panel the host asks to open (the app's Present command); cleared once it is open.
    var panelRequest: Binding<StudioPanel?>?
    @State var projectName = ""
    @State var renamingProject: StudioProjects.Saved?
    @State var renameText = ""
    @State var deletingProject: StudioProjects.Saved?
    @State var confirmNewProject = false
    @State var showHow = false
    @State var deletingScene: StudioItem?
    @State var removingDestination: StudioDestinationRow?
    /// The video the person asked to remove, waiting for their answer.
    @State var removingMedia: MediaRemoveRequest?
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    var wide: Bool { sizeClass == .regular }
    /// A phone on its side (never an iPad): the Studio has its own landscape layout (design/STUDIO-PHONE-PANELS.md 4).
    var phoneLandscape: Bool { verticalSizeClass == .compact }
    #else
    var wide: Bool { true }
    var phoneLandscape: Bool { false }
    #endif
    @State var panel: StudioPanel?
    /// Preview first: tiles pick the next scene and Take puts it on air.
    @State var previewMode = false
    @State var confirmEnd = false
    @State var recordingSince: Date?
    @State var liveSince: Date?
    var layout: StudioLayout?
    /// Stop was pressed and the engine has not finished its files yet (it reports no phase for that, so the view tracks it).
    @State var stopping = false
    /// The title or overlay being edited: its options are in the Titles panel and its canvas lies on the program picture (every
    /// layout). Nil while no editor is open.
    @State var titleSession: TitleEditSession?
    /// Where the app's other places are (the landscape rail's "Go to" menu); empty where the host has none (Mac, iPad).
    var hostMenu: [StudioMenuItem]
    /// The phone's floating panel (design/STUDIO-PHONE-PANELS.md): its content's height, whether it was expanded, what it covers
    /// completely (hidden from accessibility while covered) and the height the keyboard leaves.
    @State var phonePanelContent: CGFloat = 0
    @State var phonePanelExpanded = false
    @State var phoneCovered: Set<String> = []
    @State var phoneVisibleHeight: CGFloat = 0
    /// On its side: the open panel's least width, where its content is wider than 248 (a title's row of buttons); 0 otherwise.
    @State var phonePanelMinWidth: CGFloat = 0
    @Environment(\.accessibilityReduceMotion) var reduceMotion
    @Environment(\.dynamicTypeSize) var typeSize

    public init(model: StudioModel, pictures: StudioPictures = StudioPictures(), cameras: [StudioCamera] = [], onToggleCamera: ((StudioCamera) -> Void)? = nil, mediaImport: AnyView? = nil, chooseLogo: (() async -> URL?)? = nil, layout: StudioLayout? = nil, initialPanel: StudioPanel? = nil, outputsExtra: AnyView? = nil, audioInputs: (any StudioAudioInputHost)? = nil, clearSamples: (() -> Void)? = nil, previewMode: Bool = false, editingTitle: String? = nil, loadSamples: (() -> Void)? = nil, projectChanged: (() -> Void)? = nil, slides: PresentationModel? = nil, openSlides: (() -> Void)? = nil, hostMenu: [StudioMenuItem] = [], slidesAccessory: AnyView? = nil, settingsExtra: AnyView? = nil, panelRequest: Binding<StudioPanel?>? = nil, qualityCard: AnyView? = nil, qualityModel: CameraQualityModel? = nil) {
        self.slidesAccessory = slidesAccessory; self.settingsExtra = settingsExtra; self.panelRequest = panelRequest; self.qualityCard = qualityCard; self.qualityModel = qualityModel
        self.slides = slides; self.openSlides = openSlides; self.hostMenu = hostMenu
        self.loadSamples = loadSamples; self.projectChanged = projectChanged
        self.editingTitle = editingTitle
        _previewMode = State(initialValue: previewMode)
        self.clearSamples = clearSamples
        self.audioInputs = audioInputs
        self.outputsExtra = outputsExtra
        self.layout = layout
        _panel = State(initialValue: initialPanel)
        self.chooseLogo = chooseLogo
        self.model = model; self.pictures = pictures; self.cameras = cameras; self.onToggleCamera = onToggleCamera; self.mediaImport = mediaImport
    }

    var s: StudioState { model.state }
    @Environment(\.studioPlan) var plan
    @State var showPlan = false
    /// Record is drawn with a lock while the plan is missing (and nothing is recording or starting): pressing it opens the paywall.
    var recordLocked: Bool { s.entitlement?.isLocked("recording") == true && !s.recording && !s.preparingRecording }
    var liveLocked: Bool { s.entitlement?.isLocked("live") == true }
    public var body: some View {
        shell.modifier(StudioPlanPresenter(model: model, showPlan: $showPlan)).modifier(StudioPlanOfferHost())
            .onChange(of: panelRequest?.wrappedValue, initial: true) { _, p in
                if let p, visiblePanels.contains(p) { panel = p }
                if p != nil { panelRequest?.wrappedValue = nil }
            }
    }

    // MARK: scenes
    /// The layout the scene on air uses now, when the engine says (`preview.layout.current`, or a layout item's `active`).
    var currentLayout: String? {
        s.preview["layout"]?["current"]?.string ?? s.items("layout").first { $0.raw["active"]?.bool == true }?.itemID
    }

    /// Which of the three set-up layouts is on air (a built-in, or the project's own copy that carries the person's changes).
    var currentLayoutKind: StudioLayoutKind? {
        guard let id = currentLayout else { return nil }
        let item = s.items("layout").first { $0.itemID == id }
        return StudioLayoutKind.of(id: id, name: item?.raw["name"]?.string, custom: item?.raw["custom"]?.bool ?? false)
    }
    /// The scene on air's own copy of a layout kind, once the person has changed it there: tapping the layout again brings that
    /// back. Another scene's copy is never used (its changes belong to that scene).
    func customLayoutID(_ kind: StudioLayoutKind) -> String? {
        guard let scene = s.programScene else { return nil }
        return s.items("layout").first { ($0.raw["custom"]?.bool ?? false) && $0.raw["name"]?.string == kind.customName(scene: scene) }?.itemID
    }

    var scenes: some View {
        VStack(spacing: StudioTheme.s2) {
            if let clearSamples, !SampleMarks.hidden(), s.scenes.contains(where: { DemoStudioManifest.isSample($0.itemID) }) {
                StudioCard(tr("Sample studio")) {
                    Text("These scenes, graphics and sounds are samples so you can look around. Nothing of yours is changed.").studioHelper()
                    Button("Clear samples") { clearSamples() }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-clear-samples")
                }
            }
            StudioCard(tr("Layout")) {
                Text("How the sources sit on screen. The sources themselves are in the strip below the picture.").studioHelper()
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: StudioTheme.s1, alignment: .top)], spacing: StudioTheme.s1) {
                    ForEach(StudioLayoutChoice.all) { c in
                        let on = c.kind != nil ? currentLayoutKind == c.kind : currentLayout == c.id
                        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
                        Button { Task { await model.press("layout:" + (c.kind.flatMap(customLayoutID) ?? c.id)) } } label: {
                            VStack(spacing: StudioTheme.s0 + 2) {
                                c.icon.frame(height: 44).frame(maxWidth: .infinity)
                                    .background(on ? StudioTheme.accentSoft : StudioTheme.surface2, in: shape)
                                    .overlay(shape.strokeBorder(on ? StudioTheme.accent : StudioTheme.line, lineWidth: 1))
                                // The name wraps to a second line: "Picture in pict…" was cut at the narrowest phone, and in German and at large text.
                                Text(tr(c.name)).font(StudioTheme.helper).foregroundStyle(on ? StudioTheme.accent : StudioTheme.text)
                                    .multilineTextAlignment(.center).lineLimit(3).fixedSize(horizontal: false, vertical: true)
                            }
                        }.buttonStyle(.plain).help(tr(c.name)).accessibilityLabel(tr(c.name)).accessibilityAddTraits(on ? .isSelected : [])
                            .accessibilityIdentifier("studio-layout-" + c.id)
                    }
                }
            }
            StudioLayoutSetupCard(model: model)
            StudioCard(tr("Transition")) {
                if let t = s.option("transition") {
                    Text("Take with").studioHelper()
                    // Names wrap instead of ending in "…" ("Dip to bl…" in a segmented control on a phone).
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 96), spacing: StudioTheme.s1, alignment: .top)], spacing: StudioTheme.s1) {
                        ForEach(t.choices ?? [], id: \.first) { c in
                            let value = c.first ?? ""
                            Button { Task { await model.set("transition", value) } } label: { StudioChoiceChip(title: tr(c.last ?? ""), selected: t.text == value) }
                                .buttonStyle(.plain).accessibilityLabel(tr(c.last ?? "")).accessibilityAddTraits(t.text == value ? .isSelected : [])
                                .accessibilityIdentifier("studio-transition-" + value)
                        }
                    }.accessibilityElement(children: .contain).accessibilityIdentifier("studio-transition")
                }
                // The length only means something for a transition that takes time.
                if let d = s.option("duration_ms"), s.option("transition")?.text != "cut" {
                    slider(d, id: "studio-duration", title: tr("Transition length"), format: { String(format: "%.1f s", $0 / 1000) })
                }
            }
            StudioCard(tr("Switching help")) {
                if let a = s.control("auto") {
                    Toggle("Auto-director", isOn: Binding(get: { a.active }, set: { _ in Task { await model.press("auto") } }))
                        .accessibilityIdentifier("studio-auto")
                    Text("Cuts between sources for you, by who is speaking.").studioHelper()
                }
                let standby = s.control("standby")?.active ?? false
                Button(tr(standby ? "Back from standby" : "Standby")) { Task { await model.press("standby") } }
                    .buttonStyle(StudioButtonStyle(.secondary, selected: standby)).accessibilityIdentifier("studio-standby")
            }
        }
    }

    // MARK: cameras
    @ViewBuilder var cameraCard: some View {
        if !cameras.isEmpty {
            StudioCard(tr("Add a camera")) {
                ForEach(cameras) { cam in
                    Toggle(cam.name, isOn: Binding(get: { cam.on }, set: { _ in onToggleCamera?(cam) }))
                        .accessibilityIdentifier("studio-camera-" + cam.id)
                    if let hold = cam.hold { CameraHoldNote(hold: hold).accessibilityIdentifier("studio-camera-note-" + cam.id) }
                }
                Text("A camera you switch on becomes a scene you can cut to.").studioHelper()
            }
        }
    }

    @ViewBuilder var brandMarkCard: some View {
        if let chooseLogo { BrandMarkCard(model: model, chooseLogo: chooseLogo) }
    }

    // MARK: video clips
    @ViewBuilder var mediaCard: some View {
        if mediaImport != nil || !s.mediaPool.isEmpty || !s.clips.isEmpty {
            Group {
                StudioCard(tr("Video clips")) {
                    if let mediaImport { mediaImport }
                    if s.mediaPool.isEmpty { Text("Add a video from Files or Photos. It plays with its sound when its scene is taken or a step starts it.").studioHelper() }
                    ForEach(s.mediaPool) { m in poolRow(m) }
                }
                // One dialog, on the one card: on the Group it would be applied to every child and every clip row would carry its own
                // Remove/Cancel buttons (duplicate identifiers, several dialogs for one request).
                .confirmationDialog(MediaRemovalWords.title(name: removingMedia?.name ?? ""), isPresented: Binding(get: { removingMedia != nil }, set: { if !$0 { removingMedia = nil } }), titleVisibility: .visible) {
                    Button("Remove", role: .destructive) { if let r = removingMedia { removeNow(r) }; removingMedia = nil }
                        .accessibilityIdentifier("studio-media-remove-confirm")
                    Button("Cancel", role: .cancel) { removingMedia = nil }
                        .accessibilityIdentifier("studio-media-remove-cancel")
                } message: { Text(MediaRemovalWords.note) }
                ForEach(s.clips) { c in clipRow(c) }
            }
        }
    }

    /// Asks before taking a video out of the project, or says in plain words why it cannot go now (on air, in Preview, playing, recorded).
    func askRemove(_ r: MediaRemoveRequest) {
        if let b = r.blocked { Task { await model.showMessage(b.message(name: r.name), kind: .hint) }; return }
        removingMedia = r
    }
    private func removeNow(_ r: MediaRemoveRequest) {
        Task {
            if let c = r.clip { await model.removeMedia(c, ownedFolder: model.ownedMediaFolder) }
            else if let m = r.item { await model.removeMedia(m, ownedFolder: model.ownedMediaFolder) }
        }
    }
    /// Right-click, long press and the Delete key all say the same thing as the Remove button.
    @ViewBuilder private func removeMenu(_ r: MediaRemoveRequest) -> some View {
        Button(role: .destructive) { askRemove(r) } label: { Label("Remove video…", systemImage: "trash") }
    }

    private func poolRow(_ m: MediaItem) -> some View {
        HStack(spacing: StudioTheme.s15) {
            thumbnail(m)
            VStack(alignment: .leading, spacing: 2) {
                Text(m.name).font(StudioTheme.bodyStrong).lineLimit(1)
                HStack(spacing: StudioTheme.s0 + 2) {
                    Text(Self.time(m.durationSeconds)).font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted)
                    Image(systemName: m.hasAudio ? "speaker.wave.2.fill" : "speaker.slash").font(StudioTheme.helper).foregroundStyle(StudioTheme.muted)
                        .accessibilityLabel(tr(m.hasAudio ? "Has sound" : "No sound"))
                }
            }
            Spacer()
            if m.inUse { Text("In the show").studioHelper() }
            else {
                Button("Add to show") { Task { await model.press("media_clip_add", arg: ["id": m.id, "media": m.id, "name": m.name]) } }
                    .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-media-clip-" + m.id)
                Button("Remove") { askRemove(MediaRemoveRequest(item: m)) }
                    .buttonStyle(StudioButtonStyle(.destructive)).accessibilityIdentifier("studio-media-remove-" + m.id)
            }
        }
        .contextMenu { removeMenu(MediaRemoveRequest(item: m)) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("studio-media-item-" + m.id)
    }

    private func thumbnail(_ m: MediaItem) -> some View {
        Group {
            if let p = m.thumbnail, let cg = Self.thumbnailImage(p) {
                Image(decorative: cg, scale: 1).resizable().scaledToFill()
            } else { ZStack { StudioTheme.picture; Image(systemName: "film").foregroundStyle(StudioTheme.muted) } }
        }
        .frame(width: 64, height: 36).clipShape(RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous))
    }

    /// A pool thumbnail: the engine sends a JPEG data URL (its own probe) or the app a file path (MediaProbe).
    static func thumbnailImage(_ t: String) -> CGImage? {
        let src: CGImageSource?
        if t.hasPrefix("data:"), let comma = t.firstIndex(of: ","), let d = Data(base64Encoded: String(t[t.index(after: comma)...])) {
            src = CGImageSourceCreateWithData(d as CFData, nil)
        } else { src = CGImageSourceCreateWithURL(URL(fileURLWithPath: t) as CFURL, nil) }
        return src.flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) }
    }

    /// "Couldn't play this clip" with the reason, so a failed clip is never a silent black picture.
    func clipProblem(_ c: MediaClip) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Label("Couldn't play this clip", systemImage: "exclamationmark.triangle.fill").font(StudioTheme.helperStrong)
            if let r = c.reason, !r.isEmpty { Text(tr(r)).font(StudioTheme.helper) }
        }
        .foregroundStyle(.white).padding(StudioTheme.s1).frame(maxWidth: .infinity, alignment: .leading)
        .background(StudioTheme.live, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    /// One clip: its name and state, one scrubber with the time gone and the whole length under it, the transport as three icon
    /// buttons, how it plays, and its volume.
    private func clipRow(_ c: MediaClip) -> some View {
        StudioCard(c.name, trailing: StudioStatePill(tr(c.failed ? "Problem" : c.preparing ? "Preparing…" : ["idle": "Ready", "playing": "Playing", "paused": "Paused", "ended": "Ended"][c.state] ?? c.state),
                                                     tone: c.failed ? StudioTheme.liveText : c.playing ? StudioTheme.accent : StudioTheme.muted)
            .accessibilityElement(children: .combine).accessibilityIdentifier("studio-clip-state-" + c.id)) {
            if c.preparing {
                HStack(spacing: StudioTheme.s0 + 2) { ProgressView().controlSize(.small); Text("Preparing…").studioHelper() }
                    .accessibilityElement(children: .combine).accessibilityLabel("Preparing the clip").accessibilityIdentifier("studio-clip-preparing-" + c.id)
            }
            if c.failed { clipProblem(c).accessibilityIdentifier("studio-clip-failed-" + c.id) }
            ClipScrubber(model: model, clip: c)
            HStack(spacing: StudioTheme.s1) {
                Button { Task { await model.transport("media_toggle", clip: c.id) } } label: { Image(systemName: c.playing ? "pause.fill" : "play.fill") }
                    .buttonStyle(StudioIconButtonStyle(selected: c.playing)).help(tr(c.playing ? "Pause" : "Play")).accessibilityLabel(tr(c.playing ? "Pause" : "Play"))
                    .accessibilityIdentifier("studio-clip-toggle-" + c.id)
                Button { Task { await model.transport("media_restart", clip: c.id) } } label: { Image(systemName: "backward.end.fill") }
                    .buttonStyle(StudioIconButtonStyle()).help("Back to the start").accessibilityLabel("Back to the start")
                    .accessibilityIdentifier("studio-clip-restart-" + c.id)
                Button { Task { await model.transport("media_stop", clip: c.id) } } label: { Image(systemName: "stop.fill") }
                    .buttonStyle(StudioIconButtonStyle()).help("Stop").accessibilityLabel("Stop")
                    .accessibilityIdentifier("studio-clip-stop-" + c.id)
                Spacer(minLength: 0)
            }
            Toggle("Loop", isOn: Binding(get: { c.loop }, set: { v in Task { await model.press("media_set", arg: ["id": c.id, "loop": v]) } }))
                .accessibilityIdentifier("studio-clip-loop-" + c.id)
            Toggle("Play when taken", isOn: Binding(get: { c.playOnTake }, set: { v in Task { await model.press("media_set", arg: ["id": c.id, "playOnTake": v]) } }))
                .accessibilityIdentifier("studio-clip-playontake-" + c.id)
            if c.audio {
                VStack(alignment: .leading, spacing: 2) {
                    HStack { Text("Volume").studioHelper(); Spacer(); Text("\(Int((c.volume * 100).rounded()))%").font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.text) }
                    Slider(value: Binding(get: { c.volume }, set: { v in Task { await model.transport("media_set_volume", clip: c.id, ["volume": v]) } }), in: 0...1)
                        .accessibilityIdentifier("studio-clip-volume-" + c.id).accessibilityLabel("Volume")
                }
            }
            HStack {
                Spacer(minLength: 0)
                Button("Remove video…") { askRemove(MediaRemoveRequest(clip: c)) }
                    .buttonStyle(StudioButtonStyle(.destructive)).accessibilityIdentifier("studio-clip-remove-" + c.id)
            }
        }
        .contextMenu { removeMenu(MediaRemoveRequest(clip: c)) }
        #if os(macOS)
        .focusable().focusEffectDisabled().onDeleteCommand { askRemove(MediaRemoveRequest(clip: c)) }
        #endif
    }

    static func time(_ seconds: Double) -> String {
        let t = Int(max(0, seconds).rounded()); return String(format: "%d:%02d", t / 60, t % 60)
    }

    // MARK: titles and the rundown
    var titles: some View {
        TitlesPanel(model: model, session: $titleSession, chooseImage: chooseLogo, quick: AnyView(quickTitles),
                    brandMark: AnyView(brandMarkCard), initialEditing: editingTitle, done: { closeTitleEditor() })
            .accessibilityIdentifier("studio-titles")
    }

    /// The older fixed titles (title templates the engine lists as controls): shown only by an engine that has no designs.
    var quickTitles: some View {
        HStack {
            ForEach(s.titleControls) { c in
                Button(c.label) { Task { await model.press(c.id) } }.buttonStyle(StudioButtonStyle(.secondary, selected: c.active)).accessibilityIdentifier("studio-" + c.id.replacingOccurrences(of: ":", with: "-"))
            }
            Button("Hide titles") { Task { await model.press("title_off") } }.buttonStyle(StudioButtonStyle(.quiet))
                .disabled(s.control("title_off")?.disabled ?? true).accessibilityIdentifier("studio-title-off")
        }
    }

    /// The rundown: the show planned as steps, and one button, Next, to run it (StudioRundown.swift, design/STUDIO-RUNDOWN.md).
    var cues: some View { RundownCard(model: model, thumbs: pictures.thumbs, compact: !isWide, previewFirst: previewMode, editing: RundownCard.opensEditing != nil, openStep: RundownCard.opensEditing) }

    // MARK: mixer
    var mixer: some View {
        // The panel's header already says what this is: the first card carries no second title.
        VStack(spacing: StudioTheme.s2) {
            // Nothing is in the mixer that the person did not add: an empty one says so and offers the one thing to do.
            if s.channels.isEmpty { MixerEmptyCard(model: model, host: audioInputs) }
            ForEach(s.channels) { ch in channelStrip(ch) }
            ForEach(s.buses) { b in busStrip(b) }
            if let audioInputs { StudioCard { AudioInputsCard(model: model, host: audioInputs, offersAdd: !s.channels.isEmpty) } }
        }
    }

    private func channelStrip(_ ch: StudioItem) -> some View {
        StudioCard(ch.name, trailing: Button(tr(ch.mute ? "Unmute" : "Mute")) { Task { await model.press("mute:" + ch.itemID) } }
            .buttonStyle(StudioButtonStyle(.secondary, selected: ch.mute)).accessibilityIdentifier("studio-mute-" + ch.itemID)
            .accessibilityValue(tr(ch.mute ? "muted" : "live"))) {
            meter(ch.peakDB)
            if let g = s.option("gain:" + ch.itemID) { slider(g, id: "studio-fader-" + ch.itemID, format: { String(format: "%.1f dB", $0) }) }
            if let c = s.cleanup(for: ch.itemID) {
                // The one switch for clean-up (the engine's built-in first slot): on means it is really working on the sound.
                let on = CleanupSwitch.isOn(c)
                Toggle("Clean up this microphone", isOn: Binding(get: { on }, set: { v in Task { for p in CleanupSwitch.presses(on: v, channel: ch.itemID, cleanup: c) { await model.press(p.id, arg: p.arg) } } }))
                    .accessibilityIdentifier("studio-cleanup-" + ch.itemID)
                if on {
                    let learning = c.raw["learn"]?.string == "learning"
                    Button(tr(learning ? "Learning the room…" : "Learn the room")) { Task { await model.press("cleanup_learn", arg: ["id": ch.itemID]) } }
                        .buttonStyle(StudioButtonStyle(.secondary, selected: learning)).accessibilityIdentifier("studio-learn-" + ch.itemID)
                }
            }
            ChannelEditor(model: model, ch: ch)
        }
    }

    private func busStrip(_ b: StudioItem) -> some View {
        StudioCard(b.name, trailing: Button(tr(b.mute ? "Unmute" : "Mute")) { Task { await model.press("mutebus:" + b.itemID) } }
            .buttonStyle(StudioButtonStyle(.secondary, selected: b.mute)).accessibilityIdentifier("studio-mutebus-" + b.itemID)) {
            meter(b.peakDB)
            if let g = s.option("busgain:" + b.itemID) { slider(g, id: "studio-fader-" + b.itemID, format: { String(format: "%.1f dB", $0) }) }
        }
    }

    private func meter(_ db: Double) -> some View {
        let level = max(0, min(1, (db + 60) / 60))
        return GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(StudioTheme.surface2).overlay(Capsule().strokeBorder(StudioTheme.line, lineWidth: 1))
                Capsule().fill(level > 0.95 ? StudioTheme.liveText : StudioTheme.ok).frame(width: geo.size.width * level)
            }
        }
        .frame(height: 6).accessibilityHidden(true)
    }

    /// An engine option label in the person's language. Per-channel labels carry the channel's name ("Host level (dB)").
    static func optionLabel(_ l: String) -> String {
        for (suffix, key) in [(" level (dB)", "%@ level (dB)"), (" pan", "%@ pan")] where l.hasSuffix(suffix) { return trf(key, String(l.dropLast(suffix.count))) }
        return tr(l)
    }

    private func slider(_ o: StudioOption, id: String, title: String? = nil, format: @escaping (Double) -> String) -> some View {
        let label = title ?? Self.optionLabel(o.label)
        return VStack(alignment: .leading, spacing: 2) {
            HStack { Text(label).studioHelper(); Spacer(); Text(format(o.number)).font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.text) }
            Slider(value: Binding(get: { o.number }, set: { v in Task { await model.set(o.id, v) } }), in: (o.min ?? 0)...(o.max ?? 1))
                .accessibilityIdentifier(id).accessibilityLabel(label)
        }
    }

    // MARK: follow speech
    /// Follow speech: the slides advance as the words are spoken. (Named apart from Auto-director, which switches scenes.)
    /// One closed row until the words of the slides are loaded (StudioRundown.swift).
    var followSpeech: some View { FollowSpeechCard(model: model) }

    /// Slides from pasted text: a blank line starts a new slide, each line is one line of it.
    static func slides(from text: String) -> [[String: Any]] {
        text.components(separatedBy: "\n\n").enumerated().compactMap { i, block in
            let lines = block.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
            return lines.isEmpty ? nil : ["id": "s\(i + 1)", "group": "", "lines": lines]
        }
    }
}

/// A clip's one scrubber: it follows the clip while it plays, moves under the finger, and seeks when let go. The time gone and
/// the whole length are under it.
struct ClipScrubber: View {
    @ObservedObject var model: StudioModel
    var clip: MediaClip
    @State private var dragging: Double?
    @State private var editing = false

    private func seek(_ v: Double) {
        Task { await model.transport("media_seek", clip: clip.id, ["position_us": Int64(v * Double(clip.durationUs))]); if !editing { dragging = nil } }
    }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.2)) { ctx in
            let extra = clip.playing ? Int64(max(0, ctx.date.timeIntervalSince(model.stateStamp)) * 1e6) : 0
            let pos = min(clip.durationUs, clip.positionUs + extra)
            let fraction = clip.durationUs > 0 ? Double(pos) / Double(clip.durationUs) : 0
            VStack(spacing: 2) {
                // A drag seeks when it is let go; a change that is not a drag (a key, an assistive tool) seeks at once.
                Slider(value: Binding(get: { dragging ?? fraction }, set: { v in dragging = v; if !editing { seek(v) } }), in: 0...1) { on in
                    editing = on
                    if !on, let v = dragging { seek(v) }
                }
                .disabled(clip.durationUs <= 0)
                .accessibilityIdentifier("studio-clip-seek-" + clip.id).accessibilityLabel("Position")
                HStack { Text(StudioView.time(Double(dragging.map { Int64($0 * Double(clip.durationUs)) } ?? pos) / 1e6)); Spacer(); Text(StudioView.time(Double(clip.durationUs) / 1e6)) }
                    .font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted)
                    .accessibilityElement(children: .ignore).accessibilityLabel("Position").accessibilityIdentifier("studio-clip-progress-" + clip.id)
                    .accessibilityValue("\(Int((fraction * 100).rounded()))%")
            }
        }
    }
}

/// The built-in layouts the engine switches to with `layout:<id>`, each drawn as a small diagram.
struct StudioLayoutChoice: Identifiable {
    let id: String, name: String, rects: [CGRect]
    var kind: StudioLayoutKind? { StudioLayoutKind.of(id: id) }
    var icon: some View {
        Canvas { ctx, size in
            let inset = CGRect(x: 8, y: 6, width: size.width - 16, height: size.height - 12)
            for (i, r) in rects.enumerated() {
                let f = CGRect(x: inset.minX + r.minX * inset.width, y: inset.minY + r.minY * inset.height, width: r.width * inset.width, height: r.height * inset.height)
                ctx.fill(Path(roundedRect: f, cornerRadius: 2), with: .color(i == 0 ? StudioTheme.accent : StudioTheme.muted))
            }
        }
    }
    static let all: [StudioLayoutChoice] = [
        .init(id: "full-content", name: "Full",   // the engine's id; "full" was refused as no such layout
               rects: [CGRect(x: 0, y: 0, width: 1, height: 1)]),
        .init(id: "pip-br", name: "Picture in picture", rects: [CGRect(x: 0, y: 0, width: 1, height: 1), CGRect(x: 0.68, y: 0.68, width: 0.3, height: 0.3)]),
        .init(id: "side-by-side", name: "Side by side", rects: [CGRect(x: 0, y: 0.1, width: 0.49, height: 0.8), CGRect(x: 0.51, y: 0.1, width: 0.49, height: 0.8)]),
        .init(id: "gallery-4", name: "Four across", rects: [CGRect(x: 0, y: 0, width: 0.49, height: 0.49), CGRect(x: 0.51, y: 0, width: 0.49, height: 0.49), CGRect(x: 0, y: 0.51, width: 0.49, height: 0.49), CGRect(x: 0.51, y: 0.51, width: 0.49, height: 0.49)]),
    ]
}
