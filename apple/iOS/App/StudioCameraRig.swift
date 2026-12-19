import Foundation
import AVFoundation
import SnapEyeKit

/// Every Studio camera on iPhone and iPad, through ONE capture session.
///
/// The fault this replaces: each camera had a capture session of its own. A phone or tablet lets one ordinary session own the
/// cameras, so starting the second camera silently stopped the first, whose last picture stayed in the engine as if it were
/// live. Here, where the system supports it, all cameras are inputs of one `AVCaptureMultiCamSession`, each wired to its own
/// output by an explicit connection, so adding or removing one never stops the others. Where it is not supported the
/// `CameraDirector` lets one camera run at a time and says so on the others. The iPhone app on a Mac gives each camera a
/// session of its own: a Mac runs them all.
///
/// The decisions (which cameras run together, picture size and rate, what each camera reports) are `CameraDirector`'s, in
/// SnapEyeKit, where tests drive them with a made-up device. Every call here comes from the director's own queue, never the
/// main thread: starting a session, changing it and asking the system which cameras go together all block.
final class StudioCameraRig: NSObject, CameraHardware, @unchecked Sendable {
    private enum Kind { case multi, single, independent }

    /// One camera of the rig: its input, output and connection, and where its pictures go.
    private final class Unit: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate, @unchecked Sendable {
        let id: String
        let device: AVCaptureDevice?
        var session: AVCaptureSession?
        var ownSession = false
        var input: AVCaptureDeviceInput?
        var output: AVCaptureVideoDataOutput?
        var connection: AVCaptureConnection?
        var coordinator: AVCaptureDevice.RotationCoordinator?
        var pattern: TestPatternSource?
        var pressure: NSKeyValueObservation?
        var observers: [NSObjectProtocol] = []
        var gate: Gate?
        let queue: DispatchQueue
        let deliver: @Sendable (PictureFrame) -> Void
        init(id: String, device: AVCaptureDevice?, deliver: @escaping @Sendable (PictureFrame) -> Void) {
            self.id = id; self.device = device; self.deliver = deliver
            queue = DispatchQueue(label: "snapeye.camera." + id, qos: .userInitiated)
        }
        func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
            guard let pb = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
            CVPixelBufferLockBaseAddress(pb, .readOnly); defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
            guard let base = CVPixelBufferGetBaseAddress(pb) else { return }
            let stride = CVPixelBufferGetBytesPerRow(pb), h = CVPixelBufferGetHeight(pb)
            // Upright however the device is held: the system knows the angle that makes this camera level; the engine turns it.
            deliver(PictureFrame(width: CVPixelBufferGetWidth(pb), height: h, bytesPerRow: stride, bgra: Data(bytes: base, count: stride * h),
                                 rotation: StudioCameraRig.quarterTurns(Double(coordinator?.videoRotationAngleForHorizonLevelCapture ?? 0))))
        }
    }

    /// Open while a camera is in the rig.
    private final class Gate: @unchecked Sendable {
        private let lock = NSLock(); private var open = true
        /// Runs `body` only while open; once `close` returns it never runs again.
        func ifOpen(_ body: () -> Void) -> Bool { lock.lock(); defer { lock.unlock() }; if open { body() }; return open }
        func close() { lock.lock(); open = false; lock.unlock() }
    }

    var onEvent: (@Sendable (CameraHardwareEvent) -> Void)?
    private let onFrame: @Sendable (String, PictureFrame) -> Void
    /// UI tests: generated cameras that behave as device cameras, allowed together only in these groups.
    private let testSets: [Set<String>]?

    private let lock = NSLock()
    private var choices: [String: CameraChoice] = [:]       // under lock
    private var counts: [String: Int] = [:]                 // under lock
    private var pressureSteps: [String: Int] = [:]          // under lock

    // On the director's queue only.
    private var kind: Kind?
    private var multi: AVCaptureMultiCamSession?
    private var multiObservers: [NSObjectProtocol] = []
    private var units: [String: Unit] = [:]
    private var step = 0

    init(testSets: [Set<String>]? = nil, onFrame: @escaping @Sendable (String, PictureFrame) -> Void) {
        self.testSets = testSets; self.onFrame = onFrame
    }

    /// The cameras the Studio offers (from the main thread, when they are found).
    func setChoices(_ list: [CameraChoice]) {
        lock.lock(); choices = Dictionary(list.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a }); lock.unlock()
    }
    private func choice(_ id: String) -> CameraChoice? { lock.lock(); defer { lock.unlock() }; return choices[id] }

    private static func device(for c: CameraChoice) -> AVCaptureDevice? {
        if let uid = c.deviceID { return AVCaptureDevice(uniqueID: uid) }
        guard let type = c.deviceType else { return nil }
        return AVCaptureDevice.default(type, for: .video, position: c.position)
    }

    // MARK: CameraHardware

    func ability() -> CameraRigAbility {
        lock.lock(); let list = Array(choices.values); lock.unlock()
        let generated = Set(list.filter { $0.deviceType == nil }.map(\.id))
        if let testSets { kind = .multi; return CameraRigAbility(multiCam: true, sets: testSets) }
        if ProcessInfo.processInfo.isiOSAppOnMac {
            kind = .independent
            return CameraRigAbility(multiCam: false, independent: true, free: generated)
        }
        guard AVCaptureMultiCamSession.isMultiCamSupported else {
            kind = .single
            return CameraRigAbility(multiCam: false, free: generated)
        }
        kind = .multi
        // Which cameras the system lets run together, asked now (never from a list of models).
        var idOf: [String: String] = [:]
        for c in list { if let d = Self.device(for: c) { idOf[d.uniqueID] = c.id } }
        let found = AVCaptureDevice.DiscoverySession(deviceTypes: [.builtInWideAngleCamera, .builtInUltraWideCamera, .builtInTelephotoCamera, .external],
                                                     mediaType: .video, position: .unspecified)
        let sets = found.supportedMultiCamDeviceSets.map { Set($0.compactMap { idOf[$0.uniqueID] }) }.filter { !$0.isEmpty }
        return CameraRigAbility(multiCam: true, sets: sets, free: generated)
    }

    func attach(_ id: String, step: Int) -> CameraCost? {
        if units[id] != nil { return cost() }
        guard let c = choice(id) else { return nil }
        let sink = onFrame
        // A picture already on its way when the camera is taken out is dropped: nothing reaches the engine after `detach`.
        let gate = Gate()
        let deliver: @Sendable (PictureFrame) -> Void = { [weak self] f in
            guard gate.ifOpen({ self?.count(id) }) else { return }
            sink(id, f)
        }
        self.step = step
        if c.deviceType == nil {           // a generated picture (the simulator, tests)
            let unit = Unit(id: id, device: nil, deliver: deliver); unit.gate = gate
            let pattern = TestPatternSource()
            do { try pattern.start(deliver) } catch { return nil }
            unit.pattern = pattern; units[id] = unit
            return cost()
        }
        guard let device = Self.device(for: c), let input = try? AVCaptureDeviceInput(device: device) else { return nil }
        let unit = Unit(id: id, device: device, deliver: deliver); unit.gate = gate
        let out = AVCaptureVideoDataOutput()
        out.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
        out.alwaysDiscardsLateVideoFrames = true
        out.setSampleBufferDelegate(unit, queue: unit.queue)
        unit.input = input; unit.output = out
        let added = (kind ?? .single) == .multi ? addToShared(unit, device: device, step: step) : addAlone(unit, device: device, step: step)
        guard added else { out.setSampleBufferDelegate(nil, queue: nil); return nil }
        unit.coordinator = AVCaptureDevice.RotationCoordinator(device: device, previewLayer: nil)
        unit.pressure = device.observe(\.systemPressureState, options: [.initial, .new]) { [weak self] d, _ in
            self?.pressureChanged(id, level: d.systemPressureState.level)
        }
        units[id] = unit
        return cost()
    }

    /// Into the one shared session, beside the cameras that run, without stopping them.
    private func addToShared(_ unit: Unit, device: AVCaptureDevice, step: Int) -> Bool {
        guard let input = unit.input, let out = unit.output else { return false }
        let s = sharedSession()
        s.beginConfiguration()
        guard s.canAddInput(input) else { s.commitConfiguration(); return false }
        s.addInputWithNoConnections(input)
        guard s.canAddOutput(out) else { s.removeInput(input); s.commitConfiguration(); return false }
        s.addOutputWithNoConnections(out)
        let ports = input.ports(for: .video, sourceDeviceType: device.deviceType, sourceDevicePosition: device.position)
        guard let port = ports.first ?? input.ports.first(where: { $0.mediaType == .video }) else {
            s.removeOutput(out); s.removeInput(input); s.commitConfiguration(); return false
        }
        let connection = AVCaptureConnection(inputPorts: [port], output: out)
        guard s.canAddConnection(connection) else { s.removeOutput(out); s.removeInput(input); s.commitConfiguration(); return false }
        s.addConnection(connection)
        unit.connection = connection; unit.session = s
        Self.applyFormat(device, step: step, multiCam: true)
        s.commitConfiguration()
        if !s.isRunning { s.startRunning() }
        return true
    }

    /// A session of its own: the only camera on a device without multi-camera support, or any camera on a Mac.
    private func addAlone(_ unit: Unit, device: AVCaptureDevice, step: Int) -> Bool {
        guard let input = unit.input, let out = unit.output else { return false }
        let s = AVCaptureSession()
        s.beginConfiguration()
        if s.isMultitaskingCameraAccessSupported { s.isMultitaskingCameraAccessEnabled = true }
        guard s.canAddInput(input) else { s.commitConfiguration(); return false }
        s.addInput(input)
        guard s.canAddOutput(out) else { s.removeInput(input); s.commitConfiguration(); return false }
        s.addOutput(out)
        Self.applyFormat(device, step: step, multiCam: false)
        s.commitConfiguration()
        unit.session = s; unit.ownSession = true
        unit.observers = watchSession(s, ids: [unit.id])
        s.startRunning()
        return true
    }

    private func sharedSession() -> AVCaptureMultiCamSession {
        if let multi { return multi }
        let s = AVCaptureMultiCamSession()
        // On iPad another app beside this one would otherwise stop the cameras.
        if s.isMultitaskingCameraAccessSupported { s.isMultitaskingCameraAccessEnabled = true }
        multi = s
        multiObservers = watchSession(s, ids: nil)
        return s
    }

    func detach(_ id: String) {
        guard let unit = units.removeValue(forKey: id) else { return }
        unit.gate?.close()
        unit.pattern?.stop()
        unit.pressure?.invalidate()
        unit.observers.forEach(NotificationCenter.default.removeObserver)
        lock.lock(); pressureSteps[id] = nil; lock.unlock()
        if let s = unit.session {
            if unit.ownSession { s.stopRunning() }
            else {
                // Only this camera's connection, output and input leave; the others keep running.
                s.beginConfiguration()
                if let c = unit.connection { s.removeConnection(c) }
                if let o = unit.output { s.removeOutput(o) }
                if let i = unit.input { s.removeInput(i) }
                s.commitConfiguration()
                if !units.values.contains(where: { $0.session === s }) { s.stopRunning() }
            }
        }
        unit.output?.setSampleBufferDelegate(nil, queue: nil)
        unit.coordinator = nil
        reportPressure()
    }

    func setStep(_ step: Int) -> CameraCost {
        self.step = step
        multi?.beginConfiguration()
        for u in units.values { if let d = u.device { Self.applyFormat(d, step: step, multiCam: !u.ownSession) } }
        multi?.commitConfiguration()
        return cost()
    }

    func delivered(_ id: String) -> Int { lock.lock(); defer { lock.unlock() }; return counts[id] ?? 0 }

    func restart() {
        if let multi, !multi.isRunning, units.values.contains(where: { $0.session === multi }) { multi.startRunning() }
        for u in units.values where u.ownSession { if let s = u.session, !s.isRunning { s.startRunning() } }
    }

    // MARK: the system's side

    private func count(_ id: String) { lock.lock(); counts[id, default: 0] += 1; lock.unlock() }

    private func cost() -> CameraCost {
        guard let multi, units.values.contains(where: { $0.session === multi }) else { return CameraCost() }
        return CameraCost(hardware: multi.hardwareCost, pressure: multi.systemPressureCost)
    }

    /// Stopped, back, or an error, for every camera of a session.
    private func watchSession(_ s: AVCaptureSession, ids: Set<String>?) -> [NSObjectProtocol] {
        let nc = NotificationCenter.default
        return [
            nc.addObserver(forName: AVCaptureSession.wasInterruptedNotification, object: s, queue: nil) { [weak self] n in
                let raw = n.userInfo?[AVCaptureSessionInterruptionReasonKey] as? Int
                self?.onEvent?(.stopped(StudioCameraRig.hold(for: raw.flatMap(AVCaptureSession.InterruptionReason.init(rawValue:))), ids: ids))
            },
            nc.addObserver(forName: AVCaptureSession.interruptionEndedNotification, object: s, queue: nil) { [weak self] _ in
                self?.onEvent?(.resumed(ids: ids))
            },
            nc.addObserver(forName: AVCaptureSession.runtimeErrorNotification, object: s, queue: nil) { [weak self] _ in
                self?.onEvent?(.failed(ids: ids))
            },
        ]
    }

    /// The system's reason, as what the person is told.
    static func hold(for reason: AVCaptureSession.InterruptionReason?) -> CameraHold {
        switch reason {
        case .videoDeviceNotAvailableInBackground: return .background
        case .videoDeviceNotAvailableWithMultipleForegroundApps: return .sharedScreen
        case .videoDeviceNotAvailableDueToSystemPressure: return .pressure
        default: return .inUseElsewhere      // another part of the app or another app has the camera
        }
    }

    /// Heat: the busier the device, the lower the step every camera runs at (fair 24, serious 15, critical the small picture).
    private func pressureChanged(_ id: String, level: AVCaptureDevice.SystemPressureState.Level) {
        let s: Int
        switch level {
        case .nominal: s = 0
        case .fair: s = 1
        case .serious: s = 2
        default: s = 3
        }
        lock.lock(); let was = pressureSteps[id]; pressureSteps[id] = s; lock.unlock()
        if was != s { reportPressure() }
    }
    private func reportPressure() {
        lock.lock(); let worst = pressureSteps.values.max() ?? 0; lock.unlock()
        onEvent?(.pressure(step: worst))
    }

    /// The picture size and rate for a step: a format the session allows (in a multi-camera session only the formats the
    /// system marks for it), 720 lines or under, binned where offered, at the step's rate.
    static func applyFormat(_ device: AVCaptureDevice, step: Int, multiCam: Bool) {
        let formats = device.formats
        let infos = formats.map { f -> CameraFormatInfo in
            let d = CMVideoFormatDescriptionGetDimensions(f.formatDescription)
            let r = f.videoSupportedFrameRateRanges
            return CameraFormatInfo(width: Int(d.width), height: Int(d.height), minFPS: r.map(\.minFrameRate).min() ?? 1,
                                    maxFPS: r.map(\.maxFrameRate).max() ?? 30, binned: f.isVideoBinned, multiCam: f.isMultiCamSupported)
        }
        let st = CameraPlan.steps[min(max(step, 0), CameraPlan.steps.count - 1)]
        guard let i = CameraPlan.pickFormat(infos, step: st, multiCam: multiCam),
              let range = formats[i].videoSupportedFrameRateRanges.max(by: { $0.maxFrameRate < $1.maxFrameRate }) else { return }
        let fps = CameraPlan.rate(for: st, in: infos[i])
        // One picture every 1/fps s, kept inside what the format can do.
        var frame = CMTime(value: 1000, timescale: CMTimeScale((fps * 1000).rounded()))
        if CMTimeCompare(frame, range.minFrameDuration) < 0 { frame = range.minFrameDuration }
        if CMTimeCompare(frame, range.maxFrameDuration) > 0 { frame = range.maxFrameDuration }
        guard (try? device.lockForConfiguration()) != nil else { return }
        if device.activeFormat != formats[i] { device.activeFormat = formats[i] }
        device.activeVideoMinFrameDuration = frame
        device.activeVideoMaxFrameDuration = frame
        device.unlockForConfiguration()
    }

    /// An angle in degrees as the nearest quarter turn: 0, 90, 180 or 270.
    static func quarterTurns(_ degrees: Double) -> Int {
        let n = Int((degrees / 90).rounded()) % 4
        return (n < 0 ? n + 4 : n) * 90
    }
}
