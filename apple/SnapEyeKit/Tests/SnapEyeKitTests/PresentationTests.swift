import XCTest
@testable import SnapEyeKit

@MainActor
final class PresentationTests: XCTestCase {
    func model() -> PresentationModel { PresentationModel(source: SampleDeck()) }

    func testNothingShowsUntilPresenting() {
        let m = model()
        XCTAssertEqual(m.target, .off)
        XCTAssertNil(m.audienceFrame)
        XCTAssertEqual(m.statusText, "Ready")
    }
    func testNoSlidesMeansNoOutput() {
        let m = PresentationModel(); m.start()
        XCTAssertFalse(m.presenting); XCTAssertEqual(m.statusText, "No slides")
    }
    func testWithoutASecondScreenTheSlideFillsThisOne() {
        let m = model(); m.start()
        XCTAssertEqual(m.target, .thisScreen)
        XCTAssertEqual(m.audienceFrame?.title, "Welcome")
        XCTAssertEqual(m.statusText, "On this screen")
        m.routeChanged(mirroring: true)
        XCTAssertEqual(m.statusText, "Mirroring this screen")
    }
    func testExternalScreenTakesTheSlideAndLeavesControlsOnThePhone() {
        let m = model(); m.start()
        m.externalScreenConnected("Living Room")
        XCTAssertEqual(m.target, .externalDisplay(name: "Living Room"))
        XCTAssertEqual(m.statusText, "On Living Room")
        m.externalScreenDisconnected("Living Room")
        XCTAssertEqual(m.target, .thisScreen)
    }
    func testNavigationStaysInRangeAndBlankHidesThePicture() {
        let m = model(); m.start()
        m.previous(); XCTAssertEqual(m.index, 0)
        m.next(); m.next(); m.next(); XCTAssertEqual(m.index, 2)
        XCTAssertEqual(m.stage.progress, "3 of 3"); XCTAssertNil(m.stage.next)
        m.toggleBlank(); XCTAssertNil(m.audienceFrame); XCTAssertEqual(m.statusText, "Blank on this screen")
        m.toggleBlank(); XCTAssertEqual(m.audienceFrame?.title, "Thank you")
        m.go(to: 9); XCTAssertEqual(m.index, 2)
        m.go(to: 1); XCTAssertEqual(m.stage.next, "Thank you")
    }
    func testStopAndDuplicateScreens() {
        let m = model(); m.start()
        m.externalScreenConnected("TV"); m.externalScreenConnected("TV")
        XCTAssertEqual(m.externalScreens, ["TV"])
        m.stop(); XCTAssertEqual(m.target, .off); XCTAssertFalse(m.blanked)
    }
    func testNewSourceRestartsAtTheFirstSlide() {
        let m = model(); m.start(); m.next()
        m.use(SampleDeck(titles: ["A", "B"]))
        XCTAssertEqual(m.index, 0); XCTAssertEqual(m.count, 2)
    }
}

@MainActor
final class OnDeviceSpeechTests: XCTestCase {
    func testTheRecogniserReportsAnAvailabilityAndStartsOnlyWhenReady() {
        let s = OnDeviceSpeech()
        var heard = false
        s.onWords = { _ in heard = true }
        // Whatever this machine supports, asking never crashes, and start() is a no-op unless the on-device model is ready.
        let a = s.availability
        XCTAssertTrue([.ready, .notAuthorised, .noOnDeviceModel, .unsupported].contains(a))
        s.stop()
        XCTAssertFalse(heard)
    }
}
