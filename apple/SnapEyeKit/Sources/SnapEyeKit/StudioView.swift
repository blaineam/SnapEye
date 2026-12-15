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
    public init(id: String, name: String, on: Bool = false) { self.id = id; self.name = name; self.on = on }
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
    @State var projectName = ""
    @State var renamingProject: StudioProjects.Saved?
    @State var renameText = ""
    @State var deletingProject: StudioProjects.Saved?
    @State var confirmNewProject = false
    @State var showHow = false
    @State var deletingScene: StudioItem?
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    var wide: Bool { sizeClass == .regular }
    #else
    var wide: Bool { true }
    #endif
    @State private var pasted = ""
    @State private var songs = true
    @State private var newCue = ""
    @State var panel: StudioPanel?
    @State var previewMode = false
    @State var confirmEnd = false
    @State var outputMode: StudioOutputMode = .stream
    @State var recordingSince: Date?
    @State var liveSince: Date?
    var layout: StudioLayout?
    @State private var editingCues = false
    /// Stop was pressed and the engine has not finished its files yet (it reports no phase for that, so the view tracks it).
    @State var stopping = false

    public init(model: StudioModel, pictures: StudioPictures = StudioPictures(), cameras: [StudioCamera] = [], onToggleCamera: ((StudioCamera) -> Void)? = nil, mediaImport: AnyView? = nil, chooseLogo: (() async -> URL?)? = nil, layout: StudioLayout? = nil, initialPanel: StudioPanel? = nil, outputsExtra: AnyView? = nil, audioInputs: (any StudioAudioInputHost)? = nil, clearSamples: (() -> Void)? = nil, previewMode: Bool = false, editingTitle: String? = nil, loadSamples: (() -> Void)? = nil, projectChanged: (() -> Void)? = nil, slides: PresentationModel? = nil) {
        self.slides = slides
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

    // MARK: header and pictures
    private var header: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(s.title.isEmpty ? tr("Studio") : s.title).font(.title2.weight(.semibold))
                Text(tr(s.status)).foregroundStyle(SE.muted).accessibilityIdentifier("studio-status")
            }
            Spacer()
            if s.recording { Label("Recording", systemImage: "circle.fill").font(.subheadline.weight(.semibold)).foregroundStyle(SE.rec) }
            if plan != nil, s.entitlement?.locked.isEmpty == false { StudioFreePreviewMark { showPlan = true } }
            // Pressing it again while it is starting cancels the start. After Stop it says so until the files are finished.
            Button {
                if s.recording {
                    stopping = true
                    // "Stopping…" never outlasts the engine: if the phase does not change to idle (or the
                    // press was lost) the button goes back to showing what the engine says.
                    Task { try? await Task.sleep(for: .seconds(30)); stopping = false }
                }
                Task { await model.press("record") }
            } label: {
                HStack(spacing: 6) {
                    if recordLocked { StudioLockMark() }
                    Text(tr(stopping ? "Stopping…" : s.recording ? "Stop recording" : s.preparingRecording ? "Starting…" : "Record"))
                }
            }
            .buttonStyle(SEPrimaryButtonStyle()).fixedSize().disabled(stopping).accessibilityIdentifier("studio-record")
            .accessibilityValue(stopping ? "stopping" : s.recordingPhase)
            .onChange(of: s.recordingPhase) { _, p in if p == "idle" { stopping = false } }
            .onChange(of: s.recording) { _, r in if !r { stopping = false } }
            .onChange(of: model.message) { _, m in if m != nil { stopping = false } }
        }
    }

    private var pictureRow: some View {
        HStack(spacing: 12) {
            picture("Program", pictures.program, id: "studio-program-picture")
            picture("Preview", pictures.preview, id: "studio-preview-picture")
        }
    }
    private func picture(_ label: String, _ image: CGImage?, id: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(tr(label)).font(.caption.weight(.semibold)).foregroundStyle(SE.muted)
            ZStack {
                Color.black
                if let image { Image(decorative: image, scale: 1).resizable().scaledToFit() }
                else { Text("No picture yet").font(.footnote).foregroundStyle(.white.opacity(0.6)) }
            }
            .aspectRatio(16.0 / 9.0, contentMode: .fit)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .accessibilityIdentifier(id)
        }
    }

    // MARK: scenes
    var scenes: some View {
        VStack(spacing: SE.s2) {
            if let clearSamples, !SampleMarks.hidden(), s.scenes.contains(where: { $0.itemID.hasPrefix("demo-") }) {
                SECard {
                    Text("Sample studio").font(.headline)
                    Text("These scenes, graphics and sounds are samples so you can look around. Nothing of yours is changed.").font(.caption).foregroundStyle(SE.muted)
                    Button("Clear samples") { clearSamples() }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-clear-samples")
                }
            }
            SECard {
                Text("Layout").font(.headline)
                Text("How the sources sit on screen. The sources themselves are in the strip below the picture.").font(.caption).foregroundStyle(SE.muted)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: SE.s1)], spacing: SE.s1) {
                    ForEach(StudioLayoutChoice.all) { c in
                        Button { Task { await model.press("layout:" + c.id) } } label: {
                            VStack(spacing: 6) {
                                c.icon.frame(height: 44).frame(maxWidth: .infinity)
                                    .background(SE.surface2, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                Text(tr(c.name)).font(.caption).foregroundStyle(SE.text).lineLimit(1).minimumScaleFactor(0.8)
                            }
                        }.buttonStyle(.plain).help(tr(c.name)).accessibilityLabel(tr(c.name)).accessibilityIdentifier("studio-layout-" + c.id)
                    }
                }
            }
            SECard {
                Text("Transition").font(.headline)
                if let t = s.option("transition") {
                    Picker("Transition", selection: Binding(get: { t.text }, set: { v in Task { await model.set("transition", v) } })) {
                        ForEach(t.choices ?? [], id: \.first) { c in Text(tr(c.last ?? "")).tag(c.first ?? "") }
                    }.pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("studio-transition")
                }
                if let d = s.option("duration_ms") { slider(d, id: "studio-duration", format: { "\(Int($0)) ms" }) }
            }
            SECard {
                Text("On air").font(.headline)
                Button(tr((s.control("standby")?.active ?? false) ? "Back from standby" : "Standby")) { Task { await model.press("standby") } }
                    .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-standby")
                if let a = s.control("auto") {
                    Toggle("Auto-director", isOn: Binding(get: { a.active }, set: { _ in Task { await model.press("auto") } }))
                        .accessibilityIdentifier("studio-auto")
                    Text("Cuts between sources for you, by who is speaking.").font(.caption).foregroundStyle(SE.muted)
                }
            }
        }
    }

    // MARK: cameras
    @ViewBuilder var cameraCard: some View {
        if !cameras.isEmpty {
            SECard {
                Text("Cameras on this device").font(.headline)
                ForEach(cameras) { cam in
                    Toggle(cam.name, isOn: Binding(get: { cam.on }, set: { _ in onToggleCamera?(cam) }))
                        .accessibilityIdentifier("studio-camera-" + cam.id)
                }
                Text("A camera you switch on becomes a scene you can cut to.").font(.caption).foregroundStyle(SE.muted)
            }
        }
    }

    @ViewBuilder var brandMarkCard: some View {
        if let chooseLogo { BrandMarkCard(model: model, chooseLogo: chooseLogo) }
    }

    // MARK: video clips
    @ViewBuilder var mediaCard: some View {
        if mediaImport != nil || !s.mediaPool.isEmpty {
            SECard {
                HStack { Text("Video clips").font(.headline); Spacer() }
                if let mediaImport { mediaImport }
                if s.mediaPool.isEmpty { Text("Add a video from Files or Photos. It plays with its sound when its scene is taken or a cue starts it.").font(.footnote).foregroundStyle(SE.muted) }
                ForEach(s.mediaPool) { m in poolRow(m) }
                ForEach(s.clips) { c in clipRow(c) }
            }
        }
    }

    private func poolRow(_ m: MediaItem) -> some View {
        HStack(spacing: 10) {
            thumbnail(m)
            VStack(alignment: .leading, spacing: 2) {
                Text(m.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                HStack(spacing: 6) {
                    Text(Self.time(m.durationSeconds)).font(.caption.monospacedDigit()).foregroundStyle(SE.muted)
                    Image(systemName: m.hasAudio ? "speaker.wave.2.fill" : "speaker.slash").font(.caption).foregroundStyle(SE.muted)
                        .accessibilityLabel(tr(m.hasAudio ? "Has sound" : "No sound"))
                }
            }
            Spacer()
            if m.inUse { Text("Clip ready").font(.caption).foregroundStyle(SE.muted) }
            else {
                Button("Make clip") { Task { await model.press("media_clip_add", arg: ["id": m.id, "media": m.id, "name": m.name]) } }
                    .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-media-clip-" + m.id)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("studio-media-item-" + m.id)
    }

    private func thumbnail(_ m: MediaItem) -> some View {
        Group {
            if let p = m.thumbnail, let cg = Self.thumbnailImage(p) {
                Image(decorative: cg, scale: 1).resizable().scaledToFill()
            } else { ZStack { Color.black; Image(systemName: "film").foregroundStyle(.white.opacity(0.6)) } }
        }
        .frame(width: 64, height: 36).clipShape(RoundedRectangle(cornerRadius: 6))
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
            Label("Couldn't play this clip", systemImage: "exclamationmark.triangle.fill").font(.caption.weight(.semibold))
            if let r = c.reason, !r.isEmpty { Text(tr(r)).font(.caption) }
        }
        .foregroundStyle(.white).padding(SE.s1).frame(maxWidth: .infinity, alignment: .leading)
        .background(SE.rec.opacity(0.9), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private func clipRow(_ c: MediaClip) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(c.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                Spacer()
                Text(tr(c.failed ? "Problem" : c.preparing ? "Preparing…" : ["idle": "Ready", "playing": "Playing", "paused": "Paused", "ended": "Ended"][c.state] ?? c.state))
                    .font(.caption.weight(.semibold)).foregroundStyle(c.failed ? SE.rec : c.playing ? SE.accent : SE.muted)
                    .accessibilityIdentifier("studio-clip-state-" + c.id)
            }
            if c.preparing {
                HStack(spacing: 6) { ProgressView().controlSize(.small); Text("Preparing…").font(.caption).foregroundStyle(SE.muted) }
                    .accessibilityElement(children: .combine).accessibilityLabel("Preparing the clip").accessibilityIdentifier("studio-clip-preparing-" + c.id)
            }
            if c.failed { clipProblem(c).accessibilityIdentifier("studio-clip-failed-" + c.id) }
            TimelineView(.periodic(from: .now, by: 0.1)) { ctx in
                let extra = c.playing ? Int64(max(0, ctx.date.timeIntervalSince(model.stateStamp)) * 1e6) : 0
                let pos = min(c.durationUs, c.positionUs + extra)
                VStack(spacing: 2) {
                    ProgressView(value: c.durationUs > 0 ? Double(pos) / Double(c.durationUs) : 0).tint(SE.accent)
                        .accessibilityIdentifier("studio-clip-progress-" + c.id)
                    HStack { Text(Self.time(Double(pos) / 1e6)); Spacer(); Text(Self.time(Double(c.durationUs) / 1e6)) }
                        .font(.caption2.monospacedDigit()).foregroundStyle(SE.muted)
                }
            }
            HStack {
                Button(tr(c.playing ? "Pause" : "Play")) { Task { await model.transport("media_toggle", clip: c.id) } }
                    .buttonStyle(SEPrimaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-clip-toggle-" + c.id)
                Button("Restart") { Task { await model.transport("media_restart", clip: c.id) } }
                    .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-clip-restart-" + c.id)
                Button("Stop") { Task { await model.transport("media_stop", clip: c.id) } }
                    .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-clip-stop-" + c.id)
            }
            HStack {
                Toggle("Loop", isOn: Binding(get: { c.loop }, set: { v in Task { await model.press("media_set", arg: ["id": c.id, "loop": v]) } }))
                    .accessibilityIdentifier("studio-clip-loop-" + c.id)
                Toggle("Play when taken", isOn: Binding(get: { c.playOnTake }, set: { v in Task { await model.press("media_set", arg: ["id": c.id, "playOnTake": v]) } }))
                    .accessibilityIdentifier("studio-clip-playontake-" + c.id)
            }.font(.caption)
            if c.durationUs > 0 {
                Slider(value: Binding(get: { c.progress }, set: { v in Task { await model.transport("media_seek", clip: c.id, ["position_us": Int64(v * Double(c.durationUs))]) } }), in: 0...1)
                    .accessibilityIdentifier("studio-clip-seek-" + c.id).accessibilityLabel("Position")
            }
            if c.audio {
                HStack(spacing: 6) {
                    Image(systemName: "speaker.fill").font(.caption).foregroundStyle(SE.muted)
                    Slider(value: Binding(get: { c.volume }, set: { v in Task { await model.transport("media_set_volume", clip: c.id, ["volume": v]) } }), in: 0...1)
                        .accessibilityIdentifier("studio-clip-volume-" + c.id).accessibilityLabel("Volume")
                }
            }
        }
        .padding(.top, 6)
    }

    static func time(_ seconds: Double) -> String {
        let t = Int(max(0, seconds).rounded()); return String(format: "%d:%02d", t / 60, t % 60)
    }

    // MARK: titles and cues
    /// What a cue does with a clip when it runs (`cue_media {index, op, clip}`; the cue's state item carries `media: {op, clip}`).
    private func cueClipMenu(index: Int, cue: StudioItem) -> some View {
        let current = cue.raw["media"]
        let label = current?["op"]?.string.map { op in tr(Self.cueOps.first { $0.0 == op }?.1 ?? op) + " " + (current?["clip"]?.string ?? "") } ?? tr("No clip action")
        return Menu {
            Button("No clip action") { Task { await model.press("cue_media", arg: ["index": index, "op": NSNull()]) } }
            ForEach(s.clips) { clip in
                Menu(clip.name) {
                    ForEach(Self.cueOps, id: \.0) { op, title in
                        Button(tr(title)) { Task { await model.press("cue_media", arg: ["index": index, "op": op, "clip": clip.id]) } }
                    }
                }
            }
        } label: { Label(label, systemImage: "film").font(.caption) }
        .accessibilityIdentifier("studio-cue-clip-\(index)")
    }
    static let cueOps: [(String, String)] = [("play", "Play"), ("pause", "Pause"), ("stop", "Stop"), ("restart", "Restart")]

    var titles: some View {
        TitlesPanel(model: model, chooseImage: chooseLogo, backdrop: pictures.program ?? pictures.preview, quick: AnyView(quickTitles), initialEditing: editingTitle)
            .accessibilityIdentifier("studio-titles")
    }

    /// The older fixed titles (title templates the engine lists as controls): kept for people who only want to type a name and show it.
    var quickTitles: some View {
        HStack {
            ForEach(s.titleControls) { c in
                Button(c.label) { Task { await model.press(c.id) } }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-" + c.id.replacingOccurrences(of: ":", with: "-"))
            }
            Button("Hide titles") { Task { await model.press("title_off") } }.buttonStyle(SESecondaryButtonStyle())
                .disabled(s.control("title_off")?.disabled ?? true).accessibilityIdentifier("studio-title-off")
        }
    }

    var cues: some View {
        SECard {
            HStack {
                Text("Cues").font(.headline); Spacer()
                Button(tr(editingCues ? "Done" : "Edit")) { editingCues.toggle() }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-cues-edit")
            }
            if s.cues.isEmpty { Text("No cues in this show.").foregroundStyle(SE.muted) }
            ForEach(Array(s.cues.enumerated()), id: \.element.id) { index, c in
                HStack {
                    Image(systemName: c.current ? "play.fill" : c.raw["next"]?.bool == true ? "forward.fill" : "circle").foregroundStyle(c.current ? SE.accent : SE.muted)
                    Button(c.name) { Task { await model.press("cue:" + c.itemID) } }.accessibilityIdentifier("studio-cue-" + c.itemID)
                    Spacer()
                    if editingCues {
                        Button { Task { await model.moveCue(c.itemID, to: index - 1) } } label: { Image(systemName: "arrow.up") }
                            .disabled(index == 0).accessibilityLabel("Move up").accessibilityIdentifier("studio-cue-up-" + c.itemID)
                        Button { Task { await model.moveCue(c.itemID, to: index + 1) } } label: { Image(systemName: "arrow.down") }
                            .disabled(index == s.cues.count - 1).accessibilityLabel("Move down").accessibilityIdentifier("studio-cue-down-" + c.itemID)
                        Button(role: .destructive) { Task { await model.removeCue(c.itemID) } } label: { Image(systemName: "trash") }
                            .accessibilityLabel("Remove cue").accessibilityIdentifier("studio-cue-remove-" + c.itemID)
                    }
                    if !s.clips.isEmpty { cueClipMenu(index: index, cue: c) }
                }
            }
            if editingCues {
                HStack {
                    TextField("New cue name", text: $newCue).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-cue-name")
                    Button("Add cue for the preview") {
                        let name = newCue.trimmingCharacters(in: .whitespaces)
                        Task { await model.addCue(name: name.isEmpty ? (s.previewScene ?? tr("Cue")) : name, scene: s.previewScene); newCue = "" }
                    }.buttonStyle(SEPrimaryButtonStyle()).fixedSize().disabled(s.previewScene == nil).accessibilityIdentifier("studio-cue-add")
                }
            }
            HStack {
                Button("Previous cue") { Task { await model.press("back") } }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-cue-back")
                Button("Next cue") { Task { await model.press("go") } }.buttonStyle(SEPrimaryButtonStyle()).disabled(s.control("go")?.disabled ?? true).accessibilityIdentifier("studio-cue-go")
            }
        }
    }

    // MARK: mixer
    var mixer: some View {
        SECard {
            Text("Mixer").font(.headline)
            if s.channels.isEmpty { Text("No microphones in this show.").foregroundStyle(SE.muted) }
            ForEach(s.channels) { ch in channelStrip(ch) }
            ForEach(s.buses) { b in busStrip(b) }
            if let audioInputs { AudioInputsCard(model: model, host: audioInputs) }
        }
    }


    private func channelStrip(_ ch: StudioItem) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(ch.name).font(.subheadline.weight(.semibold))
                Spacer()
                Button(tr(ch.mute ? "Unmute" : "Mute")) { Task { await model.press("mute:" + ch.itemID) } }
                    .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-mute-" + ch.itemID)
                    .accessibilityValue(tr(ch.mute ? "muted" : "live"))
            }
            meter(ch.peakDB)
            if let g = s.option("gain:" + ch.itemID) { slider(g, id: "studio-fader-" + ch.itemID, format: { String(format: "%.1f dB", $0) }) }
            if let c = s.cleanup(for: ch.itemID) {
                // The one switch for clean-up (the engine's built-in first slot): on means it is really working on the sound.
                let on = CleanupSwitch.isOn(c)
                Toggle("Clean up this microphone", isOn: Binding(get: { on }, set: { v in Task { for p in CleanupSwitch.presses(on: v, channel: ch.itemID, cleanup: c) { await model.press(p.id, arg: p.arg) } } }))
                    .accessibilityIdentifier("studio-cleanup-" + ch.itemID)
                if on {
                    HStack {
                        let learning = c.raw["learn"]?.string == "learning"
                        Button(tr(learning ? "Learning the room…" : "Learn the room")) { Task { await model.press("cleanup_learn", arg: ["id": ch.itemID]) } }
                            .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-learn-" + ch.itemID)
                        Spacer()
                    }
                }
            }
            ChannelEditor(model: model, ch: ch)
        }
        .padding(.vertical, 4)
    }

    private func busStrip(_ b: StudioItem) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(b.name).font(.subheadline.weight(.semibold)); Spacer()
                Button(tr(b.mute ? "Unmute" : "Mute")) { Task { await model.press("mutebus:" + b.itemID) } }
                    .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-mutebus-" + b.itemID)
            }
            meter(b.peakDB)
            if let g = s.option("busgain:" + b.itemID) { slider(g, id: "studio-fader-" + b.itemID, format: { String(format: "%.1f dB", $0) }) }
        }
    }

    private func meter(_ db: Double) -> some View {
        let level = max(0, min(1, (db + 60) / 60))
        return GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(SE.surface).overlay(Capsule().stroke(SE.line))
                Capsule().fill(level > 0.95 ? SE.rec : SE.ok).frame(width: geo.size.width * level)
            }
        }
        .frame(height: 6).accessibilityHidden(true)
    }

    /// An engine option label in the person's language. Per-channel labels carry the channel's name ("Host level (dB)").
    static func optionLabel(_ l: String) -> String {
        for (suffix, key) in [(" level (dB)", "%@ level (dB)"), (" pan", "%@ pan")] where l.hasSuffix(suffix) { return trf(key, String(l.dropLast(suffix.count))) }
        return tr(l)
    }

    private func slider(_ o: StudioOption, id: String, format: @escaping (Double) -> String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack { Text(Self.optionLabel(o.label)).font(.footnote).foregroundStyle(SE.muted); Spacer(); Text(format(o.number)).font(.footnote.monospacedDigit()) }
            Slider(value: Binding(get: { o.number }, set: { v in Task { await model.set(o.id, v) } }), in: (o.min ?? 0)...(o.max ?? 1))
                .accessibilityIdentifier(id).accessibilityLabel(Self.optionLabel(o.label))
        }
    }

    // MARK: autopilot
    var autopilot: some View {
        SECard {
            Text("Autopilot").font(.headline)
            if let f = s.follow {
                let state = f.raw["state"]?.string ?? "off"
                let armed = state != "off"
                Toggle("Follow who is on", isOn: Binding(get: { armed }, set: { v in Task { await model.press("follow_arm", arg: v) } }))
                    .disabled(!ready(f))
                    .accessibilityIdentifier("studio-follow-arm")
                Text(tr(["off": "Off", "armed": "Armed: following", "paused": "Paused: you took over"][state] ?? state))
                    .foregroundStyle(SE.muted).accessibilityIdentifier("studio-follow-state")
                if let e = f.raw["refusal"]?.string, !e.isEmpty { Text(tr(e)).font(.footnote).foregroundStyle(SE.rec) }
                if let e = f.raw["error"]?.string, !e.isEmpty { Text(tr(e)).font(.footnote).foregroundStyle(SE.rec) }
                if !ready(f), f.raw["canInstall"]?.bool != false { installCard(f) }
                else if !ready(f) { Text("Speech recognition is not available on this device.").font(.footnote).foregroundStyle(SE.muted) }
                if f.raw["loaded"]?.bool ?? false {
                    let believed = Int(f.raw["believed"]?.double ?? 0), total = Int(f.raw["total"]?.double ?? 0)
                    Text("Slide \(believed + 1) of \(total)").font(.headline).accessibilityIdentifier("studio-follow-position")
                    if let line = f.raw["line"]?.string { Text("“\(line)”").font(.title3).accessibilityIdentifier("studio-teleprompter") }
                    let conf = f.raw["confidence"]?.double ?? 0
                    HStack { ProgressView(value: conf).tint(SE.accent); Text("\(Int(conf * 100))%").monospacedDigit() }
                        .accessibilityIdentifier("studio-follow-confidence")
                    if let why = f.raw["lastMove"]?["why"]?.string { Text("Last move: \(tr(why))").font(.footnote).foregroundStyle(SE.muted) }
                    HStack {
                        Button("Back one") { Task { await model.press("slides_prev") } }.buttonStyle(SESecondaryButtonStyle())
                        Button("Next slide") { Task { await model.press("slides_next") } }.buttonStyle(SESecondaryButtonStyle())
                    }
                } else { Text("No slides loaded.").foregroundStyle(SE.muted) }
                if (f.raw["undoUntilMs"]?.double ?? 0) > 0 {
                    Button("Undo the last move") { Task { await model.press("follow_undo") } }.buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("studio-follow-undo")
                }
                if let sens = s.option("follow_sensitivity") {
                    VStack(alignment: .leading) {
                        HStack { Text("Sensitivity").font(.footnote).foregroundStyle(SE.muted); Spacer(); Text("\(Int(sens.number * 100))%").font(.footnote.monospacedDigit()) }
                        Slider(value: Binding(get: { sens.number }, set: { v in Task { await model.press("follow_sensitivity", arg: v) } }), in: 0...1)
                            .accessibilityIdentifier("studio-follow-sensitivity").accessibilityLabel("Sensitivity")
                        if let h = sens.hint { Text(tr(h)).font(.caption).foregroundStyle(SE.muted) }
                    }
                }
                DisclosureGroup("Words to follow") {
                    Picker("Follows", selection: $songs) { Text("Performers").tag(true); Text("A speaker").tag(false) }.pickerStyle(.segmented)
                    TextEditor(text: $pasted).frame(minHeight: 110).accessibilityIdentifier("studio-follow-text")
                    Button("Load these slides") {
                        let slides = Self.slides(from: pasted)
                        Task { await model.press("follow_load", arg: ["mode": songs ? "songs" : "speech", "slides": slides]) }
                    }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-follow-load")
                    Text("A blank line starts a new slide. Nothing is bundled with SnapEye.").font(.caption).foregroundStyle(SE.muted)
                }
            } else { Text("Autopilot is not available.").foregroundStyle(SE.muted) }
        }
    }

    /// Whether the autopilot has something to listen with: an installed engine, or the host's own recogniser.
    private func ready(_ f: StudioItem) -> Bool { (f.raw["hasModel"]?.bool ?? false) || f.raw["speech"]?.string == "external" }

    private func installCard(_ f: StudioItem) -> some View {
        let i = f.raw["install"]
        let phase = i?["phase"]?.string ?? "idle"
        let busy = ["downloading", "verifying", "unpacking"].contains(phase)
        return VStack(alignment: .leading, spacing: 6) {
            Text("No speech engine is installed yet. It downloads once, about the size of a photo album, and stays on this device.")
                .font(.footnote).foregroundStyle(SE.muted)
            if busy {
                let done = i?["done"]?.double ?? 0, total = i?["total"]?.double ?? 0
                ProgressView(value: total > 0 ? done / total : nil)
                    .accessibilityIdentifier("studio-install-progress")
                Text(tr(phase == "verifying" ? "Checking the download" : phase == "unpacking" ? "Unpacking" : "Downloading")).font(.caption)
            } else if (f.raw["canInstall"]?.bool ?? true) {
                Button(tr(phase == "failed" ? "Try again" : "Install the speech engine")) { Task { await model.press("follow_install") } }
                    .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("studio-follow-install")
            }
            if phase == "failed", let e = i?["error"]?.string { Text(tr(e)).font(.caption).foregroundStyle(SE.rec) }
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

/// The built-in layouts the engine switches to with `layout:<id>`, each drawn as a small diagram.
struct StudioLayoutChoice: Identifiable {
    let id: String, name: String, rects: [CGRect]
    var icon: some View {
        Canvas { ctx, size in
            let inset = CGRect(x: 8, y: 6, width: size.width - 16, height: size.height - 12)
            for (i, r) in rects.enumerated() {
                let f = CGRect(x: inset.minX + r.minX * inset.width, y: inset.minY + r.minY * inset.height, width: r.width * inset.width, height: r.height * inset.height)
                ctx.fill(Path(roundedRect: f, cornerRadius: 2), with: .color(i == 0 ? SE.accent.opacity(0.9) : SE.accent2.opacity(0.85)))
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
