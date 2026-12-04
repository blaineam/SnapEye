import XCTest
import AVFoundation
@testable import SnapEyeKit

final class MP4Tests: XCTestCase {
    private func solid(_ w: Int, _ h: Int, b: UInt8, g: UInt8, r: UInt8) -> [UInt8] {
        var a = [UInt8](repeating: 255, count: w * h * 4)
        for i in 0..<(w * h) { a[i * 4] = b; a[i * 4 + 1] = g; a[i * 4 + 2] = r }
        return a
    }

    func testWritesAndReadsBackPicturesWithTheirTimes() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = 128, h = 72
        let w1 = try MP4Writer(url: url, width: w, height: h, fps: 30)
        let red = solid(w, h, b: 0, g: 0, r: 255)      // BGRA red
        for i in 0..<30 { XCTAssertTrue(red.withUnsafeBufferPointer { w1.append(bgra: $0.baseAddress!, width: w, height: h, stride: w * 4, ptsMicros: Int64(i) * 33_333) }) }
        XCTAssertEqual(try w1.finish(), 30)

        let r1 = try MP4Reader(url: url)
        XCTAssertEqual(r1.width, w); XCTAssertEqual(r1.height, h)
        var buf = [UInt8](repeating: 0, count: w * h * 4)
        var times: [Int64] = []
        while let t = buf.withUnsafeMutableBufferPointer({ r1.next(into: $0.baseAddress!) }) {
            times.append(t)
            if times.count == 1 { // top-down RGBA, lossy but clearly red
                XCTAssertGreaterThan(buf[0], 200, "red"); XCTAssertLessThan(buf[1], 60); XCTAssertLessThan(buf[2], 60)
            }
        }
        XCTAssertEqual(times.count, 30)
        XCTAssertEqual(times.first, 0); XCTAssertEqual(try XCTUnwrap(times.last), 29 * 33_333, accuracy: 2_000)
        // Rewind plays it again.
        try r1.rewind()
        XCTAssertNotNil(buf.withUnsafeMutableBufferPointer { r1.next(into: $0.baseAddress!) })
    }

    func testOddSizesAreRoundedDownAndStridePaddingIsHonoured() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = 129, h = 73, stride = w * 4 + 16
        let wr = try MP4Writer(url: url, width: w, height: h, fps: 30)
        let pix = [UInt8](repeating: 128, count: stride * h)
        for i in 0..<5 { pix.withUnsafeBufferPointer { _ = wr.append(bgra: $0.baseAddress!, width: w, height: h, stride: stride, ptsMicros: Int64(i) * 40_000) } }
        XCTAssertEqual(try wr.finish(), 5)
        let r = try MP4Reader(url: url)
        XCTAssertEqual(r.width, 128); XCTAssertEqual(r.height, 72)
    }

    func testReaderRefusesAFileWithoutVideo() {
        XCTAssertThrowsError(try MP4Reader(url: URL(fileURLWithPath: "/nonexistent.mp4")))
    }
}

final class MP4AudioTests: XCTestCase {
    /// Power of one frequency in mono samples (Goertzel).
    private func goertzel(_ x: [Float], freq: Double, rate: Double) -> Double {
        let k = 2 * cos(2 * .pi * freq / rate); var s1 = 0.0, s2 = 0.0
        for v in x { let s0 = Double(v) + k * s1 - s2; s2 = s1; s1 = s0 }
        return (s1 * s1 + s2 * s2 - k * s1 * s2) / Double(x.count * x.count)
    }

    func testSoundAndPicturesShareAFileAndStayInStep() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4a-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = 128, h = 72, rate = 48_000
        let wr = try MP4Writer(url: url, width: w, height: h, fps: 30, audio: true)
        let pix = [UInt8](repeating: 90, count: w * h * 4)
        // Two seconds: a 440 Hz tone, stereo, in 20 ms blocks, with 30 pictures per second.
        var n = 0, phase = 0.0
        for block in 0..<100 {
            var s = [Float](repeating: 0, count: 960 * 2)
            for i in 0..<960 { let v = Float(0.5 * sin(phase)); phase += 2 * .pi * 440 / Double(rate); s[i * 2] = v; s[i * 2 + 1] = v }
            XCTAssertTrue(s.withUnsafeBufferPointer { wr.appendAudio(samples: $0.baseAddress!, frames: 960, channels: 2, rate: rate, atMicros: Int64(block) * 20_000) })
            while Double(n) / 30 <= Double(block + 1) * 0.02 && n < 60 {
                pix.withUnsafeBufferPointer { _ = wr.append(bgra: $0.baseAddress!, width: w, height: h, stride: w * 4, ptsMicros: Int64(Double(n) / 30 * 1_000_000)) }; n += 1
            }
        }
        XCTAssertEqual(try wr.finish(), 60)

        let asset = AVURLAsset(url: url)
        let tracks = asset.tracksSync(.audio)
        XCTAssertEqual(tracks.count, 1, "a sound track")
        XCTAssertEqual(asset.tracksSync(.video).count, 1)
        XCTAssertEqual(try XCTUnwrap(tracks.first).durationSecondsSync, 2.0, accuracy: 0.1)
        // Decode it and look for the tone.
        let reader = try AVAssetReader(asset: asset)
        let out = AVAssetReaderTrackOutput(track: tracks[0], outputSettings: [AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true,
            AVLinearPCMIsNonInterleaved: false, AVNumberOfChannelsKey: 1, AVSampleRateKey: rate])
        reader.add(out); XCTAssertTrue(reader.startReading())
        var mono: [Float] = []
        while let sb = out.copyNextSampleBuffer(), let bb = CMSampleBufferGetDataBuffer(sb) {
            var len = 0; var ptr: UnsafeMutablePointer<CChar>?
            CMBlockBufferGetDataPointer(bb, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &len, dataPointerOut: &ptr)
            if let ptr { ptr.withMemoryRebound(to: Float.self, capacity: len / 4) { mono += Array(UnsafeBufferPointer(start: $0, count: len / 4)) } }
        }
        XCTAssertGreaterThan(mono.count, rate * 3 / 2)
        let slice = Array(mono[(rate / 2)..<(rate / 2 + 8192)])
        XCTAssertGreaterThan(goertzel(slice, freq: 440, rate: Double(rate)), 20 * goertzel(slice, freq: 1_000, rate: Double(rate)), "the 440 Hz tone is there")
    }

    /// MP4Reader.readAudio: what the engine pulls for a re-render (stereo Float, 48 kHz, from a time offset).
    func testReaderHandsBackTheSoundFromAnOffsetAndPadsPastTheEnd() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4r-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = 128, h = 72, rate = 48_000
        let wr = try MP4Writer(url: url, width: w, height: h, fps: 30, audio: true)
        let pix = [UInt8](repeating: 90, count: w * h * 4)
        var n = 0, phase = 0.0
        for block in 0..<100 {                       // two seconds of 440 Hz
            var smp = [Float](repeating: 0, count: 960 * 2)
            for i in 0..<960 { let v = Float(0.5 * sin(phase)); phase += 2 * .pi * 440 / Double(rate); smp[i * 2] = v; smp[i * 2 + 1] = v }
            _ = smp.withUnsafeBufferPointer { wr.appendAudio(samples: $0.baseAddress!, frames: 960, channels: 2, rate: rate, atMicros: Int64(block) * 20_000) }
            while Double(n) / 30 <= Double(block + 1) * 0.02 && n < 60 {
                pix.withUnsafeBufferPointer { _ = wr.append(bgra: $0.baseAddress!, width: w, height: h, stride: w * 4, ptsMicros: Int64(Double(n) / 30 * 1_000_000)) }; n += 1
            }
        }
        _ = try wr.finish()
        let r = try MP4Reader(url: url)

        // A one-second chunk from 0.25 s: all real, and the tone is in it.
        var out = [Float](repeating: 0, count: rate * 2)
        let real = out.withUnsafeMutableBufferPointer { r.readAudio(atMicros: 250_000, frames: rate, into: $0.baseAddress!) }
        XCTAssertEqual(real, rate, accuracy: 2_400, "about a full second of real sound")
        let mono = (0..<8192).map { out[$0 * 2 + 4_000] }
        XCTAssertGreaterThan(goertzel(mono, freq: 440, rate: Double(rate)), 20 * goertzel(mono, freq: 1_000, rate: Double(rate)), "the tone")

        // A chunk that runs past the end: fewer real frames, the rest silent.
        var tail = [Float](repeating: 1, count: rate * 2)
        let realTail = tail.withUnsafeMutableBufferPointer { r.readAudio(atMicros: 1_500_000, frames: rate, into: $0.baseAddress!) }
        XCTAssertLessThan(realTail, rate, "the file ends before the chunk does")
        XCTAssertEqual(realTail, rate / 2, accuracy: 4_800)
        XCTAssertEqual(tail[(rate - 1) * 2], 0, "silence past the end")
    }

    /// A generated clip: each second a different solid colour, with a tone; seek lands near the asked time.
    func testSeekingJumpsToThePictureAtThatTimeAndTheSoundFollows() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4s-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = 128, h = 72, rate = 48_000
        let wr = try MP4Writer(url: url, width: w, height: h, fps: 30, audio: true)
        var phase = 0.0, n = 0
        for block in 0..<150 {                                   // three seconds
            var smp = [Float](repeating: 0, count: 960 * 2)
            for i in 0..<960 { let v = Float(0.5 * sin(phase)); phase += 2 * .pi * 440 / Double(rate); smp[i * 2] = v; smp[i * 2 + 1] = v }
            _ = smp.withUnsafeBufferPointer { wr.appendAudio(samples: $0.baseAddress!, frames: 960, channels: 2, rate: rate, atMicros: Int64(block) * 20_000) }
            while Double(n) / 30 <= Double(block + 1) * 0.02 && n < 90 {
                let second = n / 30                               // second 0 red, 1 green, 2 blue (BGRA)
                var px = [UInt8](repeating: 255, count: w * h * 4)
                for i in 0..<(w * h) { px[i * 4] = second == 2 ? 255 : 0; px[i * 4 + 1] = second == 1 ? 255 : 0; px[i * 4 + 2] = second == 0 ? 255 : 0 }
                px.withUnsafeBufferPointer { _ = wr.append(bgra: $0.baseAddress!, width: w, height: h, stride: w * 4, ptsMicros: Int64(Double(n) / 30 * 1_000_000)) }; n += 1
            }
        }
        _ = try wr.finish()
        let r = try MP4Reader(url: url)
        XCTAssertEqual(Double(r.durationMicros) / 1_000_000, 3.0, accuracy: 0.15)
        var buf = [UInt8](repeating: 0, count: w * h * 4)
        try r.seek(toMicros: 1_500_000)
        let t = try XCTUnwrap(buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) })
        XCTAssertEqual(Double(t) / 1_000_000, 1.5, accuracy: 0.1, "the first picture after the seek")
        XCTAssertLessThan(buf[0], 90, "not red"); XCTAssertGreaterThan(buf[1], 160, "green second")
        try r.seek(toMicros: 2_500_000)
        _ = buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) }
        XCTAssertGreaterThan(buf[2], 160, "blue second"); XCTAssertLessThan(buf[0], 90); XCTAssertLessThan(buf[1], 90)
        try r.seek(toMicros: 0)
        let first = try XCTUnwrap(buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) })
        XCTAssertEqual(first, 0); XCTAssertGreaterThan(buf[0], 160, "red at the start")
        // The sound at the same offset still carries the tone.
        var out = [Float](repeating: 0, count: rate * 2)
        let real = out.withUnsafeMutableBufferPointer { r.readAudio(atMicros: 1_500_000, frames: rate, into: $0.baseAddress!) }
        XCTAssertGreaterThan(real, 40_000)
        let mono = (0..<8192).map { out[$0 * 2 + 2_000] }
        XCTAssertGreaterThan(goertzel(mono, freq: 440, rate: Double(rate)), 20 * goertzel(mono, freq: 1_000, rate: Double(rate)))
    }

    /// Frame-accurate seek for a clip jumped to a cue: the picture AT OR JUST BEFORE the time, then the following ones,
    /// plus the file's facts. Uses the shared generated clip (red 0 to 1 s, green 1 to 2 s, blue 2 to 3 s, 30 fps).
    func testAccurateSeekLandsOnThePictureAtOrBeforeAndContinuesInOrder() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4k-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        _ = try TestClip.make(seconds: 3, at: url, fps: 30)
        let r = try MP4Reader(url: url)
        let info = r.clipInfo
        XCTAssertEqual(Double(info.durationUs) / 1e6, 3.0, accuracy: 0.2)
        XCTAssertEqual(info.width, 320); XCTAssertEqual(info.height, 180)
        XCTAssertEqual(Double(info.fpsNum) / Double(info.fpsDen), 30, accuracy: 1); XCTAssertTrue(info.hasAudio); XCTAssertEqual(info.rotation, 0)
        var buf = [UInt8](repeating: 0, count: 320 * 180 * 4)
        // Just before the green second starts (0.999 s): still the last red picture, then the first green one next.
        try r.seek(toMicros: 999_000, accurate: true)
        var t = try XCTUnwrap(buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) })
        XCTAssertLessThanOrEqual(t, 999_000); XCTAssertGreaterThan(t, 999_000 - 40_000, "the picture just before, one frame at most")
        XCTAssertGreaterThan(buf[0], 160, "still red")
        t = try XCTUnwrap(buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) })
        XCTAssertGreaterThanOrEqual(t, 999_000); XCTAssertGreaterThan(buf[1], 160, "green after")
        // Mid-clip and at the very start.
        try r.seek(toMicros: 2_500_000, accurate: true)
        t = try XCTUnwrap(buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) })
        XCTAssertEqual(Double(t) / 1e6, 2.5, accuracy: 0.04); XCTAssertGreaterThan(buf[2], 160, "blue")
        try r.seek(toMicros: 0, accurate: true)
        t = try XCTUnwrap(buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) })
        XCTAssertEqual(t, 0)
        // Seeking again and again (a cue that jumps) stays correct.
        for at in [2_900_000, 100_000, 1_500_000] as [Int64] {
            try r.seek(toMicros: at, accurate: true)
            let got = try XCTUnwrap(buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) })
            XCTAssertEqual(Double(got) / 1e6, Double(at) / 1e6, accuracy: 0.04)
        }
    }

    /// The way the engine pulls a clip's sound: 50 ms chunks, one after the other, from zero to the end; then a jump back
    /// (a loop) and a jump forward (a seek). Every chunk is real sound with the tone in it, with no dropouts.
    func testTheSoundIsPulledInFiftyMillisecondChunksWithoutDropouts() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4c-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        _ = try TestClip.make(seconds: 4, at: url)
        let r = try MP4Reader(url: url)
        let chunk = 2_400, rate = 48_000
        func power(_ x: [Float], _ f: Double) -> Double { goertzel(x, freq: f, rate: Double(rate)) }
        func pull(from micros: Int64, chunks: Int) -> (real: Int, quiet: Int) {
            var real = 0, quiet = 0
            for i in 0..<chunks {
                var out = [Float](repeating: 0, count: chunk * 2)
                let n = out.withUnsafeMutableBufferPointer { r.readAudio(atMicros: micros + Int64(i) * 50_000, frames: chunk, into: $0.baseAddress!) }
                real += n
                let mono = (0..<chunk).map { out[$0 * 2] }
                if n == chunk && power(mono, 440) < 1e-6 { quiet += 1 }
            }
            return (real, quiet)
        }
        let whole = pull(from: 0, chunks: 78)                       // 3.9 s
        XCTAssertGreaterThan(whole.real, 78 * chunk - 9_600, "sound in every chunk")
        XCTAssertEqual(whole.quiet, 0, "no chunk without the tone")
        let again = pull(from: 0, chunks: 20)                       // a loop: back to the start
        XCTAssertEqual(again.real, 20 * chunk); XCTAssertEqual(again.quiet, 0)
        let jumped = pull(from: 2_000_000, chunks: 20)              // a seek
        XCTAssertEqual(jumped.real, 20 * chunk); XCTAssertEqual(jumped.quiet, 0)
        var past = [Float](repeating: 1, count: chunk * 2)
        XCTAssertEqual(past.withUnsafeMutableBufferPointer { r.readAudio(atMicros: 9_000_000, frames: chunk, into: $0.baseAddress!) }, 0, "past the end")
        XCTAssertEqual(past[0], 0)
    }

    func testReaderSaysThereIsNoSoundInAVideoOnlyFile() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4v-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let wr = try MP4Writer(url: url, width: 128, height: 72, fps: 30)
        let pix = [UInt8](repeating: 90, count: 128 * 72 * 4)
        for i in 0..<10 { pix.withUnsafeBufferPointer { _ = wr.append(bgra: $0.baseAddress!, width: 128, height: 72, stride: 512, ptsMicros: Int64(i) * 33_333) } }
        _ = try wr.finish()
        var out = [Float](repeating: 1, count: 4800 * 2)
        XCTAssertEqual(out.withUnsafeMutableBufferPointer { try! MP4Reader(url: url).readAudio(atMicros: 0, frames: 4800, into: $0.baseAddress!) }, 0)
        XCTAssertEqual(out[0], 0, "silence")
    }

    func testAMonoBlockAtAnotherRateIsAccepted() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4b-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let wr = try MP4Writer(url: url, width: 128, height: 72, fps: 30, audio: true)
        let mono = [Float](repeating: 0.1, count: 4410)
        XCTAssertTrue(mono.withUnsafeBufferPointer { wr.appendAudio(samples: $0.baseAddress!, frames: 4410, channels: 1, rate: 44_100, atMicros: 0) })
        let pix = [UInt8](repeating: 0, count: 128 * 72 * 4)
        pix.withUnsafeBufferPointer { _ = wr.append(bgra: $0.baseAddress!, width: 128, height: 72, stride: 512, ptsMicros: 0) }
        XCTAssertEqual(try wr.finish(), 1)
    }
}

/// The engine opens the same clip file from several of its own threads at once (a main and a spare decoder for the picture and
/// for the sound). The reader must not wait on Swift's cooperative task pool: with the pool busy, those opens stalled for
/// seconds and a clip never left "preparing". Here the pool is held busy and four threads open and read the file together.
final class ClipOpenUnderPressureTests: XCTestCase {
    func testFourThreadsOpenAndReadTheSameClipUnderFullCPULoad() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("mp4p-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        _ = try TestClip.make(seconds: 3, at: url)

        // Saturate every core with spinning threads (real load), as the engine's callers see it.
        let stop = NSLock(); var spinning = true
        for _ in 0..<(ProcessInfo.processInfo.activeProcessorCount * 2) {
            Thread.detachNewThread {
                var x = 1.0001
                while true { stop.lock(); let go = spinning; stop.unlock(); if !go { break }; for _ in 0..<200_000 { x = x * 1.0000001 + 0.0000001 }; if x < 0 { print(x) } }
            }
        }
        defer { stop.lock(); spinning = false; stop.unlock() }

        let finished = DispatchGroup()
        let lock = NSLock(); var results: [String] = []
        let start = Date()
        for n in 0..<4 {
            finished.enter()
            Thread.detachNewThread {
                defer { finished.leave() }
                do {
                    let r = try MP4Reader(url: url)
                    let info = r.clipInfo
                    var buf = [UInt8](repeating: 0, count: r.width * r.height * 4)
                    let t = buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) }
                    var snd = [Float](repeating: 0, count: 4_800 * 2)
                    let real = snd.withUnsafeMutableBufferPointer { r.readAudio(atMicros: 0, frames: 4_800, into: $0.baseAddress!) }
                    lock.lock(); results.append("#\(n) \(info.width)x\(info.height) first=\(t ?? -1) audio=\(real) failure=\(r.failure ?? "none")"); lock.unlock()
                } catch { lock.lock(); results.append("#\(n) error \(error)"); lock.unlock() }
            }
        }
        XCTAssertEqual(finished.wait(timeout: .now() + 10), .success, "all four opens finished under full CPU load (waited \(Date().timeIntervalSince(start)) s): \(results)")
        XCTAssertEqual(results.count, 4)
        for r in results { XCTAssertTrue(r.contains("320x180") && r.contains("first=0") && r.contains("failure=none") && !r.contains("audio=0"), r) }
        XCTAssertLessThan(Date().timeIntervalSince(start), 5, "and quickly")
    }
}
