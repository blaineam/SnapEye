import XCTest
import AVFoundation
import AudioToolbox
@testable import SnapEyeKit

/// The sound of a picked video reaches the mixer as 48 kHz stereo whatever the file holds (a phone's video is often 44.1 kHz or
/// mono). Read the way the engine pulls it (50 ms at a time, one after the other), it must be one clean continuous tone.
final class ClipAudioFormatTests: XCTestCase {
    /// A one-second-per-colour video with a 440 Hz tone, with the sound written at `rate` Hz and `channels` channels.
    private func makeFile(rate: Double, channels: Int, seconds: Int = 3, interleaved: Bool = true) throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("fmt-\(UUID().uuidString).mp4")
        let w = try AVAssetWriter(outputURL: url, fileType: .mp4)
        let v = AVAssetWriterInput(mediaType: .video, outputSettings: [AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: 64, AVVideoHeightKey: 64])
        let ad = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: v, sourcePixelBufferAttributes: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA, kCVPixelBufferWidthKey as String: 64, kCVPixelBufferHeightKey as String: 64])
        var layout = AudioChannelLayout(); layout.mChannelLayoutTag = channels == 1 ? kAudioChannelLayoutTag_Mono : kAudioChannelLayoutTag_Stereo
        let a = AVAssetWriterInput(mediaType: .audio, outputSettings: [AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: rate, AVNumberOfChannelsKey: channels, AVEncoderBitRateKey: 96_000,
                                                                       AVChannelLayoutKey: Data(bytes: &layout, count: MemoryLayout<AudioChannelLayout>.size)])
        w.add(v); w.add(a)
        XCTAssertTrue(w.startWriting()); w.startSession(atSourceTime: .zero)
        // Pictures on their own thread: the writer takes pictures and sound in step, so each side waits for the other.
        let picturesDone = DispatchGroup(); picturesDone.enter()
        DispatchQueue.global().async {
            for picture in 0..<(seconds * 10) {
                while !v.isReadyForMoreMediaData { Thread.sleep(forTimeInterval: 0.002) }
                var pb: CVPixelBuffer?; CVPixelBufferPoolCreatePixelBuffer(nil, ad.pixelBufferPool!, &pb)
                CVPixelBufferLockBaseAddress(pb!, []); memset(CVPixelBufferGetBaseAddress(pb!)!, 90, CVPixelBufferGetDataSize(pb!)); CVPixelBufferUnlockBaseAddress(pb!, [])
                XCTAssertTrue(ad.append(pb!, withPresentationTime: CMTime(value: Int64(picture), timescale: 10)))
            }
            v.markAsFinished(); picturesDone.leave()
        }
        // Sound: PCM float in blocks of 1024 frames in the file's own layout.
        var asbd = AudioStreamBasicDescription(mSampleRate: rate, mFormatID: kAudioFormatLinearPCM, mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
                                               mBytesPerPacket: UInt32(4 * channels), mFramesPerPacket: 1, mBytesPerFrame: UInt32(4 * channels), mChannelsPerFrame: UInt32(channels), mBitsPerChannel: 32, mReserved: 0)
        var fmt: CMAudioFormatDescription?
        CMAudioFormatDescriptionCreate(allocator: nil, asbd: &asbd, layoutSize: MemoryLayout<AudioChannelLayout>.size, layout: &layout, magicCookieSize: 0, magicCookie: nil, extensions: nil, formatDescriptionOut: &fmt)
        let total = Int(rate) * seconds, block = 1024
        var done = 0
        while done < total {
            let n = min(block, total - done)
            var pcm = [Float](repeating: 0, count: n * channels)
            for i in 0..<n { let s = Float(0.5 * sin(2 * .pi * 440 * Double(done + i) / rate)); for c in 0..<channels { pcm[i * channels + c] = s } }
            var bb: CMBlockBuffer?
            CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: pcm.count * 4, blockAllocator: nil, customBlockSource: nil, offsetToData: 0, dataLength: pcm.count * 4, flags: 0, blockBufferOut: &bb)
            pcm.withUnsafeBytes { _ = CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: bb!, offsetIntoDestination: 0, dataLength: pcm.count * 4) }
            var sb: CMSampleBuffer?
            CMAudioSampleBufferCreateReadyWithPacketDescriptions(allocator: nil, dataBuffer: bb!, formatDescription: fmt!, sampleCount: n, presentationTimeStamp: CMTime(value: Int64(done), timescale: CMTimeScale(rate)), packetDescriptions: nil, sampleBufferOut: &sb)
            while !a.isReadyForMoreMediaData { Thread.sleep(forTimeInterval: 0.002) }
            XCTAssertTrue(a.append(sb!)); done += n
        }
        a.markAsFinished(); picturesDone.wait()
        let g = DispatchSemaphore(value: 0); w.finishWriting { g.signal() }; g.wait()
        XCTAssertEqual(w.status, .completed, w.error?.localizedDescription ?? "")
        return url
    }

    /// Reads 1.5 s in 2400-frame chunks (what the engine asks for), checks the shape, and fits a 440 Hz sine to it.
    private func check(rate: Double, channels: Int, file: String = #function) throws {
        let url = try makeFile(rate: rate, channels: channels); defer { try? FileManager.default.removeItem(at: url) }
        let r = try MP4Reader(url: url)
        let chunk = 2400, chunks = 30                      // 1.5 s from the start
        var out = [Float](repeating: 0, count: chunk * chunks * 2)
        var real = 0
        for c in 0..<chunks {
            let at = Int64(c * chunk) * 1_000_000 / 48_000
            real += out.withUnsafeMutableBufferPointer { r.readAudio(atMicros: at, frames: chunk, into: $0.baseAddress! + c * chunk * 2) }
        }
        XCTAssertEqual(real, chunk * chunks, "every frame of the 1.5 s is real sound (\(rate) Hz, \(channels) ch)")
        // Skip the encoder's lead-in; fit A sin + B cos at 440 Hz over the rest and measure what is left over.
        let from = 4_800, n = chunk * chunks - from
        var sa = 0.0, sb = 0.0, saa = 0.0, sbb = 0.0, sab = 0.0, sxa = 0.0, sxb = 0.0
        for i in 0..<n {
            let t = Double(from + i) / 48_000, s = sin(2 * .pi * 440 * t), c = cos(2 * .pi * 440 * t), x = Double(out[(from + i) * 2])
            saa += s * s; sbb += c * c; sab += s * c; sxa += x * s; sxb += x * c; sa += 0; sb += 0
        }
        let det = saa * sbb - sab * sab
        let A = (sxa * sbb - sxb * sab) / det, B = (sxb * saa - sxa * sab) / det
        var resid = 0.0, worst = 0.0, zeros = 0, zeroRun = 0, worstRun = 0
        for i in 0..<n {
            let t = Double(from + i) / 48_000
            let e = Double(out[(from + i) * 2]) - (A * sin(2 * .pi * 440 * t) + B * cos(2 * .pi * 440 * t))
            resid += e * e; worst = max(worst, abs(e))
            if out[(from + i) * 2] == 0 { zeroRun += 1; zeros += 1; worstRun = max(worstRun, zeroRun) } else { zeroRun = 0 }
            XCTAssertEqual(out[(from + i) * 2], out[(from + i) * 2 + 1], accuracy: 1e-4, "both sides carry the same sound")
        }
        let amp = (A * A + B * B).squareRoot()
        XCTAssertEqual(amp, 0.5, accuracy: 0.06, "the level survives (\(rate) Hz, \(channels) ch)")
        XCTAssertLessThan((resid / Double(n)).squareRoot(), 0.02, "a clean tone: no clicks, gaps or noise (\(rate) Hz, \(channels) ch)")
        XCTAssertLessThan(worst, 0.08, "no click (\(rate) Hz, \(channels) ch)")
        XCTAssertLessThanOrEqual(worstRun, 3, "no silent gap (\(rate) Hz, \(channels) ch)")
    }

    func testStereo48kPlaysAsACleanTone() throws { try check(rate: 48_000, channels: 2) }
    func testMono48kPlaysAsACleanTone() throws { try check(rate: 48_000, channels: 1) }
    func testStereo441kPlaysAsACleanTone() throws { try check(rate: 44_100, channels: 2) }
    func testMono441kPlaysAsACleanTone() throws { try check(rate: 44_100, channels: 1) }
    func testMono32kPlaysAsACleanTone() throws { try check(rate: 32_000, channels: 1) }
}
