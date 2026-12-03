import XCTest
import WebRTC
import SnapEyeKit
@testable import SnapEye

/// A real WebRTC connection inside the test process: one peer plays "SnapEye on the computer" (makes the
/// offer, recvonly, as docs/app/phone.js does), the other is the app's `WebRTCCameraLink` answering it
/// through the phone-code format. Frames must arrive. The camera is replaced by generated frames (a CI
/// runner has none); everything else is the shipping path: codec, SDP, ICE, DTLS, RTP.
final class WebRTCLoopbackTests: XCTestCase {
    final class Host: NSObject, RTCPeerConnectionDelegate, RTCVideoRenderer {
        var connected = XCTestExpectation(description: "ice connected")
        var frames = 0
        var iceState = "new"
        var track: RTCVideoTrack?
        func setSize(_ size: CGSize) {}
        func renderFrame(_ frame: RTCVideoFrame?) { if frame != nil { frames += 1 } }
        func peerConnection(_ pc: RTCPeerConnection, didChange s: RTCIceConnectionState) {
            iceState = "\(s.rawValue)"
            if s == .connected || s == .completed { connected.fulfill() }
        }
        func peerConnection(_ pc: RTCPeerConnection, didStartReceivingOn t: RTCRtpTransceiver) {
            if let v = t.receiver.track as? RTCVideoTrack { track = v; v.add(self) }
        }
        func peerConnection(_ pc: RTCPeerConnection, didChange s: RTCSignalingState) {}
        func peerConnection(_ pc: RTCPeerConnection, didAdd stream: RTCMediaStream) {}
        func peerConnection(_ pc: RTCPeerConnection, didRemove stream: RTCMediaStream) {}
        func peerConnectionShouldNegotiate(_ pc: RTCPeerConnection) {}
        func peerConnection(_ pc: RTCPeerConnection, didChange s: RTCIceGatheringState) {}
        func peerConnection(_ pc: RTCPeerConnection, didGenerate c: RTCIceCandidate) {}
        func peerConnection(_ pc: RTCPeerConnection, didRemove c: [RTCIceCandidate]) {}
        func peerConnection(_ pc: RTCPeerConnection, didOpen d: RTCDataChannel) {}
    }

    func testPhoneAnswersHostOfferAndFramesArrive() async throws {
        RTCInitializeSSL()
        let factory = RTCPeerConnectionFactory(encoderFactory: RTCDefaultVideoEncoderFactory(), decoderFactory: RTCDefaultVideoDecoderFactory())
        let cfg = RTCConfiguration(); cfg.sdpSemantics = .unifiedPlan
        let host = Host()
        let hostPC = try XCTUnwrap(factory.peerConnection(with: cfg, constraints: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil), delegate: host))
        let initV = RTCRtpTransceiverInit(); initV.direction = .recvOnly
        hostPC.addTransceiver(of: .video, init: initV)
        let initA = RTCRtpTransceiverInit(); initA.direction = .recvOnly
        hostPC.addTransceiver(of: .audio, init: initA)

        let offer: RTCSessionDescription = try await withCheckedThrowingContinuation { c in
            hostPC.offer(for: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)) { d, e in
                if let d { c.resume(returning: d) } else { c.resume(throwing: e!) } }
        }
        try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
            hostPC.setLocalDescription(offer) { e in e == nil ? c.resume() : c.resume(throwing: e!) } }
        for _ in 0..<60 where hostPC.iceGatheringState != .complete { try await Task.sleep(for: .milliseconds(50)) }
        let offerCode = try PhoneCode.encode(.init(type: .offer, sdp: try XCTUnwrap(hostPC.localDescription).sdp))

        // The phone: decode the code the computer showed, answer, encode the answer code back.
        let link = WebRTCCameraLink(syntheticVideo: true)
        defer { link.close(); hostPC.close() }
        let decoded = try PhoneCode.decode(offerCode)
        let answer = try await link.answer(offer: decoded, front: false, microphone: false)
        let answerCode = try PhoneCode.encode(answer)

        let back = try PhoneCode.decode(answerCode)
        XCTAssertEqual(back.type, .answer)
        try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
            hostPC.setRemoteDescription(RTCSessionDescription(type: .answer, sdp: back.sdp)) { e in e == nil ? c.resume() : c.resume(throwing: e!) } }

        // Shared CI simulators can be very slow (the iPad run took ten minutes overall), so wait generously.
        await fulfillment(of: [host.connected], timeout: 90)
        let deadline = Date().addingTimeInterval(60)
        while host.frames < 10 && Date() < deadline { try await Task.sleep(for: .milliseconds(100)) }
        XCTAssertGreaterThanOrEqual(host.frames, 10, "video frames reached the computer's side (ice state \(host.iceState), frames \(host.frames))")
    }
}
