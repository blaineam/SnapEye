import SwiftUI
import ReplayKit
import Photos
import SnapEyeKit

/// A finished screen recording kept on this device (Documents/SnapEye Recordings, visible in the system's file browser).
struct ScreenRecording: Identifiable, Equatable {
    var url: URL
    /// The file's modification date, read once when the list is read.
    var date: Date
    var id: String { url.lastPathComponent }
    var name: String { url.deletingPathExtension().lastPathComponent }
    init(url: URL) {
        self.url = url
        date = (try? url.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
    }
}

@MainActor
final class CaptureModel: ObservableObject {
    @Published var message: String?
    @Published var recordings: [ScreenRecording] = []
    /// True while the system is recording this screen (the broadcast, or a screen recording from Control Center).
    @Published var screenIsBeingRecorded = false
    private var observer: NSObjectProtocol?

    static var library: URL {
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("SnapEye Recordings", isDirectory: true)
        try? FileManager.default.createDirectory(at: docs, withIntermediateDirectories: true)
        return docs
    }
    /// Pictures made from recordings (list posters, filmstrip tiles). Losing them is harmless.
    nonisolated static var thumbs: URL {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("RecordingThumbs", isDirectory: true)
    }
    /// PNG copies of marked frames, written only to be handed to the share sheet: one folder per recording.
    nonisolated static var stills: URL { FileManager.default.temporaryDirectory.appendingPathComponent("RecordingStills", isDirectory: true) }
    /// Where a trimmed copy is written before it is complete and moved into the library.
    nonisolated static var trimWork: URL { FileManager.default.temporaryDirectory.appendingPathComponent("RecordingTrim", isDirectory: true) }

    init() {
        screenIsBeingRecorded = UIScreen.main.isCaptured
        observer = NotificationCenter.default.addObserver(forName: UIScreen.capturedDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                let was = self.screenIsBeingRecorded
                self.screenIsBeingRecorded = UIScreen.main.isCaptured
                if was && !self.screenIsBeingRecorded { self.refresh() }
            }
        }
    }
    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    private static var seeded = false

    /// UI tests and store captures: generated recordings stand in for what the broadcast extension would hand over. Each is
    /// placed once per launch and only when its file is absent, so a test that deletes one does not get it back, and one
    /// test's leftovers never starve another. `-SNAPEYE_RESET_LIBRARY` (UI tests only) empties the library and the
    /// thumbnails first, so every test starts from the same list.
    private static func seedOnce() {
        guard !seeded else { return }
        seeded = true
        let args = ProcessInfo.processInfo.arguments, fm = FileManager.default
        if args.contains("-SNAPEYE_UITEST"), args.contains("-SNAPEYE_RESET_LIBRARY") {
            for f in (try? fm.contentsOfDirectory(at: library, includingPropertiesForKeys: nil)) ?? [] { try? fm.removeItem(at: f) }
            for dir in [thumbs, stills, trimWork] { try? fm.removeItem(at: dir) }
        }
        func absent(_ name: String) -> URL? { let f = library.appendingPathComponent(name); return fm.fileExists(atPath: f.path) ? nil : f }
        if args.contains("-SNAPEYE_SEED_RECORDING") {
            // Store captures show a realistic picture (the demo studio's clip); tests only need a clip.
            if args.contains("-SNAPEYE_CRISP"),
               let demo = Bundle.main.url(forResource: "demo-studio", withExtension: nil)?.appendingPathComponent("media/clip.mp4"), fm.fileExists(atPath: demo.path) {
                if let f = absent("SnapEye Recording 2026-12-06.mp4") { try? fm.copyItem(at: demo, to: f) }
            } else if let f = absent("SnapEye Recording sample.mp4") {
                _ = try? TestClip.make(seconds: 6, at: f)
            }
        }
        // A phone's own shape, starting on three seconds of the near-black a real screen recording begins with.
        if args.contains("-SNAPEYE_SEED_TALL"), let f = absent("SnapEye Recording tall.mp4") {
            _ = try? TestClip.make(seconds: 6, at: f, width: 180, height: 390, colours: TestClip.darkLead)
        }
        // Two minutes, so a slow test machine cannot play a clip to its end before a button is pressed.
        if args.contains("-SNAPEYE_SEED_LONG"), let f = absent("SnapEye Recording long.mp4") {
            _ = try? TestClip.make(seconds: 120, at: f, fps: 10, tone: false)
        }
        // A file that is not a video at all.
        if args.contains("-SNAPEYE_SEED_BROKEN"), let f = absent("SnapEye Recording broken.mp4") { try? Data(repeating: 0, count: 64).write(to: f) }
    }

    /// Bring finished broadcast recordings out of the extension's hand-over folder into the library, then list the library.
    /// A recording still being written has another file ending and stays in the hand-over folder: it is never listed, so it
    /// can be neither opened nor deleted.
    func refresh() {
        Self.seedOnce()
        if let inbox = BroadcastInbox.shared() {
            inbox.sweepStale()
            for url in inbox.pending() {
                let dest = Self.library.appendingPathComponent(url.lastPathComponent)
                try? FileManager.default.removeItem(at: dest)
                try? FileManager.default.moveItem(at: url, to: dest)
            }
        }
        let urls = (try? FileManager.default.contentsOfDirectory(at: Self.library, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        recordings = urls.filter(RecordingLibrary.isListed).map(ScreenRecording.init).sorted { $0.date > $1.date }
        // Pictures of recordings that are gone (deleted here, or in the system's file browser) are cleared, off the main thread.
        let kept = Set(recordings.map(\.id)), thumbs = Self.thumbs, stills = Self.stills
        Task.detached(priority: .utility) { RecordingLibrary.sweep(caches: thumbs, temporary: stills, keeping: kept) }
    }

    /// Removes one recording: its file, its thumbnails and the PNG copies of its frames that were made for sharing. Trimmed
    /// copies, saved stills and copies in Photos are kept. `stamp` is the file's size and date when the person was asked; a
    /// different file that has since taken the same name is left alone. The file goes through a file coordinator off the
    /// main thread (the folder is open to the system's file browser). False when it could not be removed; a file that is
    /// already gone counts as removed. The caller reads the list again.
    func delete(_ r: ScreenRecording, expecting stamp: RecordingLibrary.Stamp?) async -> Bool {
        let file = r.url, thumbs = Self.thumbs, stills = Self.stills
        let outcome = await Task.detached(priority: .userInitiated) {
            RecordingLibrary.delete(file: file, expecting: stamp, caches: thumbs, temporary: stills)
        }.value
        if !outcome.succeeded { ReaderTrace.note("recording delete: \(outcome)") }
        return outcome.succeeded
    }

    func screenshot() async {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first,
              let window = scene.windows.first(where: \.isKeyWindow) ?? scene.windows.first else { return }
        let img = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        message = await Photos.savePhoto(img) ? tr("Screenshot saved to Photos.") : tr("Photos access is off, so the screenshot couldn't be saved.")
    }
}

enum Photos {
    /// UI tests cannot answer the system's Photos question, so `-SNAPEYE_PHOTOS allow`, `deny` or `slow` (allowed after six
    /// seconds, to see the waiting state) stands in for the library there. Nothing is saved anywhere.
    private static let standIn: String? = {
        let a = ProcessInfo.processInfo.arguments
        guard a.contains("-SNAPEYE_UITEST"), let i = a.firstIndex(of: "-SNAPEYE_PHOTOS"), i + 1 < a.count else { return nil }
        return a[i + 1]
    }()
    private static func stoodIn() async -> Bool? {
        guard let standIn else { return nil }
        try? await Task.sleep(for: .milliseconds(standIn == "slow" ? 6000 : 150))
        return standIn != "deny"
    }
    static func authorized() async -> Bool {
        let s = PHPhotoLibrary.authorizationStatus(for: .addOnly)
        if s == .notDetermined { return await PHPhotoLibrary.requestAuthorization(for: .addOnly) == .authorized }
        return s == .authorized || s == .limited
    }
    static func saveVideo(_ url: URL) async -> Bool {
        if let answer = await stoodIn() { return answer }
        guard await authorized() else { return false }
        return (try? await PHPhotoLibrary.shared().performChanges { PHAssetChangeRequest.creationRequestForAssetFromVideo(atFileURL: url) }) != nil
    }
    static func savePhoto(_ image: UIImage) async -> Bool {
        if let answer = await stoodIn() { return answer }
        guard await authorized() else { return false }
        return (try? await PHPhotoLibrary.shared().performChanges { PHAssetChangeRequest.creationRequestForAsset(from: image) }) != nil
    }
}

/// The system's broadcast picker with SnapEye preselected. The picker view is the only way to open the system sheet, so the real
/// one is kept (nearly invisible) behind our own large button, which sends it the tap.
struct BroadcastPicker: UIViewRepresentable {
    final class Box { weak var picker: RPSystemBroadcastPickerView? }
    let box: Box
    func makeUIView(context: Context) -> RPSystemBroadcastPickerView {
        let v = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 44, height: 44))
        v.preferredExtension = "com.blainemiller.snapeye.broadcast"
        v.showsMicrophoneButton = true
        v.alpha = 0.02
        box.picker = v
        return v
    }
    func updateUIView(_ v: RPSystemBroadcastPickerView, context: Context) {}
    static func present(_ box: Box) {
        guard let button = box.picker?.subviews.compactMap({ $0 as? UIButton }).first else { return }
        button.sendActions(for: .touchUpInside)
    }
}

struct CaptureScreen: View {
    @EnvironmentObject var env: AppEnvironment
    @StateObject private var model = CaptureModel()
    @Environment(\.scenePhase) private var phase
    @State private var picker = BroadcastPicker.Box()
    @State private var opened: ScreenRecording?
    @State private var deleting: PendingDelete?
    /// Studio recordings (Documents/SnapEye Studio) are listed in their own sheet: they are folders of several files, not one clip.
    @State private var studioRecordings: [StudioRecordingEntry] = []
    @State private var showStudioRecordings = false

    /// The list's delete question: the recording it was asked about (its file, never its place in the list, which can change
    /// while the question is open) and what that file looked like then.
    private func reloadStudioRecordings() {
        guard let root = StudioRecordings.defaultRoot() else { return }
        Task.detached(priority: .utility) {
            let found = StudioRecordings.scan(root: root)
            await MainActor.run { studioRecordings = found }
        }
    }

    struct PendingDelete: Identifiable {
        let recording: ScreenRecording
        let stamp: RecordingLibrary.Stamp?
        let message: String
        var id: String { recording.id }
    }

    private func askDelete(_ r: ScreenRecording, length: Double?) {
        let url = r.url
        Task {
            let stamp = await Task.detached { RecordingLibrary.Stamp.of(url) }.value
            deleting = PendingDelete(recording: r, stamp: stamp, message: r.deleteMessage(length: length, marks: false))
        }
    }

    private func delete(_ asked: PendingDelete) {
        Task {
            let removed = await model.delete(asked.recording, expecting: asked.stamp)
            model.message = removed ? nil : tr("The recording could not be deleted.")
            model.refresh()
        }
    }

    var body: some View {
        Screen("Capture") {
            SECard {
                HStack {
                    Label("Record your screen", systemImage: "rectangle.on.rectangle").font(.headline)
                    Spacer()
                    StatusPill(text: model.screenIsBeingRecorded ? tr("Recording") : tr("Ready"), tone: model.screenIsBeingRecorded ? .rec : .idle)
                        .accessibilityIdentifier("capture-state")
                }
                Button { BroadcastPicker.present(picker) } label: { Label("Record screen", systemImage: "record.circle") }
                    .buttonStyle(SEPrimaryButtonStyle(recording: !model.screenIsBeingRecorded)).accessibilityIdentifier("record-screen")
                Text("Pick SnapEye Broadcast, tap Start, then use any app. Come back here to trim the recording and save screenshots from it.")
                    .font(.subheadline).foregroundStyle(SE.muted)
                BroadcastPicker(box: picker).frame(width: 44, height: 44).frame(maxWidth: .infinity, alignment: .trailing).accessibilityHidden(true)
            }
            if model.recordings.isEmpty {
                Text("Your recordings will be listed here.").font(.subheadline).foregroundStyle(SE.muted)
                    .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("recordings-empty")
            } else {
                SECard {
                    Text("Recordings").font(.headline)
                    ForEach(model.recordings) { r in
                        RecordingRow(recording: r, open: { opened = r }, askDelete: { length in askDelete(r, length: length) })
                    }
                }
            }
            SECard {
                Text("Studio recordings").font(.headline)
                Text(studioRecordings.isEmpty ? tr("Recordings made in the Studio are listed here, with how each one ended.") : trf("%lld recordings made in the Studio, newest first.", studioRecordings.count))
                    .font(.subheadline).foregroundStyle(SE.muted).accessibilityIdentifier("studio-recordings-summary")
                Button { showStudioRecordings = true } label: { Label("Open Studio recordings", systemImage: "film.stack") }
                    .buttonStyle(SEPrimaryButtonStyle(recording: false)).accessibilityIdentifier("open-studio-recordings")
            }
            if let m = model.message {
                Text(m).font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("capture-message")
            }
        }
        .onAppear { model.refresh(); reloadStudioRecordings() }
        .sheet(isPresented: $showStudioRecordings, onDismiss: reloadStudioRecordings) { StudioRecordingsSheet() }
        .onChange(of: phase) { _, p in if p == .active { model.refresh(); reloadStudioRecordings() } }
        .onChange(of: env.screenshotTick) { _, _ in Task { await model.screenshot() } }
        .fullScreenCover(item: $opened) { r in RecordingPlayer(recording: r, model: model) { opened = nil } }
        .alert(tr("Delete this recording?"), isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), presenting: deleting) { asked in
            Button(tr("Delete recording"), role: .destructive) { delete(asked) }
            Button(tr("Cancel"), role: .cancel) {}
        } message: { asked in Text(asked.message) }
    }
}
