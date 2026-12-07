import SwiftUI
import ReplayKit
import Photos
import SnapEyeKit

/// A finished screen recording kept on this device (Documents/SnapEye Recordings, visible in the Files app).
struct ScreenRecording: Identifiable, Equatable {
    var url: URL
    var id: String { url.lastPathComponent }
    var name: String { url.deletingPathExtension().lastPathComponent }
    var date: Date { (try? url.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast }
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

    /// Bring finished broadcast recordings out of the extension's hand-over folder into the library, then list the library.
    func refresh() {
        // UI tests: a generated recording stands in for what the broadcast extension would hand over.
        if ProcessInfo.processInfo.arguments.contains("-SNAPEYE_SEED_RECORDING"),
           ((try? FileManager.default.contentsOfDirectory(atPath: Self.library.path)) ?? []).isEmpty {
            // Store captures show a realistic picture (the demo studio's clip); tests only need a clip.
            if ProcessInfo.processInfo.arguments.contains("-SNAPEYE_CRISP"),
               let demo = Bundle.main.url(forResource: "demo-studio", withExtension: nil)?.appendingPathComponent("media/clip.mp4"), FileManager.default.fileExists(atPath: demo.path) {
                try? FileManager.default.copyItem(at: demo, to: Self.library.appendingPathComponent("SnapEye Recording 2026-12-06.mp4"))
            } else {
                try? TestClip.make(seconds: 6, at: Self.library.appendingPathComponent("SnapEye Recording sample.mp4"))
            }
        }
        if let inbox = BroadcastInbox.shared() {
            inbox.sweepStale()
            for url in inbox.pending() {
                let dest = Self.library.appendingPathComponent(url.lastPathComponent)
                try? FileManager.default.removeItem(at: dest)
                try? FileManager.default.moveItem(at: url, to: dest)
            }
        }
        let urls = (try? FileManager.default.contentsOfDirectory(at: Self.library, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        recordings = urls.filter { ["mov", "mp4"].contains($0.pathExtension.lowercased()) }.map(ScreenRecording.init).sorted { $0.date > $1.date }
    }

    func delete(_ r: ScreenRecording) { try? FileManager.default.removeItem(at: r.url); refresh() }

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
    static func authorized() async -> Bool {
        let s = PHPhotoLibrary.authorizationStatus(for: .addOnly)
        if s == .notDetermined { return await PHPhotoLibrary.requestAuthorization(for: .addOnly) == .authorized }
        return s == .authorized || s == .limited
    }
    static func saveVideo(_ url: URL) async -> Bool {
        guard await authorized() else { return false }
        return (try? await PHPhotoLibrary.shared().performChanges { PHAssetChangeRequest.creationRequestForAssetFromVideo(atFileURL: url) }) != nil
    }
    static func savePhoto(_ image: UIImage) async -> Bool {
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
                        Button { opened = r } label: {
                            HStack {
                                Image(systemName: "film").foregroundStyle(SE.accent)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(r.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                                    Text(r.date.formatted(date: .abbreviated, time: .shortened)).font(.caption).foregroundStyle(SE.muted)
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(SE.muted)
                            }
                            .frame(minHeight: 44).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain).accessibilityIdentifier("recording-" + r.id)
                        .contextMenu { Button("Delete", role: .destructive) { model.delete(r) } }
                    }
                }
            }
            if let m = model.message {
                Text(m).font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("capture-message")
            }
        }
        .onAppear { model.refresh() }
        .onChange(of: phase) { _, p in if p == .active { model.refresh() } }
        .onChange(of: env.screenshotTick) { _, _ in Task { await model.screenshot() } }
        .fullScreenCover(item: $opened) { r in RecordingPlayer(recording: r, model: model) { opened = nil } }
    }
}
