import XCTest
@testable import SnapEyeKit

final class CaptureAgeTests: XCTestCase {
    func testAnAgeIsHowLongBeforeNowSomethingWasCaptured() {
        XCTAssertEqual(CaptureAge.micros(capturedSeconds: 10.0, nowSeconds: 10.07), 70_000)
        XCTAssertEqual(CaptureAge.micros(capturedSeconds: 10.0, nowSeconds: 10.0), 0)
    }

    func testTheInputsOwnLatencyIsAddedToASoundsAge() {
        // a buffer stamped 100 ms ago from a microphone that takes 12 ms to deliver what it hears
        XCTAssertEqual(CaptureAge.micros(capturedSeconds: 5.0, nowSeconds: 5.1, extraSeconds: 0.012), 112_000)
    }

    func testAStampAMomentInTheFutureIsNowAndOneFarInTheFutureIsNotBelieved() {
        XCTAssertEqual(CaptureAge.micros(capturedSeconds: 5.01, nowSeconds: 5.0), 0)
        XCTAssertNil(CaptureAge.micros(capturedSeconds: 6.0, nowSeconds: 5.0))
    }

    func testNoStampOrAnImplausiblyOldOneGivesNoAge() {
        XCTAssertNil(CaptureAge.micros(capturedSeconds: nil, nowSeconds: 5.0))
        XCTAssertNil(CaptureAge.micros(capturedSeconds: 1.0, nowSeconds: 5.0), "four seconds old is a different clock, not a slow camera")
        XCTAssertNil(CaptureAge.micros(capturedSeconds: .nan, nowSeconds: 5.0))
    }
}
