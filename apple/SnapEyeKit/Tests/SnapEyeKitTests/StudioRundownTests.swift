import XCTest
import SwiftUI
@testable import SnapEyeKit

/// design/STUDIO-RUNDOWN.md: what a step says it will do, how one is made from what is on air, the examples, an edit that keeps
/// what it does not own, and the rules of running. No window and no engine: a state is written out as the engine sends it.
private func state(items: [[String: Any]] = [], program: String? = "host", controls: [[String: Any]] = []) -> StudioState {
    var preview: [String: Any] = [:]
    if let program { preview["program"] = program }
    let o: [String: Any] = ["title": "Show", "status": "", "live": false, "controls": controls, "options": [[String: Any]](), "items": items, "preview": preview]
    return try! JSONDecoder().decode(StudioState.self, from: JSONSerialization.data(withJSONObject: o))
}
private func json(_ o: Any) -> JSONValue { try! JSONDecoder().decode(JSONValue.self, from: JSONSerialization.data(withJSONObject: o)) }
private func step(_ actions: [[String: Any]], timer: Int64? = nil, name: String = "Welcome", id: String = "c1", index: Int = 0, current: Bool = false, next: Bool = false) -> RundownStep {
    RundownStep(id: id, index: index, name: name, actions: actions.map(json), timerUs: timer, current: current, next: next)
}

/// A project with two scenes, a custom layout, two titles, a clip that has its own scene, and a brand mark.
private let project: [[String: Any]] = [
    ["kind": "scene", "id": "host", "name": "Host", "program": true], ["kind": "scene", "id": "guest", "name": "Guest"],
    ["kind": "layout", "id": "side-by-side", "name": "side-by-side"], ["kind": "layout", "id": "mine", "name": "Three up", "custom": true],
    ["kind": "overlay", "id": "strap", "name": "Name strap", "on": true], ["kind": "overlay", "id": "ticker", "name": "Ticker", "on": false],
    ["kind": "clip", "id": "bumper", "name": "Product video", "state": "idle", "sceneId": "bumper-scene"],
    ["kind": "bug", "id": "bug", "image": "/logo.png"],
]

final class StepSummaryTests: XCTestCase {
    private func words(_ actions: [[String: Any]], timer: Int64? = nil, last: Bool = false, in s: StudioState? = nil) -> [String] {
        StepSummary.parts(step(actions, timer: timer), in: s ?? state(items: project), last: last).map(\.text)
    }

    func testEveryKindOfActionIsSaidInItsOwnWords() {
        XCTAssertEqual(words([["type": "scene", "scene": "host"]]), ["Host"])
        XCTAssertEqual(words([["type": "layout", "layout": "side-by-side"]]), ["Layout: Side by side"], "a built-in layout by its shown name")
        XCTAssertEqual(words([["type": "layout", "layout": "mine"]]), ["Layout: Three up"], "the project's own by its name")
        XCTAssertEqual(words([["type": "overlay", "overlay": "strap", "on": true]]), ["Shows Name strap"])
        XCTAssertEqual(words([["type": "overlay", "overlay": "strap", "on": true], ["type": "overlay", "overlay": "ticker", "on": true]]), ["Shows Name strap and Ticker"])
        XCTAssertEqual(words([["type": "overlay", "overlay": "strap", "on": true], ["type": "overlay", "overlay": "ticker", "on": false]]), ["Shows Name strap", "Hides the other titles"])
        XCTAssertEqual(words([["type": "overlay", "overlay": "strap", "on": false]]), ["Hides titles"])
        XCTAssertEqual(words([["type": "hide_title"]]), ["Hides titles"])
        XCTAssertEqual(words([["type": "title", "template": "lower-third", "values": [String: String]()]],
                             in: state(items: project, controls: [["id": "title:lower-third", "label": "Lower third", "active": false, "primary": false, "disabled": false]])), ["Shows Lower third"])
        for (op, said) in [("play", "Plays"), ("pause", "Pauses"), ("stop", "Stops"), ("restart", "Restarts")] {
            XCTAssertEqual(words([["type": "media", "clip": "bumper", "command": ["type": op]]]), ["\(said) Product video"])
        }
        XCTAssertEqual(words([["type": "bug", "on": true]]), ["Shows the brand mark"])
        XCTAssertEqual(words([["type": "bug", "on": false]]), ["Hides the brand mark"])
        XCTAssertEqual(words([], timer: 10_000_000), ["Goes on after 10 s"])
        XCTAssertEqual(words([["type": "standby"]]), ["Standby card"])
        XCTAssertEqual(words([["type": "resume"]]), ["Back from standby"])
        XCTAssertEqual(words([["type": "record", "on": true]]), ["Starts recording"])
        XCTAssertEqual(words([["type": "record", "on": false]]), ["Stops recording"])
        XCTAssertEqual(words([["type": "music", "source": "bed", "on": true]]), ["Starts music"])
        XCTAssertEqual(words([["type": "music", "source": "bed", "on": false]]), ["Stops music"])
        XCTAssertEqual(words([["type": "slides", "action": ["type": "next"]]]), ["Moves the slides"])
        XCTAssertEqual(words([["type": "host", "target": "camera", "action": ["preset": 2]]]), ["Sends a command"])
        XCTAssertEqual(words([["type": "note", "text": "Smile"]]), ["Smile"])
    }

    func testTheOrderIsFixedAndTheSentenceIsTheWholeLine() {
        let s = step([["type": "bug", "on": true], ["type": "media", "clip": "bumper", "command": ["type": "play"]], ["type": "overlay", "overlay": "strap", "on": true],
                      ["type": "layout", "layout": "side-by-side"], ["type": "note", "text": "Smile"], ["type": "scene", "scene": "host"]], timer: 8_000_000)
        XCTAssertEqual(StepSummary.sentence(s, in: state(items: project)),
                       "Host · Layout: Side by side · Shows Name strap · Plays Product video · Shows the brand mark · Goes on after 8 s · Smile")
    }

    func testAnEmptyStepSaysSoAndAsksToBeFilled() {
        let parts = StepSummary.parts(step([]), in: state(items: project))
        XCTAssertEqual(parts.map(\.text), ["Empty. Nothing happens yet."])
        XCTAssertTrue(parts[0].empty)
        XCTAssertTrue(StepSummary.doesNothing(step([]), in: state(items: project)))
        XCTAssertFalse(StepSummary.parts(step([["type": "scene", "scene": "host"]]), in: state(items: project))[0].empty)
    }

    func testANameThatNoLongerExistsIsNotDrawn() {
        XCTAssertEqual(words([["type": "scene", "scene": "gone"], ["type": "overlay", "overlay": "gone", "on": true], ["type": "media", "clip": "gone", "command": ["type": "play"]],
                              ["type": "bug", "on": true]]), ["Shows the brand mark"])
        XCTAssertEqual(words([["type": "scene", "scene": "gone"]]), ["Empty. Nothing happens yet."])
    }

    /// The row, the Next button's style and the line under Next use one test, so they cannot disagree.
    func testEmptyIsOneTestForTheRowTheButtonAndTheLine() {
        let s = state(items: project)
        for actions in [[["type": "scene", "scene": "gone"]], [["type": "note", "text": "  "]], [["type": "media", "clip": "gone", "command": ["type": "play"]]]] as [[[String: Any]]] {
            let st = step(actions, next: true)
            XCTAssertFalse(st.actions.isEmpty)
            XCTAssertTrue(StepSummary.doesNothing(st, in: s), "\(actions): the row says empty")
            XCTAssertEqual(RundownRun.help(next: st, nextInUs: nil, previewFirst: false, nextDoesNothing: StepSummary.doesNothing(st, in: s)), .emptyStep)
        }
        let seek = step([["type": "media", "clip": "bumper", "command": ["type": "seek", "position_us": 5]]], next: true)
        XCTAssertFalse(StepSummary.doesNothing(seek, in: s), "a seek is something")
        XCTAssertEqual(StepSummary.parts(seek, in: s).map(\.text), ["Adjusts Product video"])
    }

    /// A step called like its scene does not say the name twice.
    func testAStepNamedLikeItsSceneDoesNotRepeatTheName() {
        let s = state(items: project)
        XCTAssertEqual(StepSummary.parts(step([["type": "scene", "scene": "host"]], name: "Host"), in: s).map(\.text), ["Puts this scene on air"])
        XCTAssertEqual(StepSummary.parts(step([["type": "scene", "scene": "host"]], name: "Welcome"), in: s).map(\.text), ["Host"])
    }

    /// A title that is shown and others that are hidden: both are said.
    func testShowingOneTitleAndHidingTheOthersSaysBoth() {
        XCTAssertEqual(words([["type": "overlay", "overlay": "strap", "on": true], ["type": "overlay", "overlay": "ticker", "on": false]]), ["Shows Name strap", "Hides the other titles"])
        XCTAssertEqual(words([["type": "overlay", "overlay": "strap", "on": true]]), ["Shows Name strap"])
    }

    /// The engine never moves on from the last step by itself, so its time is not promised.
    func testTheLastStepDoesNotSayItGoesOn() {
        XCTAssertEqual(words([["type": "scene", "scene": "host"]], timer: 5_000_000, last: true), ["Host"])
        XCTAssertEqual(words([["type": "scene", "scene": "host"]], timer: 5_000_000, last: false), ["Host", "Goes on after 5 s"])
    }

    /// The editor's "Also does": what it shows but does not change, the older fixed titles included.
    func testWhatTheEditorDoesNotOwnIsListedAsKept() {
        let s = step([["type": "scene", "scene": "host"], ["type": "title", "template": "lt", "values": [String: String]()], ["type": "hide_title"],
                      ["type": "music", "source": "bed", "on": true], ["type": "host", "target": "camera", "action": [String: Any]()], ["type": "note", "text": "Smile"]])
        XCTAssertEqual(StepSummary.kept(s, in: state(items: project)).map(\.text), ["Shows lt", "Hides titles", "Starts music", "Sends a command", "Smile"])
        XCTAssertTrue(StepSummary.kept(step([["type": "scene", "scene": "host"], ["type": "overlay", "overlay": "strap", "on": true]]), in: state(items: project)).isEmpty)
    }
}

final class RundownCaptureTests: XCTestCase {
    func testAStepIsMadeFromWhatIsOnAir() {
        var items = project
        items.append(["kind": "scene_layout", "scene": "host", "layout": "side-by-side"])
        let c = RundownCapture.step(from: state(items: items))
        XCTAssertEqual(c.actions, [json(["type": "scene", "scene": "host"]), json(["type": "layout", "layout": "side-by-side"]),
                                   json(["type": "overlay", "overlay": "strap", "on": true]), json(["type": "overlay", "overlay": "ticker", "on": false])],
                       "the scene first, then its layout, then every title up or down; the brand mark is left alone")
        XCTAssertEqual(c.name, "Host, Name strap", "the scene, and the title that is up")
        XCTAssertFalse(c.actions.contains { $0["type"]?.string == "bug" })
    }

    func testTheLayoutTheEngineSaysIsOnAirWins() {
        let o: [String: Any] = ["title": "", "status": "", "live": false, "controls": [[String: Any]](), "options": [[String: Any]](), "items": project,
                                "preview": ["program": "host", "layout": ["scene": "host", "current": "pip-br"]]]
        let s = try! JSONDecoder().decode(StudioState.self, from: JSONSerialization.data(withJSONObject: o))
        XCTAssertEqual(RundownCapture.step(from: s).actions[1], json(["type": "layout", "layout": "pip-br"]))
    }

    func testAPlayingClipIsCapturedUnlessItIsTheScenesOwn() {
        var items = project.filter { $0["kind"] as? String != "overlay" && $0["kind"] as? String != "clip" }
        items.append(["kind": "clip", "id": "bumper", "name": "Product video", "state": "playing", "sceneId": "bumper-scene"])
        let c = RundownCapture.step(from: state(items: items))
        XCTAssertEqual(c.actions, [json(["type": "scene", "scene": "host"]), json(["type": "media", "clip": "bumper", "command": ["type": "play"]])])
        XCTAssertEqual(c.name, "Host", "no title is up")
        items[items.count - 1]["sceneId"] = "host"       // the clip IS the scene on air: taking the scene plays it
        XCTAssertEqual(RundownCapture.step(from: state(items: items)).actions, [json(["type": "scene", "scene": "host"])])
        items[items.count - 1] = ["kind": "clip", "id": "bumper", "name": "Product video", "state": "paused", "sceneId": "x"]
        XCTAssertEqual(RundownCapture.step(from: state(items: items)).actions.count, 1, "a clip that is not playing is not captured")
    }

    func testANameThatIsTakenGetsANumber() {
        var items = project.filter { $0["kind"] as? String != "overlay" }
        items.append(["kind": "cue", "id": "c1", "name": "Host", "index": 0])
        XCTAssertEqual(RundownCapture.step(from: state(items: items)).name, "Host 2")
        items.append(["kind": "cue", "id": "c2", "name": "Host 2", "index": 1])
        XCTAssertEqual(RundownCapture.step(from: state(items: items)).name, "Host 3")
        XCTAssertEqual(RundownCapture.free("Welcome copy", among: ["Welcome"]), "Welcome copy")
    }

    /// The engine never leaves a project without a scene, but a state that has not arrived yet has none: an empty, numbered step.
    func testWithNoSceneTheStepIsEmptyAndNumbered() {
        let c = RundownCapture.step(from: state(items: [["kind": "cue", "id": "c1", "name": "A", "index": 0]], program: nil))
        XCTAssertEqual(c.name, "Step 2"); XCTAssertTrue(c.actions.isEmpty)
    }
}

final class StepEditTests: XCTestCase {
    private let rich: [[String: Any]] = [
        ["type": "note", "text": "Smile"],
        ["type": "scene", "scene": "host", "transition": ["type": "fade", "duration_us": 500000]],
        ["type": "layout", "layout": "side-by-side"],
        ["type": "title", "template": "lt", "values": ["name": "Ann"]], ["type": "hide_title"],
        ["type": "overlay", "overlay": "strap", "on": true],
        ["type": "music", "source": "bed", "on": true],
        ["type": "host", "target": "camera", "action": ["preset": 2]],
    ]

    /// Every action the editor does not own survives a scene change, a titles change and a time change, in its place.
    func testASceneChangeKeepsTheTransitionThePlaceAndEverythingElse() {
        let a = rich.map(json)
        let out = StepEdit.settingScene("guest", in: a)
        XCTAssertEqual(out.count, a.count)
        XCTAssertEqual(out[1], json(["type": "scene", "scene": "guest", "transition": ["type": "fade", "duration_us": 500000]]), "same place, same transition")
        var rest = out; rest.remove(at: 1); var before = a; before.remove(at: 1)
        XCTAssertEqual(rest, before, "nothing else moved or changed")
    }

    func testANewSceneGoesFirstSoALayoutAppliesToIt() {
        let a = [json(["type": "layout", "layout": "side-by-side"]), json(["type": "note", "text": "x"])]
        XCTAssertEqual(StepEdit.settingScene("guest", in: a), [json(["type": "scene", "scene": "guest"])] + a)
        XCTAssertEqual(StepEdit.settingScene(nil, in: StepEdit.settingScene("guest", in: a)), a, "No change takes only the scene away")
        XCTAssertEqual(StepEdit.settingScene(nil, in: a), a)
    }

    func testTheTitlesSwitchOwnsOnlyTheTitlesOfTheLibrary() {
        let a = rich.map(json)
        XCTAssertEqual(StepEdit.titles(in: a), ["strap": true])
        let off = StepEdit.settingTitles(nil, in: a)
        XCTAssertNil(StepEdit.titles(in: off), "Titles stay as they are")
        XCTAssertEqual(off, a.filter { $0["type"]?.string != "overlay" }, "the older title, hide_title, music, the command and the note are all kept")
        let set = StepEdit.settingTitles([("strap", false), ("ticker", true)], in: a)
        XCTAssertEqual(StepEdit.titles(in: set), ["strap": false, "ticker": true])
        XCTAssertEqual(set.map { $0["type"]?.string }, ["note", "scene", "layout", "title", "hide_title", "overlay", "overlay", "music", "host"], "where the first one was")
        XCTAssertEqual(set.filter { $0["type"]?.string != "overlay" }, off)
    }

    func testTitlesSetForTheFirstTimeGoAfterTheSceneAndLayout() {
        let a = [json(["type": "scene", "scene": "host"]), json(["type": "layout", "layout": "side-by-side"]), json(["type": "note", "text": "x"])]
        XCTAssertEqual(StepEdit.settingTitles([("strap", true)], in: a).map { $0["type"]?.string }, ["scene", "layout", "overlay", "note"])
        XCTAssertEqual(StepEdit.settingTitles([("strap", true)], in: []).map { $0["type"]?.string }, ["overlay"])
        XCTAssertNil(StepEdit.titles(in: a))
    }

    /// The time is sent with the step's actions exactly as they were (`cue_set_actions` replaces the whole list).
    @MainActor func testATimeChangeSendsTheActionsBackUntouched() async throws {
        let t = FakeStudio([sampleState, sampleState])
        let m = StudioModel(transport: t)
        await m.setCueTimer("c1", actions: rich.map(json), seconds: 10)
        await m.setCueTimer("c1", actions: rich.map(json), seconds: nil)
        let on = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(t.requests[0].utf8)) as? [String: Any])
        XCTAssertEqual(on["id"] as? String, "cue_set_actions")
        let arg = try XCTUnwrap(on["arg"] as? [String: Any])
        XCTAssertEqual(json(arg["actions"] as Any), .array(rich.map(json)))
        XCTAssertEqual(arg["timer_us"] as? Int, 10_000_000)
        let off = try XCTUnwrap((JSONSerialization.jsonObject(with: Data(t.requests[1].utf8)) as? [String: Any])?["arg"] as? [String: Any])
        XCTAssertTrue(off["timer_us"] is NSNull, "switching it off takes the time away")
    }

    /// A phone that is a remote may not send a `host` action back, so for such a step the parts that rewrite the step are not offered.
    func testARemoteLeavesAStepThatSendsACommandToTheComputer() {
        let command = step(rich), plain = step([["type": "scene", "scene": "host"]])
        XCTAssertTrue(StepEdit.computerOnly(command, remote: true))
        XCTAssertFalse(StepEdit.computerOnly(command, remote: false), "on the computer itself everything is editable")
        XCTAssertFalse(StepEdit.computerOnly(plain, remote: true))
    }
}

final class RundownExampleTests: XCTestCase {
    func testThreeExamplesOfNamedSteps() {
        XCTAssertEqual(RundownExample.allCases.map(\.title), ["Interview", "Product demo", "Class"])
        XCTAssertEqual(RundownExample.interview.steps(hasClips: true), ["Opening", "Welcome", "Interview", "Clip", "Goodbye"])
        XCTAssertEqual(RundownExample.demo.steps(hasClips: true), ["Opening", "Welcome", "Demo", "Questions", "Goodbye"])
        XCTAssertEqual(RundownExample.classroom.steps(hasClips: true), ["Welcome", "Lesson", "Exercise", "Questions", "Goodbye"])
        XCTAssertEqual(RundownExample.allCases.map(\.slug), ["interview", "demo", "class"])
    }

    /// A step called "Clip" is not offered to a project that has no clip to play.
    func testWithoutAClipTheInterviewHasNoClipStep() {
        XCTAssertEqual(RundownExample.interview.steps(hasClips: false), ["Opening", "Welcome", "Interview", "Goodbye"])
        XCTAssertEqual(RundownExample.demo.steps(hasClips: false).count, 5); XCTAssertEqual(RundownExample.classroom.steps(hasClips: false).count, 5)
    }

    /// The steps are sent empty, and as one edit where the engine can take them together (one Undo for the example).
    @MainActor func testAnExampleIsOneEditOfEmptySteps() async throws {
        let t = FakeStudio([sampleState])
        let m = StudioModel(transport: t)
        await m.addCues(RundownExample.interview.steps(hasClips: true).map { ($0, [], nil) }, together: true)
        XCTAssertEqual(t.requests.count, 1)
        let r = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(t.requests[0].utf8)) as? [String: Any])
        XCTAssertEqual(r["id"] as? String, "cue_add_many")
        let cues = try XCTUnwrap((r["arg"] as? [String: Any])?["cues"] as? [[String: Any]])
        XCTAssertEqual(cues.map { $0["name"] as? String }, ["Opening", "Welcome", "Interview", "Clip", "Goodbye"])
        XCTAssertTrue(cues.allSatisfy { ($0["actions"] as? [Any])?.isEmpty == true }, "no actions: nothing guesses which scene is which")
    }

    /// An older engine has no batch: the steps go one by one.
    @MainActor func testAnOlderEngineGetsTheStepsOneByOne() async throws {
        let t = FakeStudio(Array(repeating: sampleState, count: 5))
        let m = StudioModel(transport: t)
        await m.addCues(RundownExample.demo.steps(hasClips: true).map { ($0, [], nil) }, together: false)
        XCTAssertEqual(t.requests.count, 5)
        XCTAssertTrue(t.requests.allSatisfy { $0.contains("\"cue_add\"") })
    }

    /// No word from a setting that is not everyone's, and "step" not "cue": every string of this lane, in every language's key.
    func testTheWordsOfThisLaneAreNeutralAndSayStep() throws {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { root.deleteLastPathComponent() }          // the repository
        let forbidden = try String(contentsOf: root.appendingPathComponent("design/forbidden-words.txt"), encoding: .utf8)
            .split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces).lowercased() }.filter { !$0.isEmpty && !$0.hasPrefix("#") }
        XCTAssertFalse(forbidden.isEmpty)
        let data = try Data(contentsOf: root.appendingPathComponent("apple/Localization/fragments/kit-studio-rundown.json"))
        let fragment = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: [String: Any]])
        XCTAssertGreaterThan(fragment.count, 60)
        let never = ["cue", "cues", "armed", "overlay", "bug", "timer", "auto-advance"]       // design/STUDIO-RUNDOWN.md, section 0
        for (key, values) in fragment {
            let texts = [key] + values.values.compactMap { $0 as? String }
            for text in texts {
                let low = text.lowercased()
                for w in forbidden { XCTAssertFalse(low.contains(w), "\"\(text)\" has the word \(w)") }
            }
            let words = Set(key.lowercased().split { !$0.isLetter && $0 != "-" }.map(String.init))
            for w in never { XCTAssertFalse(words.contains(w), "\"\(key)\" says \(w) to a person") }
        }
        let names = RundownExample.allCases.flatMap { $0.steps(hasClips: true) + [$0.title] }
        for n in names { for w in forbidden { XCTAssertFalse(n.lowercased().contains(w), n) } }
    }
}

final class RundownRunTests: XCTestCase {
    private let filled = step([["type": "scene", "scene": "host"]], name: "Interview", next: true)

    func testTheLineUnderNextSaysWhatNextWillDo() {
        XCTAssertEqual(RundownRun.help(next: filled, nextInUs: nil, previewFirst: false), .plain)
        XCTAssertEqual(RundownRun.help(next: filled, nextInUs: nil, previewFirst: true), .noWait, "Preview first: the stage has its own green Next, so say it does not wait for Take")
        XCTAssertEqual(RundownRun.help(next: step([], next: true), nextInUs: nil, previewFirst: false), .emptyStep, "the six words would be untrue of an empty step")
        XCTAssertEqual(RundownRun.help(next: step([], next: true), nextInUs: nil, previewFirst: true), .emptyStep)
        XCTAssertEqual(RundownRun.help(next: filled, nextInUs: 7_400_000, previewFirst: false), .countdown(8), "counted up to whole seconds")
        XCTAssertEqual(RundownRun.help(next: filled, nextInUs: 0, previewFirst: true), .countdown(0))
        XCTAssertNil(RundownRun.help(next: nil, nextInUs: nil, previewFirst: false), "the end: there is no Next to explain")
    }

    /// Red means on air. The engine only knows which step ran last.
    func testNowIsRedOnlyWhileItsSceneIsStillOnAir() {
        let now = step([["type": "scene", "scene": "host"]], current: true)
        XCTAssertTrue(RundownRun.nowIsOnAir(now, programScene: "host"))
        XCTAssertFalse(RundownRun.nowIsOnAir(now, programScene: "guest"), "another scene was taken by hand: the word stays, the red does not")
        XCTAssertFalse(RundownRun.nowIsOnAir(now, programScene: nil))
        XCTAssertTrue(RundownRun.nowIsOnAir(step([["type": "bug", "on": true]], current: true), programScene: "guest"), "a step that sets no scene claims none")
    }

    /// Previous is not drawn until it can do something, and names the step it puts on air.
    func testPreviousIsTheStepBeforeNow() {
        func steps(now: Int?) -> [RundownStep] { (0..<3).map { step([], name: "S\($0)", id: "c\($0)", index: $0, current: $0 == now) } }
        XCTAssertNil(RundownRun.previous(steps(now: nil)), "before the show starts")
        XCTAssertNil(RundownRun.previous(steps(now: 0)), "on the first step")
        XCTAssertEqual(RundownRun.previous(steps(now: 2))?.name, "S1")
        XCTAssertNil(RundownRun.previous([step([], current: true)]), "a one-step rundown never has it")
    }

    /// A phone's short panel keeps Next in view: Now, Next and the two after it, the rest behind "All N steps".
    func testAPhoneShowsAShortListWhileRunning() {
        func steps(_ n: Int, now: Int?, next: Int?) -> [RundownStep] { (0..<n).map { step([], id: "c\($0)", index: $0, current: $0 == now, next: $0 == next) } }
        XCTAssertEqual(RundownRun.visibleRows(steps(8, now: 1, next: 2), compact: true, expanded: false, editing: false), [1, 2, 3, 4])
        XCTAssertEqual(RundownRun.visibleRows(steps(8, now: nil, next: 0), compact: true, expanded: false, editing: false), [0, 1, 2], "before the start")
        XCTAssertEqual(RundownRun.visibleRows(steps(8, now: 1, next: 6), compact: true, expanded: false, editing: false), [1, 6, 7], "a step chosen by hand")
        XCTAssertEqual(RundownRun.visibleRows(steps(8, now: 7, next: nil), compact: true, expanded: false, editing: false), [7], "the end")
        let all = Array(0..<8)
        XCTAssertEqual(RundownRun.visibleRows(steps(8, now: 1, next: 2), compact: true, expanded: true, editing: false), all, "expanded in place")
        XCTAssertEqual(RundownRun.visibleRows(steps(8, now: 1, next: 2), compact: true, expanded: false, editing: true), all, "editing shows every step")
        XCTAssertEqual(RundownRun.visibleRows(steps(8, now: 1, next: 2), compact: false, expanded: false, editing: false), all, "a wide panel has the room")
        XCTAssertEqual(RundownRun.visibleRows(steps(4, now: 0, next: 1), compact: true, expanded: false, editing: false), [0, 1, 2, 3], "a short list is not cut")
    }

    /// Choosing the next step is only offered by an engine that says it can; an older one has no such item.
    func testTheEngineSaysWhetherAStepCanBeChosen() {
        let old = state(items: project)
        XCTAssertEqual(old.rundownRun, RundownRunState())
        XCTAssertFalse(old.rundownRun.canArm); XCTAssertFalse(old.rundownRun.canAddMany)
        let new = state(items: project + [["kind": "rundown_run", "id": "rundown_run", "arm": true, "add_many": true, "armed": "c3", "next_in_us": 4_000_000]])
        XCTAssertEqual(new.rundownRun, RundownRunState(canArm: true, canAddMany: true, armed: "c3", nextInUs: 4_000_000))
        let idle = state(items: [["kind": "rundown_run", "id": "rundown_run", "arm": true, "add_many": true, "armed": NSNull(), "next_in_us": NSNull()]])
        XCTAssertNil(idle.rundownRun.armed); XCTAssertNil(idle.rundownRun.nextInUs)
    }

    func testAStepIsReadFromTheEnginesItem() {
        let s = state(items: [["kind": "cue", "id": "c7", "name": "Clip", "index": 3, "timer_us": 12_000_000, "current": true, "next": false,
                               "actions": [["type": "scene", "scene": "host"], ["type": "layout", "layout": "pip-br"], ["type": "media", "clip": "bumper", "command": ["type": "restart"]],
                                           ["type": "bug", "on": false], ["type": "host", "target": "x", "action": [String: Any]()]]]])
        let c = try! XCTUnwrap(s.steps.first)
        XCTAssertEqual(c.id, "c7"); XCTAssertEqual(c.index, 3); XCTAssertEqual(c.name, "Clip"); XCTAssertTrue(c.current); XCTAssertFalse(c.next)
        XCTAssertEqual(c.scene, "host"); XCTAssertEqual(c.layout, "pip-br"); XCTAssertEqual(c.clip?.id, "bumper"); XCTAssertEqual(c.clip?.op, "restart")
        XCTAssertEqual(c.mark, false); XCTAssertEqual(c.timerSeconds, 12); XCTAssertTrue(c.hasHostAction)
    }

    /// A row tap chooses the next step by id and never sends `cue:<id>`, which would put it on air.
    @MainActor func testChoosingAStepSendsCueArmAndNeverRunsIt() async throws {
        let t = FakeStudio([sampleState, sampleState])
        let m = StudioModel(transport: t)
        await m.armCue("c3")
        await m.armCue(nil)
        let first = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(t.requests[0].utf8)) as? [String: Any])
        XCTAssertEqual(first["id"] as? String, "cue_arm"); XCTAssertEqual((first["arg"] as? [String: Any])?["id"] as? String, "c3")
        let second = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(t.requests[1].utf8)) as? [String: Any])
        XCTAssertTrue(second["arg"] is NSNull, "the plain order again")
        XCTAssertFalse(t.requests.contains { $0.contains("\"cue:") })
    }

    /// The rundown's own files draw with the Studio theme only, and a step is removed from one place: the confirmation.
    func testTheRundownUsesTheOneDesignLanguageAndRemovesOnlyAfterAsking() throws {
        var kit = URL(fileURLWithPath: #filePath)
        for _ in 0..<3 { kit.deleteLastPathComponent() }
        let banned = ["SEPrimaryButtonStyle", "SESecondaryButtonStyle", "buttonStyle(.bordered", "buttonStyle(.borderless", "SECard(", "SE.accent", "SE.bg", "SE.surface", "SE.text",
                      "SE.muted", "SE.line", "SE.rec", "accentGradient", "Color.accentColor", "Color.yellow", "Color.orange", ".foregroundStyle(.yellow", ".foregroundStyle(.orange",
                      "preferredColorScheme", ".sheet(", ".popover("]
        var views = ""
        for file in ["StudioRundown.swift", "StudioRundownLogic.swift"] {
            let text = try String(contentsOf: kit.appendingPathComponent("Sources/SnapEyeKit/" + file), encoding: .utf8)
            for b in banned { XCTAssertFalse(text.contains(b), "\(file) uses \(b)") }
            views += text
        }
        XCTAssertEqual(views.components(separatedBy: "removeCue(").count - 1, 1, "cue_remove is sent from one place")
        XCTAssertFalse(views.contains("\"cue_remove\""))
        let dialog = try XCTUnwrap(views.range(of: ".confirmationDialog(")), send = try XCTUnwrap(views.range(of: "perform(step)"))
        XCTAssertLessThan(dialog.lowerBound, send.lowerBound, "and that place is the confirmation's own button")
        XCTAssertFalse(views.contains("press(\"cue:"), "a row never runs a step")
    }
}

#if os(macOS)
import AppKit

/// The owner's gallery of the panel on a Mac: the real views in an offscreen window over the pretend engine. Set
/// SNAPEYE_RUNDOWN_GALLERY to a folder to keep the pictures; without it everything is still drawn and checked not to be blank.
@MainActor
final class RundownGalleryTests: XCTestCase {
    private func snapshot<V: View>(_ view: V, size: CGSize) throws -> NSBitmapImageRep {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height))
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: .darkAqua)
        win.contentView = hosting
        win.displayIfNeeded()
        hosting.layoutSubtreeIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(0.5))
        hosting.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        return rep
    }

    private func colours(_ rep: NSBitmapImageRep) -> Int {
        var seen = Set<UInt32>()
        for y in stride(from: 0, to: rep.pixelsHigh, by: max(1, rep.pixelsHigh / 60)) {
            for x in stride(from: 0, to: rep.pixelsWide, by: max(1, rep.pixelsWide / 60)) {
                guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                seen.insert(UInt32(c.redComponent * 255) << 16 | UInt32(c.greenComponent * 255) << 8 | UInt32(c.blueComponent * 255))
            }
        }
        return seen.count
    }

    private func keep(_ rep: NSBitmapImageRep, _ name: String) throws {
        XCTAssertGreaterThan(colours(rep), 8, "\(name) is not blank")
        guard let dir = ProcessInfo.processInfo.environment["SNAPEYE_RUNDOWN_GALLERY"] else { return }
        let out = URL(fileURLWithPath: dir)
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        try XCTUnwrap(rep.representation(using: .png, properties: [:])).write(to: out.appendingPathComponent(name + ".png"))
    }

    private func studio(panel: StudioPanel?) async -> StudioView {
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        var thumbs: [String: CGImage] = [:]
        for (i, id) in ["wide", "cam1", "closeup", "guest", "slides"].enumerated() { thumbs[id] = StudioDemoTransport.testPicture(i, size: CGSize(width: 320, height: 180)) }
        let pictures = StudioPictures(program: StudioDemoTransport.testPicture(0), preview: StudioDemoTransport.testPicture(1), thumbs: thumbs)
        return StudioView(model: model, pictures: pictures, mediaImport: AnyView(Text(verbatim: "")), chooseLogo: { nil }, layout: .wide, initialPanel: panel)
    }

    func testTheFloatingPanelRunningAndInEditModeWithTheEditorOpen() async throws {
        defer { RundownCard.opensEditing = nil }
        try keep(snapshot(await studio(panel: .rundown), size: CGSize(width: 1280, height: 800)), "mac-01-running")
        RundownCard.opensEditing = "c2"
        try keep(snapshot(await studio(panel: .rundown), size: CGSize(width: 1280, height: 1100)), "mac-02-edit-mode-editor-open")
    }

    /// The card alone at the floating panel's width: empty, the end of the rundown, a hand-taken scene, empty steps from an
    /// example, a chosen step, six steps at the smallest phone's width, and Follow speech closed and with words loaded.
    func testTheCardInEveryStateAtPanelWidth() async throws {
        func model(_ items: [[String: Any]], program: String = "wide", options: [[String: Any]] = []) async -> StudioModel {
            let o: [String: Any] = ["ok": true, "state": ["title": "", "status": "", "live": false, "controls": [[String: Any]](), "options": options,
                                                         "items": items, "preview": ["program": program]] as [String: Any]]
            let reply = String(decoding: try! JSONSerialization.data(withJSONObject: o), as: UTF8.self)
            let m = StudioModel(transport: FakeStudio([reply]))
            await m.refresh()
            return m
        }
        func card(_ items: [[String: Any]], program: String = "wide", compact: Bool = false) async -> some View {
            let m = await model(items, program: program)
            return ScrollView { RundownCard(model: m, compact: compact).padding(16) }.background(StudioTheme.bg).studioDark()
        }
        let demo = StudioDemoTransport()
        let base: [[String: Any]] = demo.scenes + demo.clips + demo.titleItems.filter { $0["kind"] as? String == "overlay" }
        let run: [String: Any] = ["kind": "rundown_run", "id": "rundown_run", "arm": true, "add_many": true]
        try keep(snapshot(await card(base + [run]), size: CGSize(width: 360, height: 400)), "mac-03-empty")
        var ended = demo.cues
        for i in 0..<3 { ended[i]["current"] = i == 2; ended[i]["next"] = false }
        try keep(snapshot(await card(base + ended), size: CGSize(width: 360, height: 420)), "mac-05-end")
        try keep(snapshot(await card(base + demo.cues, program: "closeup"), size: CGSize(width: 360, height: 420)), "mac-06-now-after-a-scene-taken-by-hand")
        // An example's steps: named and empty, the first one next. One line under Next says so; the rows stay quiet.
        var empties = demo.cues
        for i in 0..<3 { empties[i]["actions"] = [[String: Any]](); empties[i]["current"] = false; empties[i]["next"] = i == 0 }
        try keep(snapshot(await card(base + empties + [run]), size: CGSize(width: 360, height: 420)), "mac-07-an-examples-empty-steps")
        // A step chosen by hand to be next.
        var armed = demo.cues
        armed[1]["next"] = false; armed[2]["next"] = true
        let chosen: [String: Any] = ["kind": "rundown_run", "id": "rundown_run", "arm": true, "add_many": true, "armed": "c3"]
        try keep(snapshot(await card(base + armed + [chosen]), size: CGSize(width: 360, height: 420)), "mac-08-a-step-chosen-as-next")
        // Six steps on the narrowest phone's width: Now, Next and the two after it, and Next in reach.
        var six = demo.cues
        for n in 4...6 { six.append(["kind": "cue", "id": "c\(n)", "name": "Part \(n)", "current": false, "next": false, "index": n - 1, "actions": [["type": "scene", "scene": "closeup"] as [String: Any]]]) }
        try keep(snapshot(await card(base + six + [run], compact: true), size: CGSize(width: 320, height: 520)), "mac-09-six-steps-at-320-points")
        // Follow speech: the closed row, then with the words of some slides loaded (the switch, position, sensitivity).
        func follow(_ item: [String: Any], options: [[String: Any]] = []) async -> some View {
            let m = await model([item], options: options)
            return ScrollView { FollowSpeechCard(model: m).padding(16) }.background(StudioTheme.bg).studioDark()
        }
        try keep(snapshot(await follow(["kind": "follow", "loaded": false, "hasModel": false, "speech": "", "canInstall": true]), size: CGSize(width: 360, height: 120)), "mac-10-follow-speech-closed")
        let loaded: [String: Any] = ["kind": "follow", "loaded": true, "hasModel": true, "speech": "", "state": "off", "believed": 0, "total": 3, "line": "Welcome to the class", "confidence": 0.0]
        let sens: [String: Any] = ["id": "follow_sensitivity", "label": "Sensitivity", "type": "range", "value": 0.5, "min": 0, "max": 1, "hint": "Higher moves sooner, lower waits for more certainty"]
        try keep(snapshot(await follow(loaded, options: [sens]), size: CGSize(width: 360, height: 460)), "mac-11-follow-speech-with-words")
    }
}
#endif
