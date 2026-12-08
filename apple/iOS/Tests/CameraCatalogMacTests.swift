import XCTest
@testable import SnapEye

/// A Mac running the iPhone app lists every video input by its own name, once, with a stable Studio id.
/// What needs a real camera (the picture, which way up it is) is the owner's check on a real Mac.
final class CameraCatalogMacTests: XCTestCase {
    func testEveryVideoInputIsOfferedByNameNotFrontOrBack() {
        let list = CameraCatalog.macInputs(found: [("0x1", "USB Webcam"), ("0x2", "FaceTime HD Camera"), ("0x3", "Cam Link 4K"),
                                                   ("0x4", "OBS Virtual Camera"), ("0x5", "Blaine’s iPhone Camera"), ("0x2", "FaceTime HD Camera")])
        XCTAssertEqual(list.map(\.name), ["Blaine’s iPhone Camera", "Cam Link 4K", "FaceTime HD Camera", "OBS Virtual Camera", "USB Webcam"])
        XCTAssertFalse(list.contains { $0.name.contains("Front") || $0.name.contains("Back") })
        XCTAssertEqual(Set(list.map(\.id)).count, list.count, "ids are unique")
        XCTAssertEqual(list.first { $0.name == "USB Webcam" }?.deviceID, "0x1", "the exact device is kept")
    }

    func testIDsAreSafeAndStable() {
        let a = CameraCatalog.macInputs(found: [("AppleCamera:7 /x", "Cam")]).first?.id
        XCTAssertEqual(a, "cam-AppleCamera-7--x")
    }
}
