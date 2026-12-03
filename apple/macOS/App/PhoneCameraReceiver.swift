import Foundation
import CoreMedia
import CoreVideo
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
    var onFrame: ((CVPixelBuffer, CMTime) -> Void)?

    private static let factory: RTCPeerConnectionFactory = {
        RTCInitializeSSL()
        return RTCPeerConnectionFactory(encoderFactory: RTCDefaultVideoEncoderFactory(), decoderFactory: RTCDefaultVideoDecoderFactory())
    }()
    private var pc: RTCPeerConnection?

    func start() async {
        close()
        let cfg = RTCConfiguration(); cfg.sdpSemantics = .unifiedPlan
        let c = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)
        guard let pc = Self.factory.peerConnection(with: cfg, constraints: c, delegate: self) else { state = .failed("Couldn't set up the connection."); return }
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
        } catch { state = .failed("Couldn't make the connection code.") }
    }

    /// The code the phone shows after it opened ours.
    func accept(answerCode: String) async {
        guard let pc else { state = .failed("Start a connection first."); return }
        do {
            let d = try PhoneCode.decode(answerCode)
            guard d.type == .answer else { state = .failed("That is this Mac's own code. Paste the one the phone shows."); return }
            state = .connecting
            try await pc.setRemoteAsync(RTCSessionDescription(type: .answer, sdp: d.sdp))
        } catch { state = .failed((error as? LocalizedError)?.errorDescription ?? "That code didn't work.") }
    }

    func close() { pc?.close(); pc = nil; offerCode = ""; lastFrame = nil; state = .idle }

    // MARK: RTCVideoRenderer (frames arrive on a WebRTC thread)
    nonisolated func setSize(_ size: CGSize) {}
    nonisolated func renderFrame(_ frame: RTCVideoFrame?) {
        guard let f = frame, let buf = f.buffer as? RTCCVPixelBuffer else { return }
        let pb = buf.pixelBuffer
        let pts = CMClockGetTime(CMClockGetHostTimeClock())
        Task { @MainActor in self.lastFrame = pb; self.onFrame?(pb, pts) }
    }

    // MARK: RTCPeerConnectionDelegate
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didChange newState: RTCPeerConnectionState) {
        Task { @MainActor in
            switch newState {
            case .connected: self.state = .connected
            case .failed: self.state = .failed("The connection dropped.")
            case .closed: if self.state == .connected { self.state = .idle }
            default: break
            }
        }
    }
    nonisolated func peerConnection(_ pc: RTCPeerConnection, didStartReceivingOn transceiver: RTCRtpTransceiver) {
        if let v = transceiver.receiver.track as? RTCVideoTrack { v.add(self) }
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
