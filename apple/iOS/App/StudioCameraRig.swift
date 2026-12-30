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
        /// Made with the unit, before its delegate can be called, and never changed: the sample queue reads it without a lock.
        let coordinator: AVCaptureDevice.RotationCoordinator?
        var pattern: TestPatternSource?
        var pressure: NSKeyValueObservation?
        var observers: [NSObjectProtocol] = []
        var turnWatch: NSKeyValueObservation?
        var gate: Gate?
        let queue: DispatchQueue
        let deliver: @Sendable (PictureFrame) -> Void
        init(id: String, device: AVCaptureDevice?, deliver: @escaping @Sendable (PictureFrame) -> Void) {
            self.id = id; self.device = device; self.deliver = deliver
            coordinator = device.map { AVCaptureDevice.RotationCoordinator(device: $0, previewLayer: nil) }
            queue = DispatchQueue(label: "snapeye.camera." + id, qos: .userInitiated)
        }
        func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
            guard let pb = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
            let arrived = CMClockGetTime(CMClockGetHostTimeClock()).seconds
            CVPixelBufferLockBaseAddress(pb, .readOnly)
            guard let base = CVPixelBufferGetBaseAddress(pb) else { CVPixelBufferUnlockBaseAddress(pb, .readOnly); return }
            let stride = CVPixelBufferGetBytesPerRow(pb), w = CVPixelBufferGetWidth(pb), h = CVPixelBufferGetHeight(pb)
            // The camera's own memory, held until the engine has read it: a copy here was 33 MB for every 4K picture.
            nonisolated(unsafe) let held = Unmanaged.passRetained(pb)
            let bgra = Data(bytesNoCopy: base, count: stride * h, deallocator: .custom { _, _ in
                CVPixelBufferUnlockBaseAddress(held.takeUnretainedValue(), .readOnly)
                held.release()
            })
            // Upright however the device is held: the system knows the angle that makes this camera level. It is put on the
            // connection (`standUpright`), so the picture arrives turned, whatever way this camera's sensor is mounted; what the
            // connection did not turn (an angle it does not support) is left to the engine, and nothing is turned twice.
            let wanted = CameraUpright.quarterTurns(Double(coordinator?.videoRotationAngleForHorizonLevelCapture ?? 0))
            let applied = CameraUpright.quarterTurns(Double(connection.videoRotationAngle))
            let capturedAt = CMSampleBufferGetPresentationTimeStamp(sampleBuffer).seconds
            deliver(PictureFrame(width: w, height: h, bytesPerRow: stride, bgra: bgra,
                                 rotation: CameraUpright.remainingTurn(wanted: wanted, applied: applied), capturedAt: capturedAt))
            FrameTally.cameras.taken(id, ms: (CMClockGetTime(CMClockGetHostTimeClock()).seconds - arrived) * 1000, age: (arrived - capturedAt) * 1000, size: "\(w)x\(h)")
        }

        /// A picture the system threw away: the one before it was still being handed to the engine.
        func captureOutput(_ output: AVCaptureOutput, didDrop sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
            FrameTally.cameras.dropped(id)
        }

        /// The picture goes to the engine upright and NOT mirrored, the front camera included (the person's own preview mirrors a
        /// front camera, a recording and the program never do), and the connection turns it by the system's capture angle for this
        /// camera as the device is held now. A front camera's sensor is mounted differently from a back one's and newer ones
        /// differently again; the system's own turn, applied where the picture is made, does not depend on knowing how.
        func standUpright(_ connection: AVCaptureConnection) {
            if connection.isVideoMirroringSupported {
                connection.automaticallyAdjustsVideoMirroring = false
                connection.isVideoMirrored = CameraUpright.mirrors(.front, forPreview: false)   // false for every camera
            }
            guard let coordinator else { return }
            func turn() {
                let a = CGFloat(CameraUpright.quarterTurns(Double(coordinator.videoRotationAngleForHorizonLevelCapture)))
                if connection.isVideoRotationAngleSupported(a), connection.videoRotationAngle != a { connection.videoRotationAngle = a }
            }
            turn()
            turnWatch = coordinator.observe(\.videoRotationAngleForHorizonLevelCapture, options: [.new]) { _, _ in turn() }
        }
    }

    /// Open while a camera is in the rig.
    private final class Gate: @unchecked Sendable {
        private let lock = NSLock(); private var open = true
        /// Runs `body` only while open, holding the gate: once `close` returns, no `body` is running and none ever runs again.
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
    /// The person's camera quality (the director sets it before cameras are attached).
    private var quality = CameraQuality.automatic

    private var thermalWatch: NSObjectProtocol?

    init(testSets: [Set<String>]? = nil, onFrame: @escaping @Sendable (String, PictureFrame) -> Void) {
        self.testSets = testSets; self.onFrame = onFrame
        super.init()
        // The whole device's heat, not only what the cameras cost: the cameras never run above the step it allows.
        thermalWatch = NotificationCenter.default.addObserver(forName: ProcessInfo.thermalStateDidChangeNotification, object: nil, queue: nil) { [weak self] _ in
            self?.reportPressure()
        }
    }
    deinit { if let thermalWatch { NotificationCenter.default.removeObserver(thermalWatch) } }

    /// The step the device's heat asks for now.
    static var thermalStep: Int { CameraThermal.step(forState: ProcessInfo.processInfo.thermalState.rawValue) }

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
        if Self.thermalStep > 0 { reportPressure() }      // a device that is already warm starts the cameras lower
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
            _ = gate.ifOpen { self?.count(id); sink(id, f) }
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
        var added = Added.refused
        if (kind ?? .single) == .multi, offer(id, quality: quality) != .aloneOnly {
            added = addToShared(unit, device: device, step: step)
            // A camera the multi-camera session does not take (an external one, say) still runs when it is the only one:
            // in a session of its own, as before the rig existed.
            if added == .refused, !units.values.contains(where: { $0.session === multi }) { added = addAlone(unit, device: device, step: step) ? .yes : .refused }
        } else {
            // One camera at a time, or a picture the multi-camera session does not allow (the director made sure nothing else runs).
            added = addAlone(unit, device: device, step: step) ? .yes : .refused
        }
        if added == .overBudget { out.setSampleBufferDelegate(nil, queue: nil); return CameraCost(hardware: 9) }   // not added: it does not fit
        guard added == .yes else { out.setSampleBufferDelegate(nil, queue: nil); return nil }
        unit.pressure = device.observe(\.systemPressureState, options: [.initial, .new]) { [weak self] d, _ in
            self?.pressureChanged(id, level: d.systemPressureState.level)
        }
        units[id] = unit
        return cost()
    }

    private enum Added { case yes, refused, overBudget }

    /// Into the one shared session, beside the cameras that run, without stopping them. Beside running cameras it goes in at the
    /// smallest step and the cost is read BEFORE the change is committed: over budget, it is taken out again and nothing was
    /// committed, so the cameras that run never see an over-budget set-up.
    private func addToShared(_ unit: Unit, device: AVCaptureDevice, step: Int) -> Added {
        guard let input = unit.input, let out = unit.output else { return .refused }
        let s = sharedSession()
        let others = units.values.contains { $0.session === s }
        s.beginConfiguration()
        guard s.canAddInput(input) else { s.commitConfiguration(); return .refused }
        s.addInputWithNoConnections(input)
        // Whether another app beside this one may use the cameras is only reported once there is an input.
        if s.isMultitaskingCameraAccessSupported, !s.isMultitaskingCameraAccessEnabled { s.isMultitaskingCameraAccessEnabled = true }
        guard s.canAddOutput(out) else { s.removeInput(input); s.commitConfiguration(); return .refused }
        s.addOutputWithNoConnections(out)
        let ports = input.ports(for: .video, sourceDeviceType: device.deviceType, sourceDevicePosition: device.position)
        guard let port = ports.first ?? input.ports.first(where: { $0.mediaType == .video }) else {
            s.removeOutput(out); s.removeInput(input); s.commitConfiguration(); return .refused
        }
        let connection = AVCaptureConnection(inputPorts: [port], output: out)
        guard s.canAddConnection(connection) else { s.removeOutput(out); s.removeInput(input); s.commitConfiguration(); return .refused }
        s.addConnection(connection)
        Self.applyFormat(device, step: others ? CameraPlan.lastStep(quality: quality) : step, multiCam: true, quality: quality)
        if others, s.hardwareCost > 1 {
            s.removeConnection(connection); s.removeOutput(out); s.removeInput(input); s.commitConfiguration()
            return .overBudget
        }
        unit.connection = connection; unit.session = s
        unit.standUpright(connection)
        s.commitConfiguration()
        if !s.isRunning { s.startRunning() }
        return .yes
    }

    /// A session of its own: the only camera on a device without multi-camera support, or any camera on a Mac.
    private func addAlone(_ unit: Unit, device: AVCaptureDevice, step: Int) -> Bool {
        guard let input = unit.input, let out = unit.output else { return false }
        let s = AVCaptureSession()
        s.beginConfiguration()
        guard s.canAddInput(input) else { s.commitConfiguration(); return false }
        s.addInput(input)
        if s.isMultitaskingCameraAccessSupported { s.isMultitaskingCameraAccessEnabled = true }
        guard s.canAddOutput(out) else { s.removeInput(input); s.commitConfiguration(); return false }
        s.addOutput(out)
        if let connection = out.connection(with: .video) { unit.connection = connection; unit.standUpright(connection) }
        Self.applyFormat(device, step: step, multiCam: false, quality: quality)
        s.commitConfiguration()
        unit.session = s; unit.ownSession = true
        unit.observers = watchSession(s, ids: [unit.id])
        s.startRunning()
        return true
    }

    private func sharedSession() -> AVCaptureMultiCamSession {
        if let multi { return multi }
        let s = AVCaptureMultiCamSession()
        multi = s
        multiObservers = watchSession(s, ids: nil)
        return s
    }

    func detach(_ id: String) {
        guard let unit = units.removeValue(forKey: id) else { return }
        unit.gate?.close()
        unit.pattern?.stop()
        unit.pressure?.invalidate(); unit.turnWatch?.invalidate()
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
        reportPressure()
    }

    /// Every camera on the first step, from `step` on, whose cost fits. The cost is read inside the configuration, before it
    /// is committed, so a step that is over budget is replaced by a lower one without ever running; it is read again after
    /// the commit in case the system only counts it then.
    func fit(from step: Int) -> (step: Int, cost: CameraCost) {
        let last = CameraPlan.lastStep(quality: quality)
        var s = min(max(step, 0), last)
        // A fixed quality is not lowered because the system says it can only run for a while (that is its heat); only a set-up the
        // hardware cannot run at all is refused.
        let fixed = quality.isFullyFixed
        func over(_ c: CameraCost) -> Bool { c.hardware > 1 || (!fixed && c.pressure > 1) }
        func applyAll(_ s: Int) -> CameraCost {
            for u in units.values { if let d = u.device { Self.applyFormat(d, step: s, multiCam: !u.ownSession, quality: quality) } }
            return cost()
        }
        while true {
            multi?.beginConfiguration()
            var c = applyAll(s)
            while over(c), s < last { s += 1; c = applyAll(s) }
            multi?.commitConfiguration()
            c = cost()
            if over(c), s < last { s += 1; continue }
            self.step = s
            return (s, c)
        }
    }

    func setQuality(_ q: CameraQuality) { quality = q }

    /// What this camera can do of a quality, from its real formats (a camera of the test rig can do anything).
    func offer(_ id: String, quality q: CameraQuality) -> CameraQualityOffer {
        guard !q.isAutomatic else { return .together }
        guard let c = choice(id), c.deviceType != nil, let device = Self.device(for: c) else { return .together }
        return CameraPlan.offer(Self.infos(device), quality: q, multiCamDevice: kind == .multi)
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
        onEvent?(.pressure(step: max(worst, Self.thermalStep)))
    }

    /// The device's formats as the planner sees them.
    static func infos(_ device: AVCaptureDevice) -> [CameraFormatInfo] {
        device.formats.map { f in
            let d = CMVideoFormatDescriptionGetDimensions(f.formatDescription)
            let r = f.videoSupportedFrameRateRanges
            return CameraFormatInfo(width: Int(d.width), height: Int(d.height), minFPS: r.map(\.minFrameRate).min() ?? 1,
                                    maxFPS: r.map(\.maxFrameRate).max() ?? 30, binned: f.isVideoBinned, multiCam: f.isMultiCamSupported)
        }
    }

    /// The picture size and rate for a step under the person's quality: a format the session allows (in a multi-camera session only
    /// the formats the system marks for it). Automatic: 720 lines or under, binned where offered, at the step's rate. A fixed size
    /// is exactly that size; a camera that has none is left as it was (the director has already refused it).
    static func applyFormat(_ device: AVCaptureDevice, step: Int, multiCam: Bool, quality: CameraQuality = .automatic) {
        let formats = device.formats
        let infos = infos(device)
        let st = CameraPlan.step(step, quality: quality)
        guard let i = CameraPlan.pickFormat(infos, step: st, multiCam: multiCam, quality: quality),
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
    static func quarterTurns(_ degrees: Double) -> Int { CameraUpright.quarterTurns(degrees) }
}
