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
    // MARK: the second screen is part of the Studio plan

    func testPresentingOnASecondScreenAsksThePlanAndARefusalStartsNothing() {
        let m = model(); var asked: [Bool] = []
        m.secondScreenGate = { pressed in asked.append(pressed); return false }
        m.externalScreenConnected("TV")
        m.start()
        XCTAssertEqual(asked, [true], "pressing Present asks, and says it was pressed (the paywall opens)")
        XCTAssertFalse(m.presenting); XCTAssertEqual(m.target, .off)
        m.secondScreenGate = { _ in true }
        m.start()
        XCTAssertEqual(m.target, .externalDisplay(name: "TV"))
    }
    func testPresentingOnThisScreenIsFreeAndNeverAsks() {
        let m = model(); var asked = 0
        m.secondScreenGate = { _ in asked += 1; return false }
        m.start()
        XCTAssertEqual(m.target, .thisScreen); XCTAssertEqual(asked, 0)
    }
    func testAScreenArrivingMidShowIsAskedQuietlyAndARefusalKeepsTheSlideHere() {
        let m = model(); var asked: [Bool] = []
        m.secondScreenGate = { pressed in asked.append(pressed); return false }
        m.start()
        m.externalScreenConnected("TV")
        XCTAssertEqual(asked, [false], "nobody pressed anything: no paywall")
        XCTAssertFalse(m.secondScreenAllowed)
        XCTAssertEqual(m.target, .thisScreen, "the slide stays on this device; the second screen stays black")
        m.stop(); XCTAssertTrue(m.secondScreenAllowed, "the next show asks again")
    }
    func testAPlanThatLapsesDuringAShowNeverBlanksTheSecondScreen() {
        let m = model(); var paid = true
        m.secondScreenGate = { _ in paid }
        m.externalScreenConnected("TV"); m.start()
        paid = false
        m.next(); m.toggleBlank(); m.toggleBlank(); m.start()
        XCTAssertEqual(m.target, .externalDisplay(name: "TV"), "moving through the show is not a new start")
        XCTAssertEqual(m.audienceFrame?.title, "How SnapEye presents")
    }

    func testNewSourceRestartsAtTheFirstSlide() {
        let m = model(); m.start(); m.next()
        m.use(SampleDeck(titles: ["A", "B"]))
        XCTAssertEqual(m.index, 0); XCTAssertEqual(m.count, 2)
    }
}

@MainActor
final class OnDeviceSpeechTests: XCTestCase {
    func testTheRecogniserReportsAnAvailabilityAndStartsOnlyWhenReady() async {
        let s = OnDeviceSpeech()
        var heard = false
        s.onWords = { _ in heard = true }
        XCTAssertNil(s.known, "making it asks the system nothing")
        // Whatever this machine supports, asking never crashes, and start() listens only if the on-device model is ready.
        let a = await s.availability()
        XCTAssertTrue([.ready, .notAuthorised, .noOnDeviceModel, .unsupported].contains(a))
        XCTAssertEqual(s.known, a)
        s.stop()
        XCTAssertFalse(heard)
    }

    /// The system can take minutes to answer (its recognition service was slow to start on a CI simulator, and the Studio
    /// stood still for as long). The question is asked off the main thread, and the main thread goes on working meanwhile.
    func testASlowSystemAnswerDoesNotHoldTheMainThread() async {
        let release = DispatchSemaphore(value: 0)
        let seen = Seen()
        let s = OnDeviceSpeech(probe: { _ in
            seen.set(askedOnMain: Thread.isMainThread)
            _ = release.wait(timeout: .now() + 10)          // the slow service
            seen.setAnswered()
            return OnDeviceSpeech.Answer(recogniser: nil, availability: .noOnDeviceModel)
        })
        let asking = Task { await s.availability() }
        var turns = 0
        for _ in 0..<25 { try? await Task.sleep(nanoseconds: 10_000_000); turns += 1 }     // the main actor keeps taking turns
        XCTAssertEqual(turns, 25)
        XCTAssertEqual(seen.askedOnMain, false, "the system is asked on a background thread")
        XCTAssertFalse(seen.answered, "the main thread did all that while the system had not answered yet")
        XCTAssertNil(s.known)
        release.signal()
        let answer = await asking.value
        XCTAssertEqual(answer, .noOnDeviceModel)
        XCTAssertEqual(s.known, .noOnDeviceModel)
    }

    func testStartListensOnlyWhenTheSystemSaysReadyAndStopWins() async {
        let notReady = OnDeviceSpeech(probe: { _ in OnDeviceSpeech.Answer(recogniser: nil, availability: .noOnDeviceModel) })
        notReady.start()
        XCTAssertTrue(notReady.isListening, "wanted, until the system answers")
        for _ in 0..<200 where notReady.isListening { try? await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertFalse(notReady.isListening, "no on-device model: it does not listen")
        XCTAssertEqual(notReady.known, .noOnDeviceModel)

        // Stopped before the system answered: the late answer starts nothing.
        let release = DispatchSemaphore(value: 0)
        let late = OnDeviceSpeech(probe: { _ in _ = release.wait(timeout: .now() + 10); return OnDeviceSpeech.Answer(recogniser: nil, availability: .ready) })
        late.start(); late.stop()
        XCTAssertFalse(late.isListening)
        release.signal()
        for _ in 0..<200 where late.known == nil { try? await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(late.known, .ready)
        XCTAssertFalse(late.isListening, "stop() before the answer wins")
    }
}

private final class Seen: @unchecked Sendable {
    private let lock = NSLock()
    private var _askedOnMain: Bool?, _answered = false
    func set(askedOnMain: Bool) { lock.lock(); _askedOnMain = askedOnMain; lock.unlock() }
    func setAnswered() { lock.lock(); _answered = true; lock.unlock() }
    var askedOnMain: Bool? { lock.lock(); defer { lock.unlock() }; return _askedOnMain }
    var answered: Bool { lock.lock(); defer { lock.unlock() }; return _answered }
}

/// `OffMain`: questions to the system are asked off the main thread and answered on it, in the order they were asked.
@MainActor
final class OffMainTests: XCTestCase {
    func testWorkRunsOffTheMainThreadAndTheAnswerComesBackOnIt() async {
        let lane = OffMain("test.read")
        let seen = Seen()
        let done = expectation(description: "answered")
        lane.read({ seen.set(askedOnMain: Thread.isMainThread); return 7 }) { answer in
            XCTAssertTrue(Thread.isMainThread)
            XCTAssertEqual(answer, 7)
            done.fulfill()
        }
        await fulfillment(of: [done], timeout: 10)
        XCTAssertEqual(seen.askedOnMain, false)
        let onMain = await lane.run { Thread.isMainThread }
        XCTAssertFalse(onMain)
    }

    func testAnswersOfOneLaneArriveInTheOrderAsked() async {
        let lane = OffMain("test.order")
        var got: [Int] = []
        let done = expectation(description: "all answered")
        for n in 0..<40 {
            // the early ones take longer than the late ones: only the lane's order keeps them in line
            lane.read({ Thread.sleep(forTimeInterval: n < 5 ? 0.02 : 0); return n }) { got.append($0); if got.count == 40 { done.fulfill() } }
        }
        await fulfillment(of: [done], timeout: 20)
        XCTAssertEqual(got, Array(0..<40))
    }

    func testTheMainThreadIsFreeWhileTheWorkWaits() async {
        let release = DispatchSemaphore(value: 0)
        let seen = Seen()
        let done = expectation(description: "answered")
        OffMain.shared.read({ _ = release.wait(timeout: .now() + 10); seen.setAnswered(); return true }) { _ in done.fulfill() }
        var turns = 0
        for _ in 0..<25 { try? await Task.sleep(nanoseconds: 10_000_000); turns += 1 }
        XCTAssertEqual(turns, 25)
        XCTAssertFalse(seen.answered, "the main thread took its turns while the work was still waiting")
        release.signal()
        await fulfillment(of: [done], timeout: 10)
    }
}
