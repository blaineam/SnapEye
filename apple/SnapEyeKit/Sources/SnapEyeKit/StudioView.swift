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
/// cues, autopilot, titles. Shared by the iPad/iPhone app and the Mac app; it only speaks the JSON protocol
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
    @State var projectName = ""
    @State var renamingProject: StudioProjects.Saved?
    @State var renameText = ""
    @State var deletingProject: StudioProjects.Saved?
    @State var confirmNewProject = false
    @State var showHow = false
    @State var deletingScene: StudioItem?
    @State var removingDestination: StudioDestinationRow?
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
    @State private var pasted = ""
    @State private var songs = true
    @State private var newCue = ""
    @State var panel: StudioPanel?
    /// Preview first: tiles pick the next scene and Take puts it on air.
    @State var previewMode = false
    @State var confirmEnd = false
    @State var recordingSince: Date?
    @State var liveSince: Date?
    var layout: StudioLayout?
    @State private var editingCues = false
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

    public init(model: StudioModel, pictures: StudioPictures = StudioPictures(), cameras: [StudioCamera] = [], onToggleCamera: ((StudioCamera) -> Void)? = nil, mediaImport: AnyView? = nil, chooseLogo: (() async -> URL?)? = nil, layout: StudioLayout? = nil, initialPanel: StudioPanel? = nil, outputsExtra: AnyView? = nil, audioInputs: (any StudioAudioInputHost)? = nil, clearSamples: (() -> Void)? = nil, previewMode: Bool = false, editingTitle: String? = nil, loadSamples: (() -> Void)? = nil, projectChanged: (() -> Void)? = nil, slides: PresentationModel? = nil, openSlides: (() -> Void)? = nil, hostMenu: [StudioMenuItem] = []) {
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
    public var body: some View { shell.modifier(StudioPlanPresenter(model: model, showPlan: $showPlan)) }

    // MARK: scenes
    /// The layout the scene on air uses now, when the engine says (`preview.layout.current`, or a layout item's `active`).
    var currentLayout: String? {
        s.preview["layout"]?["current"]?.string ?? s.items("layout").first { $0.raw["active"]?.bool == true }?.itemID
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
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: StudioTheme.s1)], spacing: StudioTheme.s1) {
                    ForEach(StudioLayoutChoice.all) { c in
                        let on = currentLayout == c.id
                        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
                        Button { Task { await model.press("layout:" + c.id) } } label: {
                            VStack(spacing: StudioTheme.s0 + 2) {
                                c.icon.frame(height: 44).frame(maxWidth: .infinity)
                                    .background(on ? StudioTheme.accentSoft : StudioTheme.surface2, in: shape)
                                    .overlay(shape.strokeBorder(on ? StudioTheme.accent : StudioTheme.line, lineWidth: 1))
                                Text(tr(c.name)).font(StudioTheme.helper).foregroundStyle(on ? StudioTheme.accent : StudioTheme.text).lineLimit(1).minimumScaleFactor(0.8)
                            }
                        }.buttonStyle(.plain).help(tr(c.name)).accessibilityLabel(tr(c.name)).accessibilityAddTraits(on ? .isSelected : [])
                            .accessibilityIdentifier("studio-layout-" + c.id)
                    }
                }
            }
            StudioCard(tr("Transition")) {
                if let t = s.option("transition") {
                    Text("Take with").studioHelper()
                    Picker("Take with", selection: Binding(get: { t.text }, set: { v in Task { await model.set("transition", v) } })) {
                        ForEach(t.choices ?? [], id: \.first) { c in Text(tr(c.last ?? "")).tag(c.first ?? "") }
                    }.pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("studio-transition")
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
            StudioCard(tr("Video clips")) {
                if let mediaImport { mediaImport }
                if s.mediaPool.isEmpty { Text("Add a video from Files or Photos. It plays with its sound when its scene is taken or a cue starts it.").studioHelper() }
                ForEach(s.mediaPool) { m in poolRow(m) }
            }
            ForEach(s.clips) { c in clipRow(c) }
        }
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
            }
        }
        .accessibilityElement(children: .combine)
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
        }
    }

    static func time(_ seconds: Double) -> String {
        let t = Int(max(0, seconds).rounded()); return String(format: "%d:%02d", t / 60, t % 60)
    }

    // MARK: titles and cues
    /// What a cue does with a clip when it runs (`cue_media {index, op, clip}`; the cue's state item carries `media: {op, clip}`).
    private func cueClipMenu(index: Int, cue: StudioItem) -> some View {
        let current = cue.raw["media"]
        let label = current?["op"]?.string.map { op in tr(Self.cueOps.first { $0.0 == op }?.1 ?? op) + " " + (current?["clip"]?.string ?? "") } ?? tr("No clip action")
        return HStack(spacing: StudioTheme.s1) {
            Text("Media").studioHelper()
            Menu {
                Button("No clip action") { Task { await model.press("cue_media", arg: ["index": index, "op": NSNull()]) } }
                ForEach(s.clips) { clip in
                    Menu(clip.name) {
                        ForEach(Self.cueOps, id: \.0) { op, title in
                            Button(tr(title)) { Task { await model.press("cue_media", arg: ["index": index, "op": op, "clip": clip.id]) } }
                        }
                    }
                }
            } label: { Text(label).font(StudioTheme.helper) }
            .fixedSize().accessibilityIdentifier("studio-cue-clip-\(index)")
            Spacer(minLength: 0)
        }
    }
    static let cueOps: [(String, String)] = [("play", "Play"), ("pause", "Pause"), ("stop", "Stop"), ("restart", "Restart")]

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

    /// The rundown: each cue is one full-width row that runs it; Next cue is the panel's one primary.
    var cues: some View {
        StudioCard(tr("Cues"), trailing: Button(tr(editingCues ? "Done" : "Edit")) { editingCues.toggle() }
            .buttonStyle(StudioButtonStyle(.quiet, selected: editingCues)).accessibilityIdentifier("studio-cues-edit")) {
            if s.cues.isEmpty { Text("No cues yet. Press Edit to add the steps of your show.").studioHelper().accessibilityIdentifier("studio-cues-none") }
            ForEach(Array(s.cues.enumerated()), id: \.element.id) { index, c in
                VStack(alignment: .leading, spacing: StudioTheme.s0) {
                    HStack(spacing: StudioTheme.s0) {
                        Button { Task { await model.press("cue:" + c.itemID) } } label: {
                            HStack(spacing: StudioTheme.s1) {
                                Circle().fill(c.current ? StudioTheme.liveText : c.raw["next"]?.bool == true ? StudioTheme.ok : StudioTheme.line).frame(width: 8, height: 8)
                                Text(c.name).lineLimit(1)
                                Spacer(minLength: 0)
                                Image(systemName: "play.fill").font(.system(size: 11)).foregroundStyle(StudioTheme.muted)
                            }
                        }
                        .buttonStyle(StudioButtonStyle(.secondary, wide: true)).help("Run this cue now").accessibilityHint("Run this cue now")
                        .accessibilityLabel(c.name).accessibilityValue(c.current ? tr("on air") : c.raw["next"]?.bool == true ? tr("Next") : "")
                        .accessibilityIdentifier("studio-cue-" + c.itemID)
                        if editingCues {
                            Button { Task { await model.moveCue(c.itemID, to: index - 1) } } label: { Image(systemName: "arrow.up") }.buttonStyle(StudioIconButtonStyle())
                                .disabled(index == 0).help("Move up").accessibilityLabel("Move up").accessibilityIdentifier("studio-cue-up-" + c.itemID)
                            Button { Task { await model.moveCue(c.itemID, to: index + 1) } } label: { Image(systemName: "arrow.down") }.buttonStyle(StudioIconButtonStyle())
                                .disabled(index == s.cues.count - 1).help("Move down").accessibilityLabel("Move down").accessibilityIdentifier("studio-cue-down-" + c.itemID)
                            Button { Task { await model.removeCue(c.itemID) } } label: { Image(systemName: "trash") }.buttonStyle(StudioIconButtonStyle(destructive: true))
                                .help("Remove cue").accessibilityLabel("Remove cue").accessibilityIdentifier("studio-cue-remove-" + c.itemID)
                        }
                    }
                    // What else the cue does is set up in Edit, with a label; the row itself stays one clear action.
                    if editingCues && !s.clips.isEmpty { cueClipMenu(index: index, cue: c) }
                }
            }
            if editingCues {
                TextField("New cue name", text: $newCue).studioField().accessibilityIdentifier("studio-cue-name")
                Button("Add cue from the next scene") {
                    let name = newCue.trimmingCharacters(in: .whitespaces)
                    Task { await model.addCue(name: name.isEmpty ? (s.previewScene ?? tr("Cue")) : name, scene: s.previewScene); newCue = "" }
                }.buttonStyle(StudioButtonStyle(.secondary)).disabled(s.previewScene == nil).accessibilityIdentifier("studio-cue-add")
                if s.previewScene == nil { Text("Pick a scene first").studioHelper() }
            }
            HStack(spacing: StudioTheme.s1) {
                Button("Previous cue") { Task { await model.press("back") } }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-cue-back")
                Spacer(minLength: 0)
                Button("Next cue") { Task { await model.press("go") } }.buttonStyle(StudioButtonStyle(.primary)).disabled(s.control("go")?.disabled ?? true).accessibilityIdentifier("studio-cue-go")
            }
        }
    }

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
    /// Follow speech: the slides advance as the words are spoken or sung. (Named apart from Auto-director, which switches scenes.)
    var followSpeech: some View {
        StudioCard(tr("Follow speech")) {
            if let f = s.follow {
                let state = f.raw["state"]?.string ?? "off"
                let armed = state != "off"
                Toggle("Advance slides as the words are spoken", isOn: Binding(get: { armed }, set: { v in Task { await model.press("follow_arm", arg: v) } }))
                    .disabled(!ready(f))
                    .accessibilityIdentifier("studio-follow-arm")
                Text(tr(["off": "Off", "armed": "Armed: following", "paused": "Paused: you took over"][state] ?? state))
                    .studioHelper().accessibilityIdentifier("studio-follow-state")
                if let e = f.raw["refusal"]?.string, !e.isEmpty { Text(tr(e)).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
                if let e = f.raw["error"]?.string, !e.isEmpty { Text(tr(e)).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
                if !ready(f), f.raw["canInstall"]?.bool != false { installCard(f) }
                else if !ready(f) { Text("Speech recognition is not available on this device.").studioHelper() }
                if f.raw["loaded"]?.bool ?? false {
                    let believed = Int(f.raw["believed"]?.double ?? 0), total = Int(f.raw["total"]?.double ?? 0)
                    Text("Slide \(believed + 1) of \(total)").font(StudioTheme.bodyStrong).accessibilityIdentifier("studio-follow-position")
                    if let line = f.raw["line"]?.string { Text("“\(line)”").font(StudioTheme.panelTitle).accessibilityIdentifier("studio-teleprompter") }
                    let conf = f.raw["confidence"]?.double ?? 0
                    HStack { ProgressView(value: conf).tint(StudioTheme.accent); Text("\(Int(conf * 100))%").font(StudioTheme.helper.monospacedDigit()) }
                        .accessibilityIdentifier("studio-follow-confidence")
                    if let why = f.raw["lastMove"]?["why"]?.string { Text("Last move: \(tr(why))").studioHelper() }
                    HStack(spacing: StudioTheme.s1) {
                        Button("Back one") { Task { await model.press("slides_prev") } }.buttonStyle(StudioButtonStyle(.secondary))
                        Button("Next slide") { Task { await model.press("slides_next") } }.buttonStyle(StudioButtonStyle(.secondary))
                    }
                } else { Text("No slides loaded.").studioHelper() }
                if (f.raw["undoUntilMs"]?.double ?? 0) > 0 {
                    Button("Undo the last move") { Task { await model.press("follow_undo") } }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-follow-undo")
                }
                if let sens = s.option("follow_sensitivity") {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack { Text("Sensitivity").studioHelper(); Spacer(); Text("\(Int(sens.number * 100))%").font(StudioTheme.helper.monospacedDigit()) }
                        Slider(value: Binding(get: { sens.number }, set: { v in Task { await model.press("follow_sensitivity", arg: v) } }), in: 0...1)
                            .accessibilityIdentifier("studio-follow-sensitivity").accessibilityLabel("Sensitivity")
                        if let h = sens.hint { Text(tr(h)).studioHelper() }
                    }
                }
                DisclosureGroup("Words to follow") {
                    VStack(alignment: .leading, spacing: StudioTheme.s1) {
                        Text("What is being followed").studioHelper()
                        Picker("What is being followed", selection: $songs) { Text("Sung words").tag(true); Text("Spoken words").tag(false) }.pickerStyle(.segmented).labelsHidden()
                            .accessibilityIdentifier("studio-follow-mode")
                        TextEditor(text: $pasted).frame(minHeight: 110).scrollContentBackground(.hidden)
                            .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
                            .accessibilityIdentifier("studio-follow-text")
                        Button("Load these slides") {
                            let slides = Self.slides(from: pasted)
                            Task { await model.press("follow_load", arg: ["mode": songs ? "songs" : "speech", "slides": slides]) }
                        }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-follow-load")
                        Text("A blank line starts a new slide. Nothing is bundled with SnapEye.").studioHelper()
                    }.padding(.top, StudioTheme.s1)
                }
            } else { Text("Follow speech is not available.").studioHelper() }
        }
    }

    /// Whether Follow speech has something to listen with: an installed engine, or the host's own recogniser.
    private func ready(_ f: StudioItem) -> Bool { (f.raw["hasModel"]?.bool ?? false) || f.raw["speech"]?.string == "external" }

    private func installCard(_ f: StudioItem) -> some View {
        let i = f.raw["install"]
        let phase = i?["phase"]?.string ?? "idle"
        let busy = ["downloading", "verifying", "unpacking"].contains(phase)
        return VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text("No speech engine is installed yet. It downloads once, about the size of a photo album, and stays on this device.")
                .studioHelper()
            if busy {
                let done = i?["done"]?.double ?? 0, total = i?["total"]?.double ?? 0
                ProgressView(value: total > 0 ? done / total : nil)
                    .accessibilityIdentifier("studio-install-progress")
                Text(tr(phase == "verifying" ? "Checking the download" : phase == "unpacking" ? "Unpacking" : "Downloading")).studioHelper()
            } else if (f.raw["canInstall"]?.bool ?? true) {
                Button(tr(phase == "failed" ? "Try again" : "Install the speech engine")) { Task { await model.press("follow_install") } }
                    .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-follow-install")
            }
            if phase == "failed", let e = i?["error"]?.string { Text(tr(e)).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
        }
    }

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
        .init(id: "pip-br", name: "Picture in picture", rects: [CGRect(x: 0, y: 0, width: 1, height: 1), CGRect(x: 0.66, y: 0.62, width: 0.3, height: 0.32)]),
        .init(id: "side-by-side", name: "Side by side", rects: [CGRect(x: 0, y: 0.1, width: 0.49, height: 0.8), CGRect(x: 0.51, y: 0.1, width: 0.49, height: 0.8)]),
        .init(id: "gallery-4", name: "Four across", rects: [CGRect(x: 0, y: 0, width: 0.49, height: 0.49), CGRect(x: 0.51, y: 0, width: 0.49, height: 0.49), CGRect(x: 0, y: 0.51, width: 0.49, height: 0.49), CGRect(x: 0.51, y: 0.51, width: 0.49, height: 0.49)]),
    ]
}
