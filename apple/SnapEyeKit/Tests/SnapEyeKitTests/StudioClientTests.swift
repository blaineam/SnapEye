import XCTest
@testable import SnapEyeKit

/// A scripted engine: replies in the shape the real one uses (captured from `studio-host-ffi`).
final class FakeStudio: StudioTransport, @unchecked Sendable {
    var requests: [String] = []
    var replies: [String]
    init(_ replies: [String]) { self.replies = replies }
    func send(_ request: String) -> String? { requests.append(request); return replies.isEmpty ? nil : replies.removeFirst() }
}

let sampleState = """
{"ok":true,"state":{"title":"My show","status":"Program: Wide","live":false,
"controls":[{"id":"take","label":"Take","active":false,"disabled":false,"primary":true},
{"id":"record","label":"Record","active":true,"disabled":false,"primary":false},
{"id":"title:lower-third","label":"Lower third","active":false,"disabled":false,"primary":false}],
"options":[{"id":"transition","label":"Transition","type":"select","value":"fade","choices":[["cut","Cut"],["fade","Fade"]]},
{"id":"gain:mic1","label":"Camera mic level (dB)","type":"range","value":-3.5,"min":-60,"max":12}],
"items":[{"id":"wide","kind":"scene","name":"Wide","preview":false,"program":true},
{"id":"closeup","kind":"scene","name":"Close-up","preview":true,"program":false},
{"id":"mic1","kind":"channel","name":"Camera mic","mute":true,"peak_db":-12.5,"hold_db":-6},
{"kind":"cleanup","channel":"mic1","bypass":false,"features":{"noise":{"on":true,"strength":0.5,"working":0.2}}},
{"kind":"follow","canInstall":true,"hasModel":false,"error":"","install":{"phase":"idle","done":0,"total":0}}],
"preview":{"program":"wide","preview":"closeup"}}}
"""

@MainActor
final class StudioClientTests: XCTestCase {
    func testStateIsReadIntoTypedParts() throws {
        let c = StudioClient(transport: FakeStudio([sampleState]))
        let s = try c.state()
        XCTAssertEqual(s.title, "My show"); XCTAssertEqual(s.status, "Program: Wide")
        XCTAssertEqual(s.scenes.map(\.name), ["Wide", "Close-up"])
        XCTAssertTrue(s.scenes[0].program); XCTAssertTrue(s.scenes[1].preview)
        XCTAssertEqual(s.programScene, "wide"); XCTAssertEqual(s.previewScene, "closeup")
        XCTAssertTrue(s.recording); XCTAssertEqual(s.titleControls.map(\.id), ["title:lower-third"])
        XCTAssertEqual(s.option("gain:mic1")?.number, -3.5)
        XCTAssertEqual(s.option("transition")?.choices?.last, ["fade", "Fade"])
        let ch = try XCTUnwrap(s.channels.first)
        XCTAssertTrue(ch.mute); XCTAssertEqual(ch.peakDB, -12.5)
        XCTAssertEqual(s.cleanup(for: "mic1")?.raw["features"]?["noise"]?["on"]?.bool, true)
        XCTAssertEqual(s.follow?.raw["install"]?["phase"]?.string, "idle")
    }
    func testRequestsAreTheDocumentedShapes() throws {
        let t = FakeStudio([sampleState, sampleState, sampleState])
        let c = StudioClient(transport: t)
        _ = try c.press("take"); _ = try c.press("cleanup_feature", arg: ["id": "mic1", "feature": "noise"]); _ = try c.set(option: "duration_ms", value: 800)
        func obj(_ s: String) -> [String: Any] { try! JSONSerialization.jsonObject(with: Data(s.utf8)) as! [String: Any] }
        XCTAssertEqual(obj(t.requests[0])["op"] as? String, "press"); XCTAssertEqual(obj(t.requests[0])["id"] as? String, "take")
        XCTAssertEqual((obj(t.requests[1])["arg"] as? [String: String])?["feature"], "noise")
        XCTAssertEqual(obj(t.requests[2])["op"] as? String, "set_option"); XCTAssertEqual(obj(t.requests[2])["value"] as? Int, 800)
    }
    func testRefusalsAndSilenceBecomeReadableErrors() {
        XCTAssertThrowsError(try StudioClient(transport: FakeStudio([#"{"ok":false,"error":"Pick a scene first."}"#])).state()) {
            XCTAssertEqual($0.localizedDescription, "Pick a scene first.") }
        XCTAssertThrowsError(try StudioClient(transport: FakeStudio([])).state())
        XCTAssertThrowsError(try StudioClient(transport: FakeStudio(["nonsense"])).state())
    }
    func testModelKeepsTheLastGoodStateOnRefusal() async {
        let m = StudioModel(transport: FakeStudio([sampleState, #"{"ok":false,"error":"Cannot do that."}"#]))
        await m.refresh()
        XCTAssertEqual(m.state.title, "My show"); XCTAssertNil(m.message); XCTAssertTrue(m.connected)
        await m.press("take")
        XCTAssertEqual(m.state.title, "My show"); XCTAssertEqual(m.message, "Cannot do that.")
    }
}

@MainActor
final class SpokenWordsTests: XCTestCase {
    func testWordsGoToTheEngineAsFollowWords() async throws {
        let t = FakeStudio([sampleState])
        let m = StudioModel(transport: t)
        await m.hear([SpokenWord(text: "grace", startMs: 100, endMs: 400, confidence: 0.8, final: false)])
        let r = try JSONSerialization.jsonObject(with: Data(t.requests[0].utf8)) as! [String: Any]
        XCTAssertEqual(r["id"] as? String, "follow_words")
        let w = ((r["arg"] as! [String: Any])["words"] as! [[String: Any]])[0]
        XCTAssertEqual(w["text"] as? String, "grace"); XCTAssertEqual(w["start_ms"] as? Int, 100)
        XCTAssertEqual(w["final"] as? Bool, false)
    }
    func testNothingIsSentForNoWordsAndExternalSpeechIsAnnounced() async throws {
        let t = FakeStudio([sampleState])
        let m = StudioModel(transport: t)
        await m.hear([]); XCTAssertTrue(t.requests.isEmpty)
        await m.useExternalSpeech()
        let r = try JSONSerialization.jsonObject(with: Data(t.requests[0].utf8)) as! [String: Any]
        XCTAssertEqual(r["id"] as? String, "follow_external_speech")
        XCTAssertEqual((r["arg"] as? [String: Bool])?["on"], true)
    }
}

@MainActor
final class RefusalVisibilityTests: XCTestCase {
    func testARefusalSurvivesTheNextPollAndClearsOnTheNextAction() async {
        let m = StudioModel(transport: FakeStudio([sampleState, #"{"ok":false,"error":"No encoder."}"#, sampleState, sampleState]))
        await m.refresh()
        await m.press("record"); XCTAssertEqual(m.message, "No encoder.")
        await m.refresh(); XCTAssertEqual(m.message, "No encoder.", "a poll must not hide it")
        await m.press("cut"); XCTAssertNil(m.message)
    }
}

@MainActor
final class RecordingPhaseTests: XCTestCase {
    private func state(_ phase: String?, active: Bool) throws -> StudioState {
        let item = phase.map { #",{"kind":"recording","id":"recording","phase":"\#($0)"}"# } ?? ""
        let json = #"{"ok":true,"state":{"title":"","status":"","live":false,"controls":[{"id":"record","label":"Record","active":\#(active),"disabled":false,"primary":false}],"options":[],"items":[{"kind":"scene","id":"a","name":"A"}\#(item)],"preview":null}}"#
        return try StudioClient(transport: FakeStudio([json])).state()
    }
    func testPhaseComesFromTheRecordingItem() throws {
        XCTAssertEqual(try state("idle", active: false).recordingPhase, "idle")
        let p = try state("preparing", active: true)
        XCTAssertEqual(p.recordingPhase, "preparing"); XCTAssertTrue(p.preparingRecording); XCTAssertFalse(p.recording)
        XCTAssertTrue(try state("recording", active: true).recording)
    }
    func testOlderEnginesFallBackToTheRecordControl() throws {
        XCTAssertTrue(try state(nil, active: true).recording)
        XCTAssertEqual(try state(nil, active: false).recordingPhase, "idle")
    }
}
