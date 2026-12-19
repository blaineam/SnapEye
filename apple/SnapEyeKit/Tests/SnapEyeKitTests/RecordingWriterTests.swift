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

    /// A picture of one flat colour at `seconds` on the source clock, as the system hands them to the broadcast extension.
    func colourBuffer(at seconds: Double, r: UInt8, g: UInt8, b: UInt8, w: Int = 320, h: Int = 240) throws -> CMSampleBuffer {
        var pb: CVPixelBuffer?
        CVPixelBufferCreate(nil, w, h, kCVPixelFormatType_32BGRA, [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &pb)
        let p = try XCTUnwrap(pb)
        CVPixelBufferLockBaseAddress(p, [])
        let base = try XCTUnwrap(CVPixelBufferGetBaseAddress(p)).assumingMemoryBound(to: UInt8.self), stride = CVPixelBufferGetBytesPerRow(p)
        for y in 0..<h { for x in 0..<w { let o = y * stride + x * 4; base[o] = b; base[o + 1] = g; base[o + 2] = r; base[o + 3] = 255 } }
        CVPixelBufferUnlockBaseAddress(p, [])
        var fd: CMVideoFormatDescription?
        CMVideoFormatDescriptionCreateForImageBuffer(allocator: nil, imageBuffer: p, formatDescriptionOut: &fd)
        var timing = CMSampleTimingInfo(duration: CMTime(value: 1, timescale: 30), presentationTimeStamp: CMTime(seconds: seconds, preferredTimescale: 600), decodeTimeStamp: .invalid)
        var sb: CMSampleBuffer?
        CMSampleBufferCreateReadyWithImageBuffer(allocator: nil, imageBuffer: p, formatDescription: try XCTUnwrap(fd), sampleTiming: &timing, sampleBufferOut: &sb)
        return try XCTUnwrap(sb)
    }

    /// The black-preview question (design/RECORDING-VIEWER.md 0.1): does the writer ever leave an empty stretch before the
    /// first picture? A broadcast delivers sound before its first picture and its clock does not start at zero. The file must
    /// still begin on the first picture that was handed over, at time 0.
    func testSoundBeforeTheFirstPictureLeavesNoEmptyLeadIn() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".mov")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = RecordingWriter(url: url), origin = 5000.0   // the source clock is the device's uptime, never zero
        for i in 0..<5 { XCTAssertFalse(w.append(try audioBuffer(start: origin - 0.5 + Double(i) * 0.1), as: .appAudio), "sound before the first picture is dropped") }
        for f in 0..<45 {
            let t = origin + Double(f) / 30
            // The first half second is orange, then teal.
            let buffer = f < 15 ? try colourBuffer(at: t, r: 230, g: 120, b: 20) : try colourBuffer(at: t, r: 20, g: 200, b: 180)
            XCTAssertTrue(w.append(buffer, as: .video) || w.framesDropped > 0, "frame \(f)")
            if f % 3 == 0 { _ = w.append(try audioBuffer(start: t), as: .appAudio) }
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertTrue(w.finish())
        let asset = AVURLAsset(url: url)
        let tracks = try await asset.loadTracks(withMediaType: .video)
        let track = try XCTUnwrap(tracks.first)
        let range = try await track.load(.timeRange)
        XCTAssertEqual(range.start.seconds, 0, accuracy: 0.02, "the picture track starts at the start of the file")
        let length = try await asset.load(.duration).seconds
        XCTAssertEqual(length, 1.5, accuracy: 0.3, "no stretch was added for the source clock's start")
        let first = try await RecordingTools.still(from: url, at: 0)
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = try XCTUnwrap(CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.draw(first, in: CGRect(x: -first.width / 2, y: -first.height / 2, width: first.width, height: first.height))
        XCTAssertGreaterThan(px[0], 170, "the frame at 0 is the first picture that was handed over (orange): \(px)")
        XCTAssertLessThan(px[2], 90, "\(px)")
        XCTAssertFalse(RecordingViewer.isDark(luma: RecordingTools.meanLuma(of: first)), "it is not a black frame")
    }

    /// A 320 x 240 picture, dark blue with its top-left quarter white, said to be held `orientation`.
    func cornerBuffer(frame: Int, orientation: CGImagePropertyOrientation?) throws -> CMSampleBuffer {
        let w = 320, h = 240
        let sb = try colourBuffer(at: Double(frame) / 30, r: 10, g: 20, b: 120, w: w, h: h)
        let p = try XCTUnwrap(CMSampleBufferGetImageBuffer(sb))
        CVPixelBufferLockBaseAddress(p, [])
        let base = try XCTUnwrap(CVPixelBufferGetBaseAddress(p)).assumingMemoryBound(to: UInt8.self), stride = CVPixelBufferGetBytesPerRow(p)
        for y in 0..<(h / 2) { for x in 0..<(w / 2) { let o = y * stride + x * 4; base[o] = 255; base[o + 1] = 255; base[o + 2] = 255 } }
        CVPixelBufferUnlockBaseAddress(p, [])
        if let orientation {
            CMSetAttachment(sb, key: RecordingWriter.orientationKey as CFString, value: NSNumber(value: orientation.rawValue), attachmentMode: kCMAttachmentMode_ShouldPropagate)
        }
        return sb
    }

    /// Which quarter of `image` is the white one: "top-left", "top-right", "bottom-left" or "bottom-right".
    func whiteQuarter(of image: CGImage) throws -> String {
        let w = image.width, h = image.height
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = try XCTUnwrap(CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        func red(_ fx: Double, _ fy: Double) -> Int { Int(px[(Int(Double(h) * fy) * w + Int(Double(w) * fx)) * 4]) }
        let found = [("top-left", red(0.25, 0.25)), ("top-right", red(0.75, 0.25)), ("bottom-left", red(0.25, 0.75)), ("bottom-right", red(0.75, 0.75))].filter { $0.1 > 180 }
        XCTAssertEqual(found.count, 1, "exactly one quarter is white: \(found)")
        return found.first?.0 ?? "none"
    }

    /// A recording made with the phone on its side plays upright (design/RECORDING-VIEWER.md 8.4). The system's orientation
    /// marks are put on generated buffers here: a real broadcast cannot run in a test, so what the system really attaches on
    /// a device is not proven by this.
    func testARecordingMadeWithThePhoneOnItsSidePlaysUpright() async throws {
        let cases: [(CGImagePropertyOrientation?, size: (Int, Int), angle: Double, white: String)] = [
            (nil, (320, 240), 0, "top-left"),
            (.up, (320, 240), 0, "top-left"),
            (.right, (240, 320), 90, "top-right"),          // a quarter turn clockwise
            (.left, (240, 320), -90, "bottom-left"),        // a quarter turn counter-clockwise
            (.down, (320, 240), 180, "bottom-right"),
        ]
        for c in cases {
            let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".mov")
            defer { try? FileManager.default.removeItem(at: url) }
            let w = RecordingWriter(url: url)
            for f in 0..<20 {
                // Only the first picture decides: a turn of the device later in the recording is not followed.
                let buffer = try cornerBuffer(frame: f, orientation: f == 0 ? c.0 : .up)
                XCTAssertTrue(w.append(buffer, as: .video) || w.framesDropped > 0)
                try await Task.sleep(for: .milliseconds(5))
            }
            XCTAssertTrue(w.finish())
            let tracks = try await AVURLAsset(url: url).loadTracks(withMediaType: .video)
            let track = try XCTUnwrap(tracks.first)
            let (natural, turn) = try await track.load(.naturalSize, .preferredTransform)
            XCTAssertEqual(Int(natural.width), 320); XCTAssertEqual(Int(natural.height), 240, "the pixels are stored as they came")
            let shown = CGRect(origin: .zero, size: natural).applying(turn)
            XCTAssertEqual(Int(shown.width.rounded()), c.size.0, "\(String(describing: c.0))"); XCTAssertEqual(Int(shown.height.rounded()), c.size.1)
            XCTAssertEqual(shown.minX, 0, accuracy: 0.5, "the turned picture sits at the origin"); XCTAssertEqual(shown.minY, 0, accuracy: 0.5)
            XCTAssertEqual(atan2(Double(turn.b), Double(turn.a)) * 180 / .pi, c.angle, accuracy: 0.5)
            let still = try await RecordingTools.still(from: url, at: 0)
            XCTAssertEqual(still.width, c.size.0); XCTAssertEqual(still.height, c.size.1)
            XCTAssertEqual(try whiteQuarter(of: still), c.white, "held \(String(describing: c.0?.rawValue))")
        }
    }
}
