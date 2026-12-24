import Foundation

// Several cameras at once.
//
// A phone or tablet lets ONE ordinary capture session own the cameras: a second session takes them from the first, whose last
// picture then stays in the engine as if it were live. So all of the Studio's cameras share one rig. This file is the part of
// the rig that decides (which cameras may run together, at which picture size and rate, and what each camera reports to the
// person); it knows nothing of the capture system, so a test drives it with a made-up device. The capture system's side is
// `CameraHardware`, implemented in the app.

/// What this device can do with cameras, asked of the system at run time (never from a list of models).
public struct CameraRigAbility: Equatable, Sendable {
    /// One session can run several cameras (the system's multi-camera session is supported here).
    public var multiCam: Bool
    /// The groups of cameras the system says may run together, by camera id. Cameras run together only inside one group.
    public var sets: [Set<String>]
    /// Every camera can have a session of its own and they all run (a Mac).
    public var independent: Bool
    /// Pictures that are not a camera of the device (a generated test picture): they run beside anything.
    public var free: Set<String>
    public init(multiCam: Bool, sets: [Set<String>] = [], independent: Bool = false, free: Set<String> = []) {
        self.multiCam = multiCam; self.sets = sets; self.independent = independent; self.free = free
    }
}

/// Why a camera that is switched on is not giving pictures right now. Each has plain words for the person.
public enum CameraHold: String, Equatable, Sendable, CaseIterable {
    /// The device runs one camera at a time and a newer one has it.
    case oneAtATime
    /// The system does not let this camera run in the same group as the ones already on.
    case notTogether
    /// With this camera the device's camera hardware would be over its budget, even at the smallest picture and rate.
    case tooMuch
    /// Another part of the app, or another app, has the camera.
    case inUseElsewhere
    /// The app is in the background.
    case background
    /// Another app shares the screen (iPad) and the system does not allow the camera then.
    case sharedScreen
    /// The device is too hot or too busy.
    case pressure
    /// The capture system reported an error; a restart is being tried.
    case failed
    /// The camera is on and nothing reported a stop, but no picture arrives.
    case noPicture
    /// The camera could not be started (missing, refused by the system, or it stopped and did not come back).
    case unavailable
    /// The person has not allowed the app to use the camera.
    case noAccess
    /// At the camera quality the person chose this camera only runs on its own (the system does not allow that picture size in a
    /// multi-camera session), and another camera has the cameras now.
    case qualityAlone
    /// At the camera quality the person chose, the device's camera hardware cannot run this many cameras.
    case qualityTooMuch
    /// This camera has no picture of the quality the person chose.
    case qualityNotOffered
    /// The device ran low on memory at a heavy camera quality (4K or 60 pictures a second), so the cameras were stopped before the
    /// system closed SnapEye. They start again when the person switches a camera on or chooses a quality.
    case memory

    /// The sentence shown with the camera in the list and over its picture.
    public var words: String {
        switch self {
        case .oneAtATime: return tr("Paused. This device runs one camera at a time. Switch off the newer camera and this one comes back by itself.")
        case .notTogether: return tr("Waiting. This camera cannot run at the same time as the others on this device. Switch one of them off and this one starts by itself.")
        case .tooMuch: return tr("Waiting. This device cannot run this many cameras at once. Switch one off and this one starts by itself.")
        case .inUseElsewhere: return tr("Paused. Another part of SnapEye or another app is using the camera. It comes back by itself when that stops.")
        case .background: return tr("Paused while SnapEye is in the background.")
        case .sharedScreen: return tr("Paused while another app shares the screen.")
        case .pressure: return tr("Paused. This device is too hot or too busy to run its cameras. They come back by themselves.")
        case .failed: return tr("This camera stopped. SnapEye is starting it again.")
        case .noPicture: return tr("No picture is arriving from this camera.")
        case .unavailable: return tr("This camera could not be started. Use its switch to try again.")
        case .noAccess: return tr("SnapEye is not allowed to use the camera. Allow it in Settings.")
        case .qualityAlone: return tr("Paused. At the camera quality you chose, only one camera can run at a time on this device. Switch the other camera off or choose a lower quality in Settings.")
        case .qualityTooMuch: return tr("Waiting. At the camera quality you chose, this device cannot run this many cameras at once. Switch one off or choose a lower quality in Settings.")
        case .qualityNotOffered: return tr("This camera has no picture at the camera quality you chose. Choose another quality in Settings.")
        case .memory: return tr("Stopped. The device ran low on memory at the camera quality you chose, so SnapEye stopped the cameras to keep from closing. Switch a camera on again, or choose a lower quality in Settings.")
        }
    }

    /// One word for the small picture in the scene strip.
    public var badge: String {
        switch self {
        case .notTogether, .tooMuch, .qualityTooMuch: return tr("Waiting")
        case .failed, .noPicture, .unavailable, .noAccess, .qualityNotOffered, .memory: return tr("Stopped")
        default: return tr("Paused")
        }
    }
}

/// What a switched-on camera is doing.
public enum CameraState: Equatable, Sendable {
    case live
    case held(CameraHold)
    public var hold: CameraHold? { if case .held(let h) = self { return h }; return nil }
}

/// One step of picture size and rate. The rig starts at the first and goes down the list when the cameras do not fit.
public struct CameraFormatStep: Equatable, Sendable {
    public var maxHeight: Int
    public var fps: Int
    public init(maxHeight: Int, fps: Int) { self.maxHeight = maxHeight; self.fps = fps }
}

/// A capture format as the planner sees it.
public struct CameraFormatInfo: Equatable, Sendable {
    public var width: Int, height: Int
    public var minFPS: Double, maxFPS: Double
    public var binned: Bool
    /// The system allows this format in a multi-camera session.
    public var multiCam: Bool
    public init(width: Int, height: Int, minFPS: Double, maxFPS: Double, binned: Bool, multiCam: Bool) {
        self.width = width; self.height = height; self.minFPS = minFPS; self.maxFPS = maxFPS; self.binned = binned; self.multiCam = multiCam
    }
}

/// What the capture system says a set-up costs. Above 1.0 of `hardware` it cannot run at all; above 1.0 of `pressure` it can
/// run for a while and is then shut down by heat.
public struct CameraCost: Equatable, Sendable {
    public var hardware: Float
    public var pressure: Float
    public init(hardware: Float = 0, pressure: Float = 0) { self.hardware = hardware; self.pressure = pressure }
}

public enum CameraPlan {
    /// The steps, in order: 720p at 30, 24 and 15 pictures a second, then a smaller picture (540 lines or under) at 15.
    /// The engine is fed 720p, so nothing above it is asked for. Every running camera is on the same step.
    public static let steps = [CameraFormatStep(maxHeight: 720, fps: 30), CameraFormatStep(maxHeight: 720, fps: 24),
                               CameraFormatStep(maxHeight: 720, fps: 15), CameraFormatStep(maxHeight: 540, fps: 15)]

    /// The first step for this many cameras running together. A camera costs the same whether its picture fills the program or
    /// a small tile (the capture size is the step's, measured in design/STUDIO-HEAT.md), so three or more cameras start one step
    /// down (24 pictures a second) instead of finding that out from the device getting hot.
    public static func startStep(cameras: Int) -> Int { cameras >= 3 ? 1 : 0 }
    // The person's own quality (a fixed size and/or rate) is in CameraQuality.swift.

    /// May these cameras all run at the same moment on this device?
    public static func together(_ ids: Set<String>, _ a: CameraRigAbility) -> Bool {
        let real = ids.subtracting(a.free)
        if real.count <= 1 || a.independent { return true }
        return a.multiCam && a.sets.contains { $0.isSuperset(of: real) }
    }

    /// Of the cameras the person switched on (oldest first), which run and which wait, and why.
    /// Where several can run, the ones already on keep running and a camera that does not fit waits. Where only one can,
    /// the newest has the camera and the older ones are paused.
    ///
    /// `alone` are cameras that, at the person's camera quality, can only run in a session of their own: one of them runs when it is the
    /// newest camera (and nothing else does); otherwise it waits until the cameras that run are switched off.
    public static func choose(wanted: [String], ability a: CameraRigAbility, alone: Set<String> = []) -> (run: [String], held: [String: CameraHold]) {
        var run: [String] = [], held: [String: CameraHold] = [:]
        let solo = alone.subtracting(a.free)
        if !solo.isEmpty, !a.independent {
            if let newest = wanted.last, solo.contains(newest) {
                for id in wanted where id != newest { held[id] = .qualityAlone }
                return ([newest], held)
            }
            var rest = wanted
            for id in wanted where solo.contains(id) { held[id] = .qualityAlone }
            rest.removeAll { solo.contains($0) }
            let inner = choose(wanted: rest, ability: a)
            return (inner.run, held.merging(inner.held) { a, _ in a })
        }
        if a.independent || a.multiCam {
            for id in wanted {
                if together(Set(run + [id]), a) { run.append(id) } else { held[id] = .notTogether }
            }
        } else {
            let newest = wanted.last { !a.free.contains($0) }
            for id in wanted {
                if a.free.contains(id) || id == newest { run.append(id) } else { held[id] = .oneAtATime }
            }
        }
        return (run, held)
    }

    /// The format for a step: the tallest picture not over the step's height; then one that can do the step's rate; then
    /// 16:9 (the Studio's shape); then a binned one (cheaper for the sensor); then the one with the lowest top rate (cheaper);
    /// then the narrowest. In a multi-camera session only formats the system allows there. Nil when there is none.
    public static func pickFormat(_ formats: [CameraFormatInfo], step: CameraFormatStep, multiCam: Bool) -> Int? {
        let usable = formats.indices.filter { !multiCam || formats[$0].multiCam }
        func rank(_ f: CameraFormatInfo) -> [Double] {
            let fits = f.height <= step.maxHeight
            let rate = f.minFPS <= Double(step.fps) + 0.01 && f.maxFPS >= Double(step.fps) - 0.01
            let wide = abs(Double(f.width) / Double(max(f.height, 1)) - 16.0 / 9.0) < 0.02
            // smaller is better, compared left to right
            return [fits ? 0 : 1, fits ? -Double(f.height) : Double(f.height), rate ? 0 : 1, wide ? 0 : 1, f.binned ? 0 : 1, f.maxFPS, Double(f.width)]
        }
        return usable.min { rank(formats[$0]).lexicographicallyPrecedes(rank(formats[$1])) }
    }

    /// The rate to ask of a format for a step: the step's, kept inside what the format can do.
    public static func rate(for step: CameraFormatStep, in f: CameraFormatInfo) -> Double {
        min(max(Double(step.fps), f.minFPS), f.maxFPS)
    }
}

/// The device's own heat report (`ProcessInfo.thermalState`) as a step the cameras must be at or under. The capture system's
/// pressure level only covers what the cameras themselves cost; the whole device (the Studio, the recording, the screen) is
/// what throttles, so this is the safety valve that does not depend on any one cost being right.
public enum CameraThermal {
    /// `raw` is `ProcessInfo.ThermalState.rawValue`: nominal 0, fair 1, serious 2, critical 3.
    public static func step(forState raw: Int) -> Int { min(max(raw, 0), CameraPlan.steps.count - 1) }

    /// The short note shown when the cameras were lowered for heat; nil at ease.
    public static func note(step: Int) -> String? {
        if step <= 0 { return nil }
        if step >= CameraPlan.steps.count - 1 { return tr("This device is hot, so SnapEye cut the cameras to a small picture. Switch a camera off or let the device cool.") }
        return tr("This device is warm, so SnapEye lowered the cameras' picture rate. It goes back up when the device cools.")
    }
}

/// What the capture system tells the rig. `ids` nil means every camera of the rig (they share one session).
public enum CameraHardwareEvent: Equatable, Sendable {
    /// Pictures stopped for a reason the system gave; they come back by themselves (`resumed`).
    case stopped(CameraHold, ids: Set<String>?)
    case resumed(ids: Set<String>?)
    /// The capture system reported an error: the rig asks for a restart.
    case failed(ids: Set<String>?)
    /// Heat: the lowest step the cameras may run at now (0 when the device is at ease).
    case pressure(step: Int)
}

/// The capture system as the rig uses it. Every call comes from the rig's one queue, never the main thread, and may take
/// as long as the system takes. Events may be sent from any thread.
public protocol CameraHardware: AnyObject {
    /// Asked before cameras are added, and again when the list of cameras changed.
    func ability() -> CameraRigAbility
    /// Adds this camera WITHOUT stopping the ones that run. While other cameras run it is added at the smallest step, so that
    /// adding it can never take the session over its budget; the rig then calls `fit`. `step` is where the first camera starts.
    /// Nil when the system refuses it. A cost over budget (hardware above 1) means it would not fit even at the smallest step:
    /// the camera was NOT added.
    func attach(_ id: String, step: Int) -> CameraCost?
    /// Removes only this camera.
    func detach(_ id: String)
    /// Puts every running camera on the first step at or after `step` that fits the budget (hardware not above 1, heat not
    /// above 1 where a step can help), reading the cost before the change is committed so a set-up over budget never runs.
    /// Returns the step reached and what it costs there (still above 1 at the last step: it does not fit).
    func fit(from step: Int) -> (step: Int, cost: CameraCost)
    /// How many pictures this camera has delivered so far (the rig watches that the number keeps growing).
    func delivered(_ id: String) -> Int
    /// Start again what should be running (after an error, or when the Studio comes back).
    func restart()
    var onEvent: (@Sendable (CameraHardwareEvent) -> Void)? { get set }
    /// The person's camera quality. A fixed size or rate is applied as it is: no step lowers it. Called before the cameras are
    /// (re)attached, with every camera detached.
    func setQuality(_ q: CameraQuality)
    /// What this camera can do of this quality (asked of the camera's real formats).
    func offer(_ id: String, quality q: CameraQuality) -> CameraQualityOffer
}

extension CameraHardware {
    public func setQuality(_ q: CameraQuality) {}
    public func offer(_ id: String, quality q: CameraQuality) -> CameraQualityOffer { .together }
}

/// Owns the decision for all Studio cameras: the person's switches go in (`want`, `release`), each camera's state comes out
/// (`onChange`). All work, and every call to the hardware, is on its own queue.
public final class CameraDirector: @unchecked Sendable {
    private let hardware: CameraHardware
    private let queue = DispatchQueue(label: "snapeye.camera.rig", qos: .userInitiated)
    private let log: @Sendable (String) -> Void
    private let watchEvery: TimeInterval?
    private var timer: DispatchSourceTimer?

    // Everything below is touched on `queue` only.
    private var wanted: [String] = []
    private var attached: [String] = []
    private var ability: CameraRigAbility?
    private var costStep = 0        // the step the hardware budget needs
    private var floorStep = 0       // the step heat asks for
    private var applied = 0         // the step the running cameras are on
    private var planHeld: [String: CameraHold] = [:]
    private var refused: [String: CameraHold] = [:]
    private var stops: [String: CameraHold] = [:]
    private var seen: [String: Int] = [:], quiet: [String: Int] = [:], moving: [String: Int] = [:]
    private var hadPicture = Set<String>(), stalled = Set<String>()
    private var failedFor: [String: Int] = [:]
    private var quality = CameraQuality.automatic
    private var aloneOnly = Set<String>()
    private var memoryHeld = false

    private let lock = NSLock()
    private var shown: [String: CameraState] = [:]
    private var change: (@Sendable ([String: CameraState]) -> Void)?

    /// Called on the rig's queue whenever a camera's state changed, with the state of every switched-on camera.
    public var onChange: (@Sendable ([String: CameraState]) -> Void)? {
        get { lock.lock(); defer { lock.unlock() }; return change }
        set { lock.lock(); change = newValue; lock.unlock() }
    }

    /// `watchEvery`: how often the rig checks that pictures keep arriving (nil: only when `tick()` is called, for tests).
    public init(hardware: CameraHardware, watchEvery: TimeInterval? = 1, log: @escaping @Sendable (String) -> Void = { _ in }) {
        self.hardware = hardware; self.watchEvery = watchEvery; self.log = log
        hardware.onEvent = { [weak self] e in self?.queue.async { self?.handle(e) } }
    }

    deinit { timer?.cancel() }

    /// The person switched this camera on.
    public func want(_ id: String) {
        queue.async { [self] in
            memoryHeld = false      // the person asked: try again
            guard !wanted.contains(id) else { return }
            wanted.append(id); startWatching(); replan("want \(id)")
        }
    }

    /// The person switched this camera off. Cameras that were waiting are tried again, and the picture goes back up the steps.
    public func release(_ id: String) {
        queue.async { [self] in
            guard wanted.contains(id) else { return }
            wanted.removeAll { $0 == id }
            drop(id); refused = [:]
            if wanted.isEmpty { timer?.cancel(); timer = nil }
            replan("release \(id)")
            settleStep()
        }
    }

    /// The person chose another camera quality. Every running camera is taken out and put back at the new quality, which stops
    /// its picture for a moment: a change of size cannot be made to a running multi-camera session without it.
    public func setQuality(_ q: CameraQuality) {
        queue.async { [self] in
            guard q != quality else { return }
            memoryHeld = false
            quality = q
            for id in attached { drop(id) }
            refused = [:]; costStep = 0; applied = 0
            hardware.setQuality(q)
            if !wanted.isEmpty { replan("quality \(q)") }
        }
    }

    /// The system warned the app about memory. At a heavy quality (4K or 60 pictures a second: `heavy`) every camera is stopped and
    /// says why, rather than waiting for the system to close SnapEye; nothing restarts by itself (a restart would run out again).
    /// At any other quality nothing changes: Automatic is as it was.
    public func memoryWarning(heavy: Bool) {
        queue.async { [self] in
            guard heavy, !wanted.isEmpty, !memoryHeld else { return }
            memoryHeld = true
            for id in attached { drop(id) }
            costStep = 0; applied = 0
            log("camera rig: memory warning at a heavy quality: cameras stopped")
            publish()
        }
    }

    /// The camera quality now.
    public var currentQuality: CameraQuality { queue.sync { quality } }

    /// The list of cameras changed (one was plugged in or removed): ask the system again what may run together.
    public func camerasChanged() {
        queue.async { [self] in ability = nil; if !wanted.isEmpty { replan("cameras changed") } }
    }

    /// The Studio is in front again: whatever stopped or could not start is tried once more. A camera the system paused (another
    /// part of the app or another app has it, the background, heat) is left to the system, which gives it back by itself: a
    /// restart here would take the camera from whoever has it now (the phone-as-camera link, say).
    public func nudge() {
        queue.async { [self] in
            let broken = stops.values.contains { !Self.systemPauses.contains($0) } || !stalled.isEmpty
            let retry = refused.values.contains(.unavailable)
            guard broken || retry else { return }
            refused = refused.filter { $0.value != .unavailable }
            if broken { hardware.restart() }
            replan("nudge")
        }
    }
    /// Stops the system ends by itself.
    static let systemPauses: Set<CameraHold> = [.inUseElsewhere, .background, .sharedScreen, .pressure]

    /// The state of every switched-on camera, as last published.
    public func states() -> [String: CameraState] { lock.lock(); defer { lock.unlock() }; return shown }

    /// Returns when everything asked so far has been done (tests).
    public func settle() { queue.sync {} }

    /// One look at the picture counters, as the timer does it (tests call it directly).
    public func tick() { queue.sync { self.watch() } }

    // MARK: on the queue

    /// The lowest step the cameras may start at: heat's, or the one the number of cameras asks for.
    private func heatFloor(running n: Int) -> Int { CameraPlan.startFloor(heat: floorStep, cameras: n, quality: quality) }
    private var step: Int { min(max(costStep, heatFloor(running: attached.count + 1)), CameraPlan.lastStep(quality: quality)) }
    /// A camera that does not fit says so in words that name the quality when the person fixed it.
    private var tooMuch: CameraHold { quality.isAutomatic ? .tooMuch : .qualityTooMuch }

    private func startWatching() {
        guard timer == nil, let every = watchEvery else { return }
        let t = DispatchSource.makeTimerSource(queue: queue)
        t.schedule(deadline: .now() + every, repeating: every)
        t.setEventHandler { [weak self] in self?.watch() }
        t.resume(); timer = t
    }

    private func drop(_ id: String) {
        if attached.contains(id) { hardware.detach(id); attached.removeAll { $0 == id } }
        stops[id] = nil; seen[id] = nil; quiet[id] = nil; moving[id] = nil; failedFor[id] = nil
        hadPicture.remove(id); stalled.remove(id)
    }

    private func replan(_ why: String) {
        if memoryHeld { for id in attached { drop(id) }; publish(); return }
        // A camera the system refuses leaves the plan, and the plan is made again without it (so a camera it was holding
        // back is not left waiting for nothing).
        for _ in 0...wanted.count {
            let a = ability ?? hardware.ability()
            if ability == nil { log("camera rig: multiCam=\(a.multiCam) independent=\(a.independent) sets=\(a.sets.map { $0.sorted() })") }
            ability = a
            // A fixed quality: a camera with no such picture is left out, one that has it only alone runs alone.
            aloneOnly = []
            if !quality.isAutomatic {
                for id in wanted where refused[id] == nil {
                    switch hardware.offer(id, quality: quality) {
                    case .none: refused[id] = .qualityNotOffered
                    case .aloneOnly: aloneOnly.insert(id)
                    case .together: break
                    }
                }
            }
            let plan = CameraPlan.choose(wanted: wanted.filter { refused[$0] == nil }, ability: a, alone: aloneOnly)
            planHeld = plan.held
            for id in attached where !plan.run.contains(id) { drop(id) }
            var refusedOne = false
            for id in plan.run where !attached.contains(id) { if !bring(id) { refusedOne = true; break } }
            if !refusedOne { break }
        }
        log("camera rig: \(why): running=\(attached) step=\(applied) held=\(planHeld.mapValues(\.rawValue)) refused=\(refused.mapValues(\.rawValue))")
        publish()
    }

    /// Adds one camera beside the running ones. Over the hardware budget, every camera goes down a step at a time; still
    /// over at the last step, the new camera is taken out again and the others go back to where they were.
    private func bring(_ id: String) -> Bool {
        let before = costStep
        guard let first = hardware.attach(id, step: step) else { refused[id] = .unavailable; return false }
        if first.hardware > 1 {      // not even the smallest picture fits beside the others: it was not added
            refused[id] = tooMuch; costStep = before; settleStep()
            return false
        }
        let fit = hardware.fit(from: heatFloor(running: attached.count + 1))
        costStep = fit.step; applied = fit.step
        log("camera rig: \(id) fits at step \(fit.step) (hardware \(fit.cost.hardware), heat \(fit.cost.pressure))")
        if fit.cost.hardware > 1 {
            hardware.detach(id); refused[id] = tooMuch; costStep = before
            settleStep()
            return false
        }
        attached.append(id); seen[id] = hardware.delivered(id); quiet[id] = 0
        return true
    }

    /// After a camera left, or heat changed: the ones still running go to the step they need now, found by asking the cost
    /// again (a camera leaving does not mean the others fit at the first step).
    private func settleStep() {
        guard !attached.isEmpty else { costStep = 0; applied = step; return }
        let fit = hardware.fit(from: heatFloor(running: attached.count))
        costStep = fit.step; applied = fit.step
    }

    private func handle(_ e: CameraHardwareEvent) {
        func each(_ ids: Set<String>?, _ body: (String) -> Void) { for id in attached where ids?.contains(id) ?? true { body(id) } }
        switch e {
        case .stopped(let hold, let ids):
            each(ids) { stops[$0] = hold; moving[$0] = 0; seen[$0] = hardware.delivered($0) }
        case .resumed(let ids):
            each(ids) { stops[$0] = nil; failedFor[$0] = nil; quiet[$0] = 0; stalled.remove($0) }
        case .failed(let ids):
            each(ids) { stops[$0] = .failed; failedFor[$0] = 0; moving[$0] = 0; seen[$0] = hardware.delivered($0) }
        case .pressure(let s):
            // Heat is reported again by every camera that leaves, every plan and every notification, mostly with the step it already
            // was; each `settleStep` reconfigures every running camera's session (a multi-camera commit stops all their pictures
            // for a moment). Only a change of step does that.
            let floor = min(max(s, 0), CameraPlan.steps.count - 1)       // kept for the note, whatever the quality
            if floor != floorStep { floorStep = floor; if !quality.isFullyFixed { settleStep() } }
        }
        log("camera rig: \(e)")
        publish()
    }

    /// Pictures are the truth: a camera that says nothing but delivers nothing is shown as stopped, and one that was
    /// reported stopped but delivers again is shown live. A failed camera is started again a few times, then given up.
    private func watch() {
        var restart = false
        for id in attached {
            let n = hardware.delivered(id), grew = n != seen[id]
            seen[id] = n
            if let stop = stops[id] {
                moving[id] = grew ? (moving[id] ?? 0) + 1 : 0
                if (moving[id] ?? 0) >= 2 { stops[id] = nil; failedFor[id] = nil; quiet[id] = 0 }
                else if stop == .failed {
                    let t = (failedFor[id] ?? 0) + 1
                    failedFor[id] = t
                    if [1, 3, 7, 15].contains(t) { restart = true }
                    if t > 20 { stops[id] = .unavailable }
                }
                continue
            }
            if grew { quiet[id] = 0; hadPicture.insert(id); stalled.remove(id) }
            else {
                let q = (quiet[id] ?? 0) + 1
                quiet[id] = q
                // A camera takes a moment to give its first picture; one that was running is noticed sooner.
                if q == (hadPicture.contains(id) ? 3 : 6) { stalled.insert(id); restart = true }
            }
        }
        if restart { hardware.restart() }
        publish()
    }

    private func publish() {
        var now: [String: CameraState] = [:]
        for id in wanted {
            if memoryHeld { now[id] = .held(.memory) }
            else if let h = planHeld[id] ?? refused[id] { now[id] = .held(h) }
            else if let h = stops[id] { now[id] = .held(h) }
            else if stalled.contains(id) { now[id] = .held(.noPicture) }
            else { now[id] = .live }
        }
        lock.lock()
        let changed = now != shown
        shown = now
        let tell = change
        lock.unlock()
        if changed { tell?(now) }
    }
}
