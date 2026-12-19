import XCTest
import AVFoundation
import SnapEyeKit
@testable import SnapEye

/// The app's camera rig with the director, on a simulator (no camera): generated cameras go through the same rig and
/// director as device cameras. The director's decisions are proved with a made-up device in SnapEyeKit's CameraRigTests.
final class StudioCamerasTests: XCTestCase {
    final class Frames: @unchecked Sendable {
        private let lock = NSLock(); private var n: [String: Int] = [:]
        func add(_ id: String) { lock.lock(); n[id, default: 0] += 1; lock.unlock() }
        func count(_ id: String) -> Int { lock.lock(); defer { lock.unlock() }; return n[id] ?? 0 }
    }

    func generated(_ id: String) -> CameraChoice { CameraChoice(id: id, name: id, position: .unspecified, deviceType: nil) }

    /// Two cameras the device lets run together both keep delivering after the second starts; the third, which it does not,
    /// waits in words and delivers nothing; switching one off lets it start, and the one left keeps delivering.
    func testCamerasInOneRigAllKeepDelivering() {
        let frames = Frames()
        let rig = StudioCameraRig(testSets: [["a", "b"], ["b", "c"]]) { id, _ in frames.add(id) }
        rig.setChoices(["a", "b", "c"].map(generated))
        let d = CameraDirector(hardware: rig, watchEvery: nil)
        func moving(_ ids: [String]) -> Set<String> {
            d.settle()
            let before = ids.map(frames.count)
            Thread.sleep(forTimeInterval: 0.6)
            return Set(ids.indices.filter { frames.count(ids[$0]) > before[$0] }.map { ids[$0] })
        }
        d.want("a")
        XCTAssertEqual(moving(["a"]), ["a"])
        d.want("b")
        XCTAssertEqual(moving(["a", "b"]), ["a", "b"], "starting the second camera leaves the first delivering")
        d.want("c"); d.settle()
        XCTAssertEqual(d.states()["c"], .held(.notTogether))
        XCTAssertEqual(moving(["a", "b", "c"]), ["a", "b"])
        d.release("a"); d.settle()
        XCTAssertEqual(d.states()["c"], .live)
        XCTAssertEqual(moving(["a", "b", "c"]), ["b", "c"])
        d.release("b"); d.release("c"); d.settle()
    }

    func testTheSystemsReasonsReadAsPlainWords() {
        XCTAssertEqual(StudioCameraRig.hold(for: .videoDeviceInUseByAnotherClient), .inUseElsewhere)
        XCTAssertEqual(StudioCameraRig.hold(for: .videoDeviceNotAvailableInBackground), .background)
        XCTAssertEqual(StudioCameraRig.hold(for: .videoDeviceNotAvailableWithMultipleForegroundApps), .sharedScreen)
        XCTAssertEqual(StudioCameraRig.hold(for: .videoDeviceNotAvailableDueToSystemPressure), .pressure)
        XCTAssertEqual(StudioCameraRig.hold(for: nil), .inUseElsewhere)
    }

    // MARK: the switch can always be turned off (the real engine)

    @MainActor private func engine() -> (StudioHost, StudioModel) {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        return (host, StudioModel(transport: host))
    }

    /// The engine refuses to remove a source whose scene is on air or in preview. The camera stops anyway (the caller stops it
    /// first), the answer is read from the engine's state, and the words say what still holds it. A stale message from something
    /// else is not what decides.
    @MainActor
    func testTheEngineRefusingToRemoveTheSourceStillLetsTheCameraGoOff() async throws {
        let (_, model) = engine()
        await model.press("source_add", arg: ["id": "cam-a", "name": "Front", "kind": "external"])
        XCTAssertNil(model.message)
        await model.press("preview:cam-a")
        await model.press("no_such_press")                    // something unrelated leaves a message behind
        XCTAssertNotNil(model.message)
        let outcome = await CameraSwitch.takeOut(sourceID: "cam-a", name: "Front", model: model)
        XCTAssertEqual(outcome, .stays(.preview), "the engine kept it: its scene is in preview")
        XCTAssertEqual(model.message, CameraSwitch.words("Front", .preview))
        // Switching on again uses the source that stayed instead of adding it twice.
        XCTAssertFalse(CameraSwitch.needsSource("cam-a", in: model.state))
        // Once nothing holds it, the next switch off takes it out.
        await model.press("preview:wide")
        let second = await CameraSwitch.takeOut(sourceID: "cam-a", name: "Front", model: model)
        XCTAssertEqual(second, .removed)
        XCTAssertTrue(CameraSwitch.needsSource("cam-a", in: model.state))
    }

    /// Deleting the camera's scene removes its source, so there is nothing to ask the engine and nothing to refuse.
    @MainActor
    func testAfterItsSceneIsDeletedTheCameraGoesOffWithoutAMessage() async throws {
        let (_, model) = engine()
        await model.press("source_add", arg: ["id": "cam-b", "name": "Rear", "kind": "external"])
        await model.press("source_remove", arg: ["id": "cam-b"])          // "Delete scene"
        XCTAssertFalse(CameraSwitch.sourceIDs(in: model.state).contains("cam-b"))
        let outcome = await CameraSwitch.takeOut(sourceID: "cam-b", name: "Rear", model: model)
        XCTAssertEqual(outcome, .removed)
        XCTAssertNil(model.message)
        // What the Studio's switch watches: a camera that is on with no source is released after two looks.
        var watch = CameraSwitch.SourceWatch()
        let running = ["cam-b": "cam-b"]
        XCTAssertEqual(watch.check(running: running, sources: CameraSwitch.sourceIDs(in: model.state)), [])
        XCTAssertEqual(watch.check(running: running, sources: CameraSwitch.sourceIDs(in: model.state)), ["cam-b"])
    }

    // MARK: the Studio's own switch (the controller, the real engine, a generated camera)

    @MainActor private func studio() async -> StudioController {
        let c = StudioController()
        c.setCameras([], testPattern: true)
        await c.model.refresh()
        return c
    }
    @MainActor private func isOn(_ c: StudioController) -> Bool { c.cameras.first { $0.id == "cam-test" }?.on ?? false }

    /// The engine refuses (the camera's scene is in preview) and an unrelated message is showing: the switch still goes off,
    /// says what holds it, and switching on again does not add the source twice.
    @MainActor
    func testTheSwitchGoesOffWhateverTheEngineAnswers() async throws {
        let c = await studio()
        await c.toggleCameraNow("cam-test")
        XCTAssertTrue(isOn(c))
        await c.model.press("preview:cam-test")
        await c.model.press("no_such_press")
        await c.toggleCameraNow("cam-test")
        XCTAssertFalse(isOn(c), "the switch reads off although the engine kept the source")
        XCTAssertEqual(c.model.message, CameraSwitch.words(c.cameras.first { $0.id == "cam-test" }?.name ?? "", .preview))
        await c.toggleCameraNow("cam-test")
        XCTAssertTrue(isOn(c), "switching on again uses the source that stayed")
        await c.toggleCameraNow("cam-test")
    }

    /// Its scene is deleted: the camera is released after two looks and the switch reads off.
    @MainActor
    func testDeletingTheScenesSourceSwitchesTheSwitchOff() async throws {
        let c = await studio()
        await c.toggleCameraNow("cam-test")
        XCTAssertTrue(isOn(c))
        await c.model.press("source_remove", arg: ["id": "cam-test"])
        await c.model.refresh()
        c.reconcileCameras(c.model.state)
        XCTAssertTrue(isOn(c), "one look is not enough")
        c.reconcileCameras(c.model.state)
        for _ in 0..<50 where isOn(c) { try await Task.sleep(for: .milliseconds(100)) }
        XCTAssertFalse(isOn(c))
    }

    /// A camera that leaves the list while it is on is released: no switch is left running it.
    @MainActor
    func testACameraThatLeavesTheListIsReleased() async throws {
        let c = await studio()
        await c.toggleCameraNow("cam-test")
        XCTAssertTrue(isOn(c))
        c.setCameras([CameraChoice(id: "other", name: "Other", position: .unspecified, deviceType: nil)], testPattern: false)
        for _ in 0..<50 where isOn(c) { try await Task.sleep(for: .milliseconds(100)) }
        XCTAssertFalse(isOn(c))
        XCTAssertNil(c.cameras.first { $0.id == "cam-test" })
    }

    /// A camera the rig gave up on reads off with its reason, and its source and scene stay.
    @MainActor
    func testADeadCameraReadsOffAndKeepsItsScene() async throws {
        let c = await studio()
        await c.toggleCameraNow("cam-test")
        await c.switchDeadOff(["cam-test": .held(.unavailable)])
        XCTAssertFalse(isOn(c))
        XCTAssertEqual(c.cameras.first { $0.id == "cam-test" }?.hold, .unavailable)
        await c.model.refresh()
        XCTAssertTrue(CameraSwitch.sourceIDs(in: c.model.state).contains("cam-test"))
    }
}
