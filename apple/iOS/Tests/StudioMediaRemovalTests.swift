import XCTest
import AVFoundation
import SnapEyeKit
import StudioHostC
@testable import SnapEye

/// Removing a video from a Studio project, through the real engine: the clip, its scene and the app's own copy go; the person's
/// original never does; a video that is on air stays and says why.
@MainActor
final class StudioMediaRemovalTests: XCTestCase {
    override func setUp() { super.setUp(); setenv("SNAPEYE_STUDIO_LIGHT", "1", 1); setenv("SNAPEYE_STUDIO_CANVAS", "640x360", 1); setenv("SNAPEYE_STUDIO_FPS", "15", 1); snapeye_studio_set_light_recording(1) }

    /// The way the app imports: the original is somewhere else, the copy is a folder of its own inside the app's media folder.
    private func importCopy(into model: StudioModel, root: URL, original: URL) async throws -> (copy: URL, info: MediaInfo) {
        let dir = root.appendingPathComponent(UUID().uuidString.lowercased(), isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let copy = dir.appendingPathComponent(original.lastPathComponent)
        try FileManager.default.copyItem(at: original, to: copy)
        let info = try await MediaProbe.probe(url: copy)
        await model.addClip(info)
        XCTAssertNil(model.message, model.message ?? "")
        return (copy, info)
    }

    func testRemovingAVideoFreesTheAppsCopyAndLeavesTheOriginal() async throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("remove-\(UUID().uuidString)")
        let originals = base.appendingPathComponent("Photos"), owned = base.appendingPathComponent("SnapEye Studio Media")
        try FileManager.default.createDirectory(at: originals, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: owned, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }
        let original = try TestClip.make(seconds: 3, at: originals.appendingPathComponent("Holiday.mp4"))
        let model = StudioModel(transport: StudioHost(recordingsDirectory: FileManager.default.temporaryDirectory, keysFile: nil))
        await model.refresh()
        let (copy, info) = try await importCopy(into: model, root: owned, original: original)
        let thumb = try XCTUnwrap(info.thumbnailPath)
        XCTAssertTrue(FileManager.default.fileExists(atPath: copy.path)); XCTAssertTrue(FileManager.default.fileExists(atPath: thumb))
        let clip = try XCTUnwrap(model.state.clips.first)
        XCTAssertNil(clip.removeBlocked, "a clip nobody shows can go")
        let scenesBefore = model.state.scenes.count

        let removed = await model.removeMedia(clip, ownedFolder: owned)
        XCTAssertTrue(removed, model.message ?? "")
        XCTAssertTrue(model.state.clips.isEmpty); XCTAssertTrue(model.state.mediaPool.isEmpty)
        XCTAssertEqual(model.state.scenes.count, scenesBefore - 1, "the scene made for the clip goes with it")
        XCTAssertFalse(FileManager.default.fileExists(atPath: copy.path), "the app's copy is deleted")
        XCTAssertFalse(FileManager.default.fileExists(atPath: thumb))
        XCTAssertFalse(FileManager.default.fileExists(atPath: copy.deletingLastPathComponent().path), "and its folder")
        XCTAssertTrue(FileManager.default.fileExists(atPath: original.path), "the original is never touched")
        XCTAssertTrue(FileManager.default.fileExists(atPath: owned.path))
    }

    func testAVideoOnAirIsKeptAndSaysWhy() async throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("remove-air-\(UUID().uuidString)")
        let owned = base.appendingPathComponent("SnapEye Studio Media")
        try FileManager.default.createDirectory(at: owned, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }
        let original = try TestClip.make(seconds: 3, at: base.appendingPathComponent("Intro.mp4"))
        let model = StudioModel(transport: StudioHost(recordingsDirectory: FileManager.default.temporaryDirectory, keysFile: nil))
        await model.refresh()
        let (copy, _) = try await importCopy(into: model, root: owned, original: original)
        let clip0 = try XCTUnwrap(model.state.clips.first)
        let scene = try XCTUnwrap(model.state.scenes.first { $0.itemID == clip0.sceneId }, "the clip's scene")
        await model.press("preview:" + scene.itemID); await model.press("cut")
        await model.press("media_stop", arg: ["clip": clip0.id])
        let clip = try XCTUnwrap(model.state.clips.first)
        XCTAssertEqual(clip.removeBlocked, "media_on_air")

        let removed = await model.removeMedia(clip, ownedFolder: owned)
        XCTAssertFalse(removed)
        XCTAssertEqual(model.message, MediaRemovalBlock.onAir.message(name: clip.name))
        XCTAssertEqual(model.state.clips.count, 1, "nothing changed")
        XCTAssertTrue(FileManager.default.fileExists(atPath: copy.path), "the copy stays while the video is on air")

        // Off air it goes, with its copy.
        let other = try XCTUnwrap(model.state.scenes.first { $0.itemID != scene.itemID })
        await model.press("preview:" + other.itemID); await model.press("cut")
        await model.press("preview:" + (model.state.scenes.first { $0.itemID != scene.itemID && $0.itemID != other.itemID }?.itemID ?? other.itemID))
        // The take started the clip and the stop above ended it: wait for the engine to say so (it is a value, not a delay).
        let t0 = Date()
        while model.state.clips.first?.removeBlocked != nil && Date().timeIntervalSince(t0) < 60 { try await Task.sleep(for: .milliseconds(100)); await model.refresh() }
        let again = try XCTUnwrap(model.state.clips.first)
        XCTAssertNil(again.removeBlocked, "off air, stopped and not picked next, the video can go")
        let ok = await model.removeMedia(again, ownedFolder: owned)
        XCTAssertTrue(ok, model.message ?? "")
        XCTAssertFalse(FileManager.default.fileExists(atPath: copy.path))
    }
}
