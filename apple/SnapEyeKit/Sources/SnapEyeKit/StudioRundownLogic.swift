import Foundation
import SwiftUI

// The rundown's logic, with no views (design/STUDIO-RUNDOWN.md): what a step is, what it says it will do, how a step is made
// from what is on air, the examples, how an edit keeps what the editor does not own, and the small rules of running a show.
// Everything here is pure and unit tested (StudioRundownTests). A person sees the word "step"; "cue" is the protocol's word.

/// One step of the rundown as the engine sends it (a state item of kind `cue`).
public struct RundownStep: Identifiable, Equatable, Sendable {
    public var id: String
    public var index: Int
    public var name: String
    /// The engine's own action objects (`{"type": "scene", "scene": "wide"}`, ...), in order.
    public var actions: [JSONValue]
    /// "Goes on by itself": the following step runs this long after this one ran.
    public var timerUs: Int64?
    /// The step that ran last ("Now").
    public var current: Bool
    /// The step Next will run ("Next").
    public var next: Bool

    public init(id: String, index: Int, name: String, actions: [JSONValue] = [], timerUs: Int64? = nil, current: Bool = false, next: Bool = false) {
        self.id = id; self.index = index; self.name = name; self.actions = actions; self.timerUs = timerUs; self.current = current; self.next = next
    }
    public init(_ item: StudioItem, index fallback: Int = 0) {
        let r = item.raw
        self.init(id: item.itemID, index: r["index"]?.double.map { Int($0) } ?? fallback, name: item.name, actions: r["actions"]?.array ?? [],
                  timerUs: r["timer_us"]?.double.map { Int64($0) }, current: item.current, next: r["next"]?.bool ?? false)
    }

    public func actions(_ type: String) -> [JSONValue] { actions.filter { $0["type"]?.string == type } }
    /// The scene the step puts on air, when it has one.
    public var scene: String? { actions("scene").first?["scene"]?.string }
    public var layout: String? { actions("layout").first?["layout"]?.string }
    /// The step's clip action as `(clip, op)`, op being play, pause, stop or restart.
    public var clip: (id: String, op: String)? {
        guard let m = actions("media").first, let id = m["clip"]?.string else { return nil }
        return (id, m["command"]?["type"]?.string ?? "play")
    }
    /// What the step does with the brand mark: true shows it, false hides it, nil leaves it.
    public var mark: Bool? { actions("bug").first?["on"]?.bool }
    /// A command for something outside the engine: a phone that is a remote may not send one back (the computer refuses it).
    public var hasHostAction: Bool { !actions("host").isEmpty }
    public var timerSeconds: Int? { timerUs.map { max(1, Int(($0 + 500_000) / 1_000_000)) } }
}

/// What the engine says about running the rundown (the state item `rundown_run`); an older engine sends none.
public struct RundownRunState: Equatable, Sendable {
    /// The engine takes `cue_arm` (choose the next step without running it).
    public var canArm = false
    /// The engine takes `cue_add_many` (an example is one edit and one undo).
    public var canAddMany = false
    /// The step chosen by hand to be next, by id.
    public var armed: String?
    /// How long until a step that goes on by itself moves the show on, in microseconds.
    public var nextInUs: Int64?
    public init(canArm: Bool = false, canAddMany: Bool = false, armed: String? = nil, nextInUs: Int64? = nil) {
        self.canArm = canArm; self.canAddMany = canAddMany; self.armed = armed; self.nextInUs = nextInUs
    }
}

public extension StudioState {
    var steps: [RundownStep] { cues.enumerated().map { RundownStep($0.element, index: $0.offset) } }
    var rundownRun: RundownRunState {
        guard let r = items("rundown_run").first?.raw else { return RundownRunState() }
        return RundownRunState(canArm: r["arm"]?.bool ?? false, canAddMany: r["add_many"]?.bool ?? false, armed: r["armed"]?.string,
                               nextInUs: r["next_in_us"]?.double.map { Int64($0) })
    }
    /// The titles and overlays of the project, as `(id, name, on air now)`.
    var stepTitles: [(id: String, name: String, on: Bool)] { items("overlay").map { ($0.itemID, $0.name, $0.raw["on"]?.bool ?? false) } }
    /// The layouts a step can switch to: the built-in ones by their shown names, then the project's own.
    var stepLayouts: [(id: String, name: String)] {
        let own = items("layout").filter { i in !StudioLayoutChoice.all.contains { $0.id == i.itemID } }.map { ($0.itemID, StudioLayoutKind.shownName($0.name, scenes: scenes)) }
        return StudioLayoutChoice.all.map { ($0.id, tr($0.name)) } + own
    }
}

// MARK: what a step says it will do

/// The words under a step's name, built from its actions in one fixed order (design/STUDIO-RUNDOWN.md 4.2).
public enum StepSummary {
    public struct Part: Equatable, Sendable {
        public var glyph: String
        public var text: String
        /// The "does nothing yet" note, drawn in the info colour.
        public var empty = false
    }

    /// `last` is the last step of the rundown: the engine never moves on from it by itself, so its time is not said.
    public static func parts(_ step: RundownStep, in s: StudioState, last: Bool = false) -> [Part] {
        var out: [Part] = []
        // A step named like its scene does not say the name twice: the row's picture and this line say it puts the scene on air.
        if let id = step.scene, let name = s.scenes.first(where: { $0.itemID == id })?.name {
            out.append(Part(glyph: "rectangle.on.rectangle", text: name == step.name ? tr("Puts this scene on air") : name))
        }
        if let id = step.layout, let name = s.stepLayouts.first(where: { $0.id == id })?.name { out.append(Part(glyph: "rectangle.split.2x1", text: trf("Layout: %@", name))) }
        let titles = s.stepTitles
        let overlays = step.actions("overlay")
        let shown = overlays.filter { $0["on"]?.bool == true }.compactMap { a in titles.first { $0.id == a["overlay"]?.string }?.name }
        let hidden = overlays.contains { a in a["on"]?.bool == false && titles.contains { $0.id == a["overlay"]?.string } }
        if !shown.isEmpty {
            out.append(Part(glyph: "textformat", text: trf("Shows %@", list(shown))))
            if hidden || !step.actions("hide_title").isEmpty { out.append(Part(glyph: "eye.slash", text: tr("Hides the other titles"))) }
        }
        else if hidden || !step.actions("hide_title").isEmpty { out.append(Part(glyph: "eye.slash", text: tr("Hides titles"))) }
        for t in step.actions("title") {
            let id = t["template"]?.string ?? ""
            out.append(Part(glyph: "textformat", text: trf("Shows %@", s.titleControls.first { $0.id == "title:" + id }?.label ?? id)))
        }
        for m in step.actions("media") {
            guard let name = s.clips.first(where: { $0.id == m["clip"]?.string })?.name else { continue }
            switch m["command"]?["type"]?.string {
            case "pause": out.append(Part(glyph: "play.rectangle", text: trf("Pauses %@", name)))
            case "stop": out.append(Part(glyph: "play.rectangle", text: trf("Stops %@", name)))
            case "restart": out.append(Part(glyph: "play.rectangle", text: trf("Restarts %@", name)))
            case "play": out.append(Part(glyph: "play.rectangle", text: trf("Plays %@", name)))
            default: out.append(Part(glyph: "play.rectangle", text: trf("Adjusts %@", name)))      // a seek or a volume change
            }
        }
        if let on = step.mark { out.append(Part(glyph: "seal", text: on ? tr("Shows the brand mark") : tr("Hides the brand mark"))) }
        if let sec = step.timerSeconds, !last { out.append(Part(glyph: "timer", text: trf("Goes on after %lld s", sec))) }
        out += also(step)
        if out.isEmpty { out.append(Part(glyph: "circle.dashed", text: tr("Empty. Nothing happens yet."), empty: true)) }
        return out
    }

    /// True when running the step would change nothing the rows can describe. The one test for "empty": the row's line, the
    /// Next button's style and the line under it all use it, so they never disagree.
    public static func doesNothing(_ step: RundownStep, in s: StudioState, last: Bool = false) -> Bool {
        parts(step, in: s, last: last).first?.empty == true
    }

    /// What a step does that the step editor shows but does not change ("Also does"): kept untouched through every edit.
    public static func also(_ step: RundownStep) -> [Part] {
        var out: [Part] = []
        for a in step.actions {
            switch a["type"]?.string {
            case "standby": out.append(Part(glyph: "pause.rectangle", text: tr("Standby card")))
            case "resume": out.append(Part(glyph: "pause.rectangle", text: tr("Back from standby")))
            case "record": out.append(Part(glyph: "record.circle", text: a["on"]?.bool == false ? tr("Stops recording") : tr("Starts recording")))
            case "music": out.append(Part(glyph: "music.note", text: a["on"]?.bool == false ? tr("Stops music") : tr("Starts music")))
            case "slides": out.append(Part(glyph: "play.rectangle.on.rectangle", text: tr("Moves the slides")))
            case "host": out.append(Part(glyph: "arrow.up.forward.app", text: tr("Sends a command")))
            case "note": if let t = a["text"]?.string, !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { out.append(Part(glyph: "text.bubble", text: t)) }
            default: break
            }
        }
        return out
    }

    /// The editor's "Also does": the older fixed titles (which the titles switch does not own) and everything `also` lists.
    public static func kept(_ step: RundownStep, in s: StudioState) -> [Part] {
        var out: [Part] = []
        for t in step.actions("title") {
            let id = t["template"]?.string ?? ""
            out.append(Part(glyph: "textformat", text: trf("Shows %@", s.titleControls.first { $0.id == "title:" + id }?.label ?? id)))
        }
        if !step.actions("hide_title").isEmpty { out.append(Part(glyph: "eye.slash", text: tr("Hides titles"))) }
        return out + also(step)
    }

    /// The whole line as one sentence, for a screen reader and for tests.
    public static func sentence(_ step: RundownStep, in s: StudioState, last: Bool = false) -> String {
        parts(step, in: s, last: last).map(\.text).joined(separator: " · ")
    }

    static func list(_ names: [String]) -> String { names.formatted(.list(type: .and)) }
}

// MARK: a step from what is on air

/// "Add what is on air now": the scene on air, its layout, which titles are up and which are not, and a clip that is playing
/// (design/STUDIO-RUNDOWN.md 4.1). The brand mark is left alone, so a step never forces it unasked.
public enum RundownCapture {
    public struct Captured: Equatable, Sendable {
        public var name: String
        public var actions: [JSONValue]
    }

    public static func step(from s: StudioState) -> Captured {
        var actions: [JSONValue] = []
        let scene = s.scenes.first { $0.itemID == s.programScene } ?? s.scenes.first { $0.program }
        if let scene {
            actions.append(.object(["type": .string("scene"), "scene": .string(scene.itemID)]))
            let layout = s.preview["layout"]?["current"]?.string
                ?? s.items("scene_layout").first { $0.raw["scene"]?.string == scene.itemID }?.raw["layout"]?.string
            if let layout { actions.append(.object(["type": .string("layout"), "layout": .string(layout)])) }
        }
        let titles = s.stepTitles
        for t in titles { actions.append(.object(["type": .string("overlay"), "overlay": .string(t.id), "on": .bool(t.on)])) }
        for c in s.clips where c.playing && c.sceneId != scene?.itemID {
            actions.append(.object(["type": .string("media"), "clip": .string(c.id), "command": .object(["type": .string("play")])]))
        }
        var name = scene?.name ?? trf("Step %lld", s.cues.count + 1)
        if scene != nil, let up = titles.first(where: \.on) { name += ", " + up.name }
        return Captured(name: free(name, among: s.cues.map(\.name)), actions: actions)
    }

    /// `name`, or `name 2`, `name 3`... when a step is already called that.
    public static func free(_ name: String, among taken: [String]) -> String {
        guard taken.contains(name) else { return name }
        var n = 2
        while taken.contains("\(name) \(n)") { n += 1 }
        return "\(name) \(n)"
    }
}

// MARK: examples

/// "Start from an example": named steps that start empty (design/STUDIO-RUNDOWN.md 3). Nothing guesses which of a person's
/// scenes is which: an empty step says so and asks to be filled.
public enum RundownExample: String, CaseIterable, Identifiable, Sendable {
    case interview, demo, classroom
    public var id: String { rawValue }
    /// The id's last word, for accessibility identifiers (`studio-rundown-example-class`).
    public var slug: String { self == .classroom ? "class" : rawValue }
    public var title: String {
        switch self {
        case .interview: return tr("Interview")
        case .demo: return tr("Product demo")
        case .classroom: return tr("Class")
        }
    }
    /// The step names, in the person's language. A step called "Clip" is only offered when the project has a clip to play.
    public func steps(hasClips: Bool) -> [String] {
        switch self {
        case .interview: return [tr("Opening"), tr("Welcome"), tr("Interview")] + (hasClips ? [tr("Clip")] : []) + [tr("Goodbye")]
        case .demo: return [tr("Opening"), tr("Welcome"), tr("Demo"), tr("Questions"), tr("Goodbye")]
        case .classroom: return [tr("Welcome"), tr("Lesson"), tr("Exercise"), tr("Questions"), tr("Goodbye")]
        }
    }
}

// MARK: editing without destroying

/// The new action list for `cue_set_actions`: the editor changes what it owns (the scene, the titles it set) and every other
/// action stays, in its place (design/STUDIO-RUNDOWN.md 4.4).
public enum StepEdit {
    /// The scene the step puts on air (`nil` for "No change"). An existing scene action keeps its place and its transition; a
    /// new one goes first, so a layout action after it applies to that scene.
    public static func settingScene(_ scene: String?, in actions: [JSONValue]) -> [JSONValue] {
        var out = actions
        let at = out.firstIndex { $0["type"]?.string == "scene" }
        guard let scene else { if let at { out.remove(at: at) }; return out }
        if let at, case .object(var o) = out[at] { o["scene"] = .string(scene); out[at] = .object(o) }
        else { out.insert(.object(["type": .string("scene"), "scene": .string(scene)]), at: 0) }
        return out
    }

    /// The titles the step sets, in the project's order, or nil when it leaves the titles as they are (it has no `overlay`
    /// action). The older `title` and `hide_title` actions are not the editor's: they are kept and shown under "Also does".
    public static func titles(in actions: [JSONValue]) -> [String: Bool]? {
        let set = actions.filter { $0["type"]?.string == "overlay" }
        guard !set.isEmpty else { return nil }
        var out: [String: Bool] = [:]
        for a in set { if let id = a["overlay"]?.string { out[id] = a["on"]?.bool ?? false } }
        return out
    }

    /// Replace the step's `overlay` actions with `titles` (nil takes them away: "Titles stay as they are"). They go where the
    /// first one was, else after the scene and layout.
    public static func settingTitles(_ titles: [(id: String, on: Bool)]?, in actions: [JSONValue]) -> [JSONValue] {
        let first = actions.firstIndex { $0["type"]?.string == "overlay" }
        var out = actions.filter { $0["type"]?.string != "overlay" }
        guard let titles, !titles.isEmpty else { return out }
        let before = first.map { i in actions[..<i].filter { $0["type"]?.string != "overlay" }.count }
        let after = out.lastIndex { ["scene", "layout"].contains($0["type"]?.string ?? "") }.map { $0 + 1 }
        let new: [JSONValue] = titles.map { .object(["type": .string("overlay"), "overlay": .string($0.id), "on": .bool($0.on)]) }
        out.insert(contentsOf: new, at: min(out.count, before ?? after ?? 0))
        return out
    }

    /// A phone that is a remote cannot send a step's `host` action back (the computer refuses it), so the parts of the editor
    /// that rewrite the whole action list are not offered for such a step; name, layout, clip and brand mark still are.
    public static func computerOnly(_ step: RundownStep, remote: Bool) -> Bool { remote && step.hasHostAction }
}

// MARK: running

/// The small rules of running a show from the panel (design/STUDIO-RUNDOWN.md 5 and 6).
public enum RundownRun {
    /// The line under the Next button.
    public enum Help: Equatable, Sendable {
        /// "Next puts the step on air."
        case plain
        /// Preview first is on: "Next puts the step on air. It does not wait for Take."
        case noWait
        /// The step Next would run does nothing: "This step is empty. Choose what it shows."
        case emptyStep
        /// The step that is on goes on by itself: "Next in 8 s".
        case countdown(Int)
    }

    /// Nil when there is no next step (the end of the rundown).
    /// `nextDoesNothing` is `StepSummary.doesNothing` for the next step; without it a step with no actions is the empty one.
    public static func help(next: RundownStep?, nextInUs: Int64?, previewFirst: Bool, nextDoesNothing: Bool? = nil) -> Help? {
        guard let next else { return nil }
        if let us = nextInUs { return .countdown(max(0, Int((us + 999_999) / 1_000_000))) }
        if nextDoesNothing ?? next.actions.isEmpty { return .emptyStep }
        return previewFirst ? .noWait : .plain
    }

    /// Red means on air everywhere in Studio, and the engine only knows which step ran last. The Now row keeps the on-air look
    /// while the scene on air is still the step's scene (or the step sets no scene); after a scene is taken by hand it keeps
    /// the word only.
    public static func nowIsOnAir(_ step: RundownStep, programScene: String?) -> Bool {
        guard let scene = step.scene else { return true }
        return scene == programScene
    }

    /// The step Previous would run again: the one before Now. Nil before the show starts and on the first step, where
    /// Previous is not drawn at all.
    public static func previous(_ steps: [RundownStep]) -> RundownStep? {
        guard let now = steps.firstIndex(where: \.current), now > 0 else { return nil }
        return steps[now - 1]
    }

    /// The rows a phone shows while running: Now, Next and the two after it, so the Next button stays in the short panel.
    /// Everything when expanded, when editing, on a wide layout, or when the list is short anyway.
    public static func visibleRows(_ steps: [RundownStep], compact: Bool, expanded: Bool, editing: Bool) -> [Int] {
        let all = Array(steps.indices)
        guard compact, !expanded, !editing, steps.count > 4 else { return all }
        let now = steps.firstIndex(where: \.current), next = steps.firstIndex(where: \.next)
        let anchor = next ?? now ?? 0
        let keep = Set([now, anchor, anchor + 1, anchor + 2].compactMap { $0 }.filter { steps.indices.contains($0) })
        return all.filter(keep.contains)
    }
}

// MARK: a phone that is a remote

private struct StudioRemoteKey: EnvironmentKey { static let defaultValue = false }
public extension EnvironmentValues {
    /// True in a view that shows another computer's Studio (a phone as a remote): the computer decides what it may change.
    var studioRemote: Bool {
        get { self[StudioRemoteKey.self] }
        set { self[StudioRemoteKey.self] = newValue }
    }
}
