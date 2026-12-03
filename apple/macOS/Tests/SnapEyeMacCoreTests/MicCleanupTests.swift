import XCTest
import CoreMedia
@testable import SnapEyeMacCore

/// The Rust clean-up is linked when `scripts/build-clean-lib.sh` has run; CI sets
/// SNAPEYE_REQUIRE_CLEAN=1 so a missing library is a failure there, not a silent skip.
final class MicCleanupTests: XCTestCase {
    private func requireLibrary() throws {
        if !MicCleanup.isAvailable {
            XCTAssertNil(ProcessInfo.processInfo.environment["SNAPEYE_REQUIRE_CLEAN"], "the clean-up library was not built")
            throw XCTSkip("the clean-up library is not built (scripts/build-clean-lib.sh)")
        }
    }

    /// 300 Hz tone with hiss under it, interleaved stereo.
    private func noisyTone(seconds: Double, seed: UInt32 = 1) -> [Float] {
        var state = seed
        let n = Int(seconds * 48_000)
        var out = [Float](repeating: 0, count: n * 2)
        for i in 0..<n {
            state = state &* 1_664_525 &+ 1_013_904_223
            let hiss = (Float(state >> 8) / Float(1 << 24) * 2 - 1) * 0.04
            let v = 0.1 * Float(sin(2 * Double.pi * 300 * Double(i) / 48_000)) + hiss
            out[i * 2] = v; out[i * 2 + 1] = v
        }
        return out
    }

    /// Energy above about 4 kHz, from the difference of neighbouring samples (a crude high-pass that
    /// leaves the 300 Hz tone out).
    private func hiss(_ s: ArraySlice<Float>) -> Float {
        var acc: Float = 0; var count = 0
        var i = s.startIndex + 2
        while i < s.endIndex { let d = s[i] - 2 * s[i - 2] + s[i - 4 < s.startIndex ? s.startIndex : i - 4]; acc += d * d; count += 1; i += 2 }
        return acc / Float(max(count, 1))
    }

    func testTheNoiseFloorDropsAndTheSoundKeepsItsLength() throws {
        try requireLibrary()
        let c = try XCTUnwrap(MicCleanup())
        var s = noisyTone(seconds: 8)
        let before = hiss(s[(5 * 48_000 * 2)...])
        let length = s.count
        for start in stride(from: 0, to: s.count, by: 480 * 2) {
            var block = Array(s[start..<min(start + 480 * 2, s.count)])
            c.clean(&block)
            s.replaceSubrange(start..<min(start + 480 * 2, s.count), with: block)
        }
        XCTAssertEqual(s.count, length)
        let after = hiss(s[(5 * 48_000 * 2)...])
        XCTAssertLessThan(after, before / 4, "hiss only \(10 * log10(before / max(after, 1e-20))) dB lower")
    }

    func testBuffersComeOutAlignedAndTheFirstLatencyFramesAreDropped() throws {
        try requireLibrary()
        let c = try XCTUnwrap(MicCleanup())
        let t0 = CMTime(seconds: 10, preferredTimescale: 600)
        var kept = 0
        var expectedNext = t0
        for i in 0..<20 {
            let start = t0 + CMTime(value: CMTimeValue(i * 480), timescale: 48_000)
            let sb = MediaSynth.audioBuffer(frames: 480, start: start, frequency: 300, offsetFrames: i * 480)
            guard let out = c.clean(sb) else { continue }
            XCTAssertEqual(CMSampleBufferGetPresentationTimeStamp(out).seconds, expectedNext.seconds, accuracy: 1e-6,
                           "each cleaned buffer starts where the one before ended")
            let n = CMSampleBufferGetNumSamples(out)
            kept += n
            expectedNext = CMSampleBufferGetPresentationTimeStamp(out) + CMTime(value: CMTimeValue(n), timescale: 48_000)
        }
        XCTAssertEqual(kept, 20 * 480 - MicCleanup.latencyFrames, "only the clean-up's own lead-in is dropped")
    }
}
