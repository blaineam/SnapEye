import Foundation
import CoreMedia
import CoreVideo
import CoreImage
import WebRTC
import SnapEyeKit
import SnapEyeMacCore

/// Receives a phone's camera and microphone (the phone runs SnapEye on iOS or Android, or the web camera
/// page). Same no-server scheme as `docs/app/phone.js`: this Mac makes an offer code, the phone returns an
/// answer code. Frames go to the recorder's webcam overlay and separate camera file.
@MainActor
final class PhoneCameraReceiver: NSObject, ObservableObject, RTCPeerConnectionDelegate, RTCVideoRenderer {
    enum State: Equatable { case idle, waitingForPhone, connecting, connected, failed(String) }
    @Published private(set) var state = State.idle
    @Published private(set) var offerCode = ""
    @Published private(set) var lastFrame: CVPixelBuffer?
    /// Diagnostics for tests and the settings page: video track attached, frames seen (before conversion).
    private(set) var trackAttached = false
    private(set) var framesSeen = 0
    var onFrame: ((CVPixelBuffer, CMTime) -> Void)?

    private static let factory: RTCPeerConnectionFactory = {
        RTCInitializeSSL()
        return RTCPeerConnectionFactory(encoderFactory: RTCDefaultVideoEncoderFactory(), decoderFactory: RTCDefaultVideoDecoderFactory())
    }()
    private var pc: RTCPeerConnection?
    /// The wrapper must stay alive: renderers registered on it are dropped when it is released.
    private var videoTrack: RTCVideoTrack?

    func start() async {
        close()
        let cfg = RTCConfiguration(); cfg.sdpSemantics = .unifiedPlan
        let c = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)
        guard let pc = Self.factory.peerConnection(with: cfg, constraints: c, delegate: self) else { state = .failed(tr("Couldn't set up the connection.")); return }
        self.pc = pc
        for kind in [RTCRtpMediaType.video, .audio] {
            let i = RTCRtpTransceiverInit(); i.direction = .recvOnly
            pc.addTransceiver(of: kind, init: i)
        }
        do {
            let offer = try await pc.offerAsync(c)
            try await pc.setLocalAsync(offer)
            let end = Date().addingTimeInterval(3)
            while pc.iceGatheringState != .complete && Date() < end { try? await Task.sleep(for: .milliseconds(50)) }
            guard let sdp = pc.localDescription?.sdp else { throw NSError(domain: "snapeye", code: 1) }
            offerCode = try PhoneCode.encode(SessionDescription(type: .offer, sdp: sdp))
            state = .waitingForPhone
        } catch { state = .failed(tr("Couldn't make the connection code.")) }
    }

    /// The code the phone shows after it opened ours.
    func accept(answerCode: String) async {
        guard let pc else { state = .failed(tr("Start a connection first.")); return }
        do {
            let d = try PhoneCode.decode(answerCode)
            guard d.type == .answer else { state = .failed(tr("That is this Mac's own code. Paste the one the phone shows.")); return }
            state = .connecting
            try await pc.setRemoteAsync(RTCSessionDescription(type: .answer, sdp: d.sdp))
        } catch { state = .failed((error as? LocalizedError)?.errorDescription ?? tr("That code didn't work.")) }
    }

    /// Inbound video statistics (frames received/decoded, decoder), for diagnostics.
    func inboundVideoStats() async -> String {
        guard let pc else { return "no connection" }
        return await withCheckedContinuation { k in
            pc.statistics { r in
                k.resume(returning: r.statistics.values.filter { $0.type == "inbound-rtp" }.map { "\($0.values)" }.joined(separator: " | "))
            }
        }
    }

    func close() { pc?.close(); pc = nil; videoTrack = nil; offerCode = ""; lastFrame = nil; state = .idle }

    // MARK: RTCVideoRenderer (frames arrive on a WebRTC thread)
    nonisolated func setSize(_ size: CGSize) {}
    nonisolated func renderFrame(_ frame: RTCVideoFrame?) {
        guard let f = frame else { return }
        Task { @MainActor in self.framesSeen += 1 }
        // Hardware (H.264) decoding hands over a pixel buffer; software VP8/VP9 decoding hands over I420 planes.
        let rawPB: CVPixelBuffer
        if let buf = f.buffer as? RTCCVPixelBuffer { rawPB = buf.pixelBuffer }
        else if let converted = Self.pixelBuffer(from: f.buffer.toI420()) { rawPB = converted }
        else { return }
        let pts = CMClockGetTime(CMClockGetHostTimeClock())
        // A phone held upright sends its sensor's picture with a rotation to apply: stand it up before anyone uses it.
        let pb = Self.upright(rawPB, rotation: f.rotation)
        Task { @MainActor in self.lastFrame = pb; self.onFrame?(pb, pts) }
    }

    private static let turner = CIContext()
    /// The picture stood upright: WebRTC's rotation is clockwise degrees to apply. Unchanged (the same buffer) when it is 0.
    nonisolated static func upright(_ pb: CVPixelBuffer, rotation: RTCVideoRotation) -> CVPixelBuffer {
        let orientation: CGImagePropertyOrientation
        switch rotation {
        case ._90: orientation = .right
        case ._180: orientation = .down
        case ._270: orientation = .left
        default: return pb
        }
        let image = CIImage(cvPixelBuffer: pb).oriented(orientation)
        var out: CVPixelBuffer?
        CVPixelBufferCreate(nil, Int(image.extent.width), Int(image.extent.height), kCVPixelFormatType_32BGRA,
                            [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &out)
        guard let dst = out else { return pb }
        turner.render(image, to: dst)
        return dst
    }

    /// I420 (three planes) to NV12 (luma plane plus interleaved chroma), which AVFoundation and Core Image take directly.
    nonisolated static func pixelBuffer(from i420: RTCI420BufferProtocol) -> CVPixelBuffer? {
        let w = Int(i420.width), h = Int(i420.height)
        var out: CVPixelBuffer?
        CVPixelBufferCreate(nil, w, h, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                            [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &out)
        guard let pb = out else { return nil }
        CVPixelBufferLockBaseAddress(pb, [])
        defer { CVPixelBufferUnlockBaseAddress(pb, []) }
        guard let y = CVPixelBufferGetBaseAddressOfPlane(pb, 0), let uv = CVPixelBufferGetBaseAddressOfPlane(pb, 1) else { return nil }
        let ys = CVPixelBufferGetBytesPerRowOfPlane(pb, 0), uvs = CVPixelBufferGetBytesPerRowOfPlane(pb, 1)
        for r in 0..<h { memcpy(y + r * ys, i420.dataY + r * Int(i420.strideY), w) }
        for r in 0..<(h + 1) / 2 {
            let u = i420.dataU + r * Int(i420.strideU), v = i420.dataV + r * Int(i420.strideV)
            let d = uv.assumingMemoryBound(to: UInt8.self) + r * uvs
            for c in 0..<(w + 1) / 2 { d[2 * c] = u[c]; d[2 * c + 1] = v[c] }
        }
        return pb
    }

    // MARK: RTCPeerConnectionDelegate
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didChange newState: RTCPeerConnectionState) {
        Task { @MainActor in
            switch newState {
            case .connected: self.state = .connected
            case .failed: self.state = .failed(tr("The connection dropped."))
            case .closed: if self.state == .connected { self.state = .idle }
            default: break
            }
        }
    }
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didStartReceivingOn transceiver: RTCRtpTransceiver) {
        if let v = transceiver.receiver.track as? RTCVideoTrack { v.add(self); Task { @MainActor in self.videoTrack = v; self.trackAttached = true } }
    }
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didChange stateChanged: RTCSignalingState) {}
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didAdd stream: RTCMediaStream) {}
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didRemove stream: RTCMediaStream) {}
    nonisolated func peerConnectionShouldNegotiate(_ pc: RTCPeerConnection) {}
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didChange newState: RTCIceConnectionState) {}
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didChange newState: RTCIceGatheringState) {}
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didGenerate candidate: RTCIceCandidate) {}
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didRemove candidates: [RTCIceCandidate]) {}
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didOpen dataChannel: RTCDataChannel) {}
}

private extension RTCPeerConnection {
    func offerAsync(_ c: RTCMediaConstraints) async throws -> RTCSessionDescription {
        try await withCheckedThrowingContinuation { k in offer(for: c) { d, e in if let d { k.resume(returning: d) } else { k.resume(throwing: e ?? NSError(domain: "snapeye", code: 2)) } } }
    }
    func setLocalAsync(_ d: RTCSessionDescription) async throws {
        try await withCheckedThrowingContinuation { (k: CheckedContinuation<Void, Error>) in setLocalDescription(d) { e in if let e { k.resume(throwing: e) } else { k.resume() } } }
    }
    func setRemoteAsync(_ d: RTCSessionDescription) async throws {
        try await withCheckedThrowingContinuation { (k: CheckedContinuation<Void, Error>) in setRemoteDescription(d) { e in if let e { k.resume(throwing: e) } else { k.resume() } } }
    }
}
