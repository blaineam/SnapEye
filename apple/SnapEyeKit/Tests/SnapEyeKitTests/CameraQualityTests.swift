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
        XCTAssertEqual(rates.map(\.value), [15, 24, 30]); XCTAssertEqual(rates.map(\.available), [false, true, true])
        XCTAssertFalse(CameraQuality.rates.contains(60), "the Studio makes its picture 30 times a second")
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
        d.set(try JSONEncoder().encode(CameraQuality(height: 999, fps: 60)), forKey: CameraQuality.key)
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
}
