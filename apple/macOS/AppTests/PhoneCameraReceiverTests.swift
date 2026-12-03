import XCTest
import WebRTC
import SnapEyeKit
@testable import SnapEye

/// A real WebRTC connection inside the test process: the app's `PhoneCameraReceiver` makes the offer code,
/// a test "phone" decodes it, answers, and sends generated frames (a runner has no camera). Everything else is
/// the shipping path: phone-code format, SDP, ICE, DTLS, RTP, decode, and the receiver's frame callback.
@MainActor
final class PhoneCameraReceiverTests: XCTestCase {
    final class Capturer: RTCVideoCapturer {}
    final class Counter: @unchecked Sendable { private let l = NSLock(); private var n = 0; func bump() { l.lock(); n += 1; l.unlock() }; var value: Int { l.lock(); defer { l.unlock() }; return n } }

    func testPhoneAnswersAndFramesReachTheRecorderCallback() async throws {
        RTCInitializeSSL()
        let receiver = PhoneCameraReceiver()
        var frames = 0
        receiver.onFrame = { pb, _ in
            XCTAssertEqual(CVPixelBufferGetWidth(pb), 640)
            frames += 1
        }
        await receiver.start()
        XCTAssertEqual(receiver.state, .waitingForPhone)
        let offer = try PhoneCode.decode(receiver.offerCode)
        XCTAssertEqual(offer.type, .offer)

        // The phone side.
        let factory = RTCPeerConnectionFactory(encoderFactory: RTCDefaultVideoEncoderFactory(), decoderFactory: RTCDefaultVideoDecoderFactory())
        let cfg = RTCConfiguration(); cfg.sdpSemantics = .unifiedPlan
        let none = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)
        let phone = try XCTUnwrap(factory.peerConnection(with: cfg, constraints: none, delegate: nil))
        defer { phone.close(); receiver.close() }
        let source = factory.videoSource()
        try await withCheckedThrowingContinuation { (k: CheckedContinuation<Void, Error>) in
            phone.setRemoteDescription(RTCSessionDescription(type: .offer, sdp: offer.sdp)) { e in e == nil ? k.resume() : k.resume(throwing: e!) } }
        // Adding the track after the offer is applied binds it to the offered (receive-only) video slot.
        phone.add(factory.videoTrack(with: source, trackId: "cam"), streamIds: ["s"])
        let answer: RTCSessionDescription = try await withCheckedThrowingContinuation { k in
            phone.answer(for: none) { d, e in if let d { k.resume(returning: d) } else { k.resume(throwing: e!) } } }
        try await withCheckedThrowingContinuation { (k: CheckedContinuation<Void, Error>) in
            phone.setLocalDescription(answer) { e in e == nil ? k.resume() : k.resume(throwing: e!) } }
        for _ in 0..<60 where phone.iceGatheringState != .complete { try await Task.sleep(for: .milliseconds(50)) }
        let answerCode = try PhoneCode.encode(SessionDescription(type: .answer, sdp: try XCTUnwrap(phone.localDescription).sdp))
        await receiver.accept(answerCode: answerCode)

        // Generated frames, 30 per second.
        let capturer = Capturer(delegate: source)
        let sent = Counter()
        let sender = Task.detached {
            var n: Int64 = 0
            while !Task.isCancelled {
                sent.bump()
                var pb: CVPixelBuffer?
                CVPixelBufferCreate(nil, 640, 360, kCVPixelFormatType_32BGRA, [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &pb)
                if let pb {
                    CVPixelBufferLockBaseAddress(pb, [])
                    memset(CVPixelBufferGetBaseAddress(pb), Int32(40 + (n % 150)), CVPixelBufferGetBytesPerRow(pb) * 360)
                    CVPixelBufferUnlockBaseAddress(pb, [])
                    source.capturer(capturer, didCapture: RTCVideoFrame(buffer: RTCCVPixelBuffer(pixelBuffer: pb), rotation: ._0, timeStampNs: n * 33_333_333))
                }
                n += 1
                try? await Task.sleep(for: .milliseconds(33))
            }
        }
        defer { sender.cancel() }
        let deadline = Date().addingTimeInterval(60)
        while frames < 10 && Date() < deadline { try await Task.sleep(for: .milliseconds(100)) }
        var stats = ""
        await withCheckedContinuation { (k: CheckedContinuation<Void, Never>) in
            phone.statistics { r in
                for (_, v) in r.statistics where v.type == "outbound-rtp" || v.type == "transport" { stats += "\(v.type): \(v.values) " }
                k.resume()
            }
        }
        if frames < 10 { print("PHONESTATS sent=\(sent.value) RECEIVER \(await receiver.inboundVideoStats())") }
        XCTAssertGreaterThanOrEqual(frames, 10, "frames reached the recorder callback (state \(receiver.state), track attached \(receiver.trackAttached), frames seen \(receiver.framesSeen))")
        XCTAssertEqual(receiver.state, .connected)
        XCTAssertNotNil(receiver.lastFrame)
    }

    func testWrongCodeIsRejectedWithAMessage() async throws {
        let receiver = PhoneCameraReceiver()
        await receiver.start()
        await receiver.accept(answerCode: receiver.offerCode)   // this Mac's own code
        guard case .failed(let why) = receiver.state else { return XCTFail("expected failure, got \(receiver.state)") }
        XCTAssertTrue(why.contains("own code"))
        receiver.close()
    }
}

@MainActor
final class I420ConversionTests: XCTestCase {
    func testI420PlanesBecomeNV12WithSamePicture() throws {
        let buf = RTCMutableI420Buffer(width: 4, height: 2)
        for i in 0..<8 { buf.mutableDataY[i] = UInt8(10 + i) }
        buf.mutableDataU[0] = 100; buf.mutableDataU[1] = 101; buf.mutableDataV[0] = 200; buf.mutableDataV[1] = 201
        let pb = try XCTUnwrap(PhoneCameraReceiver.pixelBuffer(from: buf))
        XCTAssertEqual(CVPixelBufferGetWidth(pb), 4)
        CVPixelBufferLockBaseAddress(pb, .readOnly); defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        let y = CVPixelBufferGetBaseAddressOfPlane(pb, 0)!.assumingMemoryBound(to: UInt8.self)
        let uv = CVPixelBufferGetBaseAddressOfPlane(pb, 1)!.assumingMemoryBound(to: UInt8.self)
        XCTAssertEqual(y[0], 10); XCTAssertEqual(y[CVPixelBufferGetBytesPerRowOfPlane(pb, 0)], 14)
        XCTAssertEqual([uv[0], uv[1], uv[2], uv[3]], [100, 200, 101, 201])
    }
}
