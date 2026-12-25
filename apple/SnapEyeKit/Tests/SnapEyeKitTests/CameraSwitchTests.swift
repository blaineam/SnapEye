import XCTest
@testable import SnapEyeKit

/// A camera that is on can always be switched off, and the switch follows the engine. A scripted engine answers.
@MainActor
final class CameraSwitchTests: XCTestCase {
    /// An engine state that has these sources (each with a scene of its own), `program` and `preview` being scene ids.
    func state(sources: [String], program: String? = nil, preview: String? = nil) -> String {
        let items = sources.flatMap { id in
            [#"{"id":"\#(id)","kind":"scene","name":"\#(id)"}"#, #"{"id":"\#(id)","kind":"source_orient","name":"\#(id)"}"#]
        }.joined(separator: ",")
        let p = program.map { #""program":"\#($0)""# } ?? #""program":null"#
        let v = preview.map { #""preview":"\#($0)""# } ?? #""preview":null"#
        return #"{"ok":true,"state":{"title":"","status":"","live":false,"controls":[],"options":[],"items":[\#(items)],"preview":{\#(p),\#(v)}}}"#
    }
    func parsed(_ json: String) throws -> StudioState { try StudioClient(transport: FakeStudio([json])).state() }
    let refused = #"{"ok":false,"error":"source 'cam' is on air or in preview, or another scene uses it"}"#

    func testTheEnginesSourcesAndWhatSwitchingOnNeeds() throws {
        let s = try parsed(state(sources: ["cam", "cam-2"]))
        XCTAssertEqual(CameraSwitch.sourceIDs(in: s), ["cam", "cam-2"])
        XCTAssertFalse(CameraSwitch.needsSource("cam", in: s), "a source that stayed is used again, not added twice")
        XCTAssertTrue(CameraSwitch.needsSource("cam-3", in: s))
    }

    /// A source with no scene showing it (the phone's saved session had three) is asked for again, so the engine gives it its scene.
    func testASourceWithoutItsSceneIsAskedForAgain() throws {
        let s = try parsed(#"{"ok":true,"state":{"title":"","status":"","live":false,"controls":[],"options":[],"items":[{"id":"cam-back","kind":"source_orient","name":"Back"},{"id":"pause-card","kind":"scene","name":"Paused","hidden":true}],"preview":null}}"#)
        XCTAssertTrue(CameraSwitch.needsSource("cam-back", in: s))
    }

    func testWhatHoldsASourceIsSaidTruthfully() throws {
        XCTAssertEqual(CameraSwitch.reason(for: "cam", in: try parsed(state(sources: ["cam"], program: "cam"))), .onAir)
        XCTAssertEqual(CameraSwitch.reason(for: "cam", in: try parsed(state(sources: ["cam", "b"], program: "b", preview: "cam"))), .preview)
        XCTAssertEqual(CameraSwitch.reason(for: "cam", in: try parsed(state(sources: ["cam", "b"], program: "b"))), .shared)
        XCTAssertTrue(CameraSwitch.words("Front", .onAir).contains("Front") && CameraSwitch.words("Front", .onAir).contains("on air"))
        XCTAssertTrue(CameraSwitch.words("Front", .preview).contains("preview"))
        XCTAssertTrue(CameraSwitch.words("Front", .shared).contains("layout"))
    }

    /// The engine refuses (the camera's scene is on air): the answer is "stays", with the reason in words, read from the engine's
    /// state. A message left over from something else played no part.
    func testARefusalLeavesTheSourceAndSaysWhy() async throws {
        let on = state(sources: ["cam"], program: "cam")
        let model = StudioModel(transport: FakeStudio([#"{"ok":false,"error":"Pick a scene first."}"#, on, refused, on]))
        await model.press("take")                        // an unrelated refusal: its message is still there
        XCTAssertEqual(model.message, "Pick a scene first.")
        let outcome = await CameraSwitch.takeOut(sourceID: "cam", name: "Front", model: model)
        XCTAssertEqual(outcome, .stays(.onAir))
        XCTAssertEqual(model.message, CameraSwitch.words("Front", .onAir), "the person is told what still uses it, not the engine's raw refusal")
    }

    /// The scene was deleted (the engine took the source with it): there is nothing to ask the engine, and the answer is "gone".
    func testAfterTheSceneIsDeletedTheSourceIsGoneAndNothingIsPressed() async {
        let transport = FakeStudio([state(sources: [])])
        let model = StudioModel(transport: transport)
        let outcome = await CameraSwitch.takeOut(sourceID: "cam", name: "Front", model: model)
        XCTAssertEqual(outcome, .removed)
        XCTAssertEqual(transport.requests.count, 1, "only the state was read; no source_remove was sent for a source that is not there")
    }

    func testAnUnrelatedMessageDoesNotDecideTheAnswer() async throws {
        let model = StudioModel(transport: FakeStudio([#"{"ok":false,"error":"Pick a scene first."}"#, state(sources: ["cam"]), state(sources: []), state(sources: [])]))
        await model.press("take")
        let outcome = await CameraSwitch.takeOut(sourceID: "cam", name: "Front", model: model)
        XCTAssertEqual(outcome, .removed, "the source went; the old message does not make it stay")
    }

    func testACameraWhoseSourceIsMissingTwiceRunningIsReleased() {
        var w = CameraSwitch.SourceWatch()
        let running = ["a": "src-a", "b": "src-b"]
        XCTAssertEqual(w.check(running: running, sources: ["src-b"]), [], "one look is not enough: a project change has a gap")
        XCTAssertEqual(w.check(running: running, sources: ["src-b"]), ["a"])
        XCTAssertEqual(w.check(running: running, sources: ["src-b"]), ["a"])
        XCTAssertEqual(w.check(running: running, sources: ["src-a", "src-b"]), [])
        XCTAssertEqual(w.check(running: running, sources: ["src-b"]), [], "back in the engine in between: the count starts again")
    }
}
