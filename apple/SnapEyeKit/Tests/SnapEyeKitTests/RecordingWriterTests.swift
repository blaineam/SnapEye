import XCTest
import AVFoundation
import CoreVideo
@testable import SnapEyeKit

final class RecordingWriterTests: XCTestCase {
    func videoBuffer(frame: Int, fps: Int32 = 30, w: Int = 320, h: Int = 240) throws -> CMSampleBuffer {
        var pb: CVPixelBuffer?
        CVPixelBufferCreate(nil, w, h, kCVPixelFormatType_32BGRA, [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &pb)
        let p = try XCTUnwrap(pb)
        CVPixelBufferLockBaseAddress(p, [])
        memset(CVPixelBufferGetBaseAddress(p), Int32(frame * 8 % 256), CVPixelBufferGetDataSize(p))
        CVPixelBufferUnlockBaseAddress(p, [])
        var fd: CMVideoFormatDescription?
        CMVideoFormatDescriptionCreateForImageBuffer(allocator: nil, imageBuffer: p, formatDescriptionOut: &fd)
        var timing = CMSampleTimingInfo(duration: CMTime(value: 1, timescale: fps),
                                        presentationTimeStamp: CMTime(value: Int64(frame), timescale: fps),
                                        decodeTimeStamp: .invalid)
        var sb: CMSampleBuffer?
        CMSampleBufferCreateReadyWithImageBuffer(allocator: nil, imageBuffer: p, formatDescription: try XCTUnwrap(fd),
                                                 sampleTiming: &timing, sampleBufferOut: &sb)
        return try XCTUnwrap(sb)
    }

    /// One second of a 440 Hz tone as 16-bit mono PCM, starting at `start` seconds.
    func audioBuffer(start: Double, seconds: Double = 0.1) throws -> CMSampleBuffer {
        let rate = 44_100.0, n = Int(rate * seconds)
        var samples = [Int16](repeating: 0, count: n)
        for i in 0..<n { samples[i] = Int16(sin(2 * .pi * 440 * (start + Double(i) / rate)) * 8000) }
        var asbd = AudioStreamBasicDescription(mSampleRate: rate, mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked, mBytesPerPacket: 2,
            mFramesPerPacket: 1, mBytesPerFrame: 2, mChannelsPerFrame: 1, mBitsPerChannel: 16, mReserved: 0)
        var fd: CMAudioFormatDescription?
        CMAudioFormatDescriptionCreate(allocator: nil, asbd: &asbd, layoutSize: 0, layout: nil, magicCookieSize: 0,
                                       magicCookie: nil, extensions: nil, formatDescriptionOut: &fd)
        var block: CMBlockBuffer?
        let bytes = n * 2
        CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: bytes, blockAllocator: nil,
                                           customBlockSource: nil, offsetToData: 0, dataLength: bytes, flags: 0, blockBufferOut: &block)
        try samples.withUnsafeBytes { raw in
            XCTAssertEqual(CMBlockBufferReplaceDataBytes(with: raw.baseAddress!, blockBuffer: try XCTUnwrap(block), offsetIntoDestination: 0, dataLength: bytes), noErr)
        }
        var sb: CMSampleBuffer?
        CMAudioSampleBufferCreateReadyWithPacketDescriptions(allocator: nil, dataBuffer: try XCTUnwrap(block),
            formatDescription: try XCTUnwrap(fd), sampleCount: n,
            presentationTimeStamp: CMTime(seconds: start, preferredTimescale: 44_100), packetDescriptions: nil, sampleBufferOut: &sb)
        return try XCTUnwrap(sb)
    }

    func testWritesPlayableMovieWithVideoAndTwoSeparateAudioTracks() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".mov")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = RecordingWriter(url: url)
        // Audio before the first video frame is dropped, as in the extension.
        XCTAssertFalse(w.append(try audioBuffer(start: 0), as: .microphone))
        for f in 0..<60 {
            XCTAssertTrue(w.append(try videoBuffer(frame: f), as: .video) || w.framesDropped > 0, "frame \(f)")
            if f % 3 == 0 {
                let t = Double(f) / 30
                _ = w.append(try audioBuffer(start: t), as: .appAudio)
                _ = w.append(try audioBuffer(start: t), as: .microphone)
            }
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertTrue(w.finish())
        XCTAssertGreaterThan(w.framesWritten, 30)

        let asset = AVURLAsset(url: url)
        let videos = try await asset.loadTracks(withMediaType: .video)
        let audios = try await asset.loadTracks(withMediaType: .audio)
        XCTAssertEqual(videos.count, 1)
        XCTAssertEqual(audios.count, 2, "app sound and microphone are separate tracks")
        let size = try await videos[0].load(.naturalSize)
        XCTAssertEqual(Int(size.width), 320); XCTAssertEqual(Int(size.height), 240)
        let dur = try await asset.load(.duration).seconds
        XCTAssertGreaterThan(dur, 1.0)
        XCTAssertLessThan(dur, 3.0)
        let attrs = try FileManager.default.attributesOfItem(atPath: url.path)
        XCTAssertGreaterThan(attrs[.size] as? Int ?? 0, 1000)
    }

    func testFinishWithoutFramesWritesNothing() {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".mov")
        XCTAssertFalse(RecordingWriter(url: url).finish())
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
    }
}
