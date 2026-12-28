import XCTest
@testable import SnapEyeKit

/// Taking a video out of a Studio project: what is asked, what is refused and why, and that only the app's own copy is removed
/// from disk (never the person's original).
@MainActor
final class MediaRemovalTests: XCTestCase {
    private func state(clips: [String] = [], pool: [String] = []) -> String {
        let items = (pool + clips).joined(separator: ",")
        return #"{"ok":true,"state":{"title":"","status":"","live":false,"controls":[],"options":[],"items":[\#(items)],"preview":null}}"#
    }
    private func clipJSON(id: String = "intro", media: String? = "intro", path: String, blocked: String? = nil, name: String = "Intro") -> String {
        let m = media.map { #""media":"\#($0)","# } ?? ""
        let b = blocked.map { #""remove_blocked":"\#($0)","# } ?? ""
        return #"{"kind":"clip","id":"\#(id)","name":"\#(name)",\#(m)\#(b)"path":"\#(path)","state":"idle","position_us":0,"duration_us":3000000,"volume":1,"loop":false,"hasAudio":true,"black":false}"#
    }
    private func poolJSON(id: String = "spare", path: String) -> String {
        #"{"kind":"media_item","id":"\#(id)","name":"Spare","path":"\#(path)","duration_us":3000000,"size_bytes":10,"has_audio":true,"in_use":false}"#
    }
    private func tempFolder() throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("removal-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: d) }
        return d
    }
    /// The way the app imports a video: a folder of its own inside the media folder, the copy and its thumbnail made beside it.
    private func makeCopy(in owned: URL, name: String = "Intro.mp4") throws -> (copy: URL, thumb: URL) {
        let dir = owned.appendingPathComponent(UUID().uuidString.lowercased(), isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let copy = dir.appendingPathComponent(name), thumb = dir.appendingPathComponent(name).deletingPathExtension().appendingPathExtension("thumb.png")
        try Data("video".utf8).write(to: copy); try Data("png".utf8).write(to: thumb)
        return (copy, thumb)
    }
    private func exists(_ u: URL) -> Bool { FileManager.default.fileExists(atPath: u.path) }

    // MARK: the state

    func testAClipSaysWhichFileItPlaysAndWhatStopsItsRemoval() throws {
        let s = try StudioClient(transport: FakeStudio([state(clips: [clipJSON(path: "/m/a.mp4", blocked: "media_on_air")])])).state()
        let c = try XCTUnwrap(s.clips.first)
        XCTAssertEqual(c.mediaID, "intro"); XCTAssertEqual(c.path, "/m/a.mp4"); XCTAssertEqual(c.removeBlocked, "media_on_air")
        XCTAssertEqual(MediaRemoveRequest(clip: c).blocked, .onAir)
        let free = try XCTUnwrap(try StudioClient(transport: FakeStudio([state(clips: [clipJSON(path: "/m/a.mp4")])])).state().clips.first)
        XCTAssertNil(free.removeBlocked); XCTAssertNil(MediaRemoveRequest(clip: free).blocked)
    }

    func testEveryReasonIsAPlainSentenceThatNamesTheVideo() {
        var seen = Set<String>()
        for b in MediaRemovalBlock.allCases {
            let m = b.message(name: "Intro")
            XCTAssertTrue(m.contains("Intro"), m); XCTAssertTrue(seen.insert(m).inserted, "each reason reads differently")
            XCTAssertEqual(MediaRemovalBlock(code: b.rawValue), b)
        }
        XCTAssertNil(MediaRemovalBlock(code: nil)); XCTAssertNil(MediaRemovalBlock(code: "something_else"))
    }

    // MARK: the app's own copy

    func testTheCopyItsThumbnailAndItsFolderGoAndTheOriginalStays() throws {
        let base = try tempFolder(), owned = base.appendingPathComponent("Media"), original = base.appendingPathComponent("Photos/Intro.mp4")
        try FileManager.default.createDirectory(at: owned, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: original.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("original".utf8).write(to: original)
        let (copy, thumb) = try makeCopy(in: owned)
        XCTAssertTrue(MediaStorage.deleteImportedCopy(path: copy.path, folder: owned))
        XCTAssertFalse(exists(copy)); XCTAssertFalse(exists(thumb)); XCTAssertFalse(exists(copy.deletingLastPathComponent()))
        XCTAssertTrue(exists(owned), "the media folder itself stays"); XCTAssertTrue(exists(original), "the original is never touched")
    }

    func testNothingOutsideTheAppsFolderIsEverDeleted() throws {
        let base = try tempFolder(), owned = base.appendingPathComponent("Media"), outside = base.appendingPathComponent("Documents")
        try FileManager.default.createDirectory(at: owned, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: outside, withIntermediateDirectories: true)
        let file = outside.appendingPathComponent("Mine.mp4"); try Data("x".utf8).write(to: file)
        let thumb = outside.appendingPathComponent("Mine.thumb.png"); try Data("x".utf8).write(to: thumb)
        // a plain path elsewhere, one that climbs out with "..", a link inside the folder that points out, and the folder itself
        let climb = owned.appendingPathComponent("../Documents/Mine.mp4").path
        let link = owned.appendingPathComponent("link"); try FileManager.default.createSymbolicLink(at: link, withDestinationURL: outside)
        for path in [file.path, climb, link.appendingPathComponent("Mine.mp4").path, owned.path, owned.path + "/", ""] {
            XCTAssertFalse(MediaStorage.deleteImportedCopy(path: path, folder: owned), path)
        }
        XCTAssertTrue(exists(file)); XCTAssertTrue(exists(thumb)); XCTAssertTrue(exists(owned))
        XCTAssertFalse(MediaStorage.isInside(file.path, folder: owned)); XCTAssertFalse(MediaStorage.isInside(climb, folder: owned))
        // a folder that merely starts with the same letters is not inside it
        let sibling = base.appendingPathComponent("MediaOther"); try FileManager.default.createDirectory(at: sibling, withIntermediateDirectories: true)
        XCTAssertFalse(MediaStorage.isInside(sibling.appendingPathComponent("a.mp4").path, folder: owned))
    }

    func testACopyThatIsAlreadyGoneIsNoError() throws {
        let owned = try tempFolder()
        let missing = owned.appendingPathComponent("gone/Intro.mp4").path
        XCTAssertFalse(MediaStorage.deleteImportedCopy(path: missing, folder: owned), "nothing to delete, nothing thrown")
    }

    func testAFileDirectlyInTheFolderIsDeletedButNeverTheFolder() throws {
        let owned = try tempFolder()
        let f = owned.appendingPathComponent("Loose.mp4"); try Data("x".utf8).write(to: f)
        let other = owned.appendingPathComponent("Other.mp4"); try Data("x".utf8).write(to: other)
        XCTAssertTrue(MediaStorage.deleteImportedCopy(path: f.path, folder: owned))
        XCTAssertFalse(exists(f)); XCTAssertTrue(exists(other), "another video's file stays"); XCTAssertTrue(exists(owned))
    }

    func testAFolderWithSomethingElseInItIsKept() throws {
        let owned = try tempFolder()
        let (copy, _) = try makeCopy(in: owned)
        let note = copy.deletingLastPathComponent().appendingPathComponent("notes.txt"); try Data("x".utf8).write(to: note)
        XCTAssertTrue(MediaStorage.deleteImportedCopy(path: copy.path, folder: owned))
        XCTAssertFalse(exists(copy)); XCTAssertTrue(exists(note), "only what the app made is deleted")
    }

    // MARK: through the model

    func testRemovingAClipAsksTheEngineThenDeletesTheCopy() async throws {
        let owned = try tempFolder(); let (copy, thumb) = try makeCopy(in: owned)
        let fake = FakeStudio([state(clips: [clipJSON(path: copy.path)]), state()])
        let model = StudioModel(transport: fake)
        await model.refresh()
        let clip = try XCTUnwrap(model.state.clips.first)
        let removed = await model.removeMedia(clip, ownedFolder: owned)
        XCTAssertTrue(removed); XCTAssertNil(model.message)
        let sent = try XCTUnwrap(fake.requests.last)
        XCTAssertTrue(sent.contains("\"media_remove\""), sent); XCTAssertTrue(sent.contains("\"intro\""), sent)
        XCTAssertFalse(exists(copy)); XCTAssertFalse(exists(thumb))
    }

    func testAClipThatIsBlockedSendsNothingAndKeepsTheCopy() async throws {
        let owned = try tempFolder(); let (copy, _) = try makeCopy(in: owned)
        for code in MediaRemovalBlock.allCases {
            let fake = FakeStudio([state(clips: [clipJSON(path: copy.path, blocked: code.rawValue)])])
            let model = StudioModel(transport: fake)
            await model.refresh()
            let sentBefore = fake.requests.count
            let removed = await model.removeMedia(try XCTUnwrap(model.state.clips.first), ownedFolder: owned)
            XCTAssertFalse(removed, code.rawValue)
            XCTAssertEqual(fake.requests.count, sentBefore, "nothing is asked of the engine: \(code.rawValue)")
            XCTAssertEqual(model.message, code.message(name: "Intro")); XCTAssertEqual(model.messageKind, .hint)
            XCTAssertTrue(exists(copy), "the copy stays while the video cannot be removed")
        }
    }

    func testWhenTheEngineRefusesTheCopyStays() async throws {
        let owned = try tempFolder(); let (copy, _) = try makeCopy(in: owned)
        let refusal = #"{"ok":false,"error":"'Intro' is on air, or in a scene that is: take another scene first"}"#
        let model = StudioModel(transport: FakeStudio([state(clips: [clipJSON(path: copy.path)]), refusal]))
        await model.refresh()
        let removed = await model.removeMedia(try XCTUnwrap(model.state.clips.first), ownedFolder: owned)
        XCTAssertFalse(removed); XCTAssertNotNil(model.message)
        XCTAssertTrue(exists(copy), "a refusal removes nothing from disk")
    }

    func testTheCopyStaysIfTheStateStillHasTheVideo() async throws {
        // an engine that says ok but still lists the clip (it did not remove it) must not cost the person their copy
        let owned = try tempFolder(); let (copy, _) = try makeCopy(in: owned)
        let still = state(clips: [clipJSON(path: copy.path)])
        let model = StudioModel(transport: FakeStudio([still, still]))
        await model.refresh()
        let removed = await model.removeMedia(try XCTUnwrap(model.state.clips.first), ownedFolder: owned)
        XCTAssertFalse(removed); XCTAssertTrue(exists(copy))
    }

    func testAPoolFileNoClipPlaysCanGoAndTheLastItemLeavesAnEmptyPool() async throws {
        let owned = try tempFolder(); let (copy, _) = try makeCopy(in: owned, name: "Spare.mp4")
        let fake = FakeStudio([state(pool: [poolJSON(path: copy.path)]), state()])
        let model = StudioModel(transport: fake)
        await model.refresh()
        let item = try XCTUnwrap(model.state.mediaPool.first)
        let removed = await model.removeMedia(item, ownedFolder: owned)
        XCTAssertTrue(removed); XCTAssertTrue(model.state.mediaPool.isEmpty); XCTAssertTrue(model.state.clips.isEmpty)
        XCTAssertFalse(exists(copy))
        XCTAssertTrue(fake.requests.last?.contains("\"spare\"") ?? false)
    }

    func testWhereTheAppDoesNotCopyNoFileIsTouched() async throws {
        // the Mac plays the file where it is: removing the video only takes it out of the project
        let base = try tempFolder(); let file = base.appendingPathComponent("Intro.mp4"); try Data("x".utf8).write(to: file)
        let model = StudioModel(transport: FakeStudio([state(clips: [clipJSON(path: file.path)]), state()]))
        await model.refresh()
        let removed = await model.removeMedia(try XCTUnwrap(model.state.clips.first), ownedFolder: nil)
        XCTAssertTrue(removed); XCTAssertTrue(exists(file), "the person's file is left where it is")
    }

    func testAClipWithNoPoolFileIsRemovedByItsOwnId() async throws {
        let owned = try tempFolder()
        let fake = FakeStudio([state(clips: [clipJSON(id: "loose", media: nil, path: "/m/x.mp4")]), state()])
        let model = StudioModel(transport: fake)
        await model.refresh()
        let removed = await model.removeMedia(try XCTUnwrap(model.state.clips.first), ownedFolder: owned)
        XCTAssertTrue(removed)
        XCTAssertTrue(fake.requests.last?.contains("\"loose\"") ?? false)
    }
}
