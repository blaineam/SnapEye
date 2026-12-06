import Foundation
import AVFoundation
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
    private var videoSource: RTCVideoSource?
    private var audioTrack: RTCAudioTrack?
    private var useFront = false
    private let continuation: AsyncStream<LinkState>.Continuation
    let stateUpdates: AsyncStream<LinkState>
    private var previewViews: [RTCVideoRenderer] = []
    private var videoTrack: RTCVideoTrack?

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

    /// Show what is being sent (call from the main thread, before or after `answer`).
    func attachPreview(_ r: RTCVideoRenderer) { previewViews.append(r); videoTrack?.add(r) }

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
        previewViews.forEach { vt.add($0) }
        pc.add(vt, streamIds: ["snapeye"])
        if microphone {
            let at = Self.factory.audioTrack(withTrackId: "snapeye-audio")
            audioTrack = at
            pc.add(at, streamIds: ["snapeye"])
        }
        try await startCapture(front: front)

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

    private func startCapture(front: Bool) async throws {
        if syntheticVideo { startSynthetic(); return }
        guard let vs = videoSource else { return }
        let cap = RTCCameraVideoCapturer(delegate: vs)
        capturer = cap
        let position: AVCaptureDevice.Position = front ? .front : .back
        guard let dev = RTCCameraVideoCapturer.captureDevices().first(where: { $0.position == position })
                ?? RTCCameraVideoCapturer.captureDevices().first else { throw LinkError.noCamera }
        let formats = RTCCameraVideoCapturer.supportedFormats(for: dev)
        // Largest format up to 1080p, at up to 30 fps.
        let best = formats.filter { CMVideoFormatDescriptionGetDimensions($0.formatDescription).width <= 1920 }
            .max { CMVideoFormatDescriptionGetDimensions($0.formatDescription).width < CMVideoFormatDescriptionGetDimensions($1.formatDescription).width }
            ?? formats.last
        guard let fmt = best else { throw LinkError.noCamera }
        let fps = Int(min(30, fmt.videoSupportedFrameRateRanges.map(\.maxFrameRate).max() ?? 30))
        try await cap.startCapture(with: dev, format: fmt, fps: fps)
    }

    func switchCamera() async {
        useFront.toggle()
        await capturer?.stopCapture()
        try? await startCapture(front: useFront)
    }

    func setMicrophone(enabled: Bool) { audioTrack?.isEnabled = enabled }

    func close() {
        synthTask?.cancel(); synthTask = nil
        Task { [c = capturer] in await c?.stopCapture() }; capturer = nil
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
