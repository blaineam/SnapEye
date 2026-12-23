import Foundation
import AVFoundation
import CoreVideo
import SnapEyeKit

/// A video input the Mac offers: the built-in camera, a USB camera, a capture card, a virtual camera or an iPhone
/// used through Continuity Camera. `id` is the device's own unique ID, which survives a restart.
struct VideoInput: Equatable, Identifiable, Sendable {
    var id: String
    var name: String
}

/// Where the list of video inputs comes from (the system in the app, a fixed list in tests).
protocol VideoInputCatalog {
    func inputs() -> [VideoInput]
}

struct SystemVideoInputs: VideoInputCatalog {
    func inputs() -> [VideoInput] {
        // Everything that delivers video: the built-in camera, USB cameras and capture cards (.external), Continuity
        // Camera, Desk View, and virtual cameras such as OBS or SnapEye's own (they register as external devices).
        let types: [AVCaptureDevice.DeviceType] = [.builtInWideAngleCamera, .external, .continuityCamera, .deskViewCamera]
        let found = AVCaptureDevice.DiscoverySession(deviceTypes: types, mediaType: .video, position: .unspecified).devices
        return MacCameras.inputs(from: found.map { ($0.uniqueID, $0.localizedName) })
    }
}

/// One camera's capture, as the list uses it (the system's in the app, a stand-in in tests).
protocol MacCapturing: AnyObject, Sendable {
    var onTrouble: (@Sendable (CameraHold?) -> Void)? { get set }
    func start(_ handler: @escaping MacCameraCapture.Handler) throws
    func stop()
}

/// The Mac's video inputs as Studio sources: each is a switch in the Sources panel; on, the camera runs and its pictures
/// go into the engine as that source's picture. Which ones were on is remembered and comes back when the camera does.
@MainActor
final class MacCameras: NSObject, ObservableObject {
    @Published private(set) var cameras: [StudioCamera] = []
    /// The engine's source id for a device: stable, and safe in a scene file.
    nonisolated static func sourceID(for deviceID: String) -> String {
        "cam-" + String(deviceID.unicodeScalars.map { $0.properties.isAlphabetic || ("0"..."9").contains($0) ? Character($0) : "-" })
    }

    /// The offered list: every input once, sorted by name; the system's own list can repeat a device.
    nonisolated static func inputs(from found: [(id: String, name: String)]) -> [VideoInput] {
        var seen = Set<String>()
        return found.filter { seen.insert($0.id).inserted }
            .map { VideoInput(id: $0.id, name: $0.name) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    private let host: StudioHost
    private let catalog: VideoInputCatalog
    private let defaults: UserDefaults
    private let makeCapture: (String) -> MacCapturing
    /// Told in words when a camera is off but its source stayed in the engine (the Studio shows it as a message).
    var onNotice: ((String) -> Void)?
    private var running: [String: MacCapturing] = [:]     // device id -> capture
    /// Why a camera gives no picture, by device id: one that is on but stopped (an error, or another app took it), or one that
    /// could not be started (its switch stays off). Shown in words with the camera and on its scene, never a silent frozen picture.
    private var holds: [String: CameraHold] = [:]
    private var observers: [NSObjectProtocol] = []
    private var inputs: [VideoInput] = []
    private static let rememberKey = "studio.cameras.on"

    init(host: StudioHost, catalog: VideoInputCatalog = SystemVideoInputs(), defaults: UserDefaults = .standard,
         makeCapture: @escaping (String) -> MacCapturing = { MacCameraCapture(deviceID: $0) }) {
        self.host = host; self.catalog = catalog; self.defaults = defaults; self.makeCapture = makeCapture
        super.init()
        let nc = NotificationCenter.default
        for name in [AVCaptureDevice.wasConnectedNotification, AVCaptureDevice.wasDisconnectedNotification] {
            observers.append(nc.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in Task { @MainActor in self?.reload() } })
        }
        reload()
    }

    deinit { observers.forEach(NotificationCenter.default.removeObserver) }

    private var remembered: Set<String> {
        get { Set(defaults.stringArray(forKey: Self.rememberKey) ?? []) }
        set { defaults.set(Array(newValue).sorted(), forKey: Self.rememberKey) }
    }

    /// Re-read the inputs (a camera was plugged in or removed): a removed one stops and leaves the list, a returning one that
    /// was on before comes back on, but only when the person has already allowed camera access (nothing asks at launch).
    ///
    /// The system is asked off the main thread (camera discovery goes to a system service and can be slow to answer), so the
    /// window is drawn first and the cameras appear when they are found. `refresh()` returns when the list is up to date.
    func refresh() async {
        await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in reload { c.resume() } }
    }

    /// Asks for the inputs now (queued before this returns, so reads are answered in the order they were asked) and shows
    /// them when the answer is there. Of several reads in a row only the newest one is shown.
    private func reload(_ done: (@MainActor @Sendable () -> Void)? = nil) {
        reads += 1
        let mine = reads, asked = Asked(catalog: catalog)
        // The permission is read there too: it is a question to a system service like the list is.
        Self.lane.read({ Found(inputs: asked.catalog.inputs(), allowed: AVCaptureDevice.authorizationStatus(for: .video) == .authorized) }) { [weak self] found in
            if let self, mine == self.reads { self.show(found.inputs, allowed: found.allowed) }
            done?()
        }
    }
    private var reads = 0
    private static let lane = OffMain("mac.cameras")
    private struct Asked: @unchecked Sendable { let catalog: VideoInputCatalog }   // the catalog is only read, one read at a time
    private struct Found: Sendable { var inputs: [VideoInput]; var allowed: Bool }

    private func show(_ found: [VideoInput], allowed: Bool) {
        inputs = Self.inputs(from: found.map { ($0.id, $0.name) })   // each once, by name
        let present = Set(inputs.map(\.id))
        for id in running.keys where !present.contains(id) { stop(id, forget: false) }
        if allowed {
            for input in inputs where remembered.contains(input.id) && running[input.id] == nil { start(input) }
        }
        publish()
    }

    private func publish() {
        cameras = inputs.map { StudioCamera(id: $0.id, name: $0.name, on: running[$0.id] != nil, hold: holds[$0.id], sourceID: Self.sourceID(for: $0.id)) }
    }

    func toggle(_ cam: StudioCamera) {
        guard let input = inputs.first(where: { $0.id == cam.id }) else { return }
        if running[input.id] != nil {
            // A camera that is on can always be switched off: it stops whatever the engine says about its source.
            stop(input.id, forget: true)
            publish()
        } else {
            Task { @MainActor in
                holds[input.id] = nil
                guard await Self.allowed() else { holds[input.id] = .noAccess; publish(); return }
                start(input); remembered.insert(input.id); publish()
            }
        }
    }

    /// Stops a camera and takes its source out of the engine. The capture stops first; the engine's own state (not a message)
    /// says whether the source went, and one that stays (its scene is on air, a layout shows it) is told in words.
    /// `forget`: the person switched it off, so it is not brought back with the camera; a camera that was unplugged is.
    private func stop(_ deviceID: String, forget: Bool) {
        running[deviceID]?.stop(); running[deviceID] = nil
        if forget { holds[deviceID] = nil; remembered.remove(deviceID) }
        let id = Self.sourceID(for: deviceID)
        let client = StudioClient(transport: host)
        guard let before = try? client.state(), CameraSwitch.sourceIDs(in: before).contains(id) else { return }
        let after = (try? client.press("source_remove", arg: ["id": id])) ?? (try? client.state()) ?? before
        if case .stays(let why) = CameraSwitch.outcome(for: id, after: after) {
            onNotice?(CameraSwitch.words(inputs.first { $0.id == deviceID }?.name ?? deviceID, why))
        }
    }

    /// The switches follow the engine: a camera whose source is gone (its scene was deleted, or the engine started over and
    /// nothing put it back) is stopped. Missing in two looks in a row, so a project change does not switch cameras off.
    private var sourceWatch = CameraSwitch.SourceWatch()
    func reconcile(with state: StudioState) {
        guard !running.isEmpty else { sourceWatch = CameraSwitch.SourceWatch(); return }
        let map = Dictionary(uniqueKeysWithValues: running.keys.map { ($0, Self.sourceID(for: $0)) })
        let gone = sourceWatch.check(running: map, sources: CameraSwitch.sourceIDs(in: state))
        guard !gone.isEmpty else { return }
        for id in gone { stop(id, forget: true) }
        publish()
    }

    private static func allowed() async -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: return true
        case .notDetermined: return await AVCaptureDevice.requestAccess(for: .video)
        default: return false
        }
    }

    func start(_ input: VideoInput) {
        let id = Self.sourceID(for: input.id)
        // A source that stayed when the camera was switched off is used again; adding it would be refused as a duplicate.
        let had = (try? StudioClient(transport: host).state()).map { !CameraSwitch.needsSource(id, in: $0) } ?? false
        guard had || host.addExternalSource(id: id, name: input.name) else { holds[input.id] = .unavailable; return }
        let capture = makeCapture(input.id)
        let deviceID = input.id
        capture.onTrouble = { [weak self, weak capture] hold in
            Task { @MainActor in
                guard let self, let capture, self.running[deviceID] === capture else { return }
                self.holds[deviceID] = hold; self.publish()
            }
        }
        do {
            try capture.start { [host] width, height, rowBytes, base, rotation in
                _ = host.pushFrame(source: id, width: width, height: height, bytesPerRow: rowBytes, bgra: base, rotation: rotation)
            }
            running[input.id] = capture; holds[input.id] = nil
        } catch {
            if !had { _ = host.removeSource(id: id) }
            holds[input.id] = .unavailable      // the switch stays off, and says why
        }
        publish()
    }

    /// The engine started over (a project was opened or a blank one begun): the cameras that are running become sources again.
    func readdRunning() {
        sourceWatch = CameraSwitch.SourceWatch()
        for input in inputs where running[input.id] != nil { _ = host.addExternalSource(id: Self.sourceID(for: input.id), name: input.name) }
    }

    func stopAll() {
        for (id, capture) in running { capture.stop(); _ = host.removeSource(id: Self.sourceID(for: id)) }
        running = [:]; publish()
    }
}

/// One camera through AVCaptureSession, handing the engine upright BGRA pictures.
final class MacCameraCapture: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate, MacCapturing, @unchecked Sendable {
    /// `rotation`: clockwise degrees that stand the picture upright (the system's answer for this camera, as it is held now).
    typealias Handler = @Sendable (_ width: Int, _ height: Int, _ bytesPerRow: Int, _ base: UnsafeRawPointer, _ rotation: Int) -> Void
    private let deviceID: String
    private let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "snapeye.mac-camera")
    private var handler: Handler?
    private var coordinator: AVCaptureDevice.RotationCoordinator?
    private var turnWatch: NSKeyValueObservation?
    private var observers: [NSObjectProtocol] = []
    private let troubleLock = NSLock()
    private var troubled = false
    /// The camera stopped giving pictures (`.failed` after an error, then started again; `.inUseElsewhere` while another app
    /// has it) or gives them again (nil). From any thread.
    var onTrouble: (@Sendable (CameraHold?) -> Void)?

    init(deviceID: String) { self.deviceID = deviceID }

    deinit { observers.forEach(NotificationCenter.default.removeObserver) }

    private func trouble(_ hold: CameraHold?) {
        troubleLock.lock(); let was = troubled; troubled = hold != nil; troubleLock.unlock()
        if was || hold != nil { onTrouble?(hold) }
    }

    func start(_ handler: @escaping Handler) throws {
        guard let device = AVCaptureDevice(uniqueID: deviceID) else {
            throw NSError(domain: "snapeye", code: 2, userInfo: [NSLocalizedDescriptionKey: tr("That camera is not available.")])
        }
        self.handler = handler
        session.beginConfiguration()
        if session.canSetSessionPreset(.hd1280x720) { session.sessionPreset = .hd1280x720 }
        let input = try AVCaptureDeviceInput(device: device)
        guard session.canAddInput(input) else { session.commitConfiguration(); throw NSError(domain: "snapeye", code: 3) }
        session.addInput(input)
        let out = AVCaptureVideoDataOutput()
        out.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
        out.alwaysDiscardsLateVideoFrames = true
        out.setSampleBufferDelegate(self, queue: queue)
        guard session.canAddOutput(out) else { session.commitConfiguration(); throw NSError(domain: "snapeye", code: 4) }
        session.addOutput(out)
        // Upright, whatever way the camera is held: the system knows the angle that makes this camera level (an iPhone used
        // as a camera reports a turned picture). It goes to the engine with each picture; nothing is turned here.
        let coordinator = AVCaptureDevice.RotationCoordinator(device: device, previewLayer: nil)
        self.coordinator = coordinator
        // The connection turns the picture by that angle where it is made, and never mirrors it (a front camera is mirrored in the
        // person's own preview only); what the connection does not turn is left to the engine (`CameraUpright.remainingTurn`).
        if let connection = out.connection(with: .video) {
            if connection.isVideoMirroringSupported {
                connection.automaticallyAdjustsVideoMirroring = false
                connection.isVideoMirrored = CameraUpright.mirrors(.front, forPreview: false)
            }
            func turn() {
                let a = CGFloat(CameraUpright.quarterTurns(Double(coordinator.videoRotationAngleForHorizonLevelCapture)))
                if connection.isVideoRotationAngleSupported(a), connection.videoRotationAngle != a { connection.videoRotationAngle = a }
            }
            turn()
            turnWatch = coordinator.observe(\.videoRotationAngleForHorizonLevelCapture, options: [.new]) { _, _ in turn() }
        }
        session.commitConfiguration()
        let nc = NotificationCenter.default
        observers = [
            nc.addObserver(forName: AVCaptureSession.runtimeErrorNotification, object: session, queue: nil) { [weak self] _ in
                guard let self else { return }
                self.trouble(.failed)
                // Started again after a moment; the first picture clears the state.
                self.queue.asyncAfter(deadline: .now() + 1) { [weak self] in
                    guard let self, self.handler != nil, !self.session.isRunning else { return }
                    self.session.startRunning()
                }
            },
            nc.addObserver(forName: AVCaptureSession.wasInterruptedNotification, object: session, queue: nil) { [weak self] _ in self?.trouble(.inUseElsewhere) },
            nc.addObserver(forName: AVCaptureSession.interruptionEndedNotification, object: session, queue: nil) { [weak self] _ in self?.trouble(nil) },
        ]
        queue.async { [session] in session.startRunning() }
    }

    func stop() {
        observers.forEach(NotificationCenter.default.removeObserver); observers = []
        queue.async { [session] in session.stopRunning() }; handler = nil; coordinator = nil; turnWatch?.invalidate(); turnWatch = nil
    }

    /// An angle in degrees as the nearest quarter turn: 0, 90, 180 or 270.
    nonisolated static func quarterTurns(_ degrees: Double) -> Int {
        let n = Int((degrees / 90).rounded()) % 4
        return (n < 0 ? n + 4 : n) * 90
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        guard let pb = CMSampleBufferGetImageBuffer(sampleBuffer), let handler else { return }
        CVPixelBufferLockBaseAddress(pb, .readOnly); defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return }
        troubleLock.lock(); let wasTroubled = troubled; troubleLock.unlock()
        if wasTroubled { trouble(nil) }
        let wanted = Self.quarterTurns(Double(coordinator?.videoRotationAngleForHorizonLevelCapture ?? 0))
        handler(CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb), CVPixelBufferGetBytesPerRow(pb), UnsafeRawPointer(base),
                CameraUpright.remainingTurn(wanted: wanted, applied: Self.quarterTurns(Double(connection.videoRotationAngle))))
    }
}
