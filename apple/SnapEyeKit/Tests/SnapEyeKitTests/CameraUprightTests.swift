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

    /// Every way the device is held with every way the window is laid out, both cameras: a held side decides, flat follows the window.
    func testHeldAndWindowForBothCamerasInEveryPosture() {
        for pos in CameraUpright.Position.allCases {
            for held in CameraUpright.Held.allCases {
                for window in CameraUpright.Interface.allCases {
                    let layout: CameraUpright.Interface
                    switch held {
                    case .portrait: layout = .portrait
                    case .upsideDown: layout = .upsideDown
                    case .landscapeLeft: layout = .landscapeRight      // the home indicator on the right either way
                    case .landscapeRight: layout = .landscapeLeft
                    case .flat: layout = window
                    }
                    XCTAssertEqual(CameraUpright.angle(held: held, interface: window, position: pos, mount: .phone),
                                   CameraUpright.angle(interface: layout, position: pos, mount: .phone), "\(held) \(window) \(pos)")
                    XCTAssertEqual(CameraUpright.angle(held: held, interface: window, position: pos, mount: .level), 0)
                }
            }
        }
        // Spelled out: front and back agree upright and differ by a half turn on their sides.
        XCTAssertEqual(CameraUpright.angle(held: .portrait, interface: .portrait, position: .front, mount: .phone), 90)
        XCTAssertEqual(CameraUpright.angle(held: .landscapeLeft, interface: .landscapeRight, position: .front, mount: .phone), 180)
        XCTAssertEqual(CameraUpright.angle(held: .landscapeLeft, interface: .landscapeRight, position: .back, mount: .phone), 0)
        XCTAssertEqual(CameraUpright.angle(held: .landscapeRight, interface: .landscapeLeft, position: .front, mount: .phone), 0)
        XCTAssertEqual(CameraUpright.angle(held: .flat, interface: .portrait, position: .front, mount: .phone), 90)
    }

    /// The capture connection turns the picture by the system's angle, so the engine turns only what is left: never twice, and the
    /// whole turn when the connection could not.
    func testOnlyWhatTheConnectionDidNotTurnIsLeft() {
        for wanted in [0, 90, 180, 270] {
            XCTAssertEqual(CameraUpright.remainingTurn(wanted: wanted, applied: wanted), 0, "turned by the connection: \(wanted)")
            XCTAssertEqual(CameraUpright.remainingTurn(wanted: wanted, applied: 0), wanted, "the connection could not turn it: \(wanted)")
        }
        XCTAssertEqual(CameraUpright.remainingTurn(wanted: 0, applied: 90), 270)
        XCTAssertEqual(CameraUpright.remainingTurn(wanted: 90, applied: 270), 180)
    }

    /// Mirroring: the front camera's own preview only; the picture sent, switched to and recorded is the same for both cameras.
    func testOnlyAFrontPreviewIsMirrored() {
        for p in CameraUpright.Position.allCases {
            XCTAssertFalse(CameraUpright.mirrors(p, forPreview: false), "\(p)")
            XCTAssertEqual(CameraUpright.mirrors(p, forPreview: true), p == .front, "\(p)")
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
