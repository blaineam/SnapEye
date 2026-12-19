import XCTest
@testable import SnapEyeKit
@testable import SnapEye

/// The Mac's video inputs as Studio sources: every kind of camera is offered by its own name (never "front" or "back"),
/// the engine takes each one as a source, and one that goes away leaves the list. What needs a real camera (the picture
/// itself, its orientation) is not covered here: that is the owner's check on a real Mac.
@MainActor
final class MacCamerasTests: XCTestCase {
    struct Fixed: VideoInputCatalog { var list: [VideoInput]; func inputs() -> [VideoInput] { list } }
    final class Changing: VideoInputCatalog { var list: [VideoInput] = []; func inputs() -> [VideoInput] { list } }

    func testEveryKindOfVideoInputIsOfferedByName() {
        let found = MacCameras.inputs(from: [("0x1", "USB Webcam"), ("0x2", "FaceTime HD Camera"), ("0x3", "Cam Link 4K"),
                                             ("0x4", "OBS Virtual Camera"), ("0x5", "Blaine’s iPhone Camera"), ("0x2", "FaceTime HD Camera")])
        XCTAssertEqual(found.map(\.name), ["Blaine’s iPhone Camera", "Cam Link 4K", "FaceTime HD Camera", "OBS Virtual Camera", "USB Webcam"])
        XCTAssertFalse(found.contains { $0.name.contains("Front") || $0.name.contains("Back") })
    }

    func testSourceIDsAreStableAndSafe() {
        let id = MacCameras.sourceID(for: "0x1424000046d0825")
        XCTAssertEqual(id, MacCameras.sourceID(for: "0x1424000046d0825"))
        XCTAssertEqual(MacCameras.sourceID(for: "AppleCamera:7 /x"), "cam-AppleCamera-7--x")
    }

    func testTheListFollowsTheCatalogAndTheEngineTakesEachInputAsASource() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let catalog = Changing()
        catalog.list = [VideoInput(id: "usb-1", name: "USB Webcam"), VideoInput(id: "card-1", name: "Cam Link 4K")]
        let cameras = MacCameras(host: host, catalog: catalog, defaults: UserDefaults(suiteName: "snapeye.cams.\(UUID().uuidString)")!)
        XCTAssertTrue(cameras.cameras.isEmpty, "making it does not wait for the system: the list is filled in when the answer is there")
        await cameras.refresh()
        XCTAssertEqual(cameras.cameras.map(\.name), ["Cam Link 4K", "USB Webcam"], "by name")
        XCTAssertTrue(cameras.cameras.allSatisfy { !$0.on })
        // The engine accepts each as an external source: each arrives with its own scene.
        let model = StudioModel(transport: host)
        await model.refresh()
        let before = model.state.scenes.count
        for c in cameras.cameras { XCTAssertTrue(host.addExternalSource(id: MacCameras.sourceID(for: c.id), name: c.name), c.name) }
        await model.refresh()
        XCTAssertEqual(model.state.scenes.count, before + 2, "scenes: \(model.state.scenes.map(\.itemID))")
        XCTAssertTrue(model.state.scenes.contains { $0.itemID == MacCameras.sourceID(for: "usb-1") || $0.raw["name"]?.string == "USB Webcam" })
        // A camera is unplugged: it leaves the list.
        catalog.list = [VideoInput(id: "card-1", name: "Cam Link 4K")]
        await cameras.refresh()
        XCTAssertEqual(cameras.cameras.map(\.name), ["Cam Link 4K"])
        // Switching on a camera the system does not have changes nothing and does not crash.
        cameras.toggle(StudioCamera(id: "gone", name: "Gone"))
        XCTAssertEqual(cameras.cameras.map(\.name), ["Cam Link 4K"])
    }

    func testCameraAnglesBecomeQuarterTurns() {
        XCTAssertEqual([0, 90, 180, 270, 360, -90, 89.9, 271].map { MacCameraCapture.quarterTurns($0) }, [0, 90, 180, 270, 0, 270, 90, 270])
    }

    /// The engine takes a picture that arrives on its side together with its orientation (it turns it).
    func testTheEngineAcceptsARotatedPicture() {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        XCTAssertTrue(host.addExternalSource(id: "cam-rot", name: "Phone"))
        let px = [UInt8](repeating: 128, count: 8 * 4 * 4)
        px.withUnsafeBytes { XCTAssertTrue(host.pushFrame(source: "cam-rot", width: 8, height: 4, bytesPerRow: 32, bgra: $0.baseAddress!, rotation: 90)) }
        px.withUnsafeBytes { XCTAssertTrue(host.pushFrame(source: "cam-rot", width: 8, height: 4, bytesPerRow: 32, bgra: $0.baseAddress!)) }
    }

    /// A camera plugged in while the app runs appears in the list at once (and one unplugged leaves it).
    func testAHotPluggedCameraAppearsAndLeaves() async {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let catalog = Changing()
        let cameras = MacCameras(host: host, catalog: catalog, defaults: UserDefaults(suiteName: "snapeye.cams.\(UUID().uuidString)")!)
        await cameras.refresh()
        XCTAssertTrue(cameras.cameras.isEmpty)
        catalog.list = [VideoInput(id: "usb-1", name: "Logitech BRIO")]
        await cameras.refresh()
        XCTAssertEqual(cameras.cameras.map(\.name), ["Logitech BRIO"])
        catalog.list = [VideoInput(id: "usb-1", name: "Logitech BRIO"), VideoInput(id: "cc-1", name: "Blaine’s iPhone Camera")]
        await cameras.refresh()
        XCTAssertEqual(cameras.cameras.map(\.name), ["Blaine’s iPhone Camera", "Logitech BRIO"])
        catalog.list = []
        await cameras.refresh()
        XCTAssertTrue(cameras.cameras.isEmpty)
    }

    /// The meter reads the sound that is fed in: a quiet room reads quiet and a loud voice reads loud, never an animated demo.
    func testTheMixerMeterFollowsTheRealInputLevel() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let model = StudioModel(transport: host)
        func peak(amplitude: Float) async -> Double {
            var best = -100.0
            for round in 0..<60 {
                let block = (0..<480).map { amplitude * sinf(Float($0 + round * 480) * 0.0654) }   // about 200 Hz, 10 ms
                _ = host.feedAudio(input: "mic1", mono48k: block)
                try? await Task.sleep(for: .milliseconds(10))
                if round % 10 == 9 { await model.refresh(); best = max(best, model.state.channels.first { $0.itemID == "mic1" }?.peakDB ?? -100) }
            }
            return best
        }
        let quiet = await peak(amplitude: 0.0005)
        XCTAssertLessThan(quiet, -50, "a quiet room reads quiet, got \(quiet) dB")
        let loud = await peak(amplitude: 0.5)
        XCTAssertGreaterThan(loud, -20, "a loud voice reads loud, got \(loud) dB")
    }

    // MARK: a camera that is on can always be switched off

    final class StandIn: MacCapturing, @unchecked Sendable {
        var onTrouble: (@Sendable (CameraHold?) -> Void)?
        var stopped = false
        func start(_ handler: @escaping MacCameraCapture.Handler) throws {}
        func stop() { stopped = true }
    }

    /// One camera on, running through a stand-in capture; returns what a test needs.
    private func cameraOn() async -> (StudioHost, StudioModel, MacCameras, StandIn, String) {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let catalog = Changing(); catalog.list = [VideoInput(id: "usb-1", name: "USB Webcam")]
        let capture = StandIn()
        let cameras = MacCameras(host: host, catalog: catalog, defaults: UserDefaults(suiteName: "snapeye.cams.\(UUID().uuidString)")!, makeCapture: { _ in capture })
        await cameras.refresh()
        cameras.start(VideoInput(id: "usb-1", name: "USB Webcam"))
        let model = StudioModel(transport: host)
        await model.refresh()
        return (host, model, cameras, capture, MacCameras.sourceID(for: "usb-1"))
    }

    /// The engine will not remove a source whose scene is in preview. The camera stops and its switch goes off all the same, and the
    /// person is told what still uses it; switching on again uses the source that stayed.
    func testAnEngineRefusalDoesNotKeepTheSwitchOn() async {
        let (_, model, cameras, capture, source) = await cameraOn()
        XCTAssertEqual(cameras.cameras.first?.on, true)
        await model.press("preview:" + source)
        var notice: String?
        cameras.onNotice = { notice = $0 }
        cameras.toggle(StudioCamera(id: "usb-1", name: "USB Webcam"))
        XCTAssertTrue(capture.stopped, "the capture stopped")
        XCTAssertEqual(cameras.cameras.first?.on, false, "the switch reads off")
        XCTAssertEqual(notice, CameraSwitch.words("USB Webcam", .preview), "and says what still uses it")
        await model.refresh()
        XCTAssertTrue(CameraSwitch.sourceIDs(in: model.state).contains(source), "the engine kept the source")
        cameras.start(VideoInput(id: "usb-1", name: "USB Webcam"))
        XCTAssertNil(cameras.cameras.first?.hold, "switching on again is not refused as a duplicate")
    }

    /// Deleting the camera's scene removes its source; the camera stops by itself when the engine no longer has it.
    func testDeletingTheSceneStopsTheCameraAndTheSwitchReadsOff() async {
        let (_, model, cameras, capture, source) = await cameraOn()
        await model.press("source_remove", arg: ["id": source])
        await model.refresh()
        cameras.reconcile(with: model.state)
        XCTAssertFalse(capture.stopped, "one look is not enough: a project change has a gap")
        cameras.reconcile(with: model.state)
        XCTAssertTrue(capture.stopped)
        XCTAssertEqual(cameras.cameras.first?.on, false)
    }

    /// A message left over from something else does not decide whether the camera stops.
    func testAnUnrelatedMessageDoesNotKeepTheCameraRunning() async {
        let (_, model, cameras, capture, source) = await cameraOn()
        await model.press("no_such_press")
        XCTAssertNotNil(model.message)
        var notice: String?
        cameras.onNotice = { notice = $0 }
        cameras.toggle(StudioCamera(id: "usb-1", name: "USB Webcam"))
        XCTAssertTrue(capture.stopped)
        XCTAssertEqual(cameras.cameras.first?.on, false)
        XCTAssertNil(notice, "nothing held the source: no words")
        await model.refresh()
        XCTAssertFalse(CameraSwitch.sourceIDs(in: model.state).contains(source), "and the source was taken out")
    }

    /// A camera unplugged while on stops and leaves the list; it is not forgotten, so it returns on when plugged in again.
    func testAnUnpluggedCameraStopsAndLeaves() async {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let catalog = Changing(); catalog.list = [VideoInput(id: "usb-1", name: "USB Webcam")]
        let capture = StandIn()
        let cameras = MacCameras(host: host, catalog: catalog, defaults: UserDefaults(suiteName: "snapeye.cams.\(UUID().uuidString)")!, makeCapture: { _ in capture })
        await cameras.refresh()
        cameras.start(VideoInput(id: "usb-1", name: "USB Webcam"))
        catalog.list = []
        await cameras.refresh()
        XCTAssertTrue(capture.stopped)
        XCTAssertTrue(cameras.cameras.isEmpty)
    }
}
