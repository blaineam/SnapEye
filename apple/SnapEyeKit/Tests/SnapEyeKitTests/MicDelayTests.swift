import XCTest
@testable import SnapEyeKit

final class MicDelayTests: XCTestCase {
    private func defaults() -> UserDefaults {
        let name = "micdelay-\(UUID().uuidString)"
        let d = UserDefaults(suiteName: name)!
        d.removePersistentDomain(forName: name)
        return d
    }

    func testTheDefaultIsTheComputedAlignmentAndAChoiceIsKept() {
        let d = defaults()
        XCTAssertEqual(MicDelay.load(d), 0)
        MicDelay.save(-120, d)
        XCTAssertEqual(MicDelay.load(d), -120)
        MicDelay.save(0, d)
        XCTAssertNil(d.object(forKey: MicDelay.key), "0 is the absence of a choice")
    }

    func testTheRangeIsMinus300ToPlus500() {
        XCTAssertEqual(MicDelay.clamp(-1000), -300)
        XCTAssertEqual(MicDelay.clamp(900), 500)
        let d = defaults()
        MicDelay.save(10_000, d)
        XCTAssertEqual(MicDelay.load(d), 500)
    }

    func testSliderPositionsSnapToTenAndAreShownWithTheirSign() {
        XCTAssertEqual(MicDelay.snapped(123.4), 120)
        XCTAssertEqual(MicDelay.snapped(-8), -10)
        XCTAssertEqual(MicDelay.signed(120), "+120")
        XCTAssertEqual(MicDelay.signed(-80), "-80")
        XCTAssertEqual(MicDelay.signed(0), "0")
    }
}
