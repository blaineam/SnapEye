import XCTest
import AVFoundation
import SnapEyeKit
@testable import SnapEye

/// The Mac review model on a real video: marks, full-size stills, trim to a copy; the original stays.
@MainActor
final class RecordingReviewTests: XCTestCase {
    var dir: URL!
    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("review-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    /// A 2 s, 320x180 clip whose picture changes every frame.
    func makeClip() async throws -> URL {
        let url = dir.appendingPathComponent("Recording.mp4")
        let writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        let input = AVAssetWriterInput(mediaType: .video, outputSettings: [AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: 320, AVVideoHeightKey: 180])
        let adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA, kCVPixelBufferWidthKey as String: 320, kCVPixelBufferHeightKey as String: 180])
        writer.add(input); XCTAssertTrue(writer.startWriting()); writer.startSession(atSourceTime: .zero)
        for i in 0..<60 {
            var pb: CVPixelBuffer?
            CVPixelBufferCreate(nil, 320, 180, kCVPixelFormatType_32BGRA, nil, &pb)
            let buf = try XCTUnwrap(pb); CVPixelBufferLockBaseAddress(buf, [])
            memset(CVPixelBufferGetBaseAddress(buf), Int32((i * 4) % 255), CVPixelBufferGetDataSize(buf))
            CVPixelBufferUnlockBaseAddress(buf, [])
            while !input.isReadyForMoreMediaData { try await Task.sleep(nanoseconds: 5_000_000) }
            XCTAssertTrue(adaptor.append(buf, withPresentationTime: CMTime(value: CMTimeValue(i), timescale: 30)))
        }
        input.markAsFinished(); await writer.finishWriting()
        return url
    }

    func testMarksStillsAndTrim() async throws {
        let clip = try await makeClip()
        let size = try Data(contentsOf: clip).count
        let m = ReviewModel(url: clip); await m.load()
        XCTAssertEqual(m.duration, 2, accuracy: 0.2)
        m.seek(0.5); m.mark(); m.seek(1.5); m.mark(); m.mark(); XCTAssertEqual(m.marks.count, 2, "the same moment is marked once")
        m.step(1); XCTAssertGreaterThan(m.position, 1.5)
        let stills = await m.saveStills(m.marks, to: dir)
        XCTAssertEqual(stills.count, 2)
        for f in stills {
            let img = try XCTUnwrap(NSImage(contentsOf: f)?.cgImage(forProposedRect: nil, context: nil, hints: nil))
            XCTAssertEqual(img.width, 320, "full size"); XCTAssertEqual(img.height, 180)
        }
        XCTAssertNotEqual(try Data(contentsOf: stills[0]), try Data(contentsOf: stills[1]), "different moments, different pictures")
        let again = await m.saveStills(m.marks, to: dir)
        XCTAssertTrue(Set(again.map(\.path)).isDisjoint(with: Set(stills.map(\.path))), "nothing overwritten")
        m.trimStart = 0.5; m.trimEnd = 1.5; XCTAssertTrue(m.canTrim)
        let saved = await m.saveTrimmedCopy()
        let out = try XCTUnwrap(saved)
        let d = await RecordingTools.duration(of: out)
        XCTAssertEqual(d, 1.0, accuracy: 0.3)
        XCTAssertEqual(try Data(contentsOf: clip).count, size, "the original is unchanged")
        m.trimStart = 1.9; m.trimEnd = 1.95; XCTAssertFalse(m.canTrim, "too short to trim")
    }
}
