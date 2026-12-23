import SwiftUI
import AVFoundation
import Combine
import SnapEyeKit

/// The camera screen's state, kept by the app rather than the view, so a stream keeps running while the person is on another
/// screen and the screen comes back as it was (design/CAMERA-SCREEN.md 1.3).
@MainActor
final class CameraModel: ObservableObject {
    enum Mode: Equatable { case start, scanning, trying, session }
    /// Why the camera cannot be used, if it was refused: from Scan code, or from starting with a pasted code.
    enum Refused: Equatable { case scan, start }

    @Published private(set) var mode: Mode = .start
    @Published private(set) var session: CameraSession?
    @Published private(set) var link: CameraLink?
    @Published var input = ""
    @Published var error: String?
    @Published private(set) var refused: Refused?
    @Published var dim = false { didSet { if dim != oldValue { setBrightness(dim) } } }
    @Published var copied = false
    @Published private(set) var streamingSince: Date?
    /// The live picture of a paired session: the capturer's own session and camera.
    @Published private(set) var capture: (session: AVCaptureSession, device: AVCaptureDevice)?
    /// A short note at the foot of the picture (the microphone refused), cleared after a few seconds.
    @Published private(set) var hint: String?
    @Published var scanFront = false
    let local = LocalCameraPreview()

    private let uiTest: Bool
    private let connectAfter: Duration?
    private var bag: [AnyCancellable] = []
    private var hintTask: Task<Void, Never>?
    private var visible = true
    private var active = true

    init(uiTest: Bool, connectAfter: Duration?) {
        self.uiTest = uiTest
        self.connectAfter = connectAfter
        local.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }.store(in: &bag)
    }

    /// UI tests and store captures run on a simulator with no camera: a pretend phone with a front and a back camera.
    var pretend: Bool { uiTest }
    /// The link is the real one (a live picture), not the stand-in.
    var real: Bool { link is WebRTCCameraLink }

    var state: LinkState? { session?.state }
    var answerCode: String? { session?.answerCode }
    /// Waiting for the computer with the code to send back on screen.
    var waiting: Bool { answerCode != nil && state == .connecting }
    var streaming: Bool { state == .connected || state == .reconnecting }

    // MARK: Scanning

    func scan() {
        error = nil; refused = nil
        if pretend { mode = .scanning; return }
        guard AVCaptureDevice.default(for: .video) != nil else { error = tr("This device has no camera. Paste the link instead."); return }
        Task {
            guard await cameraAllowed() else { refused = .scan; return }
            mode = .scanning
        }
    }
    func cancelScan() { if mode == .scanning { mode = .start } }
    func scanned(_ code: String) { mode = .start; begin(code) }
    func scannerUnavailable(denied: Bool) {
        mode = .start
        if denied { refused = .scan } else { error = tr("This device has no camera. Paste the link instead.") }
    }

    // MARK: Try without a computer

    func startTrying() { error = nil; refused = nil; mode = .trying }
    func stopTrying() { if mode == .trying { local.stop(); mode = .start } }

    // MARK: A paired session

    func begin(_ text: String) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, session == nil else { return }
        error = nil; refused = nil
        let l = makeLink()
        Task {
            if l is WebRTCCameraLink {
                guard await cameraAllowed() else { refused = .start; return }
            }
            await run(link: l, offer: text)
        }
    }

    private func run(link l: CameraLink, offer: String) async {
        let s = CameraSession(link: l)
        if let rtc = l as? WebRTCCameraLink {
            rtc.onCapture = { [weak self] session, device in
                Task { @MainActor in self?.capture = (session, device) }
            }
        }
        bag.removeAll()
        local.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }.store(in: &bag)
        s.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }.store(in: &bag)
        // After the change has landed (the publisher speaks before it), never inside it.
        s.$state.dropFirst().receive(on: DispatchQueue.main).sink { [weak self, weak s] st in
            if let self, let s, self.session === s { self.changed(st) }
        }.store(in: &bag)
        link = l; session = s; mode = .session
        await s.start(offerInput: offer)
        // Stopped while it was starting: whatever the link opened after the stop (the camera) is closed again.
        guard session === s else { l.close(); return }
        // A bad code, an answer pasted instead of an offer, no camera: stay on the first screen with the reason. The half-made
        // session is never shown.
        if s.answerCode == nil {
            let why = s.error
            close()
            error = why ?? tr("Couldn't set up the connection.")
            return
        }
        if real, AVAudioApplication.shared.recordPermission == .denied {
            s.microphone = false
            show(hint: tr("The microphone is off in Settings, so the computer gets no sound."))
        }
    }

    private func changed(_ st: LinkState) {
        switch st {
        case .connected: if streamingSince == nil { streamingSince = Date() }
        case .reconnecting: break
        case .failed:
            // Lost after the code went back: the old code cannot be used again, so there is nothing to retry.
            guard session?.answerCode != nil else { return }
            close()
            error = tr("Connection lost. Make a new code on your computer, then scan it.")
        default: break
        }
        if st != .connected && st != .reconnecting { dim = false }
        updateIdleTimer()
    }

    func setMicrophone(_ on: Bool) {
        session?.microphone = on
        link?.setMicrophone(enabled: on)
        if on, real, AVAudioApplication.shared.recordPermission == .denied {
            session?.microphone = false
            show(hint: tr("The microphone is off in Settings, so the computer gets no sound."))
        }
    }

    func flip() async {
        switch mode {
        case .trying: local.flip()
        case .scanning: scanFront.toggle()
        case .session: await link?.switchCamera()
        case .start: break
        }
    }

    func useCamera(id: String) async { await (link as? WebRTCCameraLink)?.useCamera(id: id) }

    /// The lenses this device offers (front, back, ultra-wide, telephoto), asked of the system once. A simulator and the UI tests
    /// have none, and Flip stays a toggle there.
    private(set) lazy var lenses: [LensChoice] = uiTest ? [] : WebRTCCameraLink.lenses()
    /// The lens in use: the viewfinder's camera while trying, the sent camera while streaming.
    var currentLensID: String? { mode == .trying ? local.device?.uniqueID : capture?.device.uniqueID }

    /// The person chose a lens: applied to the running capture, not to the connection.
    func chooseLens(_ l: LensChoice) async {
        switch mode {
        case .trying: local.use(deviceID: l.id)
        case .session: await useCamera(id: l.id)
        default: break
        }
        objectWillChange.send()
    }

    /// Stop at once, back to the first screen with an empty field.
    func stop() {
        close()
        input = ""; error = nil
    }

    private func close() {
        session?.stop()
        bag.removeAll()
        local.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }.store(in: &bag)
        session = nil; link = nil; capture = nil; streamingSince = nil; copied = false
        dim = false
        mode = .start
        updateIdleTimer()
    }

    // MARK: Screen and app

    /// The camera screen came or went (another screen chosen): scanning ends; Try stops its camera and starts it again on return.
    func screen(visible v: Bool) {
        visible = v
        if !v, mode == .scanning { mode = .start }
        updateIdleTimer()
    }
    /// Leaving the app (or an interruption) wakes the screen: the saved brightness comes back and the dark layer is gone, so the
    /// person never returns to a dark screen the system may already have restored.
    func scene(active a: Bool) { active = a; if !a { dim = false }; updateIdleTimer() }

    /// Auto-lock would end the picture: held off while the camera is on and the app is in front.
    func updateIdleTimer() {
        let on = active && (mode == .session || (visible && (mode == .scanning || mode == .trying)))
        if UIApplication.shared.isIdleTimerDisabled != on { UIApplication.shared.isIdleTimerDisabled = on }
    }

    private func show(hint text: String) {
        hint = text
        hintTask?.cancel()
        hintTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(6))
            if !Task.isCancelled { self?.hint = nil }
        }
    }

    private func makeLink() -> CameraLink {
        uiTest ? FakeCameraLink(connectAfter: connectAfter) : WebRTCCameraLink()
    }

    private func cameraAllowed() async -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: return true
        case .notDetermined: return await AVCaptureDevice.requestAccess(for: .video)
        default: return false
        }
    }
}

private var savedBrightness: CGFloat?
@MainActor private func setBrightness(_ dim: Bool) {
    let screen = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.screen }.first
    guard let screen else { return }
    if dim { savedBrightness = screen.brightness; screen.brightness = 0.01 }
    else if let b = savedBrightness { screen.brightness = b; savedBrightness = nil }
}
