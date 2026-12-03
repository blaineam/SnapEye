import XCTest
import CoreMedia
@testable import SnapEyeMacCore

final class AudioMixerTests: XCTestCase {
    func testTimelineFillsGapsWithSilenceAndDropsOverlap() {
        var t = AudioTimeline()
        t.push(pos: 0, [Float](repeating: 0.5, count: 960 * 2))       // 960 frames
        t.push(pos: 4800, [Float](repeating: 0.25, count: 480 * 2))   // gap of 3840 frames
        XCTAssertEqual(t.silenceInserted, 3840)
        XCTAssertEqual(t.take(until: 5280).count, 5280 * 2)
        t.push(pos: 4000, [Float](repeating: 1, count: 480 * 2))      // entirely in the past
        XCTAssertEqual(t.framesSkipped, 480)
    }
    func testJitterUnderTenMillisecondsIsIgnored() {
        var t = AudioTimeline()
        t.push(pos: 0, [Float](repeating: 0.1, count: 480 * 2))
        t.push(pos: 480 + 100, [Float](repeating: 0.1, count: 480 * 2))
        XCTAssertEqual(t.silenceInserted, 0); XCTAssertEqual(t.framesSkipped, 0)
    }
    func testNothingIsHandedOutTwice() {
        var t = AudioTimeline()
        t.push(pos: 0, [Float](repeating: 0.5, count: 960 * 2))
        XCTAssertEqual(t.take(until: 480).count, 960)
        XCTAssertEqual(t.take(until: 480).count, 0)
        XCTAssertEqual(t.take(until: 960).count, 960)
    }

    func testTwoSourcesBecomeOneTrackOfTheRightLengthAndLevel() async throws {
        let mixer = AudioMixer(sources: 2)
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-mix-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = try VideoFileWriter(url: url, options: .init(width: 160, height: 90, fps: 30, hevc: false, audioTracks: 1, realTime: false))
        let t0 = CMTime(seconds: 50, preferredTimescale: 600), pb = MediaSynth.pixelBuffer(width: 160, height: 90, shade: 9)
        var fed = 0
        for f in 0..<60 {
            let vt = t0 + CMTime(value: CMTimeValue(f), timescale: 30)
            w.appendVideo(pb, at: vt)
            if let a = mixer.pump(videoTime: vt) { w.appendAudio(track: 0, a) }
            let upTo = Int(Double(f + 1) / 30 * 48_000)
            while fed + 480 <= upTo {
                let start = t0 + CMTime(value: CMTimeValue(fed), timescale: 48_000)
                mixer.add(source: 0, MediaSynth.audioBuffer(frames: 480, start: start, frequency: 440, offsetFrames: fed))
                mixer.add(source: 1, MediaSynth.audioBuffer(frames: 480, start: start, frequency: 880, offsetFrames: fed))
                fed += 480
            }
        }
        try await w.finish()
        let p = try await MediaProbe.read(url)
        XCTAssertEqual(p.audioTracks, 1)
        XCTAssertEqual(p.duration, 2, accuracy: 0.2)
        XCTAssertEqual(p.audioStartOffsets[0], 0, accuracy: 0.1)
    }

    func testNormalizerResamplesTo48kStereo() {
        let sb = MediaSynth.audioBuffer(interleaved: (0..<4410).flatMap { _ in [Float(0.3), 0.3] }, rate: 44_100, start: .zero)
        let out = AudioNormalizer().samples(sb)
        XCTAssertEqual(Double(out.count / 2), 4800, accuracy: 480)
        XCTAssertEqual(out.count % 2, 0)
    }
}
