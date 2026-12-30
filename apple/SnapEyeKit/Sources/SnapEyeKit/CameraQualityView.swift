import SwiftUI

// The Studio's quality setting: camera picture size and rate, the detail of the pictures on screen, and the size of what is
// recorded and streamed. The shell (the iPhone app) answers what the device can do; this is what the person sees and chooses.

/// The state behind the card. The host fills in what the device offers and reacts to a choice.
@MainActor public final class CameraQualityModel: ObservableObject {
    @Published public var quality: CameraQuality
    @Published public var detail: PictureDetail
    @Published public var output: OutputSize
    /// The formats of every camera the Studio can use (empty until the host has asked the system).
    @Published public var cameraFormats: [[CameraFormatInfo]] = []
    /// A note about the device's heat, shown when the cameras are on and the device is warm.
    @Published public var heatNote: String?
    public var multiCamDevice = false
    public var memory: UInt64 = ProcessInfo.processInfo.physicalMemory
    public var encoder4K = true
    public var onQuality: (CameraQuality) -> Void = { _ in }
    public var onDetail: (PictureDetail) -> Void = { _ in }
    public var onOutput: (OutputSize) -> Void = { _ in }

    /// What the engine is making the program at right now (the size, as lines, and the rate). A choice applies while Studio runs:
    /// the engine reports what it took (`applyEngine`), what is waiting for a recording to end, and a fall-back the watchdog made.
    public private(set) var runningLines: Int
    public private(set) var runningFPS: Int
    /// The size as the setting names it (1080p unless the engine runs 4K).
    public var runningOutput: OutputSize { runningLines >= 2160 ? .p2160 : .p1080 }
    /// Why a chosen size or rate has not been taken yet, in the engine's words ("a recording is running").
    @Published public private(set) var engineWaiting: String?
    /// The watchdog's fall-back: what was chosen, what runs now, and why. The choice itself stays stored.
    @Published public private(set) var fallback: QualityFallback?
    public struct QualityFallback: Equatable, Sendable { public var chosen: String; public var running: String; public var reason: String }
    /// The app sets this once the engine's size and rate are known (a saved choice the device cannot carry was replaced).
    public func markRunning(output: OutputSize, fps: Int) { runningLines = output.dimensions?.height ?? 1080; runningFPS = fps }
    /// What the engine says it is doing (its `output` state item). Called as the state arrives.
    public func applyEngine(lines: Int, fps: Int, waiting: String?, fallback f: (chosen: String, running: String, reason: String)?) {
        runningLines = lines; runningFPS = fps
        if engineWaiting != waiting { engineWaiting = waiting }
        let next = f.map { QualityFallback(chosen: $0.chosen, running: $0.running, reason: $0.reason) }
        if fallback != next { fallback = next }
    }
    /// One line for the sheet when a choice is waiting for the recording to end.
    public var waitingNote: String? {
        guard let w = engineWaiting else { return nil }
        return w.contains("recording") ? tr("Applies when this recording ends.") : tr("Applies when the stream delay is turned off.")
    }
    /// One line for the sheet when the watchdog fell back: plain words, and the choice is kept.
    public var fallbackNote: String? {
        fallback.map { trf("No picture came from %@, so Studio is running at %@ for now. Your choice is kept: tap Try again.", $0.chosen, $0.running) }
    }
    /// Try the kept choice again (after a fall-back).
    public var onRetry: () -> Void = {}

    /// Whether a recording also keeps each camera and source as its own file beside the program (on by default, as designed).
    /// Off records the program file only: far fewer video encoders at once, which is lighter on a phone. Applies to the next recording.
    public static let eachSourceKey = "studio.recordEachSource"
    public static func loadEachSource(_ d: UserDefaults = .standard) -> Bool { d.object(forKey: eachSourceKey) as? Bool ?? true }
    @Published public var recordEachSource: Bool = CameraQualityModel.loadEachSource()
    public var onRecordEachSource: (Bool) -> Void = { _ in }
    public func chooseEachSource(_ on: Bool) {
        recordEachSource = on
        UserDefaults.standard.set(on, forKey: Self.eachSourceKey)
        onRecordEachSource(on)
    }

    /// "Preview at full quality": off (the default) lets the engine draw the program at the size the screen shows while nothing is
    /// recorded or streamed (much less work for the same picture); on always draws it at the full output size, as before. It never
    /// changes what is recorded or streamed. Stored as `studio.previewFullQuality`.
    public static let previewFullKey = "studio.previewFullQuality"
    public static func loadPreviewFull(_ d: UserDefaults = .standard) -> Bool { d.bool(forKey: previewFullKey) }
    @Published public var previewFull: Bool = CameraQualityModel.loadPreviewFull()
    public var onPreviewFull: (Bool) -> Void = { _ in }
    public func choosePreviewFull(_ on: Bool) {
        previewFull = on
        if on { UserDefaults.standard.set(true, forKey: Self.previewFullKey) } else { UserDefaults.standard.removeObject(forKey: Self.previewFullKey) }
        onPreviewFull(on)
    }

    public init(quality: CameraQuality = .automatic, detail: PictureDetail = .automatic, output: OutputSize = .automatic) {
        self.quality = quality; self.detail = detail; self.output = output
        runningLines = output.dimensions?.height ?? 1080; runningFPS = quality.fps == 60 ? 60 : 30
    }

    /// The size and rate the program is recorded and streamed at right now, as a few characters: "1080p 30".
    public var outputSummary: String { "\(runningLines)p \(runningFPS)" }
    public static func summary(output: OutputSize, fps: Int) -> String {
        let lines = output.dimensions?.height ?? 1080
        return "\(lines)p \(fps)"
    }
    public var sizes: [CameraQualityOption] {
        CameraQualityMenu.limited(CameraQualityMenu.sizes(cameras: cameraFormats, rate: quality.fps, multiCamDevice: multiCamDevice), kind: .size, current: quality, output: output, memory: memory)
    }
    public var rates: [CameraQualityOption] {
        CameraQualityMenu.limited(CameraQualityMenu.rates(cameras: cameraFormats, height: quality.height, multiCamDevice: multiCamDevice), kind: .rate, current: quality, output: output, memory: memory)
    }
    public func outputNote(_ o: OutputSize) -> String? {
        if let why = o.unavailable(memory: memory, encoder4K: encoder4K) { return why }
        return QualityGuard.problem(quality: quality, output: o, memory: memory)
    }

    /// A choice the device cannot carry is refused here too (the menus already switch it off).
    public func chooseSize(_ h: Int?) {
        var t = quality; t.height = h
        guard QualityGuard.problem(quality: t, output: output, memory: memory) == nil else { return }
        quality = t; onQuality(quality)
    }
    public func chooseRate(_ r: Int?) {
        var t = quality; t.fps = r
        guard QualityGuard.problem(quality: t, output: output, memory: memory) == nil else { return }
        quality = t; onQuality(quality)
    }
    public func chooseDetail(_ d: PictureDetail) { detail = d; onDetail(d) }
    public func chooseOutput(_ o: OutputSize) {
        guard outputNote(o) == nil else { return }
        output = o; onOutput(o)
    }
}

/// One choice in a list: a button with a check, greyed out with its reason when the device cannot do it.
private struct QualityRow: View {
    let title: String
    let selected: Bool
    let note: String?
    let enabled: Bool
    let id: String
    let action: () -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button(action: action) {
                HStack(spacing: StudioTheme.s1) {
                    Text(title)
                    Spacer(minLength: 0)
                    if selected { Image(systemName: "checkmark").font(.system(size: 12, weight: .semibold)) }
                }
            }
            .buttonStyle(StudioButtonStyle(.secondary, selected: selected, wide: true))
            .disabled(!enabled)
            .accessibilityIdentifier(id)
            .accessibilityAddTraits(selected ? .isSelected : [])
            if let note { Text(note).studioHelper().accessibilityIdentifier(id + "-note") }
        }
    }
}

/// The one switch for saving every camera and source as its own file beside the program file. The same model backs it everywhere it is
/// shown (the Output sheet, Settings, and the Outputs panel's Recording card), so they always agree, and it reaches the engine through
/// `onRecordEachSource` (snapeye_studio_set_light_recording). One of it per screen.
public struct StudioRecordingFilesToggle: View {
    @ObservedObject var model: CameraQualityModel
    public init(model: CameraQualityModel) { self.model = model }
    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Toggle(tr("Record each source separately"), isOn: Binding(get: { model.recordEachSource }, set: { model.chooseEachSource($0) }))
                .accessibilityIdentifier("studio-record-each-source")
            Text(tr("On: every camera and source is also saved as its own file beside the program file, to edit later. Off: only the program file is saved, which is lighter on the phone. Applies to the next recording.")).studioHelper()
        }
    }
}

public struct StudioRecordingFilesCard: View {
    @ObservedObject var model: CameraQualityModel
    public init(model: CameraQualityModel) { self.model = model }
    public var body: some View {
        StudioCard(tr("Recording files")) { StudioRecordingFilesToggle(model: model) }
    }
}

/// What the engine is doing with the chosen size and rate: a choice waiting for the recording to end, or the watchdog's fall-back with
/// a way to try again. Shown once per screen.
public struct StudioQualityStatusNotes: View {
    @ObservedObject var model: CameraQualityModel
    public init(model: CameraQualityModel) { self.model = model }
    public var body: some View {
        if let w = model.waitingNote {
            Text(w).font(StudioTheme.helper).foregroundStyle(StudioTheme.info).accessibilityIdentifier("studio-quality-output-waiting")
        }
        if let f = model.fallbackNote {
            Text(f).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText).accessibilityIdentifier("studio-quality-fallback")
            Button(tr("Try again")) { model.onRetry() }.buttonStyle(StudioButtonStyle(.secondary, height: 32)).accessibilityIdentifier("studio-quality-retry")
        }
    }
}

public struct CameraQualityCard: View {
    @ObservedObject var model: CameraQualityModel
    /// Settings shows the recording-files switch first; the Output sheet shows it itself, first, and passes false.
    let includeRecordingFiles: Bool
    /// The sheet shows the status notes itself, under its summary; Settings shows them here.
    let showsStatus: Bool
    public init(model: CameraQualityModel, includeRecordingFiles: Bool = true, showsStatus: Bool = true) { self.model = model; self.includeRecordingFiles = includeRecordingFiles; self.showsStatus = showsStatus }

    public var body: some View {
        if includeRecordingFiles { StudioRecordingFilesCard(model: model) }
        StudioCard(tr("Camera quality")) {
            if showsStatus { StudioQualityStatusNotes(model: model) }
            Text("Automatic lowers the cameras when the device gets warm or the cameras cost too much. A size or rate you choose is never lowered by SnapEye.").studioHelper()
            if let heat = model.heatNote { Text(heat).studioHelper().accessibilityIdentifier("studio-quality-heat") }
            Text("Picture size").font(StudioTheme.helper.weight(.semibold))
            QualityRow(title: tr("Automatic"), selected: model.quality.height == nil, note: nil, enabled: true, id: "studio-quality-size-auto") { model.chooseSize(nil) }
            ForEach(model.sizes) { o in
                QualityRow(title: o.title, selected: model.quality.height == o.value, note: o.note, enabled: o.available, id: "studio-quality-size-\(o.value)") { model.chooseSize(o.value) }
            }
            Text("Frame rate").font(StudioTheme.helper.weight(.semibold))
            QualityRow(title: tr("Automatic"), selected: model.quality.fps == nil, note: nil, enabled: true, id: "studio-quality-rate-auto") { model.chooseRate(nil) }
            ForEach(model.rates) { o in
                QualityRow(title: o.title, selected: model.quality.fps == o.value, note: o.note, enabled: o.available, id: "studio-quality-rate-\(o.value)") { model.chooseRate(o.value) }
            }
            Text("60 pictures a second is a choice, never the default: it runs hot. The program follows at once.").studioHelper()
            Text("Changing the quality restarts the cameras for a moment.").studioHelper()
        }
        StudioCard(tr("Picture on screen")) {
            Text("How sharp the program and preview are on this screen. What is recorded and streamed does not depend on it.").studioHelper()
            QualityRow(title: tr("Automatic"), selected: model.detail == .automatic, note: tr("Up to 1080p, and 720p on a device with under 4 GB of memory."), enabled: true, id: "studio-quality-detail-auto") { model.chooseDetail(.automatic) }
            QualityRow(title: tr("Full screen detail"), selected: model.detail == .full, note: tr("The screen's own pixels, up to 4K. Uses more memory and battery."), enabled: true, id: "studio-quality-detail-full") { model.chooseDetail(.full) }
            Toggle(tr("Preview at full quality"), isOn: Binding(get: { model.previewFull }, set: { model.choosePreviewFull($0) }))
                .accessibilityIdentifier("studio-preview-full-quality")
            Text(tr("Off: while nothing is recorded or streamed, Studio draws the program at the size this screen shows, which keeps the phone cooler. On: it always draws at the full recording size, as before. What is recorded and streamed is always at your chosen size and rate.")).studioHelper()
        }
        StudioCard(tr("Recording and streaming size")) {
            Text("The size of the program that is recorded and streamed. A streaming service that does not take the size you choose may refuse the stream.").studioHelper()
            ForEach(OutputSize.allCases, id: \.self) { o in
                QualityRow(title: o.title, selected: model.output == o, note: model.outputNote(o), enabled: model.outputNote(o) == nil, id: "studio-quality-output-\(o.rawValue)") { model.chooseOutput(o) }
            }
        }
    }
}


/// The sheet behind the "Output" chip beside Record and Go Live: what the program is recorded and streamed at now, and every
/// choice of capture size, frame rate, picture detail and output size in one place (the Settings panel keeps the same cards).
public struct StudioQualitySheet: View {
    @ObservedObject var model: CameraQualityModel
    @Environment(\.dismiss) private var dismiss
    public init(model: CameraQualityModel) { self.model = model }
    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: StudioTheme.s2) {
                    // The separate-files switch is the first thing in the sheet, always on screen: the summary's notes (a fall-back, a
                    // choice waiting for the recording to end) can run to several lines and must never push it below the fold.
                    StudioRecordingFilesCard(model: model)
                    StudioCard(tr("Recording and streaming now")) {
                        Text(model.outputSummary).font(StudioTheme.bodyStrong).accessibilityIdentifier("studio-quality-summary")
                        StudioQualityStatusNotes(model: model)
                        Text(tr("Capture size and frame rate are for the cameras. The recording and streaming size is set below.")).studioHelper()
                    }
                    CameraQualityCard(model: model, includeRecordingFiles: false, showsStatus: false)
                }
                .padding(StudioTheme.s3)
            }
            .background(StudioTheme.bg)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                Button(tr("Done")) { dismiss() }.buttonStyle(StudioButtonStyle(.primary, height: StudioTheme.barButtonHeight, wide: true)).accessibilityIdentifier("studio-quality-done")
                    .padding(.horizontal, StudioTheme.s3).padding(.vertical, StudioTheme.s2)
                    .background(alignment: .top) { StudioTheme.bg.overlay(alignment: .top) { StudioTheme.line.frame(height: 1) }.ignoresSafeArea(edges: .bottom) }
            }
        }
        .presentationDragIndicator(.visible).presentationCornerRadius(StudioTheme.rLg)
    }
}

/// The chip beside Record and Go Live: the size and rate the program is recorded and streamed at, opening the quality sheet.
struct StudioQualityChip: View {
    @ObservedObject var model: CameraQualityModel
    /// The narrow form drops the word "Output" and keeps the size and rate ("360p 15"); it is never cut to "Ou…".
    var compact = false
    let open: () -> Void
    var body: some View {
        Button(action: open) {
            Label(compact ? model.outputSummary : trf("Output %@", model.outputSummary), systemImage: "slider.horizontal.3").labelStyle(.titleAndIcon)
                .lineLimit(1).fixedSize(horizontal: true, vertical: false)
        }
        .buttonStyle(StudioButtonStyle(.quiet, height: 32))
        .accessibilityLabel(trf("Output %@. Capture size, frame rate and output size.", model.outputSummary))
        .accessibilityIdentifier("studio-quality-chip")
    }
}
