import SwiftUI
import AppKit
import ServiceManagement
import UserNotifications
import SnapEyeKit
import ScreenCaptureKit
import SnapEyeMacCore

typealias AppSettings = SnapEyeMacCore.Settings

@MainActor
final class AppModel: ObservableObject {
    static let shared = AppModel()
    @Published var settings: AppSettings { didSet { save(); applySettings() } }
    @Published var isRecording = false
    @Published var status = tr("Ready")
    @Published var permissionGranted = false
    @Published var lastFile: URL?
    @Published var lastRecording: URL?
    /// Where captures and recordings are saved now.
    var recordingsFolder: URL { settings.destination == .folder ? URL(fileURLWithPath: settings.folder ?? outputDir.path) : outputDir }

    private let args = ProcessInfo.processInfo.arguments
    private(set) var fake: Bool
    private let source: CaptureSource
    private let service: CaptureService
    private let recorder = ScreenRecorder()
    let phone = PhoneCameraReceiver()
    let presentation = PresentationController()
    private let hotkeys = HotKeyCenter()
    let pairing = PhonePairingModel()
    private var remote: PhoneRemote?
    private var remoteRunning: (Bool, UInt16)?
    private let settingsURL: URL
    private let outputDir: URL

    init() {
        let a = ProcessInfo.processInfo.arguments
        fake = a.contains("--fake-capture")
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("SnapEye")
        try? FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        settingsURL = fake ? FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-ui-settings-\(UUID().uuidString).json") : support.appendingPathComponent("settings.json")
        if let i = a.firstIndex(of: "--output-dir"), i + 1 < a.count { outputDir = URL(fileURLWithPath: a[i + 1]) }
        else {
            // Direct build: the real Desktop. Sandboxed build: the Desktop is not reachable without the user
            // choosing it, so default to the real ~/Pictures/SnapEye (assets.pictures entitlement).
            let home = URL(fileURLWithPath: String(cString: getpwuid(getuid())!.pointee.pw_dir))
            if ProcessInfo.processInfo.environment["APP_SANDBOX_CONTAINER_ID"] != nil {
                outputDir = home.appendingPathComponent("Pictures/SnapEye")
                try? FileManager.default.createDirectory(at: outputDir, withIntermediateDirectories: true)
            } else { outputDir = home.appendingPathComponent("Desktop") }
        }
        settings = (try? JSONDecoder().decode(AppSettings.self, from: Data(contentsOf: settingsURL))) ?? AppSettings()
        source = fake ? FakeCaptureSource(width: 800, height: 450) : SCKCaptureSource()
        service = CaptureService(source: source, pasteboard: PasteboardWriter(), desktop: outputDir)
        refreshPermission()
        if !fake { restoreFolderAccess() }
        presentation.start()
        // A picture on a display is part of the Studio plan, from Studio's Outputs and from this window's list alike: the engine's
        // gate answers (the Studio host starts if it has not yet, and its paywall opens when it refuses).
        presentation.gate = { StudioController.shared.allowStart("pres_output", ["on": true]) }
        phone.onFrame = { [weak self] pb, pts in self?.recorder.submitExternalCamera(pb, at: pts) }
        if !fake { applySettings() }
    }

    // MARK: save folder (a security-scoped bookmark, so the sandboxed build keeps access across launches)
    private static let bookmarkKey = "saveFolderBookmark"
    private var scopedFolder: URL?

    func restoreFolderAccess() {
        guard let data = UserDefaults.standard.data(forKey: Self.bookmarkKey) else { return }
        var stale = false
        guard let url = try? URL(resolvingBookmarkData: data, options: .withSecurityScope, relativeTo: nil, bookmarkDataIsStale: &stale),
              url.startAccessingSecurityScopedResource() else { return }
        scopedFolder = url
        if stale { storeBookmark(url) }
        if settings.folder != url.path { settings.folder = url.path }
    }

    private func storeBookmark(_ url: URL) {
        if let d = try? url.bookmarkData(options: .withSecurityScope, includingResourceValuesForKeys: nil, relativeTo: nil) {
            UserDefaults.standard.set(d, forKey: Self.bookmarkKey)
        }
    }

    func chooseFolder() {
        let p = NSOpenPanel()
        p.canChooseDirectories = true; p.canChooseFiles = false; p.canCreateDirectories = true
        p.prompt = tr("Save Here"); p.message = tr("Choose where SnapEye saves screenshots and recordings.")
        guard p.runModal() == .OK, let url = p.url else { return }
        scopedFolder?.stopAccessingSecurityScopedResource()
        storeBookmark(url)
        _ = url.startAccessingSecurityScopedResource(); scopedFolder = url
        settings.folder = url.path; settings.destination = .folder
    }

    // MARK: permissions
    func refreshPermission() { permissionGranted = source.permissionGranted }
    func requestPermission() { _ = SCKCaptureSource.requestPermission(); refreshPermission() }
    func openPrivacySettings() {
        NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")!)
    }

    // MARK: capture
    func captureScreen() { run { try await self.service.capture(.display(id: CGMainDisplayID()), settings: self.settings) } }

    func captureRegion() {
        status = tr("Drag to choose an area")
        RegionPicker.pick { [weak self] display, rect in
            guard let self, let rect else { self?.status = tr("Ready"); return }
            self.run { try await self.service.capture(.region(display: display, rect: rect), settings: self.settings) }
        }
    }

    func captureWindow() {
        if fake { run { try await self.service.capture(.window(id: 0), settings: self.settings) }; return }
        WindowPicker.shared.pick { [weak self] filter in
            guard let self, let filter else { return }
            self.run {
                let img = try await SCKCaptureSource().screenshot(filter: filter, showCursor: self.settings.video.showCursor)
                return try self.service.deliver(img, settings: self.settings)
            }
        }
    }

    private func run(_ work: @escaping () async throws -> CaptureResult) {
        Task { @MainActor in
            do {
                let r = try await work()
                lastFile = r.url
                status = r.url.map { trf("Saved %@", $0.lastPathComponent) } ?? tr("Copied to the clipboard")
                if settings.showThumbnail, !fake { Thumbnail.show(file: r.url) }
            } catch CaptureError.permissionDenied {
                status = tr("SnapEye needs Screen Recording permission"); refreshPermission()
            } catch { status = trf("Capture failed: %@", "\(error)") }
        }
    }

    // MARK: recording
    func toggleRecording() {
        Task { @MainActor in
            if isRecording {
                CaptionPanel.hide()
                do {
                    let r = try await recorder.stop(); lastFile = r.screenFile; lastRecording = r.screenFile; status = trf("Saved %@", r.screenFile.lastPathComponent)
                    if settings.showThumbnail { ReviewWindowController.shared.open(r.screenFile, stillsFolder: recordingsFolder) }
                }
                catch { status = trf("Recording failed: %@", "\(error)") }
                isRecording = false
            } else {
                let name = Naming.fileName(prefix: "SnapEye", stamp: .init(date: Date()), ext: "mp4")
                let dir = settings.destination == .folder ? URL(fileURLWithPath: settings.folder ?? outputDir.path) : outputDir
                let url = Naming.uniqueURL(dir: dir, name: name, exists: { FileManager.default.fileExists(atPath: $0.path) })
                let cam = settings.video.webcam.saveSeparateFullRes
                    ? Naming.uniqueURL(dir: dir, name: url.deletingPathExtension().lastPathComponent + " camera.mp4", exists: { FileManager.default.fileExists(atPath: $0.path) }) : nil
                do {
                    if fake { isRecording = true; status = tr("Recording (test)"); return }
                    recorder.onCaption = { t in Task { @MainActor in CaptionPanel.show(t) } }
                    try await recorder.start(display: CGMainDisplayID(), settings: settings, to: url, cameraURL: cam)
                    isRecording = true; status = tr("Recording")
                } catch CaptureError.permissionDenied { status = tr("SnapEye needs Screen Recording permission"); refreshPermission() }
                catch { status = trf("Could not start recording: %@", "\(error)") }
            }
        }
    }

    // MARK: settings side effects
    private func save() { try? JSONEncoder().encode(settings).write(to: settingsURL, options: .atomic) }

    private func applySettings() {
        hotkeys.unregisterAll()
        let h = settings.hotkeys
        for (hk, act) in [(h.screen, captureScreen), (h.region, captureRegion), (h.window, captureWindow), (h.record, toggleRecording)] as [(Hotkey, () -> Void)] {
            _ = try? hotkeys.register(hk) { act() }
        }
        if !fake {
            do { if settings.startAtLogin { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() } } catch {}
        }
        applyRemote()
    }

    /// Starts or stops the remote when its settings change (not on every other change: a restart drops the phones).
    private func applyRemote(again: Bool = false) {
        if !settings.remote.token.isEmpty { settings.remote.token = ""; return }   // the one shared secret of earlier builds is gone; re-enters via didSet
        let wanted = (settings.remote.enabled, settings.remote.port)
        if !again, let running = remoteRunning, running == wanted { return }
        remoteRunning = wanted
        pairing.use(nil); remote = nil   // stops the old one and frees its port
        pairing.recover = { [weak self] in PhoneRemote.forget(); self?.applyRemote(again: true) }
        guard settings.remote.enabled, !fake else { return }
        do {
            let server = try PhoneRemote(controller: RemoteBridge(model: self), port: settings.remote.port)
            remote = server
            pairing.use(server)
        } catch {
            pairing.use(nil, problem: error.localizedDescription)
        }
    }
}

/// Bridges the remote server's threads to the main-actor model.
final class RemoteBridge: RemoteController, @unchecked Sendable {
    weak var model: AppModel?
    /// The Studio engine while Studio is open on this Mac, else nil. Asking never opens Studio or starts the engine.
    private let studioHost: @Sendable () -> StudioHost?
    init(model: AppModel?, studioHost: @escaping @Sendable () -> StudioHost? = RemoteBridge.openStudio) { self.model = model; self.studioHost = studioHost }

    static let openStudio: @Sendable () -> StudioHost? = {
        let look: @MainActor () -> StudioHost? = { StudioWindowController.shared.isOpen ? StudioController.shared.host : nil }
        return Thread.isMainThread ? MainActor.assumeIsolated(look) : DispatchQueue.main.sync { MainActor.assumeIsolated(look) }
    }

    func studio(_ request: [String: Any]) -> [String: Any] {
        guard let host = studioHost() else { return ["ok": false, "error": tr("Studio isn't open on the computer. Open it from the SnapEye menu.")] }
        return host.dispatch(request) ?? ["ok": false, "error": "expected a JSON request"]
    }
    func state() -> [String: Any] {
        let (rec, status) = DispatchQueue.main.sync { (model?.isRecording ?? false, model?.status ?? "") }
        return ["title": "SnapEye", "status": status, "controls": [
            ["id": "screen", "label": tr("Capture screen"), "active": false], ["id": "region", "label": tr("Capture area"), "active": false],
            ["id": "window", "label": tr("Capture window"), "active": false], ["id": "record", "label": rec ? tr("Stop recording") : tr("Record screen"), "active": rec]]]
    }
    func press(_ id: String) -> String? {
        let known: [String: @MainActor (AppModel) -> Void] = ["screen": { $0.captureScreen() }, "region": { $0.captureRegion() }, "window": { $0.captureWindow() }, "record": { $0.toggleRecording() }]
        guard let f = known[id] else { return "no button \(id)" }
        Task { @MainActor in if let m = self.model { f(m) } }
        return nil
    }
}

struct PasteboardWriter: PasteboardSink {
    func put(png: Data) { DispatchQueue.main.async { let p = NSPasteboard.general; p.clearContents(); p.setData(png, forType: .png) } }
}
