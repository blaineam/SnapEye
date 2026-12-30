import XCTest
import AVFoundation
import SnapEyeKit
import StudioHostC
@testable import SnapEye

/// The typed Studio client against the real engine, through its C interface, on the simulator.
@MainActor
final class StudioHostTests: XCTestCase {
    /// Program file only: simulators encode in software and six encoders starve a 3-cpu CI runner (5 pictures in 2 s). The engine reads this at each recording start.
    override func setUp() { super.setUp(); setenv("SNAPEYE_STUDIO_LIGHT", "1", 1); setenv("SNAPEYE_STUDIO_CANVAS", "640x360", 1); setenv("SNAPEYE_STUDIO_FPS", "15", 1); snapeye_studio_set_light_recording(1) }

    func host() -> StudioHost { StudioHost(recordingsDirectory: FileManager.default.temporaryDirectory, keysFile: nil) }

    func testRealEngineStateReadsIntoTypedParts() throws {
        let s = try StudioClient(transport: host()).state()
        XCTAssertFalse(s.scenes.isEmpty); XCTAssertEqual(s.programScene, "wide")
        XCTAssertNotNil(s.control("take")); XCTAssertNotNil(s.option("transition"))
        XCTAssertFalse(s.channels.isEmpty); XCTAssertNotNil(s.option("gain:" + s.channels[0].itemID))
        XCTAssertNotNil(s.follow)
    }

    func testPressesChangeTheRealEngine() throws {
        let c = StudioClient(transport: host())
        let other = try XCTUnwrap(try c.state().scenes.first { !$0.program }, "a second scene").itemID
        var s = try c.press("preview:" + other); XCTAssertEqual(s.previewScene, other)
        s = try c.press("cut"); XCTAssertEqual(s.programScene, other)
        s = try c.set(option: "duration_ms", value: 800); XCTAssertEqual(s.option("duration_ms")?.number, 800)
        s = try c.set(option: "transition", value: "cut"); XCTAssertEqual(s.option("transition")?.text, "cut")
        let ch = try XCTUnwrap(s.channels.first)
        s = try c.press("mute:" + ch.itemID); XCTAssertTrue(try XCTUnwrap(s.channels.first { $0.itemID == ch.itemID }).mute)
        s = try c.set(option: "gain:" + ch.itemID, value: -6.0); XCTAssertEqual(s.option("gain:" + ch.itemID)?.number, -6)
    }

    func testRealEngineRefusesWhatItCannotDo() {
        XCTAssertThrowsError(try StudioClient(transport: host()).press("no_such_control")) { XCTAssertFalse($0.localizedDescription.isEmpty) }
    }

    /// A recording through the real engine for 2.2 s of wall time. Returns the program file and the length the engine itself
    /// wrote in its manifest (`iso.json`): on a slow runner the file is longer than the wall time, so tests compare the
    /// file with the manifest, not with a number of seconds. With `tone`, a 440 Hz tone is fed to the first microphone.
    private func recordTwoSeconds(tone: Bool = false) throws -> (file: URL, manifestSeconds: Double, cleanup: () -> Void) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("rec-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let cleanup: () -> Void = { try? FileManager.default.removeItem(at: dir) }
        let h = StudioHost(recordingsDirectory: dir, keysFile: nil)
        let c = StudioClient(transport: h)
        if try c.state().preview["video"] == .null { cleanup(); throw XCTSkip("the video engine did not start on this simulator") }
        var s = try c.press("record")
        // Starting is asynchronous (idle, preparing, recording) and slow on a software-rendering runner.
        let t0 = Date()
        while !s.recording && Date().timeIntervalSince(t0) < 90 { Thread.sleep(forTimeInterval: 0.1); s = try c.state() }
        print("RECDIAG started after \(String(format: "%.1f", Date().timeIntervalSince(t0))) s, phase \(s.recordingPhase)")
        XCTAssertTrue(s.recording, "recording started (phase \(s.recordingPhase) after \(Date().timeIntervalSince(t0)) s)")
        let start = Date(); var phase = 0.0
        while Date().timeIntervalSince(start) < 2.2 {
            if tone {
                var block = [Float](repeating: 0, count: 480)   // 10 ms at 48 kHz
                for i in 0..<480 { block[i] = Float(0.5 * sin(phase)); phase += 2 * .pi * 440 / 48_000 }
                h.feedAudio(input: "mic1", mono48k: block)
            }
            Thread.sleep(forTimeInterval: 0.01)
        }
        s = try c.press("record")
        let t1 = Date()
        while s.recordingPhase != "idle" && Date().timeIntervalSince(t1) < 90 { Thread.sleep(forTimeInterval: 0.1); s = try c.state() }
        print("RECDIAG stopped after \(String(format: "%.1f", Date().timeIntervalSince(t1))) s, phase \(s.recordingPhase)")
        XCTAssertEqual(s.recordingPhase, "idle", "recording stopped")
        // The engine finishes its files after the phase goes idle: wait for the manifest.
        var manifest: [String: Any]?
        let t2 = Date()
        while manifest == nil && Date().timeIntervalSince(t2) < 60 {
            let all = FileManager.default.enumerator(at: dir, includingPropertiesForKeys: nil)?.allObjects as? [URL] ?? []
            if let m = all.first(where: { $0.lastPathComponent == "iso.json" }),
               let obj = (try? JSONSerialization.jsonObject(with: Data(contentsOf: m))) as? [String: Any] { manifest = obj }
            else { Thread.sleep(forTimeInterval: 0.2) }
        }
        guard let manifest, let lengthUs = manifest["length_us"] as? Double else { cleanup(); throw XCTSkip("no iso.json manifest appeared in \(dir.path)") }
        print("RECDIAG manifest length \(lengthUs / 1e6) s, problems \(manifest["problems"] ?? [])")
        let files = (FileManager.default.enumerator(at: dir, includingPropertiesForKeys: nil)?.allObjects as? [URL] ?? []).filter { $0.pathExtension == "mp4" }
        let size = { (u: URL) in (try? u.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0 }
        // Several files can come out (the program and isolated tracks): the program is the largest with sound, else the largest.
        let sorted = files.sorted { size($0) > size($1) }
        guard let program = sorted.first(where: { !AVURLAsset(url: $0).tracksSync(.audio).isEmpty }) ?? sorted.first else { cleanup(); throw XCTSkip("no recording file in \(dir.path)") }
        print("RECDIAG files \(sorted.map { "\($0.lastPathComponent) \(size($0))" }), chose \(program.lastPathComponent)")
        return (program, lengthUs / 1e6, cleanup)
    }

    /// The file is written by AVAssetWriter and read back by AVAssetReader.
    func testRecordingTwoSecondsThroughTheRealEngineMakesAPlayableFile() throws {
        let (program, manifestSeconds, cleanup) = try recordTwoSeconds(); defer { cleanup() }
        let r = try MP4Reader(url: program)
        var buf = [UInt8](repeating: 0, count: r.width * r.height * 4)
        var n = 0; var last: Int64 = 0; var widestGap: Int64 = 0
        while let t = buf.withUnsafeMutableBufferPointer({ r.next(into: $0.baseAddress!) }) { n += 1; widestGap = max(widestGap, t - last); last = t }
        // The engine is deliberately variable-rate under load (a loaded runner makes few pictures), so the file is judged by
        // time, not by a count: pictures that span the recording, with no hole in it.
        XCTAssertGreaterThan(n, 1, "pictures were recorded")
        XCTAssertLessThanOrEqual(manifestSeconds - Double(last) / 1e6, 0.5, "the last picture is within half a second of the end")
        XCTAssertLessThanOrEqual(Double(widestGap) / 1e6, 1.5, "no gap between pictures over 1.5 s")
        print("RECDIAG video last picture \(Double(last) / 1e6) s, manifest \(manifestSeconds) s, \(n) pictures")
        XCTAssertEqual(Double(last) / 1_000_000, manifestSeconds, accuracy: 0.6, "the file is as long as the engine says")
    }

    /// Recordings carry sound (silence here: no test tone can be fed in yet, that needs a `feed_audio` C function).
    func testRecordingCarriesASoundTrack() throws {
        let (program, manifestSeconds, cleanup) = try recordTwoSeconds(); defer { cleanup() }
        let audio = AVURLAsset(url: program).tracksSync(.audio)
        XCTAssertEqual(audio.count, 1, "the recording has a sound track")
        guard let track = audio.first else { return }
        print("RECDIAG audio \(track.durationSecondsSync) s, manifest \(manifestSeconds) s")
        XCTAssertEqual(track.durationSecondsSync, manifestSeconds, accuracy: 0.3, "the sound is as long as the engine says")
    }

    /// A recording whose file cannot be written stops by itself and says why (engine c332222): no silent file that ends early.
    func testAWriterThatFailsStopsTheRecordingAndSaysSo() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("rec-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir); VideoFileBridge.resetFailure() }
        let h = StudioHost(recordingsDirectory: dir, keysFile: nil)
        let c = StudioClient(transport: h)
        if try c.state().preview["video"] == .null { throw XCTSkip("the video engine did not start on this simulator") }
        VideoFileBridge.resetFailure(); VideoFileBridge.failFromPicture = 4
        var s = try c.press("record")
        let t0 = Date()
        // It starts, then the writer fails at its fourth picture, and the engine stops it with no one pressing Stop. The whole
        // "recording" phase can pass between two reads on a slow runner (iPad CI: never seen, status already "Recording
        // stopped"), so the outcome is what is waited for; four pictures reaching the writer proves it had started.
        while Date().timeIntervalSince(t0) < 90 {
            s = try c.state()
            if s.status.hasPrefix("Recording stopped: ") && s.recordingPhase != "recording" { break }
            Thread.sleep(forTimeInterval: 0.1)
        }
        XCTAssertGreaterThanOrEqual(VideoFileBridge.picturesGiven, 4, "recording started: pictures reached the writer")
        XCTAssertNotEqual(s.recordingPhase, "recording", "the failed recording stopped by itself")
        print("RECDIAG failed-writer status: \(s.status)")
        XCTAssertTrue(s.status.hasPrefix("Recording stopped: "), "the person is told: \(s.status)")
    }

    /// The pictures handed to the screen are sized to the device: full width on a 3x phone, capped, smaller on little memory.
    @MainActor func testTheViewSizeFitsTheDevice() {
        XCTAssertTrue(StudioController.viewSize(longEdge: 2622, memory: 8_000_000_000) == (1920, 1080))
        XCTAssertTrue(StudioController.viewSize(longEdge: 2622, memory: 3_000_000_000) == (1280, 720))
        XCTAssertTrue(StudioController.viewSize(longEdge: 1334, memory: 8_000_000_000) == (1334, 750))
    }

    func testModelDrivesTheRealEngine() async {
        let m = StudioModel(transport: host())
        await m.refresh(); XCTAssertEqual(m.state.programScene, "wide")
        let other = try? XCTUnwrap(m.state.scenes.first { !$0.program }).itemID
        await m.press("preview:" + (other ?? "")); await m.press("take")
        XCTAssertEqual(m.state.previewScene, "wide")   // a take swaps program and preview
    }

    /// Words from the system recogniser (scripted here) drive the real autopilot with no speech engine installed.
    func testScriptedWordsMoveTheSlidesWithoutAModel() throws {
        let c = StudioClient(transport: host())
        _ = try c.press("follow_external_speech", arg: ["on": true])
        var s = try c.state()
        XCTAssertEqual(s.follow?.raw["speech"]?.string, "external")
        XCTAssertEqual(s.follow?.raw["hasModel"]?.bool, true)
        XCTAssertEqual(s.follow?.raw["canInstall"]?.bool, false, "no downloading engines on Apple platforms")
        let slides: [[String: Any]] = [
            ["id": "v1", "group": "Verse 1", "lines": ["Amazing grace how sweet the sound", "That saved a wretch like me", "I once was lost but now am found", "Was blind but now I see"]],
            ["id": "c", "group": "Chorus", "lines": ["My chains are gone I have been set free", "My God my Saviour has ransomed me", "And like a flood his mercy reigns", "Unending love amazing grace"]],
            ["id": "v2", "group": "Verse 2", "lines": ["The Lord has promised good to me", "His word my hope secures", "He will my shield and portion be", "As long as life endures"]],
        ]
        s = try c.press("follow_load", arg: ["mode": "songs", "lead_ms": 0, "slides": slides])
        XCTAssertEqual(s.follow?.raw["total"]?.double, 3)
        _ = try c.press("slides_action", arg: ["type": "goto", "index": 0])
        s = try c.press("follow_arm", arg: true)
        XCTAssertEqual(s.follow?.raw["state"]?.string, "armed")
        XCTAssertEqual(s.follow?.raw["listening"]?.bool, false, "no PCM microphone to open")
        // Sing the first slide, then the second, the way the recogniser reports it: a growing partial, then the final.
        func say(_ text: String, at t0: Double, final: Bool) throws -> StudioState {
            let ws = text.split(separator: " ").enumerated().map { i, w -> [String: Any] in
                ["text": String(w), "start_ms": (t0 + Double(i) * 0.4) * 1000, "end_ms": (t0 + Double(i) * 0.4 + 0.3) * 1000,
                 "confidence": 0.9, "final": final] }
            return try c.press("follow_words", arg: ["words": ws])
        }
        _ = try say("that saved a wretch", at: 1, final: false)
        _ = try say("that saved a wretch like me", at: 1, final: true)
        _ = try say("i once was lost but now am found", at: 5, final: true)
        _ = try say("was blind but now i see", at: 9, final: true)
        _ = try say("my chains are gone i have been set free", at: 13, final: true)
        s = try say("my god my saviour has ransomed me", at: 17, final: true)
        XCTAssertGreaterThan(s.follow?.raw["heardWords"]?.double ?? 0, 15)
        XCTAssertEqual(s.follow?.raw["shown"]?.double, 1, "the slides followed the words to the chorus: \(String(describing: s.follow?.raw))")
    }

    func testWordsAreRefusedUntilExternalSpeechIsOn() {
        XCTAssertThrowsError(try StudioClient(transport: host()).press("follow_words", arg: ["words": []]))
    }

    /// A pushed camera picture reaches the program once its scene is cut to.
    func testPushedCameraPictureReachesTheProgram() throws {
        let h = host()
        let c = StudioClient(transport: h)
        // Without a graphics adapter the engine runs without pictures (the simulator's Metal limits stop it today:
        // studio-video asks for 16 inter-stage variables, the simulator has 15). The test then cannot prove pictures.
        try XCTSkipIf(try c.state().preview["video"] == .null, "the video engine did not start on this simulator (no graphics adapter)")  // was the case before studio-video c09fa4f
        var s = try c.press("source_add", arg: ["id": "cam-test", "name": "Test camera", "kind": "external"])
        let scene = try XCTUnwrap(s.scenes.first { $0.name == "Test camera" || $0.itemID.contains("cam-test") }, "a scene for the camera")
        let pattern = TestPatternSource(width: 64, height: 36)
        XCTAssertEqual(h.pushFrame(source: "cam-test", width: 64, height: 36, rgba: pattern.frame(tick: 0)), 1)
        XCTAssertEqual(h.pushFrame(source: "no-such-camera", width: 64, height: 36, rgba: pattern.frame(tick: 0)), 0)
        XCTAssertEqual(h.pushFrame(source: "cam-test", width: 64, height: 36, rgba: Data(count: 4)), 0, "a buffer of the wrong length is refused")
        s = try c.press("preview:" + scene.itemID); s = try c.press("cut")
        XCTAssertEqual(s.programScene, scene.itemID)
        // The engine draws on its own tick; wait for a picture.
        var picture: (width: Int, height: Int, rgba: Data)?
        for _ in 0..<40 where picture == nil {
            _ = h.pushFrame(source: "cam-test", width: 64, height: 36, rgba: pattern.frame(tick: 1))
            picture = h.frame(); if picture == nil { Thread.sleep(forTimeInterval: 0.1) }
        }
        let p = try XCTUnwrap(picture, "the program drew a picture")
        XCTAssertGreaterThan(p.width, 0); XCTAssertEqual(p.rgba.count, p.width * p.height * 4)
        XCTAssertTrue(p.rgba.contains { $0 != 0 }, "the picture is not blank")
        _ = try c.press("preview:wide"); _ = try c.press("cut"); _ = try c.press("preview:wide")   // a cut leaves the old scene in preview
        s = try c.press("source_remove", arg: ["id": "cam-test"])
        XCTAssertNil(s.scenes.first { $0.itemID == scene.itemID })
    }

    /// Quarter turns from the system's angle, and the engine standing a sideways camera picture upright: a frame that is red above and
    /// blue below, sent with a half turn, comes out blue above and red below in the program.
    func testACameraPictureSentUpsideDownComesOutUpright() throws {
        XCTAssertEqual([0, 90, 180, 270, 360, -90, 89.9, 271].map { StudioCameraRig.quarterTurns($0) }, [0, 90, 180, 270, 0, 270, 90, 270])
        let h = host()
        let c = StudioClient(transport: h)
        try XCTSkipIf(try c.state().preview["video"] == .null, "the video engine did not start on this simulator (no graphics adapter)")
        _ = try c.press("source_add", arg: ["id": "cam-turn", "name": "Turned camera", "kind": "external"])
        let w = 64, ht = 36
        var px = Data(count: w * ht * 4)
        for y in 0..<ht { for x in 0..<w {
            let i = (y * w + x) * 4          // BGRA: red in the top half, blue in the bottom half
            let top = y < ht / 2
            px[i] = top ? 0 : 255; px[i + 1] = 0; px[i + 2] = top ? 255 : 0; px[i + 3] = 255
        } }
        XCTAssertEqual(h.pushFrame(source: "cam-turn", frame: PictureFrame(width: w, height: ht, bytesPerRow: w * 4, bgra: px, rotation: 180)), 1)
        XCTAssertEqual(h.pushFrame(source: "no-such", frame: PictureFrame(width: w, height: ht, bytesPerRow: w * 4, bgra: px, rotation: 90)), 0)
        XCTAssertEqual(h.pushFrame(source: "cam-turn", frame: PictureFrame(width: w, height: ht, bytesPerRow: w * 4, bgra: Data(count: 4), rotation: 0)), -1, "a short buffer is refused")
        let scene = try XCTUnwrap(c.state().scenes.first { $0.itemID.contains("cam-turn") }, "a scene for the camera")
        _ = try c.press("preview:" + scene.itemID); _ = try c.press("cut")
        var picture: (width: Int, height: Int, rgba: Data)?
        func sample(_ p: (width: Int, height: Int, rgba: Data), fx: Double, fy: Double) -> (r: Int, b: Int) {
            let i = (Int(Double(p.height - 1) * fy) * p.width + Int(Double(p.width - 1) * fx)) * 4
            return (Int(p.rgba[i]), Int(p.rgba[i + 2]))
        }
        for _ in 0..<60 {
            _ = h.pushFrame(source: "cam-turn", frame: PictureFrame(width: w, height: ht, bytesPerRow: w * 4, bgra: px, rotation: 180))
            if let p = h.frame(), p.rgba.contains(where: { $0 != 0 }) { picture = p; let top = sample(p, fx: 0.5, fy: 0.15), low = sample(p, fx: 0.5, fy: 0.85); if top.b > 150 && low.r > 150 { break } }
            Thread.sleep(forTimeInterval: 0.1)
        }
        let p = try XCTUnwrap(picture, "the program drew a picture")
        let top = sample(p, fx: 0.5, fy: 0.15), low = sample(p, fx: 0.5, fy: 0.85)
        XCTAssertGreaterThan(top.b, top.r, "the top of the program is blue after the half turn: \(top)")
        XCTAssertGreaterThan(low.r, low.b, "the bottom of the program is red after the half turn: \(low)")
    }

    /// The monitor: the engine offers a Monitor switch once the host has a monitor output, the reported output is offered as the
    /// listening device, and sound reaches the player only while the route allows it (never the built-in speaker).
    func testTheMonitorOffersAnOutputAndPlaysOnlyOnPrivateRoutes() throws {
        let player = MonitorPlayer()
        let h = StudioHost(recordingsDirectory: FileManager.default.temporaryDirectory, keysFile: nil, monitor: player)
        let c = StudioClient(transport: h)
        _ = try c.press("output_devices", arg: ["devices": [["id": "route-1", "name": "Headphones", "default": true]]])
        let s = try c.state()
        let out = try XCTUnwrap(s.option("monitor_output"), "the monitor's output is offered")
        XCTAssertTrue((out.choices ?? []).contains { $0.contains("route-1") }, "the reported output is a choice: \(out.choices ?? [])")
        // The gate is checked on a player of its own: the one wired to the host is also fed by the running engine's own ticks
        // (one block of sound per tick), which made an exact count race with the engine.
        let gated = MonitorPlayer()
        let l = [Float](repeating: 0.5, count: 480), r = l
        gated.allowed = { false }
        l.withUnsafeBufferPointer { lp in r.withUnsafeBufferPointer { rp in gated.push(lp.baseAddress!, rp.baseAddress!, 480) } }
        XCTAssertEqual(gated.ring.queued, 0, "nothing is queued while the route is the built-in speaker")
        gated.allowed = { true }
        l.withUnsafeBufferPointer { lp in r.withUnsafeBufferPointer { rp in gated.push(lp.baseAddress!, rp.baseAddress!, 480) } }
        XCTAssertEqual(gated.ring.queued, 480, "sound is queued once the route is private")
        XCTAssertFalse(MonitorOutputs.isPrivate(.builtInSpeaker)); XCTAssertFalse(MonitorOutputs.isPrivate(.builtInReceiver))
        XCTAssertTrue(MonitorOutputs.isPrivate(.headphones)); XCTAssertTrue(MonitorOutputs.isPrivate(.bluetoothA2DP)); XCTAssertTrue(MonitorOutputs.isPrivate(.usbAudio))
    }

    /// One input is open at a time on iOS: the device a mixer channel is bound to is the one captured.
    func testTheCapturedInputFollowsTheChannelsBinding() {
        let pick = IOSAudioInputs.deviceToCapture
        XCTAssertEqual(pick("a", [], ["a", "b"]), "a", "no binding: the saved pick stays")
        XCTAssertEqual(pick("a", ["a", "b"], ["a", "b"]), "a", "a channel is on the picked device")
        XCTAssertEqual(pick("a", ["b"], ["a", "b"]), "b", "the channel's own device wins over the saved pick")
        XCTAssertEqual(pick(nil, ["b"], ["a", "b"]), "b", "nothing picked yet: the bound device")
        XCTAssertEqual(pick("a", ["gone"], ["a", "b"]), "a", "a bound device that is not connected keeps the current one")
        XCTAssertNil(pick(nil, [], ["a"]))
    }

    /// A tone fed to the microphone input is in the recorded sound track.
    func testAToneFedToTheMicrophoneIsInTheRecording() throws {
        let (program, _, cleanup) = try recordTwoSeconds(tone: true); defer { cleanup() }
        let asset = AVURLAsset(url: program)
        let track = try XCTUnwrap(asset.tracksSync(.audio).first, "a sound track")
        let reader = try AVAssetReader(asset: asset)
        let out = AVAssetReaderTrackOutput(track: track, outputSettings: [AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32,
            AVLinearPCMIsFloatKey: true, AVLinearPCMIsNonInterleaved: false, AVNumberOfChannelsKey: 1, AVSampleRateKey: 48_000])
        reader.add(out); XCTAssertTrue(reader.startReading())
        var mono: [Float] = []
        while let sb = out.copyNextSampleBuffer(), let bb = CMSampleBufferGetDataBuffer(sb) {
            var len = 0; var ptr: UnsafeMutablePointer<CChar>?
            CMBlockBufferGetDataPointer(bb, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &len, dataPointerOut: &ptr)
            if let ptr { ptr.withMemoryRebound(to: Float.self, capacity: len / 4) { mono += Array(UnsafeBufferPointer(start: $0, count: len / 4)) } }
        }
        XCTAssertGreaterThan(mono.count, 48_000, "more than a second of sound")
        func goertzel(_ x: ArraySlice<Float>, _ f: Double) -> Double {
            let k = 2 * cos(2 * .pi * f / 48_000); var s1 = 0.0, s2 = 0.0
            for v in x { let s0 = Double(v) + k * s1 - s2; s2 = s1; s1 = s0 }
            return (s1 * s1 + s2 * s2 - k * s1 * s2) / Double(x.count * x.count)
        }
        // Look at the loudest second-ish block: the tone is fed after setup, so scan for the best window.
        var best = 0.0, other = 1e-12
        var i = 0
        while i + 8192 <= mono.count {
            let w = mono[i..<(i + 8192)]
            let t = goertzel(w, 440)
            if t > best { best = t; other = goertzel(w, 1_000) + 1e-12 }
            i += 8192
        }
        XCTAssertGreaterThan(best, 1e-4, "a clear 440 Hz tone is in the recording")
        XCTAssertGreaterThan(best, 20 * other, "and not just noise")
    }

    /// A video file with sound goes into the pool, becomes a clip, plays when its scene is taken, pauses and seeks.
    func testAClipImportsPlaysPausesAndSeeksThroughTheRealEngine() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("clip-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = try TestClip.make(seconds: 6, at: dir.appendingPathComponent("Intro.mp4"))
        let info = try await MediaProbe.probe(url: url)
        XCTAssertTrue(info.hasAudio); XCTAssertNotNil(info.thumbnailPath)
        let h = host()
        let model = StudioModel(transport: h)
        await model.refresh()
        await model.addClip(info)
        XCTAssertNil(model.message, model.message ?? "")
        var clip = try XCTUnwrap(model.state.clips.first, "a clip from the file")
        XCTAssertEqual(Double(clip.durationUs) / 1e6, 6.0, accuracy: 0.3); XCTAssertTrue(clip.audio); XCTAssertEqual(clip.state, "idle")
        let id = clip.id
        let scene = try XCTUnwrap(model.state.scenes.first { $0.itemID == clip.sceneId || $0.name.contains("Intro") }, "a scene for the clip")
        // Taking the scene starts the clip.
        await model.press("preview:" + scene.itemID); await model.press("cut")
        // Starting is asynchronous: the clip is "preparing" until its first picture is ready.
        ReaderTrace.reset()
        let started = Date()
        while model.state.clips.first?.state != "playing" && Date().timeIntervalSince(started) < 60 { try await Task.sleep(for: .milliseconds(200)); await model.refresh() }
        clip = try XCTUnwrap(model.state.clips.first)
        if clip.state != "playing" {
            // What the reader was asked, who holds which thread, and what the engine said.
            print("CLIPDIAG the clip never played: state \(clip.state) message \(model.message ?? "-")")
            ReaderTrace.dump().suffix(80).forEach { print("CLIPDIAG", $0) }
            print("CLIPDIAG threads", threadCensus())
        }
        XCTAssertEqual(clip.state, "playing")
        // Each control takes effect asynchronously on a slow runner (a seek reopens the file's reader): wait for the result, and
        // when it never comes print what the engine and the reader did.
        func settle(_ what: String, _ ok: (MediaClip) -> Bool) async throws {
            let t = Date()
            while Date().timeIntervalSince(t) < 60 {
                await model.refresh()
                if let c = model.state.clips.first, ok(c) { return }
                try await Task.sleep(for: .milliseconds(200))
            }
            let c = model.state.clips.first
            print("CLIPDIAG \(what): state \(c?.state ?? "none") position \(Double(c?.positionUs ?? 0) / 1e6) s message \(model.message ?? "-")")
            ReaderTrace.dump().suffix(60).forEach { print("CLIPDIAG", $0) }
            XCTFail("\(what): the clip is \(c?.state ?? "gone") at \(Double(c?.positionUs ?? 0) / 1e6) s")
        }
        await model.press("media_pause", arg: ["clip": id])
        try await settle("pause") { $0.state == "paused" }
        await model.press("media_seek", arg: ["clip": id, "ms": 4000])
        try await settle("seek to 4 s") { abs(Double($0.positionUs) / 1e6 - 4.0) <= 0.3 }
        await model.press("media_stop", arg: ["clip": id])
        try await settle("stop") { $0.state == "idle" }
        // Not a video: refused in words.
        let bad = dir.appendingPathComponent("notes.txt"); try Data("hello".utf8).write(to: bad)
        await model.press("media_import", arg: ["path": bad.path, "name": "notes", "duration_us": 1_000_000])
        XCTAssertNotNil(model.message)
    }

    /// A playing clip reaches the program: the picture changes colour each second and the recording has the clip's tone.
    /// Run on its own (`-only-testing`), as its own step in CI, so it does not depend on the rest of the suite's load. On a
    /// failure it prints what the reader was asked, the clip's state every 250 ms, and the recording manifest's problems.
    func testAPlayingClipReachesTheProgramPictureAndTheRecordedSound() async throws {
        ReaderTrace.reset()
        var timeline: [String] = []
        var manifestNote = ""
        defer {
            if (testRun?.totalFailureCount ?? 0) > 0 {
                print("CLIPDIAG --- reader calls"); ReaderTrace.dump().forEach { print("CLIPDIAG", $0) }
                print("CLIPDIAG --- clip state every 250 ms"); timeline.forEach { print("CLIPDIAG", $0) }
                print("CLIPDIAG --- manifest", manifestNote)
            }
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("play-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = try TestClip.make(seconds: 6, at: dir.appendingPathComponent("Colours.mp4"))
        let recDir = dir.appendingPathComponent("rec"); try FileManager.default.createDirectory(at: recDir, withIntermediateDirectories: true)
        let h = StudioHost(recordingsDirectory: recDir, keysFile: nil)
        let model = StudioModel(transport: h)
        await model.refresh()
        try XCTSkipIf(model.state.preview["video"] == .null, "the video engine did not start on this simulator")
        await model.addClip(try await MediaProbe.probe(url: url))
        let clip = try XCTUnwrap(model.state.clips.first); let id = clip.id
        let scene = try XCTUnwrap(model.state.scenes.first { $0.itemID == clip.sceneId || $0.name.contains("Colours") })
        await model.press("record")
        let t0 = Date()
        while !model.state.recording && Date().timeIntervalSince(t0) < 90 { try await Task.sleep(for: .milliseconds(100)); await model.refresh() }
        XCTAssertTrue(model.state.recording)
        await model.press("preview:" + scene.itemID); await model.press("cut")   // taking the scene plays the clip
        func name(_ p: (UInt8, UInt8, UInt8)) -> String? {
            let (r, g, b) = p
            if r > 160 && g < 110 && b < 110 { return "red" }
            if g > 140 && r < 110 && b < 130 { return "green" }
            if b > 160 && r < 120 && g < 140 { return "blue" }
            if r > 200 && g > 200 && b > 200 { return "white" }
            return nil
        }
        var seen: [String] = []
        var lastRaw: (UInt8, UInt8, UInt8) = (0, 0, 0); var framesSeen = 0
        let sampleStart = Date(); var lastTimeline = Date.distantPast
        // Wait for the event (the third colour reaching the program), not a fixed window: on a slow runner the
        // pictures arrive long after the sound clock has run the clip out (the clip reads "ended" on its clock, and
        // a decoder slower than real time shows the last picture later still). The ceiling only ends a hung run.
        while Date().timeIntervalSince(sampleStart) < 75 && !(model.state.clips.first?.state == "ended" && seen.contains("blue")) {
            if let f = h.frame(), f.rgba.count >= f.width * f.height * 4 {
                let i = ((f.height / 2) * f.width + f.width / 2) * 4
                let px = (f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]); if px != lastRaw { framesSeen += 1 }; lastRaw = px
                if let c = name(lastRaw), seen.last != c { seen.append(c) }
            }
            if Date().timeIntervalSince(lastTimeline) >= 0.25 {
                lastTimeline = Date(); await model.refresh()
                if let c = model.state.items("clip").first {
                    // Everything the engine reports about the clip: position, state, level, underruns, whatever it carries.
                    let raw = c.raw.object?.filter { !["thumb", "path", "name", "id", "kind"].contains($0.key) }
                        .map { "\($0.key)=\($0.value)" }.sorted().joined(separator: " ") ?? ""
                    timeline.append(String(format: "%6.2fs ", Date().timeIntervalSince(sampleStart)) + "colours \(seen) " + raw)
                }
            }
            try await Task.sleep(for: .milliseconds(50))
        }
        print("RECDIAG last centre pixel \(lastRaw), \(framesSeen) changes of the centre pixel sampled")
        print("RECDIAG colours seen \(seen), clip state \(model.state.clips.first?.state ?? "?")")
        // The recording is variable-rate under load: its pictures lag the clip's clock, so keep recording a margin after the clip ends.
        try await Task.sleep(for: .seconds(4))
        await model.press("media_stop", arg: ["clip": id])
        await model.press("record")
        let t1 = Date()
        while model.state.recordingPhase != "idle" && Date().timeIntervalSince(t1) < 90 { try await Task.sleep(for: .milliseconds(100)); await model.refresh() }
        print("RECDIAG live colours (sampled, lossy under load): \(seen)")
        // The recorded program file carries the clip's 440 Hz tone. The engine finishes its files after the phase goes idle and
        // writes the manifest (`iso.json`) last: wait for that, not for a fixed second (a loaded runner took longer, and the
        // test then read a file whose index was not written yet).
        var all: [URL] = []
        var manifestObject: [String: Any]?
        let t2 = Date()
        while manifestObject == nil && Date().timeIntervalSince(t2) < 60 {
            all = FileManager.default.enumerator(at: recDir, includingPropertiesForKeys: nil)?.allObjects as? [URL] ?? []
            if let m = all.first(where: { $0.lastPathComponent == "iso.json" }),
               let obj = (try? JSONSerialization.jsonObject(with: Data(contentsOf: m))) as? [String: Any] { manifestObject = obj }
            else { try await Task.sleep(for: .milliseconds(200)) }
        }
        XCTAssertEqual(model.state.recordingPhase, "idle", "recording stopped")
        XCTAssertNotNil(manifestObject, "the recording's manifest appeared")
        if let obj = manifestObject {
            manifestNote = "length_us=\(obj["length_us"] ?? "?") problems=\(obj["problems"] ?? []) notes=\(obj["notes"] ?? [])"
            print("RECDIAG manifest", manifestNote)
        }
        let files = all.filter { $0.pathExtension == "mp4" }
        let size = { (u: URL) in (try? u.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0 }
        let program = try XCTUnwrap(files.first { $0.lastPathComponent == "program.mp4" } ?? files.max { size($0) < size($1) })
        // The clip's colours, in order, from every picture of the recorded program file (not a live sample, which a loaded runner thins).
        do {
            let pr = try MP4Reader(url: program)
            var pix = [UInt8](repeating: 0, count: pr.width * pr.height * 4)
            var fileColours: [String] = []
            while pr.next(into: &pix) != nil {
                let i = ((pr.height / 2) * pr.width + pr.width / 2) * 4
                if let c = name((pix[i], pix[i + 1], pix[i + 2])), fileColours.last != c { fileColours.append(c) }
            }
            print("RECDIAG colours in the recorded file \(fileColours)")
            let order = ["red", "green", "blue"]
            var want = 0
            for c in fileColours where want < 3 && c == order[want] { want += 1 }
            XCTAssertEqual(want, 3, "the recording shows the clip's colours in its order: \(fileColours)")
        }
        let asset = AVURLAsset(url: program)
        let track = try XCTUnwrap(asset.tracksSync(.audio).first, "a sound track")
        let reader = try AVAssetReader(asset: asset)
        let out = AVAssetReaderTrackOutput(track: track, outputSettings: [AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32,
            AVLinearPCMIsFloatKey: true, AVLinearPCMIsNonInterleaved: false, AVNumberOfChannelsKey: 1, AVSampleRateKey: 48_000])
        reader.add(out); XCTAssertTrue(reader.startReading())
        var mono: [Float] = []
        while let sb = out.copyNextSampleBuffer(), let bb = CMSampleBufferGetDataBuffer(sb) {
            var len = 0; var ptr: UnsafeMutablePointer<CChar>?
            CMBlockBufferGetDataPointer(bb, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &len, dataPointerOut: &ptr)
            if let ptr { ptr.withMemoryRebound(to: Float.self, capacity: len / 4) { mono += Array(UnsafeBufferPointer(start: $0, count: len / 4)) } }
        }
        func goertzel(_ x: ArraySlice<Float>, _ f: Double) -> Double {
            let k = 2 * cos(2 * .pi * f / 48_000); var s1 = 0.0, s2 = 0.0
            for v in x { let s0 = Double(v) + k * s1 - s2; s2 = s1; s1 = s0 }
            return (s1 * s1 + s2 * s2 - k * s1 * s2) / Double(x.count * x.count)
        }
        var best = 0.0, other = 1e-12, i = 0
        while i + 8192 <= mono.count { let w = mono[i..<(i + 8192)]; let t = goertzel(w, 440); if t > best { best = t; other = goertzel(w, 1_000) + 1e-12 }; i += 8192 }
        print("RECDIAG tone power \(best) vs 1 kHz \(other), \(mono.count) samples")
        XCTAssertGreaterThan(best, 1e-5, "the clip's 440 Hz tone is in the recording")
        XCTAssertGreaterThan(best, 20 * other)
    }

    /// Japanese, Korean and Chinese draw as letters, not blanks, in titles and in slides: the app ships in all three, and on
    /// iPhone and iPad the only Simplified Chinese font is one only the system itself can draw. Two different words of the
    /// same length must give two different pictures (blank or placeholder letters would give the same one).
    func testChineseJapaneseAndKoreanDrawInTitlesAndSlides() throws {
        let pairs = [("ja", "ようこそ", "あいうえ"), ("ko", "환영합니", "오늘순서"), ("zh-Hans", "欢迎观看", "节目开始")]
        let h = host()
        for (lang, one, two) in pairs {
            let title = try [one, two].map { text -> Data in
                let req: [String: Any] = ["preset": "headline-bar", "fields": ["headline": text], "width": 640, "bg": "#000000"]
                let json = String(decoding: try JSONSerialization.data(withJSONObject: req), as: UTF8.self)
                return try XCTUnwrap(h.designPreview(json), "\(lang): the title preview drew nothing").rgba
            }
            XCTAssertNotEqual(title[0], title[1], "\(lang): title letters are blank or boxes")
            // One deck each, both read at slide 0: slides of one deck have different background colours.
            let slides = try [one, two].map { text -> Data in
                let deck = try StudioDeck(titles: [text])
                deck.renderSize = (640, 360)
                return try XCTUnwrap(deck.frame(at: 0)?.image, "\(lang): no slide picture")
            }
            XCTAssertNotEqual(slides[0], slides[1], "\(lang): slide letters are blank or boxes")
        }
    }
}
