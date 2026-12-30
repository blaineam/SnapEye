import XCTest
@testable import SnapEyeKit

/// Deleting a scene (its own titles and overlays go with it; its layout copies are the engine's, see the stages test): what the
/// question says and what is shown of a layout copy.
@MainActor
final class StudioSceneRemovalTests: XCTestCase {
    typealias Layout = (id: String, name: String, tiles: String)
    static let pip = StudioLayoutSetupTests.pipBR

    /// A state with scenes `wide` (on air) and `talk` (picked next), `extra` more scenes, overlays `(id, scene or nil for every stage)`,
    /// layouts, and what layout each scene uses.
    static func state(extra: [String] = [], overlays: [(String, String?)] = [], layouts: [Layout] = [], uses: [(String, String)] = []) -> String {
        let scenes = ([("wide", true, false), ("talk", false, true)] + extra.map { ($0, false, false) })
            .map { #"{"kind":"scene","id":"\#($0.0)","name":"\#($0.0.capitalized)","program":\#($0.1),"preview":\#($0.2)}"# }
        let ov = overlays.map { o -> String in
            let own = o.1.map { #","global":false,"scene":"\#($0)""# } ?? #","global":true"#
            return #"{"kind":"overlay","id":"\#(o.0)","name":"Title \#(o.0)","on":false\#(own)}"#
        }
        let lay = layouts.map { #"{"kind":"layout","id":"\#($0.id)","name":"\#($0.name)","custom":true,"active":false,"tiles":\#($0.tiles)}"# }
        let use = uses.map { #"{"kind":"scene_layout","scene":"\#($0.0)","layout":"\#($0.1)","slots":{}}"# }
        let items = (scenes + ov + lay + use).joined(separator: ",")
        return #"{"ok":true,"state":{"title":"T","status":"","live":false,"controls":[],"options":[],"items":[\#(items)],"preview":{"program":"wide","preview":"talk"}}}"#
    }
    func state(_ json: String) throws -> StudioState { try StudioClient(transport: FakeStudio([json])).state() }
    func request(_ s: String) -> [String: Any] { try! JSONSerialization.jsonObject(with: Data(s.utf8)) as! [String: Any] }

    // MARK: the question
    func testTheQuestionSaysTheScenesOwnTitlesAndOverlaysGoWithIt() throws {
        let s = try state(Self.state(extra: ["intro"], overlays: [("a", "intro"), ("b", nil)]))
        let intro = try XCTUnwrap(s.scenes.first { $0.itemID == "intro" })
        XCTAssertEqual(StudioSceneRemoval.note(for: intro, in: s), tr("Its own titles and overlays are deleted with it."))
        XCTAssertEqual(StudioSceneRemoval.ownedTitles(of: "intro", in: s).map(\.id), ["a"], "the one shown on every stage is not the scene's")
    }
    func testASceneWithNoTitlesOfItsOwnSaysNothingOfThem() throws {
        let s = try state(Self.state(extra: ["intro"], overlays: [("b", nil), ("c", "wide")]))
        let intro = try XCTUnwrap(s.scenes.first { $0.itemID == "intro" })
        XCTAssertEqual(StudioSceneRemoval.note(for: intro, in: s), "")
    }
    func testTheNoteKeepsWhatIsPutOnAirInItsPlaceAndAddsTheTitles() throws {
        let s = try state(Self.state(overlays: [("a", "wide"), ("b", "talk")]))
        let wide = try XCTUnwrap(s.scenes.first { $0.itemID == "wide" }), talk = try XCTUnwrap(s.scenes.first { $0.itemID == "talk" })
        XCTAssertEqual(StudioSceneRemoval.note(for: wide, in: s), tr("It is on air. Studio puts another scene on air first.") + "\n" + tr("Its own titles and overlays are deleted with it."))
        XCTAssertEqual(StudioSceneRemoval.note(for: talk, in: s), tr("It is picked next. Studio picks another scene first.") + "\n" + tr("Its own titles and overlays are deleted with it."))
    }

    // MARK: a layout copy's name
    func testTheSceneIdInACopysNameIsNeverShown() throws {
        let s = try state(Self.state(extra: ["intro"]))
        let copy = StudioLayoutKind.pictureInPicture.customName(scene: "intro")
        XCTAssertEqual(StudioLayoutKind.shownName(copy, scenes: s.scenes), tr("Picture in picture") + " · Intro")
        XCTAssertFalse(StudioLayoutKind.shownName(copy, scenes: s.scenes).contains("intro"), "the key is not words")
        // the scene is gone: the kind alone, not the key
        let gone = StudioLayoutKind.sideBySide.customName(scene: "deleted-scene")
        XCTAssertEqual(StudioLayoutKind.shownName(gone, scenes: s.scenes), tr("Side by side"))
        // the older copy every scene shared, and layouts that are the person's own
        XCTAssertEqual(StudioLayoutKind.shownName(StudioLayoutKind.fourAcross.customName, scenes: s.scenes), tr("Four across"))
        XCTAssertEqual(StudioLayoutKind.shownName("My own", scenes: s.scenes), "My own")
    }
    func testARundownStepListsACopyByTheScenesName() throws {
        let copy = StudioLayoutKind.pictureInPicture.customName(scene: "talk")
        let s = try state(Self.state(layouts: [("custom-1", copy, Self.pip), ("custom-2", "My own", Self.pip)]))
        let names = s.stepLayouts.map(\.name)
        XCTAssertTrue(names.contains(tr("Picture in picture") + " · Talk"), "\(names)")
        XCTAssertTrue(names.contains("My own"))
        XCTAssertFalse(names.contains { $0.contains("(set up)") || $0.contains("talk") }, "\(names)")
    }
}
