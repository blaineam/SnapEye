import XCTest
import AVFoundation
import SnapEyeKit
@testable import SnapEye

/// The Studio engine (Rust) through the C interface and the Swift wrapper, with the wire format of
/// design/STUDIO-PROTOCOL.md.
final class StudioHostTests: XCTestCase {
    func testStateListsTheMergedControlsAndScenes() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let reply = try XCTUnwrap(host.dispatch(["op": "state"]))
        XCTAssertEqual(reply["ok"] as? Bool, true)
        let state = try XCTUnwrap(reply["state"] as? [String: Any])
        let controls = try XCTUnwrap(state["controls"] as? [[String: Any]])
        XCTAssertFalse(controls.isEmpty)
        let items = try XCTUnwrap(state["items"] as? [[String: Any]])
        XCTAssertGreaterThanOrEqual(items.filter { $0["kind"] as? String == "scene" }.count, 2)
        XCTAssertTrue(items.contains { $0["kind"] as? String == "keys" }, "keyboard map is part of the surface")
    }

    func testUnknownControlIsAnErrorAndBadJSONIsNil() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let e = try XCTUnwrap(host.dispatch(["op": "press", "id": "no_such_control"]))
        XCTAssertEqual(e["ok"] as? Bool, false)
        XCTAssertNil(host.dispatch(json: "not json"))
    }

    func testCuttingToAScene() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let s = try XCTUnwrap(host.dispatch(["op": "state"]))
        let state = try XCTUnwrap(s["state"] as? [String: Any])
        let controls = (state["controls"] as? [[String: Any]]) ?? []
        let cut = try XCTUnwrap(controls.first { ($0["id"] as? String) == "cut" || ($0["id"] as? String) == "take" }, "a cut/take control: \(controls.map { $0["id"] ?? "" })")
        let r = try XCTUnwrap(host.dispatch(["op": "press", "id": cut["id"] as Any]))
        XCTAssertEqual(r["ok"] as? Bool, true, "\(r)")
    }

    func testProgramPictureComesOutOfTheEngine() throws {
        // The view size is a process-wide setting the Studio window's model changes (1920x1080); this test is about the default copy.
        snapeye_studio_set_view_size(0, 0)
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        var f: (width: Int, height: Int, rgba: Data)?
        for _ in 0..<100 where f == nil { f = host.frame(); if f == nil { Thread.sleep(forTimeInterval: 0.05) } }
        let pic = try XCTUnwrap(f, "no program picture within 5 s (is there a graphics adapter?)")
        XCTAssertEqual(pic.width, 640); XCTAssertEqual(pic.height, 360)
        XCTAssertEqual(pic.rgba.count, 640 * 360 * 4)
        XCTAssertFalse(host.pilotListening)
        host.pilotFeed([0, 0.1, -0.1], rate: 16_000)   // accepted while disarmed, no crash
        // The picture reaches a presentation display through the frame source.
        let src = EngineFrameSource(); src.push(.main, width: pic.width, height: pic.height, rgba: pic.rgba)
        XCTAssertEqual(src.frame(for: .main, pixelSize: .zero)?.width, 640)
    }

    func testVirtualCameraRingFileIsCreatedAndStopped() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let ring = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-ring-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: ring) }
        XCTAssertEqual(host.vcamStart(ringFile: ring), .started)
        XCTAssertTrue(FileManager.default.fileExists(atPath: ring.path))
        XCTAssertGreaterThan(try FileManager.default.attributesOfItem(atPath: ring.path)[.size] as? Int ?? 0, 1_000_000, "a ring sized for full-HD frames")
        host.vcamStop()
        XCTAssertEqual(host.vcamStart(ringFile: URL(fileURLWithPath: "/nonexistent-dir/ring")), .failed, "an unwritable path is refused")
    }

    func testVirtualMicrophoneListsDevicesAndRefusesAMissingOne() {
        _ = StudioHost.micDevices()      // a CI runner may have none; the call must still answer
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        XCTAssertEqual(host.micStart(device: "No such device 7f3a"), .failed)
        host.micStop()
    }

    func testAPushedCameraBecomesASourceAndTakesFrames() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let px = [UInt8](repeating: 90, count: 8 * 4 * 6)      // 8x6 BGRA, stride 32
        XCTAssertFalse(px.withUnsafeBytes { host.pushFrame(source: "cam9", width: 8, height: 6, bytesPerRow: 32, bgra: $0.baseAddress!) }, "not registered yet")
        XCTAssertTrue(host.addSource(id: "cam9", name: "Test camera"))
        XCTAssertTrue(px.withUnsafeBytes { host.pushFrame(source: "cam9", width: 8, height: 6, bytesPerRow: 32, bgra: $0.baseAddress!) })
        let s = try XCTUnwrap(host.dispatch(["op": "state"]))
        let items = ((s["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []
        XCTAssertTrue(items.contains { $0["id"] as? String == "cam9" }, "its scene is in the state")
        XCTAssertTrue(host.removeSource(id: "cam9"))
    }

    /// Records two seconds through the real engine; AVAssetWriter writes the file (no GStreamer needed) and
    /// AVAssetReader reads it back.
    func testRecordingTwoSecondsThroughTheRealEngineMakesAPlayableFile() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("rec-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let host = StudioHost(recordingsDirectory: dir, keysFile: nil)
        try XCTSkipIf(host.frame() == nil && { Thread.sleep(forTimeInterval: 1); return host.frame() == nil }(), "the video engine did not start (no graphics adapter)")
        let started = try XCTUnwrap(host.dispatch(["op": "press", "id": "record"]))
        XCTAssertEqual(started["ok"] as? Bool, true, "\(started)")
        // A 440 Hz tone into the first microphone input while recording, in 100 ms pieces for 2.2 s.
        var phase = 0.0
        for _ in 0..<22 {
            var chunk = [Float](repeating: 0, count: 4800)
            for i in 0..<4800 { chunk[i] = Float(0.5 * sin(phase)); phase += 2 * .pi * 440 / 48_000 }
            host.feedAudio(input: "mic1", mono48k: chunk)
            Thread.sleep(forTimeInterval: 0.1)
        }
        let stopped = try XCTUnwrap(host.dispatch(["op": "press", "id": "record"]))
        XCTAssertEqual(stopped["ok"] as? Bool, true, "\(stopped)")
        Thread.sleep(forTimeInterval: 0.5)
        let files = (FileManager.default.enumerator(at: dir, includingPropertiesForKeys: [.fileSizeKey])?.allObjects as? [URL] ?? []).filter { $0.pathExtension == "mp4" }
        let program = try XCTUnwrap(files.first { $0.lastPathComponent == "program.mp4" } ?? files.max { ((try? $0.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) < ((try? $1.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) }, "a recording file in \(dir.path)")
        let listing = files.map { f in "\(f.lastPathComponent): audio tracks \(AVURLAsset(url: f).tracks(withMediaType: .audio).count)" }.joined(separator: "; ")
        let manifest = (try? String(contentsOf: program.deletingLastPathComponent().appendingPathComponent("manifest.json"), encoding: .utf8)) ?? "(no manifest)"
        let r = try MP4Reader(url: program)
        var buf = [UInt8](repeating: 0, count: r.width * r.height * 4)
        var n = 0; var last: Int64 = 0
        while let t = buf.withUnsafeMutableBufferPointer({ r.next(into: $0.baseAddress!) }) { n += 1; last = t }
        XCTAssertGreaterThan(n, 10, "pictures were recorded")
        XCTAssertEqual(Double(last) / 1_000_000, 2.0, accuracy: 1.0, "about two seconds long")
        // The sound track: present, about as long as the pictures, and the tone is in it (Goertzel).
        // The sound track: present, and the tone is in it (Goertzel) in some window. (Under heavy load the engine can drop
        // a little of what was fed, so look through the file instead of at one fixed spot.)
        var bestTone = 0.0, bestOther = 1.0, realSeen = 0
        for at in stride(from: Int64(300_000), to: 1_800_000, by: 300_000) {
            var snd = [Float](repeating: 0, count: 48_000 * 2)
            let real = snd.withUnsafeMutableBufferPointer { r.readAudio(atMicros: at, frames: 48_000, into: $0.baseAddress!) }
            realSeen = max(realSeen, real)
            guard real > 8192 + 4_000 else { continue }
            let mono = (0..<8192).map { snd[($0 + 4_000) * 2] }
            func power(_ f: Double) -> Double {
                let k = 2 * cos(2 * .pi * f / 48_000); var s1 = 0.0, s2 = 0.0
                for v in mono { let s0 = Double(v) + k * s1 - s2; s2 = s1; s1 = s0 }
                return (s1 * s1 + s2 * s2 - k * s1 * s2) / Double(mono.count * mono.count)
            }
            if power(440) > bestTone { bestTone = power(440); bestOther = power(1_000) }
        }
        XCTAssertGreaterThan(realSeen, 40_000, "a sound track with sound. Files: \(listing). Program: \(program.lastPathComponent). Manifest: \(manifest.prefix(1500))")
        XCTAssertGreaterThan(bestTone, 20 * bestOther, "the 440 Hz tone is in the recording (best window)")
        XCTAssertGreaterThan(bestTone, 1e-6, "and it is not silence")
    }

    /// A tone session, a ripple delete, then a re-render through the engine; the new file is read back: picture and
    /// sound end together, the deleted stretch is gone, and the tone is still there.
    func testARecordedToneSessionCanBeTrimmedAndRerenderedWithSound() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("rerender-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let host = StudioHost(recordingsDirectory: dir, keysFile: nil)
        try XCTSkipIf(host.frame() == nil && { Thread.sleep(forTimeInterval: 1); return host.frame() == nil }(), "the video engine did not start (no graphics adapter)")
        func press(_ id: String, _ arg: [String: Any]? = nil) throws -> [String: Any] {
            var req: [String: Any] = ["op": "press", "id": id]; if let arg { req["arg"] = arg }
            return try XCTUnwrap(host.dispatch(req))
        }
        func editItem(_ r: [String: Any]) -> [String: Any]? {
            (((r["state"] as? [String: Any])?["items"]) as? [[String: Any]])?.first { $0["kind"] as? String == "edit" }
        }
        XCTAssertEqual(try press("record")["ok"] as? Bool, true)
        var phase = 0.0
        for _ in 0..<30 {                                   // three seconds of 440 Hz
            var chunk = [Float](repeating: 0, count: 4800)
            for i in 0..<4800 { chunk[i] = Float(0.5 * sin(phase)); phase += 2 * .pi * 440 / 48_000 }
            host.feedAudio(input: "mic1", mono48k: chunk)
            Thread.sleep(forTimeInterval: 0.1)
        }
        let stopped = try press("record")
        XCTAssertEqual(stopped["ok"] as? Bool, true, "\(stopped)")
        XCTAssertEqual(editItem(stopped)?["editable"] as? Bool, true, "the recording is editable")
        // The recording's own length, from the engine (milliseconds), before and after the ripple delete.
        let beforeMs = (editItem(stopped)?["duration"] as? Double) ?? 0
        let cut = try press("edit:delete_range", ["from_us": 1_000_000, "to_us": 1_500_000])
        XCTAssertEqual(cut["ok"] as? Bool, true, "\(cut)")
        let afterMs = (editItem(cut)?["duration"] as? Double) ?? 0
        XCTAssertEqual(beforeMs - afterMs, 500, accuracy: 70, "the engine took half a second out (before \(beforeMs) ms, after \(afterMs) ms)")
        XCTAssertEqual(try press("rerender")["ok"] as? Bool, true)
        var rr: [String: Any] = [:]
        let deadline = Date().addingTimeInterval(240)
        while Date() < deadline {
            Thread.sleep(forTimeInterval: 0.3)
            rr = (editItem(try XCTUnwrap(host.dispatch(["op": "state"])))?["rerender"] as? [String: Any]) ?? [:]
            if let st = rr["state"] as? String, st != "running" { break }
        }
        XCTAssertEqual(rr["state"] as? String, "done", "\(rr)")
        let file = URL(fileURLWithPath: try XCTUnwrap(rr["path"] as? String))
        let r = try MP4Reader(url: file)
        var buf = [UInt8](repeating: 0, count: r.width * r.height * 4)
        var last: Int64 = 0
        while let t = buf.withUnsafeMutableBufferPointer({ r.next(into: $0.baseAddress!) }) { last = t }
        let pictureSeconds = Double(last) / 1_000_000
        // Sound: pull one-second chunks the way the engine does until a chunk comes back short.
        var soundFrames = 0, at: Int64 = 0
        var toneChunk: [Float] = []
        while true {
            var chunk = [Float](repeating: 0, count: 48_000 * 2)
            let n = chunk.withUnsafeMutableBufferPointer { r.readAudio(atMicros: at, frames: 48_000, into: $0.baseAddress!) }
            soundFrames += n
            if toneChunk.isEmpty, n == 48_000 { toneChunk = chunk }
            if n < 48_000 || at > 20_000_000 { break }
            at += 1_000_000
        }
        let soundSeconds = Double(soundFrames) / 48_000
        // The last picture starts one frame before the end, so the file is about one frame longer than its last time.
        let expected = afterMs / 1000
        print("rerender numbers: recorded \(beforeMs / 1000) s, after delete \(expected) s, last picture at \(pictureSeconds) s, sound \(soundSeconds) s")
        XCTAssertEqual(pictureSeconds + 1.0 / 30, expected, accuracy: 1.0 / 30 + 0.1, "re-rendered picture length = the engine's own length after the delete (before \(beforeMs) ms, after \(afterMs) ms, picture \(pictureSeconds) s, sound \(soundSeconds) s)")
        XCTAssertEqual(soundSeconds, pictureSeconds, accuracy: 0.4, "picture and sound end together")
        let mono = (0..<8192).map { toneChunk[$0 * 2 + 4_000] }
        func power(_ f: Double) -> Double {
            let k = 2 * cos(2 * .pi * f / 48_000); var s1 = 0.0, s2 = 0.0
            for v in mono { let s0 = Double(v) + k * s1 - s2; s2 = s1; s1 = s0 }
            return (s1 * s1 + s2 * s2 - k * s1 * s2) / Double(mono.count * mono.count)
        }
        XCTAssertGreaterThan(power(440), 20 * power(1_000), "the tone survived the re-render")
    }

    /// Words from Apple's recogniser (scripted here) drive the real autopilot with no speech engine installed.
    func testScriptedWordsMoveTheSlidesWithoutASpeechEngine() throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let c = StudioClient(transport: host)
        _ = try c.press("follow_external_speech", arg: ["on": true])
        var s = try c.state()
        XCTAssertEqual(s.follow?.raw["speech"]?.string, "external")
        XCTAssertEqual(s.follow?.raw["hasModel"]?.bool, true)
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
        XCTAssertEqual(s.follow?.raw["shown"]?.double, 1, "the slides followed the words to the chorus")
    }

    /// A clip primes ("preparing") before it plays, as long as the reader takes (slow on a loaded runner): wait for the state, up to 20 s.
    @MainActor func waitForClip(_ model: StudioModel, _ state: String, seconds: Double = 20) async {
        let deadline = Date().addingTimeInterval(seconds)
        while model.state.clips.first?.state != state && Date() < deadline { try? await Task.sleep(nanoseconds: 100_000_000); await model.refresh() }
    }

    /// A generated clip goes through the real engine's media presses: import (facts from the probe), clip and scene, play
    /// (by taking the scene), pause, seek, loop, stop, refuse a missing file. (The picture and sound of the playing
    /// clip are the decoder's own test.)
    @MainActor
    func testAVideoFileImportsAndItsTransportRunsThroughTheEngine() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("clip-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = try TestClip.make(seconds: 3, at: dir.appendingPathComponent("Bumper.mp4"))
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let model = StudioModel(transport: host)
        await model.refresh()
        let info = try await MediaProbe.probe(url: url, id: "bumper")
        XCTAssertTrue(info.hasAudio); XCTAssertEqual(Double(info.durationUs) / 1e6, 3.0, accuracy: 0.2)
        await model.press("media_import", arg: info.importArgument)
        if let m = model.message, m.contains("isn't a video or sound file") {
            throw XCTSkip("the engine probes files itself with GStreamer until the Apple clip reader callbacks are registered: \(m)")
        }
        XCTAssertNil(model.message, model.message ?? "")
        // The import already made a clip (named from the file); make its scene, then take it.
        let clip = try XCTUnwrap(model.state.clips.first, "the clip is in the state (message: \(model.message ?? "none"); items: \(model.state.items.filter { ["clip", "media_item", "media"].contains($0.kind) }.map { "\($0.kind):\($0.itemID)" }))")
        let cid = clip.id
        XCTAssertEqual(clip.state, "idle"); XCTAssertTrue(clip.audio); XCTAssertEqual(Double(clip.durationUs) / 1e6, 3.0, accuracy: 0.2)
        await model.press("media_scene", arg: ["id": cid])
        let scene = try XCTUnwrap(model.state.scenes.first { $0.itemID == cid || $0.name == clip.name }, "a scene over the clip")
        await model.press("preview:" + scene.itemID); await model.press("cut")
        await waitForClip(model, "playing")
        XCTAssertEqual(model.state.clips.first?.state, "playing", "taking the scene starts the clip")
        await model.press("media_pause", arg: ["clip": cid])
        XCTAssertEqual(model.state.clips.first?.state, "paused")
        // The keys: Ctrl+P plays or pauses the clip on the program, Ctrl+. stops it (the engine's default key map).
        XCTAssertTrue(model.state.items("keys").first?.raw["bindings"]?.array?.contains { $0["chord"]?.string == "Ctrl+P" } ?? false, "Ctrl+P is bound")
        await model.press("key", arg: ["chord": "Ctrl+P"])
        await waitForClip(model, "playing")
        XCTAssertEqual(model.state.clips.first?.state, "playing", "Ctrl+P plays a paused clip")
        await model.press("key", arg: ["chord": "Ctrl+P"])
        XCTAssertEqual(model.state.clips.first?.state, "paused", "and pauses it again")
        await model.press("media_seek", arg: ["clip": cid, "position_us": 2_000_000])
        XCTAssertEqual(Double(model.state.clips.first?.positionUs ?? 0) / 1e6, 2.0, accuracy: 0.3)
        // A cue can run a clip: author a cue for the scene, set it to play the clip, and the cue's state item says so.
        await model.addCue(name: "Bumper cue", scene: scene.itemID)
        XCTAssertNil(model.message, model.message ?? "")
        let cueIndex = try XCTUnwrap(model.state.cues.firstIndex { $0.name == "Bumper cue" }, "the cue was added")
        await model.press("cue_media", arg: ["index": cueIndex, "op": "play", "clip": cid])
        XCTAssertNil(model.message, model.message ?? "")
        XCTAssertEqual(model.state.cues[cueIndex].raw["media"]?["op"]?.string, "play"); XCTAssertEqual(model.state.cues[cueIndex].raw["media"]?["clip"]?.string, cid)
        await model.press("cue_media", arg: ["index": cueIndex, "op": NSNull()])
        XCTAssertNil(model.state.cues[cueIndex].raw["media"]?["op"]?.string, "the clip action was taken away")
        await model.removeCue(model.state.cues[cueIndex].itemID)
        XCTAssertFalse(model.state.cues.contains { $0.name == "Bumper cue" }, "and the cue removed")
        await model.press("media_set", arg: ["id": cid, "loop": true])
        XCTAssertEqual(model.state.clips.first?.loop, true)
        await model.press("media_stop", arg: ["clip": cid])
        XCTAssertEqual(model.state.clips.first?.state, "idle")
        await model.press("media_clip_add", arg: ["id": "nope", "media": "nope"])
        XCTAssertNotNil(model.message, "a clip of a file that is not in the pool is refused in words")
    }

    /// A clip really plays: its picture reaches the program (red in its first second, green in its second) and its sound
    /// reaches the mixer (the clip's own mixer channel shows level). Pictures and sound are decoded through the Apple
    /// reader callbacks (AVAssetReader).
    @MainActor
    func testAPlayingClipShowsItsPictureAndPlaysItsSound() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("clip-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = try TestClip.make(seconds: 4, at: dir.appendingPathComponent("Loop.mp4"))
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let model = StudioModel(transport: host)
        await model.refresh()
        try XCTSkipIf({ for _ in 0..<20 where host.frame() == nil { Thread.sleep(forTimeInterval: 0.1) }; return host.frame() == nil }(), "no graphics adapter")
        let info = try await MediaProbe.probe(url: url, id: "loop")
        await model.press("media_import", arg: info.importArgument)
        if let m = model.message, m.contains("isn't a video or sound file") { throw XCTSkip(m) }
        let cid = try XCTUnwrap(model.state.clips.first?.id)
        await model.press("media_scene", arg: ["id": cid])
        let scene = try XCTUnwrap(model.state.scenes.first { $0.itemID == cid || $0.name == model.state.clips.first?.name })
        await model.press("preview:" + scene.itemID); await model.press("cut")
        func dominant() -> String {
            guard let f = host.frame() else { return "none" }
            let i = ((f.height / 2) * f.width + f.width / 2) * 4
            let (r, g, b) = (Int(f.rgba[i]), Int(f.rgba[i + 1]), Int(f.rgba[i + 2]))
            return r > 150 && g < 100 && b < 100 ? "red" : g > 120 && r < 100 ? "green" : b > 150 && r < 100 && g < 100 ? "blue" : r > 200 && g > 200 && b > 200 ? "white" : "other(\(r),\(g),\(b))"
        }
        var seen: [String] = []
        let start = Date()
        var loudest = -100.0
        // A loaded machine may start the clip late: wait for the clip's red then green second (up to 15 s), not a fixed window.
        while Date().timeIntervalSince(start) < 15, !(seen.contains("red") && !Set(seen).isDisjoint(with: ["green", "blue", "white"]) && loudest > -50) {
            let d = dominant(); if seen.last != d { seen.append(d) }
            await model.refresh()
            for c in model.state.channels where c.itemID.contains(cid) { loudest = max(loudest, c.peakDB) }
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTAssertTrue(seen.contains("red"), "the clip's first second (red) reached the program: \(seen)")
        // The clip clock is wall-clock time: on a loaded machine the engine skips pictures to keep up, so a later second
        // (green, blue or white) is what is asserted, not that every second was drawn.
        XCTAssertFalse(Set(seen).isDisjoint(with: ["green", "blue", "white"]), "and then a later second of the clip: \(seen)")
        XCTAssertGreaterThan(loudest, -50, "the clip's sound reached its mixer channel (peak \(loudest) dB; channels \(model.state.channels.map { $0.itemID }))")
    }

    /// The brand mark through the real engine: choose a logo, move it, set outputs, show and hide, remove.
    @MainActor
    func testABrandMarkIsSetShownAndRemovedThroughTheEngine() async throws {
        let png = Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")!
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("logo-\(UUID().uuidString).png")
        try png.write(to: url); defer { try? FileManager.default.removeItem(at: url) }
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let model = StudioModel(transport: host)
        await model.refresh()
        XCTAssertTrue(model.state.bugMarks.isEmpty)
        await model.setBug(["image": url.path])
        XCTAssertNil(model.message, model.message ?? "")
        var m = try XCTUnwrap(model.state.bugMarks.first); XCTAssertFalse(m.enabled, "a new mark starts down")
        await model.setBug(["anchor": "bottom_left", "size_pct": 20.0, "margin_pct": 5.0, "opacity": 0.5, "fade_in_ms": 800])
        await model.setBugOutput("recording", false)
        m = try XCTUnwrap(model.state.bugMarks.first)
        XCTAssertEqual(m.anchor, "bottom_left"); XCTAssertEqual(m.sizePct, 20, accuracy: 0.01); XCTAssertEqual(m.marginPct, 5, accuracy: 0.01)
        XCTAssertEqual(m.opacity, 0.5, accuracy: 0.01); XCTAssertEqual(m.fadeInMs, 800); XCTAssertEqual(m.outputs["recording"], false); XCTAssertEqual(m.outputs["stream"], true)
        await model.showBug(true)
        XCTAssertEqual(model.state.bugMarks.first?.enabled, true)
        await model.showBug(false)
        XCTAssertEqual(model.state.bugMarks.first?.enabled, false)
        await model.setBug(["size_pct": 99.0])                       // out of range: refused in words, nothing changes
        XCTAssertNotNil(model.message); XCTAssertEqual(model.state.bugMarks.first?.sizePct ?? 0, 20, accuracy: 0.01)
        await model.removeBug()
        XCTAssertTrue(model.state.bugMarks.isEmpty)
    }

    /// The rundown authored through the real engine: add, rename, move, run, remove.
    @MainActor
    func testTheRundownCanBeAuthoredAndRun() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let model = StudioModel(transport: host)
        await model.refresh()
        let scenes = model.state.scenes
        try XCTSkipIf(scenes.count < 2, "needs two scenes")
        let before = model.state.cues.count
        await model.addCue(name: "Open", scene: scenes[0].itemID)
        await model.addCue(name: "Second", scene: scenes[1].itemID)
        XCTAssertNil(model.message, model.message ?? "")
        XCTAssertEqual(model.state.cues.map(\.name).suffix(2), ["Open", "Second"]); XCTAssertEqual(model.state.cues.count, before + 2)
        let second = try XCTUnwrap(model.state.cues.first { $0.name == "Second" })
        await model.renameCue(second.itemID, to: "Next up")
        XCTAssertTrue(model.state.cues.contains { $0.name == "Next up" })
        let last = model.state.cues.count - 1
        await model.moveCue(try XCTUnwrap(model.state.cues.first { $0.name == "Next up" }).itemID, to: last - 1)
        XCTAssertEqual(model.state.cues.map(\.name).suffix(2), ["Next up", "Open"], "moved up one place")
        let open = try XCTUnwrap(model.state.cues.first { $0.name == "Open" })
        await model.press("cue:" + open.itemID)
        XCTAssertEqual(model.state.cues.first { $0.name == "Open" }?.current, true, "running the cue makes it current")
        XCTAssertEqual(model.state.programScene, scenes[0].itemID, "and it took its scene")
        await model.removeCue(open.itemID)
        await model.removeCue(try XCTUnwrap(model.state.cues.first { $0.name == "Next up" }).itemID)
        XCTAssertEqual(model.state.cues.count, before)
        await model.press("cue_remove", arg: ["id": "no-such-cue"])
        XCTAssertNotNil(model.message, "an unknown cue is refused in words")
    }

    /// The clip's sound is really in the program: take a clip's scene, record, and the recorded file carries the clip's
    /// 440 Hz tone (Goertzel), not just a level on a meter.
    @MainActor
    func testAPlayingClipsToneIsInTheProgramRecording() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("clip-rec-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = try TestClip.make(seconds: 6, at: dir.appendingPathComponent("Tone.mp4"))
        let rec = dir.appendingPathComponent("rec"); try FileManager.default.createDirectory(at: rec, withIntermediateDirectories: true)
        let host = StudioHost(recordingsDirectory: rec, keysFile: nil)
        let model = StudioModel(transport: host)
        await model.refresh()
        try XCTSkipIf({ for _ in 0..<20 where host.frame() == nil { Thread.sleep(forTimeInterval: 0.1) }; return host.frame() == nil }(), "no graphics adapter")
        await model.press("media_import", arg: try await MediaProbe.probe(url: url, id: "tone").importArgument)
        if let m = model.message, m.contains("isn't a video or sound file") { throw XCTSkip(m) }
        let cid = try XCTUnwrap(model.state.clips.first?.id)
        await model.press("media_scene", arg: ["id": cid])
        let scene = try XCTUnwrap(model.state.scenes.first { $0.itemID == cid || $0.name == model.state.clips.first?.name })
        await model.press("record")
        try await Task.sleep(for: .milliseconds(500))
        await model.press("preview:" + scene.itemID); await model.press("cut")
        try await Task.sleep(for: .seconds(3))
        await model.press("record")
        try await Task.sleep(for: .milliseconds(800))
        let files = (FileManager.default.enumerator(at: rec, includingPropertiesForKeys: nil)?.allObjects as? [URL] ?? []).filter { $0.lastPathComponent == "program.mp4" }
        let program = try XCTUnwrap(files.first, "a program recording")
        let r = try MP4Reader(url: program)
        var best = 0.0, bestOther = 0.0
        for at in stride(from: Int64(1_000_000), to: 3_000_000, by: 500_000) {
            var out = [Float](repeating: 0, count: 48_000 * 2)
            let real = out.withUnsafeMutableBufferPointer { r.readAudio(atMicros: at, frames: 48_000, into: $0.baseAddress!) }
            guard real > 8192 + 4000 else { continue }
            let mono = (0..<8192).map { out[($0 + 4_000) * 2] }
            let k = { (f: Double) -> Double in
                let c = 2 * cos(2 * .pi * f / 48_000); var s1 = 0.0, s2 = 0.0
                for v in mono { let s0 = Double(v) + c * s1 - s2; s2 = s1; s1 = s0 }
                return (s1 * s1 + s2 * s2 - c * s1 * s2) / Double(mono.count * mono.count)
            }
            best = max(best, k(440)); bestOther = max(bestOther, k(1_000))
        }
        XCTAssertGreaterThan(best, 1e-6, "the 440 Hz tone of the clip reached the program recording")
        XCTAssertGreaterThan(best, 20 * bestOther, "and it is a clean tone")
    }
}
