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
        XCTAssertEqual(cameras.cameras.map(\.name), ["USB Webcam", "Cam Link 4K"])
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
        cameras.refresh()
        XCTAssertEqual(cameras.cameras.map(\.name), ["Cam Link 4K"])
        // Switching on a camera the system does not have changes nothing and does not crash.
        cameras.toggle(StudioCamera(id: "gone", name: "Gone"))
        XCTAssertEqual(cameras.cameras.map(\.name), ["Cam Link 4K"])
    }
}
