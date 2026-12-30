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

    func testABufferIsNeverYoungerThanItsOwnLength() {
        // stamped 3 ms ago (a delivery time), but 100 ms of sound is here: its first sample is 100 ms old, plus the input's 20 ms
        XCTAssertEqual(CaptureAge.micros(capturedSeconds: 5.097, nowSeconds: 5.1, extraSeconds: 0.020, atLeastSeconds: 0.1), 120_000)
        // a stamp older than the buffer is long is kept
        XCTAssertEqual(CaptureAge.micros(capturedSeconds: 5.0, nowSeconds: 5.13, atLeastSeconds: 0.1), 130_000)
        XCTAssertEqual(CaptureAge.micros(capturedSeconds: 5.0, nowSeconds: 5.13, atLeastSeconds: .nan), 130_000)
    }
}
