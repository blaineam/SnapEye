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
}
