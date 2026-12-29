import XCTest
import QuartzCore
@testable import SnapEye

/// The UI-test diary's animation probe (what names the layer that keeps XCUITest from finding the app idle after a rotation).
@MainActor
final class StudioPerfProbeTests: XCTestCase {
    func testAQuietTreeReportsNothing() {
        let root = CALayer(); root.addSublayer(CALayer())
        XCTAssertNil(StudioPerf.animatingLayers(in: [root]))
    }

    func testARepeatingAnimationIsNamedAndCountedAsForever() {
        let root = CALayer(); let child = CALayer(); root.addSublayer(child)
        let spin = CABasicAnimation(keyPath: "transform.rotation.z"); spin.duration = 1; spin.repeatCount = .infinity
        child.add(spin, forKey: "spin")
        let once = CABasicAnimation(keyPath: "opacity"); once.duration = 1
        root.add(once, forKey: "fade")
        let line = StudioPerf.animatingLayers(in: [root])
        XCTAssertNotNil(line)
        XCTAssertTrue(line?.contains("2 (1 repeating forever)") == true, line ?? "")
        XCTAssertTrue(line?.contains("CALayer:spin∞") == true, line ?? "")
        XCTAssertTrue(line?.contains("CALayer:fade") == true, line ?? "")
    }

    func testTheWalkIsBounded() {
        let root = CALayer()
        for _ in 0..<50 { root.addSublayer(CALayer()) }
        let a = CABasicAnimation(keyPath: "opacity"); a.duration = 1
        root.sublayers?.last?.add(a, forKey: "late")
        XCTAssertNil(StudioPerf.animatingLayers(in: [root], nodeCap: 10), "past the cap nothing more is walked")
    }
}
