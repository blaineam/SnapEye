import XCTest
@testable import SnapEyeKit

/// The person's own camera quality (design/STUDIO-CAMERA-QUALITY.md): Automatic is what ran before; a fixed choice is never lowered
/// by heat or by the number of cameras, is offered only where the device can do it, and is shown with a reason where it cannot.
final class CameraQualityTests: XCTestCase {
    let four = ["cam-front", "cam-back", "cam-ultrawide", "cam-tele"]
    func f(_ w: Int, _ h: Int, _ lo: Double = 1, _ hi: Double = 30, binned: Bool = false, multi: Bool = true) -> CameraFormatInfo {
        CameraFormatInfo(width: w, height: h, minFPS: lo, maxFPS: hi, binned: binned, multiCam: multi)
    }
    func make(_ able: CameraRigAbility) -> (FakeRig, CameraDirector) {
        let rig = FakeRig(able)
        return (rig, CameraDirector(hardware: rig, watchEvery: nil))
    }
    func states(_ d: CameraDirector) -> [String: CameraState] { d.settle(); return d.states() }

    // MARK: Automatic is unchanged

    func testAutomaticIsTheStepsAsTheyWere() {
        let q = CameraQuality.automatic
        XCTAssertTrue(q.isAutomatic); XCTAssertFalse(q.isFullyFixed)
        for i in 0..<CameraPlan.steps.count { XCTAssertEqual(CameraPlan.step(i, quality: q), CameraPlan.steps[i]) }
        XCTAssertEqual(CameraPlan.lastStep(quality: q), CameraPlan.steps.count - 1)
        for (heat, n) in [(0, 1), (0, 3), (2, 2), (3, 5)] {
            XCTAssertEqual(CameraPlan.startFloor(heat: heat, cameras: n, quality: q), max(heat, CameraPlan.startStep(cameras: n)))
        }
        let formats = [f(1920, 1080, 1, 60), f(1280, 720, 1, 30, binned: true), f(960, 540)]
        XCTAssertEqual(CameraPlan.pickFormat(formats, step: CameraPlan.steps[0], multiCam: true, quality: q),
                       CameraPlan.pickFormat(formats, step: CameraPlan.steps[0], multiCam: true))
        XCTAssertEqual(CameraThermal.note(step: 2, quality: q), CameraThermal.note(step: 2))
    }

    // MARK: A fixed choice is not lowered

    func testAFixedQualityIsTheSameOnEveryStep() {
        let q = CameraQuality(height: 1080, fps: 30)
        XCTAssertTrue(q.isFullyFixed)
        for i in 0..<CameraPlan.steps.count { XCTAssertEqual(CameraPlan.step(i, quality: q), CameraFormatStep(maxHeight: 1080, fps: 30)) }
        XCTAssertEqual(CameraPlan.lastStep(quality: q), 0)
        for (heat, n) in [(0, 1), (0, 3), (3, 2), (3, 6)] { XCTAssertEqual(CameraPlan.startFloor(heat: heat, cameras: n, quality: q), 0, "heat \(heat), \(n) cameras") }
    }

    func testAHalfFixedQualityFollowsTheStepsInTheOtherPart() {
        let size = CameraQuality(height: 1080)
        XCTAssertEqual(CameraPlan.step(0, quality: size), CameraFormatStep(maxHeight: 1080, fps: 30))
        XCTAssertEqual(CameraPlan.step(2, quality: size), CameraFormatStep(maxHeight: 1080, fps: 15), "the rate left on Automatic still goes down")
        XCTAssertEqual(CameraPlan.step(3, quality: size).maxHeight, 1080, "the size never does")
        let rate = CameraQuality(fps: 24)
        XCTAssertEqual(CameraPlan.step(3, quality: rate), CameraFormatStep(maxHeight: 540, fps: 24))
        XCTAssertEqual(CameraPlan.startFloor(heat: 2, cameras: 1, quality: size), 2)
    }

    /// Three cameras start one step down and heat steps further down under Automatic; with a fixed quality the director never asks
    /// the hardware for anything but the first step, and the heat reports change nothing.
    func testHeatAndCameraCountDoNotLowerAFixedQuality() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.setQuality(CameraQuality(height: 1080, fps: 30))
        d.want("cam-front"); d.want("cam-back"); d.want("cam-ultrawide"); d.settle()
        XCTAssertEqual(rig.step, 0, "three cameras do not start one step down: \(rig.calls)")
        for s in [1, 2, 3] { rig.onEvent?(.pressure(step: s)); d.settle(); XCTAssertEqual(rig.step, 0, "heat step \(s)") }
        XCTAssertEqual(Set(rig.fitFrom), [0], "every fit asked from the first step: \(rig.fitFrom)")
        XCTAssertEqual(d.states().values.filter { $0 == .live }.count, 3)
        // Same set-up on Automatic goes down, so the test can tell.
        let (rig2, d2) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d2.want("cam-front"); d2.want("cam-back"); d2.want("cam-ultrawide"); d2.settle()
        rig2.onEvent?(.pressure(step: 3)); d2.settle()
        XCTAssertEqual(rig2.step, 3)
    }

    /// Heat the hardware reports as a cost over 1 ("can run for a while, then the system stops it") does not lower a fixed quality
    /// either; only the budget it cannot run at all over does, and then the camera waits and says why.
    func testAHotCostDoesNotLowerAFixedQualityButAnOverBudgetOneRefusesTheCamera() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        rig.cost = { cameras, step in CameraCost(hardware: 0.5, pressure: cameras >= 2 && step < 1 ? 1.2 : 0.8) }
        d.setQuality(CameraQuality(height: 720, fps: 30))
        d.want("cam-front"); d.want("cam-back"); d.settle()
        XCTAssertEqual(rig.step, 0); XCTAssertEqual(d.states(), ["cam-front": .live, "cam-back": .live])
        // Over the hardware budget at that quality: nothing is stepped down; the new camera waits with the quality's words.
        rig.cost = { cameras, step in CameraCost(hardware: Float(cameras) * 0.45 - Float(step) * 0.2) }
        d.want("cam-ultrawide"); d.settle()
        XCTAssertEqual(d.states()["cam-ultrawide"], .held(.qualityTooMuch), "\(rig.calls)")
        XCTAssertEqual(d.states()["cam-front"], .live); XCTAssertEqual(rig.step, 0)
        XCTAssertEqual(rig.overBudgetCommits, 0)
        // The same on Automatic goes down a step instead.
        d.setQuality(.automatic); d.settle()
        XCTAssertEqual(d.states()["cam-ultrawide"], .live, "\(rig.calls)")
        XCTAssertGreaterThan(rig.step, 0)
    }

    // MARK: Apply live

    func testChangingTheQualityPutsTheRunningCamerasBackAtTheNewOne() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.want("cam-back"); d.settle()
        rig.calls = []
        d.setQuality(CameraQuality(height: 1080, fps: 24)); d.settle()
        XCTAssertEqual(rig.quality, CameraQuality(height: 1080, fps: 24))
        let order = rig.calls.filter { $0.hasPrefix("detach") || $0.hasPrefix("quality") || $0.hasPrefix("attach") }
        XCTAssertEqual(order, ["detach cam-front", "detach cam-back", "quality 1080/24", "attach cam-front@0", "attach cam-back@0"].map { $0 }, "\(rig.calls)")
        XCTAssertEqual(d.states(), ["cam-front": .live, "cam-back": .live])
        XCTAssertEqual(d.currentQuality, CameraQuality(height: 1080, fps: 24))
        rig.calls = []
        d.setQuality(CameraQuality(height: 1080, fps: 24)); d.settle()
        XCTAssertEqual(rig.calls, [], "the same quality again changes nothing")
    }

    // MARK: Only what the device offers

    func testACameraWithNoSuchPictureWaitsAndTheOthersRun() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        rig.offers = ["cam-tele": CameraQualityOffer.none]
        d.setQuality(CameraQuality(height: 2160, fps: 30))
        d.want("cam-front"); d.want("cam-tele"); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .live, "cam-tele": .held(.qualityNotOffered)])
        XCTAssertEqual(CameraHold.qualityNotOffered.badge, tr("Stopped"))
        // Automatic needs nothing special from the camera.
        d.setQuality(.automatic); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .live, "cam-tele": .live])
    }

    /// A picture the system does not allow in a multi-camera session runs only alone: the newest camera has the cameras, the
    /// others say why; when it leaves they come back.
    func testAPictureThatOnlyRunsAloneTakesTheCamerasAndGivesThemBack() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        rig.offers = ["cam-back": .aloneOnly]
        d.setQuality(CameraQuality(height: 2160, fps: 30))
        d.want("cam-front"); d.want("cam-ultrawide"); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .live, "cam-ultrawide": .live])
        d.want("cam-back"); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .held(.qualityAlone), "cam-ultrawide": .held(.qualityAlone), "cam-back": .live], "\(rig.calls)")
        XCTAssertEqual(rig.attached, ["cam-back"])
        d.release("cam-back"); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .live, "cam-ultrawide": .live])
        // A camera that only runs alone, switched on while others run, waits instead of taking them.
        d.want("cam-back"); d.release("cam-front"); d.settle()
        XCTAssertNotNil(d.states()["cam-back"])
    }

    func testChooseWithCamerasThatRunOnlyAlone() {
        let a = CameraRigAbility(multiCam: true, sets: [Set(four)])
        var r = CameraPlan.choose(wanted: ["cam-front", "cam-back"], ability: a, alone: ["cam-back"])
        XCTAssertEqual(r.run, ["cam-back"]); XCTAssertEqual(r.held, ["cam-front": .qualityAlone])
        r = CameraPlan.choose(wanted: ["cam-back", "cam-front", "cam-tele"], ability: a, alone: ["cam-back"])
        XCTAssertEqual(r.run, ["cam-front", "cam-tele"]); XCTAssertEqual(r.held, ["cam-back": .qualityAlone], "the older camera waits for the newer ones")
        XCTAssertEqual(CameraPlan.choose(wanted: ["cam-front", "cam-back"], ability: a).run, ["cam-front", "cam-back"], "no restriction: unchanged")
        // A Mac runs every camera in its own session whatever the picture.
        let mac = CameraRigAbility(multiCam: false, independent: true)
        XCTAssertEqual(CameraPlan.choose(wanted: ["x", "y"], ability: mac, alone: ["y"]).run, ["x", "y"])
    }

    func testAFixedHeightIsExactAndNeverBecomesASmallerPicture() {
        let formats = [f(3840, 2160, 1, 30, multi: false), f(1920, 1080, 1, 60), f(1280, 720, 1, 30, binned: true), f(1920, 1440, 1, 30), f(960, 540)]
        let s4k = CameraFormatStep(maxHeight: 2160, fps: 30)
        XCTAssertEqual(CameraPlan.pickFormat(formats, step: s4k, multiCam: false, quality: CameraQuality(height: 2160)), 0)
        XCTAssertNil(CameraPlan.pickFormat(formats, step: s4k, multiCam: true, quality: CameraQuality(height: 2160)),
                     "not offered in a multi-camera session; never 1080p in its place")
        XCTAssertNil(CameraPlan.pickFormat([f(1920, 1080), f(1280, 720)], step: s4k, multiCam: false, quality: CameraQuality(height: 2160)))
        XCTAssertEqual(CameraPlan.pickFormat(formats, step: CameraFormatStep(maxHeight: 1080, fps: 30), multiCam: true, quality: CameraQuality(height: 1080)), 1)
        XCTAssertNil(CameraPlan.pickFormat(formats, step: CameraFormatStep(maxHeight: 1440, fps: 30), multiCam: true, quality: CameraQuality(height: 1440)), "4:3 is not the Studio's shape")
        // Automatic keeps its old way: the nearest smaller picture.
        XCTAssertEqual(CameraPlan.pickFormat(formats, step: CameraPlan.steps[0], multiCam: true, quality: .automatic), 2)
    }

    func testWhatACameraOffersOfAQuality() {
        let formats = [f(3840, 2160, 1, 30, multi: false), f(1920, 1080, 1, 60), f(1280, 720, 1, 30)]
        XCTAssertEqual(CameraPlan.offer(formats, quality: CameraQuality(height: 2160, fps: 30), multiCamDevice: true), .aloneOnly)
        XCTAssertEqual(CameraPlan.offer(formats, quality: CameraQuality(height: 2160, fps: 30), multiCamDevice: false), .together, "a device without multi-camera runs one camera anyway")
        XCTAssertEqual(CameraPlan.offer(formats, quality: CameraQuality(height: 1080, fps: 30), multiCamDevice: true), .together)
        XCTAssertEqual(CameraPlan.offer(formats, quality: CameraQuality(height: 720, fps: 60), multiCamDevice: true), .none, "that size is not offered at that rate")
        XCTAssertEqual(CameraPlan.offer(formats, quality: CameraQuality(height: 540), multiCamDevice: true), .none)
        XCTAssertEqual(CameraPlan.offer(formats, quality: .automatic, multiCamDevice: true), .together)
        XCTAssertEqual(CameraPlan.offer(formats, quality: CameraQuality(fps: 24), multiCamDevice: true), .together)
    }

    func testTheMenusShowOnlyWhatTheDeviceCanDoWithTheReason() {
        let back = [f(3840, 2160, 1, 30, multi: false), f(1920, 1080, 1, 60), f(1280, 720, 1, 30), f(960, 540)]
        let front = [f(1920, 1080), f(1280, 720)]
        var sizes = CameraQualityMenu.sizes(cameras: [back, front], rate: nil, multiCamDevice: true)
        XCTAssertEqual(sizes.map(\.value), [540, 720, 1080, 2160])
        XCTAssertEqual(sizes.map(\.available), [true, true, true, true])
        XCTAssertEqual(sizes.last?.note, tr("Works with one camera at a time on this device."))
        XCTAssertNil(sizes[2].note)
        sizes = CameraQualityMenu.sizes(cameras: [front], rate: nil, multiCamDevice: true)
        XCTAssertEqual(sizes.map(\.available), [false, true, true, false])
        XCTAssertEqual(sizes[3].note, tr("No camera on this device offers this size."))
        // The rates for the size chosen: 60 is never in the list; 15 and 24 only where a format can do them.
        let rates = CameraQualityMenu.rates(cameras: [[f(1920, 1080, 20, 30), f(3840, 2160, 24, 30, multi: false)]], height: 1080, multiCamDevice: true)
        XCTAssertEqual(rates.map(\.value), [15, 24, 30, 60]); XCTAssertEqual(rates.map(\.available), [false, true, true, false], "no format does 60 at 1080p: off, with a reason")
        XCTAssertNotNil(rates[3].note)
        // 60 where a camera's multi-camera format does it; only alone where only a non-multi-camera format does.
        let cams = [[f(1920, 1080, 1, 60), f(3840, 2160, 1, 30, multi: false)]]
        XCTAssertEqual(CameraQualityMenu.rates(cameras: cams, height: 1080, multiCamDevice: true).map(\.available), [true, true, true, true])
        XCTAssertFalse(CameraQualityMenu.rates(cameras: cams, height: 2160, multiCamDevice: true)[3].available, "4K does 30 here: no 4K at 60")
        let only = [[f(1920, 1080, 1, 60, multi: false), f(1280, 720, 1, 30)]]
        XCTAssertEqual(CameraQualityMenu.rates(cameras: only, height: 1080, multiCamDevice: true)[3].note, tr("Works with one camera at a time on this device."))
        XCTAssertNil(CameraQuality.automatic.fps, "60 is never the default")
        XCTAssertEqual(CameraQualityMenu.sizes(cameras: [], rate: nil, multiCamDevice: true).map(\.available), [false, false, false, false])
    }

    // MARK: Saved choice

    func testTheChoiceIsSavedAndReadBack() throws {
        let name = "snapeye-quality-test-" + UUID().uuidString
        let d = try XCTUnwrap(UserDefaults(suiteName: name)); defer { d.removePersistentDomain(forName: name) }
        XCTAssertEqual(CameraQuality.load(d), .automatic); XCTAssertEqual(PictureDetail.load(d), .automatic); XCTAssertEqual(OutputSize.load(d), .automatic)
        CameraQuality(height: 2160, fps: 24).save(d); PictureDetail.full.save(d); OutputSize.p2160.save(d)
        XCTAssertEqual(CameraQuality.load(d), CameraQuality(height: 2160, fps: 24))
        XCTAssertEqual(PictureDetail.load(d), .full); XCTAssertEqual(OutputSize.load(d), .p2160)
        CameraQuality(height: nil, fps: 15).save(d)
        XCTAssertEqual(CameraQuality.load(d), CameraQuality(height: nil, fps: 15))
        CameraQuality.automatic.save(d); PictureDetail.automatic.save(d); OutputSize.automatic.save(d)
        XCTAssertEqual(CameraQuality.load(d), .automatic); XCTAssertNil(d.data(forKey: CameraQuality.key))
        // Something that is not a choice reads as Automatic for that part.
        d.set(try JSONEncoder().encode(CameraQuality(height: 999, fps: 61)), forKey: CameraQuality.key)
        XCTAssertEqual(CameraQuality.load(d), .automatic)
        d.set("nonsense", forKey: PictureDetail.key); d.set("nonsense", forKey: OutputSize.key)
        XCTAssertEqual(PictureDetail.load(d), .automatic); XCTAssertEqual(OutputSize.load(d), .automatic)
    }

    // MARK: Heat is still said

    func testTheHeatNoteSaysTheQualityWasNotLowered() {
        let fixed = CameraQuality(height: 1080, fps: 30)
        XCTAssertNil(CameraThermal.note(step: 0, quality: fixed))
        for s in 1...3 {
            let n = CameraThermal.note(step: s, quality: fixed)
            XCTAssertNotNil(n); XCTAssertNotEqual(n, CameraThermal.note(step: s), "step \(s): it must not say the cameras were lowered")
        }
        XCTAssertNotEqual(CameraThermal.note(step: 1, quality: CameraQuality(height: 720)), CameraThermal.note(step: 1, quality: fixed))
    }

    func testTheHoldsForAQualityHaveOwnWords() {
        for h in [CameraHold.qualityAlone, .qualityTooMuch, .qualityNotOffered] {
            XCTAssertTrue(h.words.contains("quality"), "\(h)")
        }
    }

    // MARK: Picture detail and output size

    func testPictureDetailOverridesTheCapButNeverBelowTheScreen() {
        XCTAssertTrue(PictureDetail.automatic.viewSize(longEdge: 2868, memory: 8_000_000_000) == (1920, 1080))
        XCTAssertTrue(PictureDetail.automatic.viewSize(longEdge: 2868, memory: 3_000_000_000) == (1280, 720))
        XCTAssertTrue(PictureDetail.full.viewSize(longEdge: 2868, memory: 8_000_000_000) == (2868, 1612))
        XCTAssertTrue(PictureDetail.full.viewSize(longEdge: 2868, memory: 3_000_000_000) == (2868, 1612), "the person's choice is not capped by memory")
        XCTAssertTrue(PictureDetail.full.viewSize(longEdge: 5000, memory: 8_000_000_000) == (3840, 2160))
        XCTAssertTrue(PictureDetail.full.viewSize(longEdge: 1334, memory: 8_000_000_000) == (1334, 750))
    }

    func testOutputSizes() {
        XCTAssertNil(OutputSize.automatic.dimensions)
        XCTAssertTrue(OutputSize.p2160.dimensions! == (3840, 2160)); XCTAssertTrue(OutputSize.p1080.dimensions! == (1920, 1080)); XCTAssertTrue(OutputSize.p720.dimensions! == (1280, 720))
        XCTAssertNil(OutputSize.p2160.unavailable(memory: 8_000_000_000, encoder4K: true))
        XCTAssertNotNil(OutputSize.p2160.unavailable(memory: 4_000_000_000, encoder4K: true), "not enough memory: said, not silently 1080p")
        XCTAssertNotNil(OutputSize.p2160.unavailable(memory: 8_000_000_000, encoder4K: false))
        XCTAssertNil(OutputSize.p1080.unavailable(memory: 1, encoder4K: false))
    }

    // MARK: 60 pictures a second, memory and crashes

    func testSixtyIsAFixedChoiceHeatDoesNotLower() {
        let q = CameraQuality(height: 1080, fps: 60)
        for i in 0..<CameraPlan.steps.count { XCTAssertEqual(CameraPlan.step(i, quality: q), CameraFormatStep(maxHeight: 1080, fps: 60)) }
        let f1080 = f(1920, 1080, 1, 60)
        XCTAssertEqual(CameraPlan.pickFormat([f(1920, 1080, 1, 30), f1080], step: CameraPlan.step(0, quality: q), multiCam: true, quality: q), 1, "the format that can do 60")
        XCTAssertEqual(CameraPlan.rate(for: CameraPlan.step(0, quality: q), in: f1080), 60)
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.setQuality(q)
        d.want("cam-front"); d.want("cam-back"); d.settle()
        for s in [1, 2, 3] { rig.onEvent?(.pressure(step: s)); d.settle(); XCTAssertEqual(rig.step, 0) }
        XCTAssertEqual(d.states(), ["cam-front": .live, "cam-back": .live])
    }

    func testTheSystemsOwnPressureStopOfAFixedQualityIsShownAndClearsWithoutChangingTheQuality() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.setQuality(CameraQuality(height: 2160, fps: 30))
        d.want("cam-front"); d.settle()
        rig.onEvent?(.stopped(.pressure, ids: nil)); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .held(.pressure)])
        XCTAssertEqual(d.currentQuality, CameraQuality(height: 2160, fps: 30), "the system stopped it; SnapEye did not lower anything")
        rig.onEvent?(.resumed(ids: nil)); rig.pump(); d.tick(); rig.pump(); d.tick(); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .live])
    }

    func testAMemoryWarningAtAHeavyQualityStopsTheCamerasAndTheyDoNotRestartByThemselves() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.setQuality(CameraQuality(height: 2160, fps: 30))
        d.want("cam-front"); d.want("cam-back"); d.settle()
        d.memoryWarning(heavy: true); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .held(.memory), "cam-back": .held(.memory)])
        XCTAssertEqual(rig.attached, [], "nothing is left running")
        d.nudge(); d.camerasChanged(); rig.pump(); d.tick(); d.settle()
        XCTAssertEqual(d.states().values.filter { $0 == .live }.count, 0, "Studio coming to the front, a new camera list and the watch do not restart it")
        d.memoryWarning(heavy: true); d.settle()          // a second warning changes nothing more
        XCTAssertEqual(rig.attached, [])
        // The person switches a camera on: all try again. Or chooses a quality.
        d.want("cam-ultrawide"); d.settle()
        XCTAssertEqual(Set(d.states().values.compactMap { $0 == .live ? true : nil }).count, 1)
        XCTAssertEqual(d.states().values.filter { $0 == .live }.count, 3)
        d.memoryWarning(heavy: true); d.settle()
        d.setQuality(CameraQuality(height: 1080, fps: 30)); d.settle()
        XCTAssertEqual(d.states().values.filter { $0 == .live }.count, 3, "a new quality starts them again")
    }

    func testAMemoryWarningAtAutomaticOrALightQualityChangesNothing() {
        let (rig, d) = make(CameraRigAbility(multiCam: true, sets: [Set(four)]))
        d.want("cam-front"); d.settle()
        d.memoryWarning(heavy: false); d.settle()
        XCTAssertEqual(d.states(), ["cam-front": .live]); XCTAssertEqual(rig.attached, ["cam-front"])
        XCTAssertTrue(CameraHold.memory.words.contains("memory"))
    }

    func testTheDeviceGuardRefusesWhatItCannotCarryAndSaysWhy() {
        let gb: UInt64 = 1_000_000_000
        let q60 = CameraQuality(height: 1080, fps: 60), q4k = CameraQuality(height: 2160, fps: 30), q4k60 = CameraQuality(height: 2160, fps: 60)
        XCTAssertNil(QualityGuard.problem(quality: .automatic, output: .automatic, memory: 1 * gb), "Automatic is never refused")
        XCTAssertNil(QualityGuard.problem(quality: q4k, output: .automatic, memory: 3 * gb), "4K alone is the 4K gates' business, not this one")
        XCTAssertNotNil(QualityGuard.problem(quality: q60, output: .automatic, memory: 3 * gb))
        XCTAssertNil(QualityGuard.problem(quality: q60, output: .p1080, memory: 4 * gb))
        XCTAssertNotNil(QualityGuard.problem(quality: q4k60, output: .automatic, memory: 6 * gb))
        XCTAssertNotNil(QualityGuard.problem(quality: q60, output: .p2160, memory: 6 * gb), "4K output at 60")
        XCTAssertNil(QualityGuard.problem(quality: q4k60, output: .p2160, memory: 8 * gb))
        // A saved choice from a bigger device: the rate that cannot be carried goes back to Automatic, the size stays.
        XCTAssertEqual(QualityGuard.safe(q4k60, output: .automatic, memory: 6 * gb), CameraQuality(height: 2160, fps: nil))
        XCTAssertEqual(QualityGuard.safe(q4k, output: .automatic, memory: 6 * gb), q4k)
        // The menus switch the combination off with the reason, and only that option.
        let cams = [[f(1920, 1080, 1, 60), f(3840, 2160, 1, 60)]]
        let rates = CameraQualityMenu.limited(CameraQualityMenu.rates(cameras: cams, height: 2160, multiCamDevice: false), kind: .rate, current: CameraQuality(height: 2160), output: .automatic, memory: 6 * gb)
        XCTAssertEqual(rates.map(\.available), [true, true, true, false])
        XCTAssertEqual(rates[3].note, tr("4K at 60 pictures a second needs more memory than this device has."))
    }

    @MainActor func testTheModelRefusesACombinationTheDeviceCannotCarry() {
        let m = CameraQualityModel(quality: CameraQuality(height: 2160, fps: 30))
        m.memory = 6_000_000_000
        var told: [CameraQuality] = []
        m.onQuality = { told.append($0) }
        m.chooseRate(60)
        XCTAssertEqual(m.quality.fps, 30); XCTAssertEqual(told, [], "4K at 60 on 6 GB is refused, nothing is applied")
        m.chooseSize(1080); XCTAssertEqual(m.quality, CameraQuality(height: 1080, fps: 30)); XCTAssertEqual(told.count, 1)
        m.chooseRate(60); XCTAssertEqual(m.quality.fps, 60)
        m.encoder4K = true
        m.chooseOutput(.p2160)
        XCTAssertEqual(m.output, .automatic, "4K output beside 60 on 6 GB is refused")
        XCTAssertNotNil(m.outputNote(.p2160))
    }
}

/// The output chip beside Record and Go Live and the honest "next launch" line (owner could not find size and rate).
@MainActor
final class OutputSummaryTests: XCTestCase {
    func testTheSummaryIsTheSizeAndRateTheProgramRunsAt() {
        XCTAssertEqual(CameraQualityModel().outputSummary, "1080p 30", "Automatic is 1080p at 30")
        XCTAssertEqual(CameraQualityModel(quality: CameraQuality(height: 1080, fps: 60), output: .p720).outputSummary, "720p 60")
        XCTAssertEqual(CameraQualityModel(output: .p2160).outputSummary, "2160p 30")
    }

    /// Size and rate apply while Studio runs: the model tells the engine at once, and what the engine reports is what the sheet says.
    func testAnOutputChoiceIsSentAtOnceAndTheEngineSaysWhatItDid() {
        let m = CameraQualityModel(output: .p1080)
        var sent: [OutputSize] = []
        m.onOutput = { sent.append($0) }
        m.memory = 16_000_000_000; m.encoder4K = true
        m.chooseOutput(.p2160)
        XCTAssertEqual(sent, [.p2160], "the choice goes to the engine now, not at the next launch")
        XCTAssertNil(m.waitingNote)
        // the engine took it
        m.applyEngine(lines: 2160, fps: 30, waiting: nil, fallback: nil)
        XCTAssertEqual(m.outputSummary, "2160p 30")
        XCTAssertEqual(m.runningOutput, .p2160)
        // a recording is running: the engine keeps the old size and says why
        m.chooseOutput(.p1080)
        m.applyEngine(lines: 2160, fps: 30, waiting: "a recording is running", fallback: nil)
        XCTAssertEqual(m.waitingNote, "Applies when this recording ends.")
        XCTAssertEqual(m.outputSummary, "2160p 30")
        m.applyEngine(lines: 1080, fps: 30, waiting: nil, fallback: nil)
        XCTAssertNil(m.waitingNote, "applied when the recording ended")
        XCTAssertEqual(m.outputSummary, "1080p 30")
    }

    func testTheCameraRateIsSentAtOnceToo() {
        let m = CameraQualityModel()
        m.memory = 16_000_000_000
        var told: [CameraQuality] = []
        m.onQuality = { told.append($0) }
        m.chooseRate(60)
        XCTAssertEqual(told.last?.fps, 60)
    }

    /// The watchdog's fall-back: plain words, the choice is kept (the model's output and quality are untouched), and Try again is offered.
    func testAFallbackSaysWhyKeepsTheChoiceAndCanBeRetried() {
        let m = CameraQualityModel(quality: CameraQuality(height: nil, fps: 60), output: .p2160)
        var retried = 0
        m.onRetry = { retried += 1 }
        m.applyEngine(lines: 2160, fps: 30, waiting: nil, fallback: (chosen: "2160p 60", running: "2160p 30", reason: "x"))
        XCTAssertEqual(m.fallbackNote, "No picture came from 2160p 60, so Studio is running at 2160p 30 for now. Your choice is kept: tap Try again.")
        XCTAssertEqual(m.output, .p2160, "the stored choice is not changed")
        XCTAssertEqual(m.quality.fps, 60)
        m.onRetry()
        XCTAssertEqual(retried, 1)
        m.applyEngine(lines: 2160, fps: 60, waiting: nil, fallback: nil)
        XCTAssertNil(m.fallbackNote)
    }

    func testRecordEachSourceDefaultsOnAndIsRemembered() {
        let key = CameraQualityModel.eachSourceKey
        let saved = UserDefaults.standard.object(forKey: key)
        defer { if let saved { UserDefaults.standard.set(saved, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) } }
        UserDefaults.standard.removeObject(forKey: key)
        XCTAssertTrue(CameraQualityModel.loadEachSource(), "each source is recorded unless the person turns it off")
        let m = CameraQualityModel()
        var told: Bool?
        m.onRecordEachSource = { told = $0 }
        m.chooseEachSource(false)
        XCTAssertEqual(told, false)
        XCTAssertFalse(CameraQualityModel.loadEachSource())
    }

    /// Heat: the preview is drawn at the screen's size until the person asks for the full one; the switch is off by default, is
    /// remembered, and tells the engine. It never touches the quality choices (what is recorded and streamed).
    func testPreviewAtFullQualityIsOffByDefaultRememberedAndTold() {
        let key = CameraQualityModel.previewFullKey
        let saved = UserDefaults.standard.object(forKey: key)
        defer { if let saved { UserDefaults.standard.set(saved, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) } }
        UserDefaults.standard.removeObject(forKey: key)
        XCTAssertFalse(CameraQualityModel.loadPreviewFull(), "the lighter preview is the default")
        let m = CameraQualityModel(quality: CameraQuality(height: 2160, fps: 60), detail: .full, output: .p2160)
        XCTAssertFalse(m.previewFull)
        var told: [Bool] = []
        m.onPreviewFull = { told.append($0) }
        m.choosePreviewFull(true)
        XCTAssertTrue(CameraQualityModel.loadPreviewFull())
        XCTAssertEqual(m.quality, CameraQuality(height: 2160, fps: 60), "the camera quality is untouched")
        XCTAssertEqual(m.output, .p2160, "the output size is untouched")
        XCTAssertEqual(m.detail, .full, "the picture on screen choice is untouched")
        m.choosePreviewFull(false)
        XCTAssertFalse(CameraQualityModel.loadPreviewFull())
        XCTAssertEqual(told, [true, false])
    }

    /// The heavy-recording notice (owner iPhone 2026-12-24): said before recording, never a refusal, only when every source is saved separately.
    func testTheHeavyRecordingNoticeNamesTheCombinationAndNeverRefuses() {
        XCTAssertNil(QualityGuard.recordingNotice(output: .p2160, fps: 60, separateFiles: false, cameras: 3), "switched off: nothing to warn about")
        XCTAssertNil(QualityGuard.recordingNotice(output: .p1080, fps: 30, separateFiles: true, cameras: 1))
        XCTAssertNil(QualityGuard.recordingNotice(output: .p1080, fps: 30, separateFiles: true, cameras: 2))
        XCTAssertNotNil(QualityGuard.recordingNotice(output: .p1080, fps: 30, separateFiles: true, cameras: 3), "three cameras died at 1080p 30 on the phone")
        let heavy = QualityGuard.recordingNotice(output: .p2160, fps: 60, separateFiles: true, cameras: 2)
        XCTAssertTrue(heavy?.contains("Record each source separately") == true && heavy?.contains("1080p") == true && heavy?.contains("record anyway") == true, heavy ?? "")
        XCTAssertFalse(heavy?.contains("-16364") == true)
    }
}
