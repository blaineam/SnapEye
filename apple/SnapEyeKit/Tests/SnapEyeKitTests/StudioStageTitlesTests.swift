import XCTest
@testable import SnapEyeKit

/// Titles and overlays belong to the stage (scene) they were added on, unless they show on every stage. The engine decides what is on
/// the picture (crates/studio-integration/tests/stages.rs); these are the app's side: what the Titles panel lists, how a row reads the
/// engine's answer, the "Show on every stage" switch and what a copy keeps. A state from before stages owned titles has neither key,
/// and every title in it is on every stage, as it always was.
@MainActor
final class StudioStageTitlesTests: XCTestCase {
    /// Program scene `program`; overlays given as (id, kind, scene or nil for every stage, written with the new keys or the old shape).
    static func state(program: String, _ overlays: [(String, String, String?, Bool)], legacy: Bool = false) -> String {
        let scenes = #"{"kind":"scene","id":"cam1","name":"Camera one","program":\#(program == "cam1"),"preview":false},{"kind":"scene","id":"cam2","name":"Camera two","program":\#(program == "cam2"),"preview":false}"#
        let items = overlays.map { o -> String in
            let stage = legacy ? "" : #","scene":\#(o.2.map { "\"" + $0 + "\"" } ?? "null"),"global":\#(o.2 == nil)"#
            return #"{"kind":"overlay","id":"\#(o.0)","name":"\#(o.0)","overlay_kind":"\#(o.1)","on":\#(o.3)\#(stage)}"#
        }
        return #"{"ok":true,"state":{"title":"T","status":"","live":false,"controls":[],"options":[],"items":[\#(scenes),\#(items.joined(separator: ","))],"preview":{"program":"\#(program)"}}}"#
    }
    func read(_ json: String) throws -> StudioState { try StudioClient(transport: FakeStudio([json])).state() }

    static let mixed: [(String, String, String?, Bool)] = [("name-a", "design", "cam1", true), ("name-b", "design", "cam2", false), ("clock", "countdown", nil, false)]

    func testTheListHoldsTheStageOnAirAndTheGlobalOnes() throws {
        let a = try read(Self.state(program: "cam1", Self.mixed))
        XCTAssertEqual(StudioTitleRow.rows(a).map(\.id), ["name-a", "clock"])
        XCTAssertEqual(StudioTitleRow.elsewhere(a), 1)
        let b = try read(Self.state(program: "cam2", Self.mixed))
        XCTAssertEqual(StudioTitleRow.rows(b).map(\.id), ["name-b", "clock"])
        XCTAssertEqual(StudioTitleRow.allRows(b).count, 3, "every title is still known, whatever stage is on air")
    }
    func testRowsSayWhereTheyBelong() throws {
        let s = try read(Self.state(program: "cam1", Self.mixed))
        let rows = StudioTitleRow.allRows(s)
        XCTAssertEqual(rows.map(\.scene), ["cam1", "cam2", nil])
        XCTAssertEqual(rows.map(\.isGlobal), [false, false, true])
        XCTAssertEqual(rows[1].stageLabel(s), "Camera two", "the stage's name, not its id")
        XCTAssertEqual(rows[2].stageLabel(s), "Every stage")
    }
    func testNothingOnAirListsOnlyTheGlobalOnes() throws {
        XCTAssertEqual(StudioTitleRow.rows(try read(Self.state(program: "none", Self.mixed))).map(\.id), ["clock"])
    }
    /// Older projects and older engines: no `scene` and no `global`. Every title stays on every stage, so nothing disappears.
    func testATitleFromBeforeStagesOwnedTitlesIsOnEveryStage() throws {
        let s = try read(Self.state(program: "cam2", Self.mixed, legacy: true))
        XCTAssertEqual(StudioTitleRow.rows(s).map(\.id), ["name-a", "name-b", "clock"])
        XCTAssertTrue(StudioTitleRow.allRows(s).allSatisfy(\.isGlobal))
        XCTAssertEqual(StudioTitleRow.elsewhere(s), 0)
    }
    func testTheSwitchIsDrawnAtOnceAndSentAsGlobal() async throws {
        let json = Self.state(program: "cam1", Self.mixed)
        let t = FakeStudio([json, json, json])
        let model = StudioModel(transport: t)
        await model.refresh()
        let session = TitleEditSession(model: model, overlayID: "name-a")
        XCTAssertEqual(session.item?.raw["global"]?.bool, false)
        session.edit(["global": true], .now)
        XCTAssertEqual(session.draft?.raw["global"]?.bool, true, "the editor shows it before the engine answers")
        XCTAssertEqual(session.draft?.raw["scene"], .null)
        await session.flush()
        let sent = t.requests.compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
            .filter { $0["id"] as? String == "design_edit" }.compactMap { $0["arg"] as? [String: Any] }
        XCTAssertEqual(sent.count, 1)
        XCTAssertEqual(sent.first?["global"] as? Bool, true); XCTAssertEqual(sent.first?["id"] as? String, "name-a")
    }
    func testACopyKeepsTheStageOfTheOneItCameFrom() async throws {
        let json = Self.state(program: "cam1", Self.mixed)
        for (id, scene) in [("name-a", "cam1"), ("clock", nil as String?)] {
            let t = FakeStudio([json, json, json, json, json])
            let model = StudioModel(transport: t)
            await model.refresh()
            let row = try XCTUnwrap(StudioTitleRow.allRows(model.state).first { $0.id == id })
            await TitlesPanel.duplicate(row, model: model, open: { _ in })
            let add = t.requests.compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
                .first { $0["id"] as? String == "design_add" }?["arg"] as? [String: Any]
            XCTAssertEqual(add?["scene"] as? String, scene, id)
            XCTAssertEqual(add?["global"] as? Bool, scene == nil ? true : nil, id)
        }
    }
}
