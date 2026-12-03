import XCTest
import AVFoundation
@testable import SnapEyeMacCore

/// Writes real files with the production writer from synthetic frames, then reads them back.
final class VideoTests: XCTestCase {
    func tmp(_ n: String) -> URL { FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-\(UUID().uuidString)-\(n)") }

    func record(hevc: Bool, audioTracks: Int, audioDelay: Double, seconds: Double = 2, fps: Int = 30) async throws -> MediaProbe {
        let url = tmp("t.mp4"); defer { try? FileManager.default.removeItem(at: url) }
        let w = try VideoFileWriter(url: url, options: .init(width: 320, height: 180, fps: fps, hevc: hevc, audioTracks: audioTracks, realTime: false))
        let frames = Int(seconds * Double(fps))
        let t0 = CMTime(seconds: 100, preferredTimescale: 600)
        let pb = MediaSynth.pixelBuffer(width: 320, height: 180, shade: 40)
        // Audio in 10 ms packets starting audioDelay after the first video frame.
        let aStart = t0 + CMTime(seconds: audioDelay, preferredTimescale: 48000)
        var emittedAudio = 0
        for f in 0..<frames {
            w.appendVideo(pb, at: t0 + CMTime(value: CMTimeValue(f), timescale: CMTimeScale(fps)))
            let upTo = (Double(f + 1) / Double(fps) - audioDelay) * 48000
            while Double(emittedAudio + 480) <= upTo {
                for t in 0..<audioTracks {
                    w.appendAudio(track: t, MediaSynth.audioBuffer(frames: 480, start: aStart + CMTime(value: CMTimeValue(emittedAudio), timescale: 48000), frequency: 440 * Double(t + 1), offsetFrames: emittedAudio))
                }
                emittedAudio += 480
            }
            try await Task.sleep(nanoseconds: 2_000_000)
        }
        try await w.finish()
        XCTAssertEqual(w.droppedVideoFrames, 0)
        return try await MediaProbe.read(url)
    }

    func testHEVCVideoWithOneAudioTrack() async throws {
        let p = try await record(hevc: true, audioTracks: 1, audioDelay: 0)
        XCTAssertEqual(p.width, 320); XCTAssertEqual(p.height, 180)
        XCTAssertEqual(p.videoFrames, 60); XCTAssertEqual(p.duration, 2, accuracy: 0.15)
        XCTAssertEqual(p.audioTracks, 1); XCTAssertEqual(p.audioStartOffsets[0], 0, accuracy: 0.05)
        XCTAssertEqual(p.codec, "hvc1")
    }
    func testH264WithSeparateSystemAndMicTracks() async throws {
        let p = try await record(hevc: false, audioTracks: 2, audioDelay: 0)
        XCTAssertEqual(p.audioTracks, 2); XCTAssertEqual(p.codec, "avc1")
    }
    func testLateAudioKeepsItsOffset() async throws {
        let p = try await record(hevc: false, audioTracks: 1, audioDelay: 0.25)
        XCTAssertEqual(p.audioStartOffsets[0], 0.25, accuracy: 0.06, "A/V sync: audio that starts late must stay late")
    }
    func testNoAudioFile() async throws {
        let p = try await record(hevc: false, audioTracks: 0, audioDelay: 0, seconds: 1)
        XCTAssertEqual(p.audioTracks, 0)
    }
}
