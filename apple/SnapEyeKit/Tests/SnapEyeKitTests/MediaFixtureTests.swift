import XCTest
@testable import SnapEyeKit

/// The views' model read from a dump of the REAL engine (crates/studio-host-ffi test `the_media_state_fixture_is_what_the_engine_sends`),
/// so a rename in the engine fails here and not in front of the owner.
final class MediaFixtureTests: XCTestCase {
    func state() throws -> StudioState {
        let url = try XCTUnwrap(Bundle.module.url(forResource: "Fixtures/studio-media-state", withExtension: "json"))
        let items = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        let body: [String: Any] = ["title": "", "status": "", "live": false, "controls": [], "options": [], "items": items, "preview": NSNull()]
        return try JSONDecoder().decode(StudioState.self, from: JSONSerialization.data(withJSONObject: body))
    }

    func testTheRealEnginesClipItemIsReadWithItsPositionLengthAndFlags() throws {
        let clip = try XCTUnwrap(try state().engineClips.first, "a clip (kind \"clip\")")
        XCTAssertEqual(clip.id, "Intro"); XCTAssertEqual(clip.state, "paused")
        XCTAssertEqual(clip.positionUs, 1_500_000); XCTAssertEqual(clip.durationUs, 3_000_000)
        XCTAssertEqual(clip.progress, 0.5, accuracy: 0.001)
        XCTAssertTrue(clip.audio); XCTAssertFalse(clip.loop); XCTAssertTrue(clip.playOnTake)
        XCTAssertEqual(clip.sceneId, "Intro")
        XCTAssertFalse(clip.playing)
    }

    func testThePoolFileThatHasNoClipIsListedAndTheClipsFileIsInUse() throws {
        let files = try state().poolFiles
        let loose = try XCTUnwrap(files.first { $0.id == "Loose" })
        XCTAssertEqual(loose.durationUs, 5_000_000); XCTAssertFalse(loose.hasAudio); XCTAssertEqual(loose.width, 640)
        XCTAssertNil(loose.thumbnail, "no thumbnail was given")
        XCTAssertEqual(try state().engineClips.count, 1)
    }

    func testAThumbnailDataURLDecodesAndAFilePathToo() throws {
        // A 1x1 PNG as a data URL, and as a file.
        let png = Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")!
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("t-\(UUID().uuidString).png")
        try png.write(to: url); defer { try? FileManager.default.removeItem(at: url) }
        XCTAssertNotNil(StudioView.thumbnailImage("data:image/png;base64," + png.base64EncodedString()))
        XCTAssertNotNil(StudioView.thumbnailImage(url.path))
        XCTAssertNil(StudioView.thumbnailImage("/no/such/file.png"))
    }

    func testTheBrandMarkIsReadFromTheRealEnginesState() throws {
        let s = try state()
        let m = try XCTUnwrap(s.bugMarks.first, "a mark (kind \"bug\")")
        XCTAssertEqual(m.id, "bug"); XCTAssertEqual(m.anchor, "top_right"); XCTAssertEqual(m.imageName, "logo.png")
        XCTAssertEqual(m.sizePct, 12, accuracy: 0.01); XCTAssertEqual(m.marginPct, 3, accuracy: 0.01); XCTAssertEqual(m.opacity, 0.8, accuracy: 0.01)
        XCTAssertEqual(m.fadeInMs, 400); XCTAssertEqual(m.fadeOutMs, 600)
        XCTAssertEqual(m.outputs["recording"], false); XCTAssertEqual(m.outputs["stream"], true)
        XCTAssertTrue(m.enabled); XCTAssertFalse(m.visible, "up but not yet faded in at the instant of the dump")
        XCTAssertEqual(Set(BugMark.outputNames.map(\.id)), Set(m.outputs.keys), "the card offers every output the engine has")
        XCTAssertEqual(Set(BugMark.anchors.map(\.id)).count, 6)
    }
}
