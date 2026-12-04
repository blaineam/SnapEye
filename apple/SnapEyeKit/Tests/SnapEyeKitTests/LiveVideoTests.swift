import XCTest
import AVFoundation
@testable import SnapEyeKit

final class LiveVideoTests: XCTestCase {
    func fixture(_ name: String) throws -> Data {
        let url = try XCTUnwrap(Bundle.module.url(forResource: "Fixtures/" + name, withExtension: nil))
        return try Data(contentsOf: url)
    }
    func pixel(_ p: LiveH264Decoder.Picture, _ x: Int, _ y: Int) -> (Int, Int, Int) {
        let i = (y * p.width + x) * 4; return (Int(p.rgba[i]), Int(p.rgba[i + 1]), Int(p.rgba[i + 2]))
    }
    /// The NAL unit types of an Annex-B access unit, in order.
    static func nalTypes(_ d: Data) -> [Int] {
        var out: [Int] = []; let b = [UInt8](d); var i = 0
        while i + 4 < b.count { if b[i] == 0, b[i + 1] == 0, b[i + 2] == 0, b[i + 3] == 1 { out.append(Int(b[i + 4] & 0x1f)); i += 4 } else { i += 1 } }
        return out
    }
    func goertzel(_ x: [Float], freq: Double, rate: Double) -> Double {
        let k = 2 * cos(2 * .pi * freq / rate); var s1 = 0.0, s2 = 0.0
        for v in x { let s0 = Double(v) + k * s1 - s2; s2 = s1; s1 = s0 }
        return (s1 * s1 + s2 * s2 - k * s1 * s2) / Double(x.count * x.count)
    }

    // The real fixtures of the engine's own tests (studio-video), pushed in small chunks the way a network delivers them.
    func testTheBarsStreamDecodesToTheRightSizeAndColoursAndASizeChangeRestarts() throws {
        let dec = LiveH264Decoder()
        let bars = try fixture("bars_320x180.h264")
        var t: UInt64 = 5_000
        for chunk in stride(from: 0, to: bars.count, by: 1100) { dec.push(bars.subdata(in: chunk..<min(bars.count, chunk + 1100)), ptsUs: t) }
        dec.flush()
        let p = try XCTUnwrap(dec.current, "a picture from the bars stream")
        XCTAssertEqual(p.width, 320); XCTAssertEqual(p.height, 180)
        XCTAssertGreaterThan(dec.framesDecoded, 10)
        let grey = pixel(p, 20, 20); XCTAssertTrue(grey.0 > 140 && grey.1 > 140 && grey.2 > 140, "grey bar \(grey)")
        let red = pixel(p, 320 * 11 / 14, 20); XCTAssertTrue(red.0 > 140 && red.1 < 70 && red.2 < 70, "red bar \(red)")
        XCTAssertNotNil(dec.latest()); XCTAssertNil(dec.latest(), "taken once")

        t = 9_000
        let restartsBefore = dec.restarts
        let red160 = try fixture("red_160x90.h264")
        for chunk in stride(from: 0, to: red160.count, by: 700) { dec.push(red160.subdata(in: chunk..<min(red160.count, chunk + 700)), ptsUs: t) }
        dec.flush()
        let q = try XCTUnwrap(dec.current)
        XCTAssertEqual(q.width, 160); XCTAssertEqual(q.height, 90)
        let px = pixel(q, 80, 45); XCTAssertTrue(px.0 > 180 && px.1 < 70 && px.2 < 70, "solid red \(px)")
        XCTAssertGreaterThan(dec.restarts, restartsBefore, "the new size restarted the decoder")
    }

    // The encoder's own output, decoded again: size from the SPS, colours, keyframes with parameter sets, an AAC config and
    // frames that decode to the tone.
    func testTheEncoderMakesAStreamTheDecoderAndAnAACDecoderReadBack() throws {
        let w = 320, h = 180
        let enc = try XCTUnwrap(LiveEncoder(width: w, height: h, fps: 30, videoKbps: 1500, audioKbps: 96))
        var phase = 0.0
        for n in 0..<60 {                                         // two seconds
            var px = [UInt8](repeating: 255, count: w * h * 4)
            for y in 0..<h { for x in 0..<w {
                let i = (y * w + x) * 4
                if x < w / 2 { px[i] = 0; px[i + 1] = 200; px[i + 2] = 0 } else { px[i] = 220; px[i + 1] = 0; px[i + 2] = 0 }   // BGRA: left green, right blue
            } }
            XCTAssertTrue(px.withUnsafeBufferPointer { enc.pushVideo(bgra: $0.baseAddress!, stride: w * 4, width: w, height: h, ptsUs: 1_000_000 + UInt64(n) * 33_333) })
            var smp = [Float](repeating: 0, count: 1600 * 2)       // 33 ms of 440 Hz
            for i in 0..<1600 { let v = Float(0.5 * sin(phase)); phase += 2 * .pi * 440 / 48_000; smp[i * 2] = v; smp[i * 2 + 1] = v }
            XCTAssertTrue(smp.withUnsafeBufferPointer { enc.pushAudio($0.baseAddress!, frames: 1600, atUs: 1_000_000 + UInt64(n) * 33_333) })
        }
        enc.finish()
        var video: [EncodedPacket] = [], aac: [EncodedPacket] = [], config: [EncodedPacket] = []
        while let p = enc.nextPacket() { switch p.kind { case .video: video.append(p); case .aacFrame: aac.append(p); case .audioConfig: config.append(p) } }
        XCTAssertEqual(config.count, 1); XCTAssertEqual(config.first?.data, Data([0x11, 0x90]), "AAC-LC, 48 kHz, stereo")
        XCTAssertGreaterThanOrEqual(video.count, 55)
        XCTAssertEqual(video.first?.ptsUs, 0, "times count from the first picture")
        let key = try XCTUnwrap(video.first); XCTAssertTrue(key.key)
        XCTAssertEqual(Array(key.data.prefix(4)), [0, 0, 0, 1], "Annex B")
        let types = Self.nalTypes(key.data)
        XCTAssertEqual(Array(types.prefix(2)), [7, 8], "an SPS then a PPS in front of the keyframe")
        XCTAssertTrue(types.contains(5), "and the IDR picture itself")
        XCTAssertFalse(video.dropFirst().first?.key ?? true, "no keyframe on every picture")
        XCTAssertGreaterThan(aac.count, 85)                          // 2 s of 1024-sample frames is about 94
        XCTAssertEqual(aac.first?.ptsUs, 0)

        // The video again, through the live decoder.
        let dec = LiveH264Decoder()
        for p in video { dec.push(p.data, ptsUs: p.ptsUs) }
        dec.flush()
        let pic = try XCTUnwrap(dec.current)
        XCTAssertEqual(pic.width, w); XCTAssertEqual(pic.height, h)
        let l = pixel(pic, 40, 90), r = pixel(pic, 280, 90)
        XCTAssertTrue(l.1 > 120 && l.0 < 90 && l.2 < 90, "left half green \(l)")
        XCTAssertTrue(r.2 > 130 && r.0 < 90 && r.1 < 90, "right half blue \(r)")

        // The sound again, through an AAC decoder.
        var desc = AudioStreamBasicDescription(mSampleRate: 48_000, mFormatID: kAudioFormatMPEG4AAC, mFormatFlags: UInt32(MPEG4ObjectID.AAC_LC.rawValue),
                                               mBytesPerPacket: 0, mFramesPerPacket: 1024, mBytesPerFrame: 0, mChannelsPerFrame: 2, mBitsPerChannel: 0, mReserved: 0)
        let aacFormat = try XCTUnwrap(AVAudioFormat(streamDescription: &desc))
        let pcmFormat = try XCTUnwrap(AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 2, interleaved: true))
        let dc = try XCTUnwrap(AVAudioConverter(from: aacFormat, to: pcmFormat))
        var mono: [Float] = []
        for p in aac.prefix(80) {
            let comp = AVAudioCompressedBuffer(format: aacFormat, packetCapacity: 1, maximumPacketSize: p.data.count)
            p.data.withUnsafeBytes { memcpy(comp.data, $0.baseAddress!, p.data.count) }
            comp.packetCount = 1; comp.byteLength = UInt32(p.data.count)
            comp.packetDescriptions![0] = AudioStreamPacketDescription(mStartOffset: 0, mVariableFramesInPacket: 0, mDataByteSize: UInt32(p.data.count))
            let out = AVAudioPCMBuffer(pcmFormat: pcmFormat, frameCapacity: 2048)!
            var fed = false; var err: NSError?
            _ = dc.convert(to: out, error: &err) { _, st in if fed { st.pointee = .noDataNow; return nil }; fed = true; st.pointee = .haveData; return comp }
            let n = Int(out.frameLength); let f = out.floatChannelData![0]
            for i in 0..<n { mono.append(f[i * 2]) }
        }
        XCTAssertGreaterThan(mono.count, 40_000)
        let slice = Array(mono[20_000..<(20_000 + 8192)])
        XCTAssertGreaterThan(goertzel(slice, freq: 440, rate: 48_000), 20 * goertzel(slice, freq: 1_000, rate: 48_000), "the 440 Hz tone survived AAC")
    }

    func testAPacketBiggerThanTheBufferIsReportedByItsSizeNotLost() throws {
        let enc = try XCTUnwrap(LiveEncoder(width: 64, height: 64, fps: 30, videoKbps: 500, audioKbps: 64))
        var px = [UInt8](repeating: 128, count: 64 * 64 * 4)
        for i in 0..<px.count { px[i] = UInt8((i * 37) & 255) }
        XCTAssertTrue(px.withUnsafeBufferPointer { enc.pushVideo(bgra: $0.baseAddress!, stride: 256, width: 64, height: 64, ptsUs: 0) })
        enc.finish()
        let p = try XCTUnwrap(enc.nextPacket()); XCTAssertEqual(p.kind, .video); XCTAssertGreaterThan(p.data.count, 20)
        XCTAssertNil(enc.nextPacket())
    }
}

extension Data {
    func contains(subsequence s: [UInt8]) -> Bool {
        guard s.count <= count else { return false }
        for i in 0...(count - s.count) where self[startIndex + i] == s[0] { if Array(self[(startIndex + i)..<(startIndex + i + s.count)]) == s { return true } }
        return false
    }
}
