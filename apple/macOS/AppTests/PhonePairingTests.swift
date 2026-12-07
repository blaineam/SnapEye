import XCTest
@testable import SnapEye

final class FakePairingServer: PhonePairingServer {
    var asked: PendingPhone?
    var answers: [Bool] = []
    var cancelled = 0, resets = 0
    var refusal: String?
    var tried = false
    func reused() -> Bool { defer { tried = false }; return tried }
    func removeAll() throws { try save(); list = [] }
    var list: [PairedPhone] = []
    func newCode() throws -> PairingCode { if let refusal { throw PairingProblem(message: refusal) }; return PairingCode(link: "snapeye://pair?v=2&h=mac.local&p=8723&k=abc&c=0123", expiresIn: 3) }
    func cancelCode() { cancelled += 1 }
    func pending() -> PendingPhone? { asked }
    var numbers: [String] = []
    var failing = false
    private func save() throws { if failing { throw PairingProblem(message: "the list could not be saved") } }
    func answer(_ number: String, allow: Bool) {
        numbers.append(number)
        answers.append(allow)
        if allow, let p = asked { list.append(PairedPhone(id: "d1", name: p.name, pairedAt: Date(), lastUsed: nil)) }
        asked = nil
    }
    func devices() -> [PairedPhone] { list }
    func revoke(_ id: String) throws { try save(); list.removeAll { $0.id == id } }
    func reset() throws { try save(); resets += 1; list = [] }
}

@MainActor
final class PhonePairingTests: XCTestCase {
    func model(_ server: FakePairingServer) -> PhonePairingModel { let m = PhonePairingModel(); m.use(server); return m }

    func testACodeCountsDownAndGoesAway() {
        let s = FakePairingServer(), m = model(s)
        m.pairAPhone(); XCTAssertNotNil(m.code); XCTAssertEqual(m.secondsLeft, 3)
        m.tick(); m.tick(); XCTAssertEqual(m.secondsLeft, 1)
        m.tick(); XCTAssertNil(m.code, "expired"); XCTAssertEqual(s.cancelled, 1)
        XCTAssertEqual(PhonePairingModel.countdown(119), "1:59")
    }

    func testAPhoneIsPairedOnlyWhenThePersonAllowsIt() {
        for allow in [false, true] {
            let s = FakePairingServer(), m = model(s)
            var shown: PendingPhone?
            m.ask = { shown = $0; return allow }
            m.pairAPhone()
            s.asked = PendingPhone(name: "Pixel 9", number: "4821")
            m.tick()
            XCTAssertEqual(shown?.number, "4821", "the number the phone shows is in the question")
            XCTAssertEqual(s.answers, [allow])
            XCTAssertEqual(s.numbers, ["4821"], "the answer names the phone that was shown")
            XCTAssertEqual(m.phones.map(\.name), allow ? ["Pixel 9"] : [])
            XCTAssertNil(m.code, "one code, one question")
        }
    }

    func testRemoveRemoveAllAndReset() {
        let s = FakePairingServer()
        s.list = [PairedPhone(id: "a", name: "A", pairedAt: nil, lastUsed: nil), PairedPhone(id: "b", name: "B", pairedAt: nil, lastUsed: Date())]
        let m = model(s)
        m.remove(m.phones[0]); XCTAssertEqual(m.phones.map(\.id), ["b"])
        m.removeAll(); XCTAssertTrue(m.phones.isEmpty)
        m.pairAPhone(); m.resetPairing(); XCTAssertEqual(s.resets, 1); XCTAssertNil(m.code)
    }

    func testAProblemIsSaidAndResetStillWorksWithoutAServer() {
        let s = FakePairingServer(), m = model(s)
        s.refusal = "This computer isn't on a network a phone can reach."
        m.pairAPhone(); XCTAssertNil(m.code); XCTAssertNotNil(m.problem)
        s.tried = true; m.refresh(); XCTAssertTrue(m.codeReused)
        var recovered = false
        m.recover = { recovered = true }
        m.use(nil, problem: "The list of paired phones is damaged. Reset pairing.")
        XCTAssertNotNil(m.problem)
        m.resetPairing(); XCTAssertTrue(recovered)
    }

    func testARemovalThatCouldNotBeSavedIsSaid() {
        let s = FakePairingServer()
        s.list = [PairedPhone(id: "a", name: "A", pairedAt: nil, lastUsed: nil)]
        let m = model(s)
        s.failing = true
        m.remove(m.phones[0]); XCTAssertNotNil(m.problem); XCTAssertEqual(m.phones.map(\.id), ["a"])
        s.failing = false
        m.removeAll(); XCTAssertNil(m.problem); XCTAssertTrue(m.phones.isEmpty)
    }

    func testTheQRCodeHoldsTheLink() throws {
        let link = "snapeye://pair?v=2&h=mac.local&p=8723&k=abc&c=0123456789abcdef"
        let img = try XCTUnwrap(PhonePairingModel.qr(link))
        let cg = try XCTUnwrap(img.cgImage(forProposedRect: nil, context: nil, hints: nil))
        let detector = try XCTUnwrap(CIDetector(ofType: CIDetectorTypeQRCode, context: nil, options: nil))
        // pad with white so the finder has its quiet zone
        let base = CIImage(cgImage: cg)
        let padded = base.composited(over: CIImage(color: .white).cropped(to: base.extent.insetBy(dx: -40, dy: -40)))
        XCTAssertEqual((detector.features(in: padded).first as? CIQRCodeFeature)?.messageString, link)
    }
}
