import XCTest
import CoreGraphics
@testable import SnapEyeKit

/// design/CAMERA-SCREEN.md 5.3 and 2.2: the picture's turn and the control edge, as pure functions. A simulator has no camera,
/// so this table is what the upright picture on a real phone rests on.
final class CameraUprightTests: XCTestCase {
    func testThePhoneTableForEveryWayUpAndBothCameras() {
        let want: [CameraUpright.Interface: (back: Int, front: Int)] = [
            .portrait: (90, 90), .upsideDown: (270, 270), .landscapeRight: (0, 180), .landscapeLeft: (180, 0),
        ]
        for i in CameraUpright.Interface.allCases {
            XCTAssertEqual(CameraUpright.angle(interface: i, position: .back, mount: .phone), want[i]!.back, "\(i) back")
            XCTAssertEqual(CameraUpright.angle(interface: i, position: .front, mount: .phone), want[i]!.front, "\(i) front")
        }
    }

    func testALevelCameraIsNeverTurned() {
        for i in CameraUpright.Interface.allCases {
            for p in CameraUpright.Position.allCases {
                XCTAssertEqual(CameraUpright.angle(interface: i, position: p, mount: .level), 0, "\(i) \(p)")
            }
        }
    }

    func testQuarterTurnsSnapToTheNearestQuarter() {
        XCTAssertEqual([0, 90, 180, 270, 360, -90, 89.9, 271].map(CameraUpright.quarterTurns), [0, 90, 180, 270, 0, 270, 90, 270])
        XCTAssertEqual(CameraUpright.quarterTurns(.nan), 0)
    }

    func testTheControlEdge() {
        typealias L = CameraLayout
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 393, height: 852), phone: true, interface: .portrait), .bottom, "iPhone portrait")
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 852, height: 393), phone: true, interface: .landscapeRight), .right, "iPhone, home indicator on the right")
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 852, height: 393), phone: true, interface: .landscapeLeft), .left, "iPhone, home indicator on the left")
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 820, height: 1180), phone: false, interface: .portrait), .bottom, "iPad portrait")
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 1180, height: 820), phone: false, interface: .landscapeLeft), .right, "iPad landscape, either way")
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 1180, height: 820), phone: false, interface: .landscapeRight), .right)
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 320, height: 700), phone: false, interface: .landscapeLeft), .bottom, "Slide Over")
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 1440, height: 900), phone: false, interface: .portrait), .right, "a wide Mac window")
        XCTAssertEqual(L.controlEdge(size: CGSize(width: 600, height: 600), phone: true, interface: .landscapeLeft), .bottom, "square")
    }
}

@MainActor
final class FakeCameraLinkTests: XCTestCase {
    func offer() throws -> String { try PhoneCode.encode(.init(type: .offer, sdp: String(repeating: "o", count: 200))) }

    func testByDefaultThePretendComputerConnectsAtOnce() async throws {
        let s = CameraSession(link: FakeCameraLink())
        await s.start(offerInput: try offer())
        for _ in 0..<50 where s.state != .connected { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertEqual(s.state, .connected)
    }

    func testWithNoDelayItNeverConnects() async throws {
        let s = CameraSession(link: FakeCameraLink(connectAfter: nil))
        await s.start(offerInput: try offer())
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertNotNil(s.answerCode)
        XCTAssertEqual(s.state, .connecting, "waiting for the computer, with the answer on screen")
    }

    func testWithADelayItConnectsLater() async throws {
        let s = CameraSession(link: FakeCameraLink(connectAfter: .milliseconds(300)))
        await s.start(offerInput: try offer())
        XCTAssertEqual(s.state, .connecting)
        for _ in 0..<100 where s.state != .connected { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertEqual(s.state, .connected)
    }
}
