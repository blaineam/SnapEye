import Foundation

/// What a camera's switch does to the engine, and what the switch is allowed to believe.
///
/// The fault this replaces: switching a camera off first asked the engine to remove its source and only stopped the camera when
/// the engine answered without a message. Any refusal (the scene is on air, a layout uses it), any message left over from
/// something else, or a source that was already gone (its scene was deleted, which removes the source) kept the camera running
/// with its switch on, for good. Now the camera stops first, whatever the engine says; the engine is then asked to take the
/// source out; and what is left is told in words. The engine's own state, not a local list, says which sources exist.
public enum CameraSwitch {
    /// Why a source stayed in the engine after its camera was switched off.
    public enum Reason: Equatable, Sendable { case onAir, preview, shared }
    public enum Outcome: Equatable, Sendable {
        /// The source is gone from the engine (with the scenes that showed only it).
        case removed
        /// The source stays, because of `Reason`; the camera is off all the same.
        case stays(Reason)
    }

    /// Every source the engine has (each is listed once as a `source_orient` item).
    public static func sourceIDs(in state: StudioState) -> Set<String> { Set(state.items("source_orient").map(\.itemID)) }

    /// Switching a camera on needs a new source only when the engine has none by that id (one that stayed when the camera was
    /// switched off is used again; adding it again would be refused as a duplicate).
    /// A source that stayed with no scene of its own (the scene is gone) is asked for again too: the engine gives it its scene
    /// back, so a camera that is on always has something to put on air. A scene of a camera is named for it (`id`, `id-2`).
    public static func needsSource(_ id: String, in state: StudioState) -> Bool {
        !sourceIDs(in: state).contains(id) || !state.scenes.contains { $0.itemID == id || $0.itemID.hasPrefix(id + "-") }
    }

    /// What holds a source that the engine did not let go: its scene on air or in preview; anything else the engine refuses for
    /// (a layout or another scene showing it, a transition or standby return in progress) is told in general words, never guessed.
    public static func reason(for id: String, in state: StudioState) -> Reason {
        if state.programScene == id { return .onAir }
        if state.previewScene == id { return .preview }
        return .shared
    }

    /// The answer after the engine was asked to remove the source: gone, or still held and by what.
    public static func outcome(for id: String, after state: StudioState) -> Outcome {
        sourceIDs(in: state).contains(id) ? .stays(reason(for: id, in: state)) : .removed
    }

    /// The words for a source that stayed, naming the camera.
    public static func words(_ name: String, _ reason: Reason) -> String {
        switch reason {
        case .onAir: return trf("%@ is off. Its scene is on air, so the scene stays. Take another scene to air, then delete this scene to remove it.", name)
        case .preview: return trf("%@ is off. Its scene is in preview, so the scene stays. Preview another scene, then delete this scene to remove it.", name)
        case .shared: return trf("%@ is off. Its scene is still in use (on air, in preview, in the middle of a change, or shown by another scene or layout), so the scene stays. Finish or undo that, then delete this scene to remove it.", name)
        }
    }

    /// Cameras that are on while the engine has no source for them (their scene was deleted, or the engine started over): a
    /// camera has to be missing in two looks in a row, so the moment between a project closing and its cameras being added
    /// again does not switch them off.
    public struct SourceWatch: Sendable {
        private var missing: [String: Int] = [:]
        public init() {}
        /// `running`: camera id -> its source id. Returns the cameras whose source has been missing twice running.
        public mutating func check(running: [String: String], sources: Set<String>) -> [String] {
            var out: [String] = []
            var next: [String: Int] = [:]
            for (cam, src) in running where !sources.contains(src) {
                let n = (missing[cam] ?? 0) + 1
                if n >= 2 { out.append(cam) }
                next[cam] = min(n, 2)
            }
            missing = next
            return out.sorted()
        }
    }

    /// Takes a camera's source out of the engine after the camera was stopped. Reads the engine first (a polled state may be
    /// behind), asks to remove the source only when it is there, and reads the answer from the engine's state, never from a
    /// message that may be about something else. A source that stays is told in words. `model.message` is not consulted.
    @MainActor
    public static func takeOut(sourceID: String, name: String, model: StudioModel) async -> Outcome {
        await model.refresh()
        guard sourceIDs(in: model.state).contains(sourceID) else { return .removed }
        await model.press("source_remove", arg: ["id": sourceID])
        await model.refresh()
        let result = outcome(for: sourceID, after: model.state)
        if case .stays(let why) = result { await model.showMessage(words(name, why), kind: .hint) }
        return result
    }
}
