import XCTest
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
        XCTAssertTrue(host.vcamStart(ringFile: ring))
        XCTAssertTrue(FileManager.default.fileExists(atPath: ring.path))
        XCTAssertGreaterThan(try FileManager.default.attributesOfItem(atPath: ring.path)[.size] as? Int ?? 0, 1_000_000, "a ring sized for full-HD frames")
        host.vcamStop()
        XCTAssertFalse(host.vcamStart(ringFile: URL(fileURLWithPath: "/nonexistent-dir/ring")), "an unwritable path is refused")
    }

    func testVirtualMicrophoneListsDevicesAndRefusesAMissingOne() {
        _ = StudioHost.micDevices()      // a CI runner may have none; the call must still answer
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        XCTAssertFalse(host.micStart(device: "No such device 7f3a"))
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
        Thread.sleep(forTimeInterval: 2.2)
        let stopped = try XCTUnwrap(host.dispatch(["op": "press", "id": "record"]))
        XCTAssertEqual(stopped["ok"] as? Bool, true, "\(stopped)")
        Thread.sleep(forTimeInterval: 0.5)
        let files = (FileManager.default.enumerator(at: dir, includingPropertiesForKeys: [.fileSizeKey])?.allObjects as? [URL] ?? []).filter { $0.pathExtension == "mp4" }
        let program = try XCTUnwrap(files.max { ((try? $0.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) < ((try? $1.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) }, "a recording file in \(dir.path)")
        let r = try MP4Reader(url: program)
        var buf = [UInt8](repeating: 0, count: r.width * r.height * 4)
        var n = 0; var last: Int64 = 0
        while let t = buf.withUnsafeMutableBufferPointer({ r.next(into: $0.baseAddress!) }) { n += 1; last = t }
        XCTAssertGreaterThan(n, 10, "pictures were recorded")
        XCTAssertEqual(Double(last) / 1_000_000, 2.0, accuracy: 1.0, "about two seconds long")
    }
}
