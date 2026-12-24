import XCTest
@testable import SnapEyeKit

/// A made-up capture system: it delivers pictures for the cameras that are attached, and can be told what the device allows,
/// what a set-up costs, and to stop, fail and come back. It also keeps the rule of a real phone when it is not a
/// multi-camera device: a camera attached while another still is takes the pictures away from the other one, silently.
final class FakeRig: CameraHardware, @unchecked Sendable {
    var onEvent: (@Sendable (CameraHardwareEvent) -> Void)?
    var able: CameraRigAbility
    var attached: [String] = []
    var counts: [String: Int] = [:]
    var silenced = Set<String>()
    var stoppedAll = false
    var refuse = Set<String>()
    var cost: (_ cameras: Int, _ step: Int) -> CameraCost = { _, _ in CameraCost() }
    var step = 0
    var calls: [String] = []
    var restarts = 0
    var onRestart: (() -> Void)?
    /// Times a set-up over the hardware budget was committed (a real device raises an error for the whole session then).
    var overBudgetCommits = 0
    /// The person's camera quality, and what each camera can do of it (default: everything, together).
    var quality = CameraQuality.automatic
    var offers: [String: CameraQualityOffer] = [:]
    var fitFrom: [Int] = []

    func setQuality(_ q: CameraQuality) { quality = q; calls.append("quality \(q.height.map(String.init) ?? "auto")/\(q.fps.map(String.init) ?? "auto")") }
    func offer(_ id: String, quality q: CameraQuality) -> CameraQualityOffer { offers[id] ?? .together }

    init(_ able: CameraRigAbility) { self.able = able }

    func ability() -> CameraRigAbility { able }
    func attach(_ id: String, step: Int) -> CameraCost? {
        calls.append("attach \(id)@\(step)")
        if refuse.contains(id) { return nil }
        if !able.multiCam && !able.independent && !able.free.contains(id) { silenced.formUnion(attached.filter { !able.free.contains($0) }) }
        // Like the real rig: beside running cameras the new one goes in at the smallest step, and is left out when even that is over.
        let last = CameraPlan.lastStep(quality: quality)
        let at = attached.isEmpty ? step : last
        let c = cost(attached.count + 1, at)
        if c.hardware > 1 && !attached.isEmpty { calls.append("refused \(id)"); return CameraCost(hardware: 9) }
        if c.hardware > 1 { overBudgetCommits += 1 }
        attached.append(id); self.step = at
        return c
    }
    func detach(_ id: String) { calls.append("detach \(id)"); attached.removeAll { $0 == id }; silenced.remove(id) }
    func fit(from step: Int) -> (step: Int, cost: CameraCost) {
        var s = step
        fitFrom.append(step)
        // A fixed quality is not lowered for heat (pressure); only the hardware budget can stop it.
        let heatMatters = !quality.isFullyFixed
        while cost(attached.count, s).hardware > 1 || (heatMatters && cost(attached.count, s).pressure > 1), s < CameraPlan.lastStep(quality: quality) { s += 1 }
        let c = cost(attached.count, s)
        if c.hardware > 1 { overBudgetCommits += 1 }
        calls.append("fit \(step)->\(s)"); self.step = s
        return (s, c)
    }
    func delivered(_ id: String) -> Int { counts[id] ?? 0 }
    func restart() { restarts += 1; onRestart?() }

    /// Time passes: every camera that can deliver gives pictures.
    func pump(_ n: Int = 3) { for id in attached where !stoppedAll && !silenced.contains(id) { counts[id, default: 0] += n } }
}

final class CameraRigTests: XCTestCase {
    let four = ["cam-front", "cam-back", "cam-ultrawide", "cam-tele"]

    func make(_ able: CameraRigAbility) -> (FakeRig, CameraDirector) {
        let rig = FakeRig(able)
        return (rig, CameraDirector(hardware: rig, watchEvery: nil))
    }
    /// Lets time pass and says which cameras gave new pictures meanwhile.
    func delivering(_ rig: FakeRig, _ d: CameraDirector) -> Set<String> {
        d.settle()
        let before = rig.counts
        rig.pump(); d.tick()
        return Set(rig.counts.filter { $0.value > (before[$0.key] ?? 0) }.keys)
    }
    func holds(_ d: CameraDirector) -> [String: CameraHold] { d.settle(); return d.states().compactMapValues(\.hold) }
    func live(_ d: CameraDirector) -> Set<String> { d.settle(); return Set(d.states().filter { $0.value == .live }.keys) }

    // MARK: the owner's report

    /// "Only the last camera added stays updating": starting camera B leaves camera A delivering, and A is never taken out.
    func testStartingASecondCameraLeavesTheFirstDelivering() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [["cam-front", "cam-back"]]))
        d.want("cam-front")
        XCTAssertEqual(delivering(rig, d), ["cam-front"])
        d.want("cam-back")
        XCTAssertEqual(delivering(rig, d), ["cam-front", "cam-back"], "both keep giving pictures")
        XCTAssertEqual(delivering(rig, d), ["cam-front", "cam-back"])
        XCTAssertFalse(rig.calls.contains("detach cam-front"), "the first camera was never taken out: \(rig.calls)")
        XCTAssertEqual(live(d), ["cam-front", "cam-back"])
    }

    func testFourCamerasInASupportedSetAllDeliver() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        for (i, id) in four.enumerated() {
            d.want(id)
            XCTAssertEqual(delivering(rig, d), Set(four.prefix(i + 1)), "after switching on \(id)")
        }
        XCTAssertEqual(live(d), Set(four)); XCTAssertTrue(holds(d).isEmpty)
        XCTAssertFalse(rig.calls.contains { $0.hasPrefix("detach") }, "\(rig.calls)")
    }

    /// A camera the system does not allow beside the others is reported in words and does not pose as live; the others keep
    /// delivering; and it starts by itself when the one in its way is switched off.
    func testACameraThatCannotJoinIsReportedAndStartsWhenItCan() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [["cam-front", "cam-back"], ["cam-back", "cam-tele"]]))
        d.want("cam-front"); d.want("cam-back"); d.want("cam-tele")
        XCTAssertEqual(holds(d), ["cam-tele": .notTogether])
        XCTAssertEqual(live(d), ["cam-front", "cam-back"])
        XCTAssertEqual(delivering(rig, d), ["cam-front", "cam-back"])
        XCTAssertFalse(rig.calls.contains { $0.hasPrefix("attach cam-tele") }, "it was not even tried: \(rig.calls)")
        XCTAssertFalse(CameraHold.notTogether.words.isEmpty)
        d.release("cam-front")
        XCTAssertEqual(live(d), ["cam-back", "cam-tele"], "the waiting camera started by itself")
        XCTAssertEqual(delivering(rig, d), ["cam-back", "cam-tele"])
        XCTAssertFalse(rig.calls.contains("detach cam-back"), "the camera that stayed on was not interrupted: \(rig.calls)")
    }

    func testSwitchingOneCameraOffLeavesTheOthers() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        four.forEach(d.want)
        d.release("cam-back")
        XCTAssertEqual(delivering(rig, d), ["cam-front", "cam-ultrawide", "cam-tele"])
        XCTAssertEqual(rig.calls.filter { $0.hasPrefix("detach") }, ["detach cam-back"])
        XCTAssertNil(d.states()["cam-back"], "a camera that is off has no state")
    }

    // MARK: devices that run one camera at a time

    /// The newest camera has the device, as before; but the older one says it is paused instead of showing a stale picture
    /// as live, and comes back by itself.
    func testOnADeviceWithOneCameraAtATimeTheOlderCameraSaysItIsPaused() {
        let (rig, d) = make(CameraRigAbility(multiCam: false))
        d.want("cam-front"); d.want("cam-back")
        XCTAssertEqual(holds(d), ["cam-front": .oneAtATime])
        XCTAssertEqual(delivering(rig, d), ["cam-back"])
        XCTAssertTrue(rig.silenced.isEmpty, "the paused camera was taken out first, not left to be cut off by the system")
        d.release("cam-back")
        XCTAssertEqual(live(d), ["cam-front"])
        XCTAssertEqual(delivering(rig, d), ["cam-front"])
    }

    func testAGeneratedPictureRunsBesideAnything() {
        let (rig, d) = make(CameraRigAbility(multiCam: false, free: ["cam-test"]))
        d.want("cam-front"); d.want("cam-test"); d.want("cam-back")
        XCTAssertEqual(holds(d), ["cam-front": .oneAtATime])
        XCTAssertEqual(delivering(rig, d), ["cam-test", "cam-back"])
    }

    /// A Mac lets every camera have a session of its own.
    func testOnAMacEveryCameraRuns() {
        let (rig, d) = make(CameraRigAbility(multiCam: false, independent: true))
        ["a", "b", "c"].forEach(d.want)
        XCTAssertEqual(delivering(rig, d), ["a", "b", "c"]); XCTAssertTrue(holds(d).isEmpty)
    }

    // MARK: the hardware budget

    /// Over budget, every camera goes down the steps in order; the first step that fits is kept.
    func testOverBudgetTheCamerasStepDownInOrder() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        rig.cost = { cameras, step in CameraCost(hardware: Float(cameras) * 0.45 - Float(step) * 0.2) }   // three cameras fit from step 2
        d.want("cam-front"); d.want("cam-back")
        XCTAssertEqual(live(d), ["cam-front", "cam-back"]); XCTAssertEqual(rig.step, 0)
        d.want("cam-tele")
        XCTAssertEqual(live(d), ["cam-front", "cam-back", "cam-tele"])
        XCTAssertEqual(rig.step, 2, "\(rig.calls)")
        XCTAssertEqual(rig.calls.suffix(2), ["attach cam-tele@1", "fit 1->2"])
        XCTAssertEqual(rig.overBudgetCommits, 0, "no set-up over budget was ever committed: \(rig.calls)")
        XCTAssertEqual(CameraPlan.steps.map(\.fps), [30, 24, 15, 15]); XCTAssertEqual(CameraPlan.steps.map(\.maxHeight), [720, 720, 720, 540])
        // One fewer: the picture goes back up.
        d.release("cam-tele")
        XCTAssertEqual(live(d), ["cam-front", "cam-back"]); XCTAssertEqual(rig.step, 0, "\(rig.calls)")
    }

    /// Switching one camera off must not put the rest back on a picture size that is over the budget.
    func testSwitchingOneOffKeepsTheOthersOnTheStepTheyNeed() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        rig.cost = { cams, step in CameraCost(hardware: Float(cams) * (0.39 - Float(step) * 0.05)) }   // 4 cameras need step 3, 3 need step 2, 2 fit at 0
        four.forEach(d.want)
        XCTAssertEqual(live(d), Set(four)); XCTAssertEqual(rig.step, 3, "\(rig.calls)")
        d.release("cam-tele")
        XCTAssertEqual(live(d), ["cam-front", "cam-back", "cam-ultrawide"])
        XCTAssertEqual(rig.step, 2, "three still need step 2, not 0: \(rig.calls)")
        d.release("cam-ultrawide"); d.settle()
        XCTAssertEqual(rig.step, 0, "two fit at the first step again")
        XCTAssertEqual(rig.overBudgetCommits, 0, "\(rig.calls)")
    }

    func testACameraThatDoesNotFitAtAnyStepWaitsAndTheOthersGoBackToTheirStep() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        rig.cost = { cameras, _ in CameraCost(hardware: cameras >= 3 ? 1.4 : 0.6) }
        d.want("cam-front"); d.want("cam-back"); d.want("cam-tele")
        XCTAssertEqual(holds(d), ["cam-tele": .tooMuch])
        XCTAssertEqual(rig.attached, ["cam-front", "cam-back"]); XCTAssertEqual(rig.step, 0, "\(rig.calls)")
        XCTAssertEqual(delivering(rig, d), ["cam-front", "cam-back"])
        d.release("cam-back")
        XCTAssertEqual(live(d), ["cam-front", "cam-tele"], "with room again it starts by itself")
    }

    /// A set-up that would overheat goes down the steps, but is not refused for that alone.
    func testASetUpThatRunsHotStepsDownButStillRuns() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        rig.cost = { cameras, step in CameraCost(hardware: 0.5, pressure: cameras >= 2 && step < 1 ? 1.2 : 0.8) }
        d.want("cam-front"); d.want("cam-back")
        XCTAssertEqual(live(d), ["cam-front", "cam-back"]); XCTAssertEqual(rig.step, 1)
    }

    func testHeatLowersTheRateAndEaseRaisesIt() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.want("cam-back"); d.settle()
        rig.onEvent?(.pressure(step: 2)); d.settle()
        XCTAssertEqual(rig.step, 2); XCTAssertEqual(live(d), ["cam-front", "cam-back"])
        rig.onEvent?(.pressure(step: 0)); d.settle()
        XCTAssertEqual(rig.step, 0)
    }


    // MARK: heat reported again (design/STUDIO-HEAT.md, "Reconfiguring")

    /// Heat is reported again by every camera that leaves, every plan and every thermal notification, mostly with the step it
    /// already was. Each of those reconfigured every running camera's session (`fit`); only a change of step may.
    func testHeatReportedAgainAtTheSameStepDoesNotReconfigureTheCameras() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.want("cam-back"); d.want("cam-ultrawide"); d.settle()
        rig.onEvent?(.pressure(step: 1)); d.settle()
        let fits = { rig.calls.filter { $0.hasPrefix("fit") }.count }
        let before = fits()
        for _ in 0..<20 { rig.onEvent?(.pressure(step: 1)); d.settle() }     // a warm phone: twenty reports of "fair"
        XCTAssertEqual(fits(), before, "same step again: nothing reconfigured (it was 20 full multi-camera reconfigurations)")
        rig.onEvent?(.pressure(step: 2)); d.settle()
        XCTAssertEqual(fits(), before + 1, "a new step is one reconfiguration")
        XCTAssertEqual(rig.step, 2)
        rig.onEvent?(.pressure(step: 0)); d.settle()
        XCTAssertEqual(fits(), before + 2); XCTAssertEqual(rig.step, 1, "three cameras come back up to 24, not 30")
    }

    // MARK: heat budget (design/STUDIO-HEAT.md)

    /// Three or more cameras start at 24 pictures a second; one or two at 30. Every step stays at 720 lines or under, so no
    /// camera is ever asked for more than the engine is fed.
    func testThreeCamerasStartOneStepDownAndTwoDoNot() {
        XCTAssertEqual((0...6).map { CameraPlan.startStep(cameras: $0) }, [0, 0, 0, 1, 1, 1, 1])
        XCTAssertTrue(CameraPlan.steps.allSatisfy { $0.maxHeight <= 720 && $0.fps <= 30 })
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.want("cam-back"); d.settle()
        XCTAssertEqual(rig.step, 0, "two cameras: \(rig.calls)")
        d.want("cam-ultrawide"); d.settle()
        XCTAssertEqual(rig.step, 1, "the third camera takes every camera to 24: \(rig.calls)")
        d.release("cam-ultrawide"); d.settle()
        XCTAssertEqual(rig.step, 0, "and back to 30 when it leaves")
    }

    /// The device's own heat report maps to the steps one to one (nominal, fair, serious, critical), whatever the number, and
    /// says so in words from the first step down.
    func testTheDevicesHeatReportMapsToSteps() {
        XCTAssertEqual([0, 1, 2, 3].map { CameraThermal.step(forState: $0) }, [0, 1, 2, 3])
        XCTAssertEqual(CameraThermal.step(forState: -4), 0); XCTAssertEqual(CameraThermal.step(forState: 9), CameraPlan.steps.count - 1)
        XCTAssertNil(CameraThermal.note(step: 0))
        XCTAssertNotNil(CameraThermal.note(step: 1)); XCTAssertNotNil(CameraThermal.note(step: 2))
        XCTAssertNotEqual(CameraThermal.note(step: 1), CameraThermal.note(step: 3))
    }

    // MARK: stops

    /// The camera is taken by something else: every camera says so, none poses as live, and all clear when it comes back.
    func testAnInterruptionIsShownAndClears() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.want("cam-back"); d.settle()
        rig.stoppedAll = true
        rig.onEvent?(.stopped(.inUseElsewhere, ids: nil))
        XCTAssertEqual(holds(d), ["cam-front": .inUseElsewhere, "cam-back": .inUseElsewhere])
        XCTAssertTrue(delivering(rig, d).isEmpty)
        rig.stoppedAll = false
        rig.onEvent?(.resumed(ids: nil))
        XCTAssertTrue(holds(d).isEmpty)
        XCTAssertEqual(delivering(rig, d), ["cam-front", "cam-back"])
    }

    /// Coming back to the Studio does not take the camera from whoever has it now (the Camera tab, the phone-as-camera link):
    /// the system gives it back when they stop. A failed camera is started again.
    func testComingBackToTheStudioLeavesASystemPauseToTheSystem() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.settle()
        rig.onEvent?(.stopped(.inUseElsewhere, ids: nil))
        d.nudge(); d.settle()
        XCTAssertEqual(rig.restarts, 0)
        XCTAssertEqual(holds(d), ["cam-front": .inUseElsewhere])
        rig.onEvent?(.failed(ids: nil))
        d.nudge(); d.settle()
        XCTAssertEqual(rig.restarts, 1)
    }

    /// The "came back" notice is lost: pictures arriving again are enough.
    func testPicturesArrivingAgainClearAStop() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.settle()
        rig.onEvent?(.stopped(.background, ids: nil))
        XCTAssertEqual(holds(d), ["cam-front": .background])
        _ = delivering(rig, d); _ = delivering(rig, d)
        XCTAssertTrue(holds(d).isEmpty)
    }

    /// An error from the capture system: the camera says it stopped, a restart is asked for, and it is live again after it.
    func testAFailureIsRestartedAndRecovers() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.want("cam-back"); d.settle()
        rig.stoppedAll = true
        rig.onEvent?(.failed(ids: nil))
        XCTAssertEqual(holds(d), ["cam-front": .failed, "cam-back": .failed])
        rig.onRestart = { [unowned rig] in rig.stoppedAll = false; rig.onEvent?(.resumed(ids: nil)) }
        d.tick()
        XCTAssertEqual(rig.restarts, 1)
        XCTAssertTrue(holds(d).isEmpty)
        XCTAssertEqual(delivering(rig, d), ["cam-front", "cam-back"])
    }

    /// A failure that does not recover ends in a plain state, not in "starting again" for ever, and not in a frozen picture.
    func testAFailureThatDoesNotRecoverIsReported() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.settle()
        rig.stoppedAll = true
        rig.onEvent?(.failed(ids: nil)); d.settle()
        for _ in 0..<25 { d.tick() }
        XCTAssertEqual(rig.restarts, 4, "tried a few times, further apart")
        XCTAssertEqual(holds(d), ["cam-front": .unavailable])
    }

    /// Nothing reported a stop, but no picture arrives (the case that used to look live): the camera says so, a restart is
    /// tried, and it clears when pictures come.
    func testACameraThatSilentlyStopsDeliveringIsNoticed() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.want("cam-back")
        XCTAssertEqual(delivering(rig, d), ["cam-front", "cam-back"])
        rig.silenced = ["cam-front"]
        for _ in 0..<3 { _ = delivering(rig, d) }
        XCTAssertEqual(holds(d), ["cam-front": .noPicture])
        XCTAssertEqual(live(d), ["cam-back"]); XCTAssertEqual(rig.restarts, 1)
        rig.silenced = []
        _ = delivering(rig, d)
        XCTAssertTrue(holds(d).isEmpty)
    }

    /// A camera the system refuses says so; it does not keep an older camera paused for nothing.
    func testARefusedCameraIsReportedAndDoesNotHoldTheOthersBack() {
        let (rig, d) = make(CameraRigAbility(multiCam: false))
        rig.refuse = ["cam-back"]
        d.want("cam-front"); d.want("cam-back")
        XCTAssertEqual(holds(d), ["cam-back": .unavailable])
        XCTAssertEqual(delivering(rig, d), ["cam-front"])
        rig.refuse = []
        d.nudge()
        XCTAssertEqual(holds(d), ["cam-front": .oneAtATime], "tried again when the Studio comes back")
    }

    func testStatesArePublishedOnEveryChange() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [["a", "b"]]))
        let seen = Seen()
        d.onChange = { seen.add($0) }
        d.want("a"); d.want("b"); d.want("c"); d.settle()
        XCTAssertEqual(seen.all.last, ["a": .live, "b": .live, "c": .held(.notTogether)])
        rig.onEvent?(.stopped(.pressure, ids: nil)); d.settle()
        XCTAssertEqual(seen.all.last, ["a": .held(.pressure), "b": .held(.pressure), "c": .held(.notTogether)])
    }
    final class Seen: @unchecked Sendable {
        private let lock = NSLock(); private var list: [[String: CameraState]] = []
        func add(_ s: [String: CameraState]) { lock.lock(); list.append(s); lock.unlock() }
        var all: [[String: CameraState]] { lock.lock(); defer { lock.unlock() }; return list }
    }

    // MARK: formats and words

    func testTheFormatForEachStep() {
        func f(_ w: Int, _ h: Int, _ max: Double, binned: Bool = false, multi: Bool = true) -> CameraFormatInfo {
            CameraFormatInfo(width: w, height: h, minFPS: 1, maxFPS: max, binned: binned, multiCam: multi)
        }
        let formats = [f(3840, 2160, 60, multi: false), f(1920, 1080, 60), f(1280, 720, 60), f(1280, 720, 30, binned: true), f(1280, 720, 30),
                       f(960, 720, 30), f(1280, 720, 240, multi: false), f(640, 480, 30), f(960, 540, 30)]
        XCTAssertEqual(CameraPlan.pickFormat(formats, step: CameraPlan.steps[0], multiCam: true), 3, "720p, binned, the lowest top rate")
        XCTAssertEqual(CameraPlan.pickFormat(formats, step: CameraPlan.steps[3], multiCam: true), 8, "the smaller picture at the last step")
        XCTAssertEqual(CameraPlan.pickFormat([f(1920, 1080, 30), f(1920, 1440, 30)], step: CameraPlan.steps[0], multiCam: true), 0, "nothing small enough: the smallest there is")
        XCTAssertNil(CameraPlan.pickFormat([f(1280, 720, 30, multi: false)], step: CameraPlan.steps[0], multiCam: true))
        XCTAssertEqual(CameraPlan.pickFormat([f(1280, 720, 30, multi: false)], step: CameraPlan.steps[0], multiCam: false), 0)
        XCTAssertEqual(CameraPlan.rate(for: CameraPlan.steps[0], in: f(1280, 720, 24)), 24, "never a rate the format cannot do")
        XCTAssertEqual(CameraPlan.rate(for: CameraPlan.steps[2], in: f(1280, 720, 30)), 15)
    }

    func testEveryHoldHasWordsAndABadge() {
        for h in CameraHold.allCases {
            XCTAssertGreaterThan(h.words.count, 20, "\(h)"); XCTAssertFalse(h.badge.isEmpty, "\(h)")
        }
        XCTAssertEqual(Set(CameraHold.allCases.map(\.words)).count, CameraHold.allCases.count, "each reason reads differently")
    }

    /// The fault was one capture session per camera. The Studio's cameras on iPhone and iPad go through the one rig: no
    /// source file of the app makes a capture session of its own for a Studio camera.
    func testStudioCamerasShareOneRig() throws {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { root.deleteLastPathComponent() }          // apple/
        let app = root.appendingPathComponent("iOS/App")
        let rig = try String(contentsOf: app.appendingPathComponent("StudioCameraRig.swift"), encoding: .utf8)
        XCTAssertTrue(rig.contains("AVCaptureMultiCamSession()"), "the rig uses the system's multi-camera session")
        for file in ["CameraSources.swift", "StudioScreen.swift"] {
            let text = try String(contentsOf: app.appendingPathComponent(file), encoding: .utf8)
            XCTAssertFalse(text.contains("AVCaptureSession()") || text.contains("AVCaptureMultiCamSession()"), "\(file) makes a capture session of its own")
        }
    }
}
