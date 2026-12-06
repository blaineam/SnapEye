import SwiftUI
import ReplayKit
import Photos
import SnapEyeKit

@MainActor
final class CaptureModel: ObservableObject {
    @Published var recording = false
    @Published var microphone = true
    @Published var camera = false
    @Published var message: String?
    @Published var pendingBroadcasts = 0
    private let recorder = RPScreenRecorder.shared()

    func refreshInbox() {
        pendingBroadcasts = BroadcastInbox.shared()?.pending().count ?? 0
    }

    /// Move finished broadcast recordings into Photos, then delete the files.
    func importBroadcasts() async {
        guard let inbox = BroadcastInbox.shared() else { return }
        var saved = 0
        for url in inbox.pending() {
            if await Photos.saveVideo(url) { try? FileManager.default.removeItem(at: url); saved += 1 }
        }
        refreshInbox()
        if saved > 0 { message = saved == 1 ? tr("Saved 1 screen recording to Photos.") : trf("Saved %lld screen recordings to Photos.", saved) }
    }

    func toggleRecording() async {
        if recording { await stop() } else { await start() }
    }

    private func start() async {
        recorder.isMicrophoneEnabled = microphone
        recorder.isCameraEnabled = camera
        do {
            try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
                recorder.startRecording { e in if let e { c.resume(throwing: e) } else { c.resume() } }
            }
            recording = true; message = nil
            if camera, let v = recorder.cameraPreviewView { CameraOverlay.show(v) }
        } catch { message = error.localizedDescription }
    }

    private func stop() async {
        CameraOverlay.hide()
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(CaptureNaming.name(kind: "Recording", ext: "mov"))
        do {
            try await recorder.stopRecording(withOutput: url)
            recording = false
            let ok = await Photos.saveVideo(url)
            try? FileManager.default.removeItem(at: url)
            message = ok ? tr("Saved to Photos.") : tr("Photos access is off, so the recording couldn't be saved.")
        } catch { recording = false; message = error.localizedDescription }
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

/// The camera bubble ReplayKit asks us to place on screen while recording.
@MainActor
enum CameraOverlay {
    private static var view: UIView?
    static func show(_ v: UIView) {
        guard let window = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first else { return }
        v.frame = CGRect(x: 16, y: 80, width: 110, height: 110)
        v.layer.cornerRadius = 55; v.clipsToBounds = true
        window.addSubview(v); view = v
    }
    static func hide() { view?.removeFromSuperview(); view = nil }
}

struct BroadcastPicker: UIViewRepresentable {
    func makeUIView(context: Context) -> RPSystemBroadcastPickerView {
        let v = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 56, height: 56))
        v.preferredExtension = "com.blainemiller.snapeye.broadcast"
        v.showsMicrophoneButton = true
        return v
    }
    func updateUIView(_ v: RPSystemBroadcastPickerView, context: Context) {}
}

struct CaptureScreen: View {
    @EnvironmentObject var env: AppEnvironment
    @StateObject private var model = CaptureModel()
    @Environment(\.scenePhase) private var phase

    var body: some View {
        Screen("Capture") {
            SECard {
                HStack {
                    Label("Record this app", systemImage: "record.circle").font(.headline)
                    Spacer()
                    StatusPill(text: model.recording ? tr("Recording") : tr("Ready"), tone: model.recording ? .rec : .idle)
                }
                Toggle("Microphone", isOn: $model.microphone).disabled(model.recording)
                Toggle("Camera bubble", isOn: $model.camera).disabled(model.recording)
                Button { Task { await model.toggleRecording() } } label: {
                    Label(model.recording ? tr("Stop and save") : tr("Start recording"), systemImage: model.recording ? "stop.fill" : "circle.fill")
                }
                .buttonStyle(SEPrimaryButtonStyle(recording: !model.recording))
                .keyboardShortcut("r", modifiers: .command)
                .accessibilityIdentifier("record")
            }
            SECard {
                Label("Record the whole screen", systemImage: "rectangle.on.rectangle").font(.headline)
                Text("Records any app, with its sound and your microphone as separate tracks. The recording is saved on this device and moved into Photos here.")
                    .font(.subheadline).foregroundStyle(SE.muted)
                HStack {
                    BroadcastPicker().frame(width: 56, height: 56).accessibilityLabel("Start screen broadcast")
                    Text("Choose “SnapEye Broadcast”").foregroundStyle(SE.muted)
                }
                if model.pendingBroadcasts > 0 {
                    Button(model.pendingBroadcasts == 1 ? tr("Save 1 recording to Photos") : trf("Save %lld recordings to Photos", model.pendingBroadcasts)) {
                        Task { await model.importBroadcasts() }
                    }.buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("import-broadcasts")
                }
            }
            SECard {
                Label("Screenshot", systemImage: "camera.viewfinder").font(.headline)
                Text("iOS only lets an app capture its own window. To capture other apps, use the side button and volume, or record the whole screen.")
                    .font(.subheadline).foregroundStyle(SE.muted)
                Button { Task { await model.screenshot() } } label: { Label("Screenshot SnapEye", systemImage: "photo") }
                    .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("screenshot")
            }
            if let m = model.message {
                Text(m).font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("capture-message")
            }
        }
        .onAppear { model.refreshInbox() }
        .onChange(of: phase) { _, p in if p == .active { model.refreshInbox(); Task { await model.importBroadcasts() } } }
        .onChange(of: env.screenshotTick) { _, _ in Task { await model.screenshot() } }
    }
}
