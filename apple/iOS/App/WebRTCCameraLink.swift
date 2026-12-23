import Foundation
import AVFoundation
import UIKit
import WebRTC
import SnapEyeKit

/// The phone as a camera and microphone for SnapEye on a computer: answers the computer's offer.
/// No signalling server: candidates are gathered before the answer is returned (like phone.js).
final class WebRTCCameraLink: NSObject, CameraLink, RTCPeerConnectionDelegate, @unchecked Sendable {
    private static let factory: RTCPeerConnectionFactory = {
        RTCInitializeSSL()
        return RTCPeerConnectionFactory(encoderFactory: RTCDefaultVideoEncoderFactory(),
                                        decoderFactory: RTCDefaultVideoDecoderFactory())
    }()

    private var pc: RTCPeerConnection?
    private var capturer: RTCCameraVideoCapturer?
    private var stamp: UprightStamp?
    private var videoSource: RTCVideoSource?
    private var audioTrack: RTCAudioTrack?
    private var useFront = false
    /// A camera chosen by name (a Mac's cameras, a camera plugged into an iPad), instead of front or back.
    private var chosenID: String?
    private let continuation: AsyncStream<LinkState>.Continuation
    let stateUpdates: AsyncStream<LinkState>
    private var videoTrack: RTCVideoTrack?
    /// The camera being sent, once capture runs.
    private(set) var device: AVCaptureDevice?
    /// Told the capture session and camera whenever capture (re)starts, so the screen's viewfinder shows exactly this camera.
    var onCapture: (@Sendable (AVCaptureSession, AVCaptureDevice) -> Void)?

    /// Tests: send generated frames instead of opening a camera (CI runners have none).
    let syntheticVideo: Bool
    private var synthTask: Task<Void, Never>?

    init(syntheticVideo: Bool = false) {
        self.syntheticVideo = syntheticVideo
        var c: AsyncStream<LinkState>.Continuation!
        stateUpdates = AsyncStream { c = $0 }
        continuation = c
        super.init()
    }

    func answer(offer: SessionDescription, front: Bool, microphone: Bool) async throws -> SessionDescription {
        close()
        useFront = front
        if !syntheticVideo { try configureAudioSession() }
        let cfg = RTCConfiguration()
        cfg.sdpSemantics = .unifiedPlan
        // Same rule as phone.js: a public address in the offer means the computer wants a STUN server.
        if offer.sdp.contains("srflx") { cfg.iceServers = [RTCIceServer(urlStrings: ["stun:stun.l.google.com:19302"])] }
        let c = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)
        guard let pc = Self.factory.peerConnection(with: cfg, constraints: c, delegate: self) else { throw LinkError.setup }
        self.pc = pc

        try await pc.setRemote(RTCSessionDescription(type: .offer, sdp: offer.sdp))

        let vs = Self.factory.videoSource()
        videoSource = vs
        let vt = Self.factory.videoTrack(with: vs, trackId: "snapeye-video")
        videoTrack = vt
        pc.add(vt, streamIds: ["snapeye"])
        if microphone {
            let at = Self.factory.audioTrack(withTrackId: "snapeye-audio")
            audioTrack = at
            pc.add(at, streamIds: ["snapeye"])
        }
        try await startCapture()

        let answer = try await pc.answer(for: c)
        try await pc.setLocal(answer)
        await gathered(pc)
        guard let local = pc.localDescription else { throw LinkError.setup }
        continuation.yield(.connecting)
        return SessionDescription(type: .answer, sdp: local.sdp)
    }

    enum LinkError: LocalizedError {
        case setup, noCamera
        var errorDescription: String? {
            switch self {
            case .setup: return tr("Couldn't set up the connection.")
            case .noCamera: return tr("No camera is available.")
            }
        }
    }

    private func configureAudioSession() throws {
        let s = AVAudioSession.sharedInstance()
        // Background audio: the microphone keeps streaming when the screen locks.
        try s.setCategory(.playAndRecord, mode: .videoChat, options: [.allowBluetoothHFP, .defaultToSpeaker, .mixWithOthers])
        try s.setActive(true)
    }

    private func startSynthetic() {
        guard let vs = videoSource else { return }
        synthTask = Task {
            var n = 0
            while !Task.isCancelled {
                var pb: CVPixelBuffer?
                CVPixelBufferCreate(nil, 320, 240, kCVPixelFormatType_32BGRA, [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &pb)
                if let pb {
                    CVPixelBufferLockBaseAddress(pb, [])
                    memset(CVPixelBufferGetBaseAddress(pb), Int32(n * 9 % 256), CVPixelBufferGetDataSize(pb))
                    CVPixelBufferUnlockBaseAddress(pb, [])
                    let frame = RTCVideoFrame(buffer: RTCCVPixelBuffer(pixelBuffer: pb), rotation: ._0,
                                              timeStampNs: Int64(n) * 33_000_000)
                    vs.capturer(RTCVideoCapturer(), didCapture: frame)
                }
                n += 1
                try? await Task.sleep(for: .milliseconds(33))
            }
        }
    }

    /// The cameras a person can choose among by name: a Mac's own and plugged-in cameras (there is no front or back there).
    static func namedCameras() -> [AVCaptureDevice] {
        ProcessInfo.processInfo.isiOSAppOnMac ? CameraCatalog.macDevices() : []
    }

    private func pickDevice() -> AVCaptureDevice? {
        if let chosenID, let d = AVCaptureDevice(uniqueID: chosenID) { return d }
        let all = RTCCameraVideoCapturer.captureDevices()
        let position: AVCaptureDevice.Position = useFront ? .front : .back
        return all.first(where: { $0.position == position }) ?? all.first ?? Self.namedCameras().first
    }

    private func startCapture() async throws {
        if syntheticVideo { startSynthetic(); return }
        guard let vs = videoSource else { return }
        // Every frame passes through the stamp, which marks the quarter turn that stands it upright (the capturer's own guess
        // follows the device's tilt only, and is wrong lying flat and on a Mac).
        let stamp = self.stamp ?? UprightStamp(target: vs)
        self.stamp = stamp
        // One capturer, and so one capture session, for the whole link: a flip changes its camera, and the viewfinder stays on it.
        let cap = capturer ?? RTCCameraVideoCapturer(delegate: stamp)
        capturer = cap
        let session = cap.captureSession
        if session.isMultitaskingCameraAccessSupported && !session.isMultitaskingCameraAccessEnabled {
            session.beginConfiguration(); session.isMultitaskingCameraAccessEnabled = true; session.commitConfiguration()   // Split View, Stage Manager
        }
        guard let dev = pickDevice() else { throw LinkError.noCamera }
        let formats = RTCCameraVideoCapturer.supportedFormats(for: dev)
        // Largest format up to 1080p, at up to 30 fps.
        let best = formats.filter { CMVideoFormatDescriptionGetDimensions($0.formatDescription).width <= 1920 }
            .max { CMVideoFormatDescriptionGetDimensions($0.formatDescription).width < CMVideoFormatDescriptionGetDimensions($1.formatDescription).width }
            ?? formats.last
        guard let fmt = best else { throw LinkError.noCamera }
        let fps = Int(min(30, fmt.videoSupportedFrameRateRanges.map(\.maxFrameRate).max() ?? 30))
        let level = ProcessInfo.processInfo.isiOSAppOnMac || dev.deviceType == .external || dev.position == .unspecified
        // Flat means the device itself says face up or face down. Before device orientation notifications run it reads "unknown",
        // and that is not flat: the coordinator has its own motion data then, so it is trusted.
        let (interface, flat) = await MainActor.run { () -> (CameraUpright.Interface, Bool) in
            if !level { UIDevice.current.beginGeneratingDeviceOrientationNotifications() }   // ended by the stamp's stop()
            let o = UIDevice.current.orientation
            return (CameraUpright.Interface.current, o == .faceUp || o == .faceDown)
        }
        let fallback = CameraUpright.angle(interface: interface, position: dev.position == .front ? .front : .back, mount: level ? .level : .phone)
        stamp.use(device: dev, fallback: fallback, level: level, deviceIsFlat: flat)
        try await cap.startCapture(with: dev, format: fmt, fps: fps)
        // The turn goes onto the capture connection, where the picture is made, so the sensor's mounting (a front one differs from a
        // back one, and newer ones again) never matters; the stamp only marks what the connection did not turn.
        stamp.attach(connection: cap.captureSession.outputs.compactMap { $0 as? AVCaptureVideoDataOutput }.first?.connection(with: .video), level: level)
        device = dev
        onCapture?(session, dev)
    }

    func switchCamera() async {
        useFront.toggle(); chosenID = nil
        await capturer?.stopCapture()
        try? await startCapture()
    }

    /// Every lens this device has (front, back, ultra-wide, telephoto), asked of the system now.
    static func lenses() -> [LensChoice] {
        let found = AVCaptureDevice.DiscoverySession(deviceTypes: [.builtInWideAngleCamera, .builtInUltraWideCamera, .builtInTelephotoCamera],
                                                     mediaType: .video, position: .unspecified).devices.map { d -> CameraLenses.Found in
            let place: CameraLenses.Placement = d.position == .front ? .front : d.position == .back ? .back : .other
            let glass: CameraLenses.Glass = d.deviceType == .builtInWideAngleCamera ? .wide : d.deviceType == .builtInUltraWideCamera ? .ultraWide
                : d.deviceType == .builtInTelephotoCamera ? .telephoto : .other
            return CameraLenses.Found(id: d.uniqueID, placement: place, glass: glass)
        }
        return CameraLenses.choices(from: found)
    }

    /// A camera by its system id (a lens, or `namedCameras()`). Only the capture changes; the connection to the computer stays.
    func useCamera(id: String) async {
        if let d = AVCaptureDevice(uniqueID: id), d.position != .unspecified { useFront = d.position == .front }
        chosenID = id
        await capturer?.stopCapture()
        try? await startCapture()
    }

    func setMicrophone(enabled: Bool) { audioTrack?.isEnabled = enabled }

    func close() {
        synthTask?.cancel(); synthTask = nil
        Task { [c = capturer] in await c?.stopCapture() }; capturer = nil
        stamp?.stop(); stamp = nil; device = nil
        pc?.close(); pc = nil
        videoTrack = nil; audioTrack = nil; videoSource = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        continuation.yield(.idle)
    }

    private func gathered(_ pc: RTCPeerConnection) async {
        let deadline = Date().addingTimeInterval(3)
        while pc.iceGatheringState != .complete && Date() < deadline { try? await Task.sleep(for: .milliseconds(50)) }
    }

    // MARK: RTCPeerConnectionDelegate
    func peerConnection(_ pc: RTCPeerConnection, didChange newState: RTCPeerConnectionState) {
        switch newState {
        case .connected: continuation.yield(.connected)
        case .connecting, .new: continuation.yield(.connecting)
        case .disconnected: continuation.yield(.reconnecting)   // ICE often recovers on its own
        case .failed: continuation.yield(.failed)
        case .closed: continuation.yield(.idle)
        @unknown default: break
        }
    }
    func peerConnection(_ pc: RTCPeerConnection, didChange stateChanged: RTCSignalingState) {}
    func peerConnection(_ pc: RTCPeerConnection, didAdd stream: RTCMediaStream) {}
    func peerConnection(_ pc: RTCPeerConnection, didRemove stream: RTCMediaStream) {}
    func peerConnectionShouldNegotiate(_ pc: RTCPeerConnection) {}
    func peerConnection(_ pc: RTCPeerConnection, didChange newState: RTCIceConnectionState) {}
    func peerConnection(_ pc: RTCPeerConnection, didChange newState: RTCIceGatheringState) {}
    func peerConnection(_ pc: RTCPeerConnection, didGenerate candidate: RTCIceCandidate) {}
    func peerConnection(_ pc: RTCPeerConnection, didRemove candidates: [RTCIceCandidate]) {}
    func peerConnection(_ pc: RTCPeerConnection, didOpen dataChannel: RTCDataChannel) {}
}

private extension RTCPeerConnection {
    func setRemote(_ d: RTCSessionDescription) async throws {
        try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
            setRemoteDescription(d) { e in if let e { c.resume(throwing: e) } else { c.resume() } }
        }
    }
    func setLocal(_ d: RTCSessionDescription) async throws {
        try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
            setLocalDescription(d) { e in if let e { c.resume(throwing: e) } else { c.resume() } }
        }
    }
    func answer(for constraints: RTCMediaConstraints) async throws -> RTCSessionDescription {
        try await withCheckedThrowingContinuation { c in
            answer(for: constraints) { d, e in
                if let d { c.resume(returning: d) } else { c.resume(throwing: e ?? NSError(domain: "snapeye", code: 1)) }
            }
        }
    }
}

/// Sits between the camera capturer and the video source and marks each frame with the quarter turn that stands it upright
/// (design/CAMERA-SCREEN.md 5.2). The angle is the system rotation coordinator's capture angle, the same one Studio's own cameras
/// use; while the device lies flat at the start (the coordinator then only knows a stale guess) it is the angle for the way the
/// window is laid out, until the device is first held up. A level camera (a Mac's, a plugged-in one) is never turned.
/// The pixels are not touched: receivers turn them, or the encoder does before sending.
final class UprightStamp: NSObject, RTCVideoCapturerDelegate, @unchecked Sendable {
    private let target: RTCVideoSource
    private let lock = NSLock()
    private var degrees = 90
    private var coordinator: AVCaptureDevice.RotationCoordinator?
    private var observation: NSKeyValueObservation?
    private var orientationWatch: NSObjectProtocol?
    private var trusted = false   // guarded by `lock`: it is written from the coordinator's queue and the main queue
    private var connection: AVCaptureConnection?   // guarded by `lock`

    init(target: RTCVideoSource) { self.target = target }

    func use(device: AVCaptureDevice, fallback: Int, level: Bool, deviceIsFlat: Bool) {
        stop()
        set(fallback)
        guard !level else { return }
        let c = AVCaptureDevice.RotationCoordinator(device: device, previewLayer: nil)
        coordinator = c
        lock.lock(); trusted = !deviceIsFlat; lock.unlock()
        if !deviceIsFlat { set(CameraUpright.quarterTurns(Double(c.videoRotationAngleForHorizonLevelCapture))) }
        observation = c.observe(\.videoRotationAngleForHorizonLevelCapture, options: [.new]) { [weak self] c, _ in
            self?.trust()
            self?.set(CameraUpright.quarterTurns(Double(c.videoRotationAngleForHorizonLevelCapture)))
        }
        // Lifted from flat into the way the coordinator already guessed: it reports no change, so take its angle now.
        orientationWatch = NotificationCenter.default.addObserver(forName: UIDevice.orientationDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            guard let self, !self.isTrusted, UIDevice.current.orientation.isValidInterfaceOrientation, let c = self.coordinator else { return }
            self.trust()
            self.set(CameraUpright.quarterTurns(Double(c.videoRotationAngleForHorizonLevelCapture)))
        }
    }

    func stop() {
        observation?.invalidate(); observation = nil; coordinator = nil
        if let orientationWatch { NotificationCenter.default.removeObserver(orientationWatch) }
        if orientationWatch != nil { DispatchQueue.main.async { UIDevice.current.endGeneratingDeviceOrientationNotifications() } }
        orientationWatch = nil
    }

    private var isTrusted: Bool { lock.lock(); defer { lock.unlock() }; return trusted }
    private func trust() { lock.lock(); trusted = true; lock.unlock() }

    private func set(_ d: Int) {
        lock.lock(); degrees = d; let c = connection; lock.unlock()
        turn(c, to: d)
    }

    /// The capture connection turns the picture itself where the system supports the angle; never mirrored, a front camera included
    /// (the screen mirrors its own preview only).
    func attach(connection c: AVCaptureConnection?, level: Bool) {
        lock.lock(); connection = level ? nil : c; let d = degrees; lock.unlock()
        guard let c, !level else { return }
        if c.isVideoMirroringSupported { c.automaticallyAdjustsVideoMirroring = false; c.isVideoMirrored = CameraUpright.mirrors(.front, forPreview: false) }
        turn(c, to: d)
    }

    private func turn(_ c: AVCaptureConnection?, to d: Int) {
        guard let c, c.isVideoRotationAngleSupported(CGFloat(d)), c.videoRotationAngle != CGFloat(d) else { return }
        c.videoRotationAngle = CGFloat(d)
    }

    func capturer(_ capturer: RTCVideoCapturer, didCapture frame: RTCVideoFrame) {
        lock.lock(); let wanted = degrees; let c = connection; lock.unlock()
        let d = CameraUpright.remainingTurn(wanted: wanted, applied: CameraUpright.quarterTurns(Double(c?.videoRotationAngle ?? 0)))
        let rotation: RTCVideoRotation = d == 90 ? ._90 : d == 180 ? ._180 : d == 270 ? ._270 : ._0
        let stamped = frame.rotation == rotation ? frame : RTCVideoFrame(buffer: frame.buffer, rotation: rotation, timeStampNs: frame.timeStampNs)
        target.capturer(capturer, didCapture: stamped)
    }
}
