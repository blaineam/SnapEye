import XCTest
@testable import SnapEyeKit

/// The remote camera's lens list: what a phone with one, two, three and four lenses offers, in what order, with what names.
final class CameraLensesTests: XCTestCase {
    typealias F = CameraLenses.Found
    let front = F(id: "f", placement: .front, glass: .wide)
    let back = F(id: "b", placement: .back, glass: .wide)
    let ultra = F(id: "u", placement: .back, glass: .ultraWide)
    let tele = F(id: "t", placement: .back, glass: .telephoto)

    func testAProPhoneOffersFourLensesInOrderWhateverOrderTheSystemListsThem() {
        let list = CameraLenses.choices(from: [tele, back, front, ultra])
        XCTAssertEqual(list.map(\.lens), [.front, .back, .ultraWide, .telephoto])
        XCTAssertEqual(list.map(\.id), ["f", "b", "u", "t"])
        XCTAssertTrue(CameraLenses.offersChoice(list))
    }

    func testAPhoneWithOnlyFrontAndBackJustFlips() {
        let list = CameraLenses.choices(from: [back, front])
        XCTAssertEqual(list.map(\.lens), [.front, .back]); XCTAssertFalse(CameraLenses.offersChoice(list))
        XCTAssertEqual(CameraLenses.flipped(from: "f", in: list)?.id, "b"); XCTAssertEqual(CameraLenses.flipped(from: "b", in: list)?.id, "f")
    }

    func testThreeLensesIsAChoice() {
        XCTAssertTrue(CameraLenses.offersChoice(CameraLenses.choices(from: [front, back, ultra])))
        XCTAssertEqual(CameraLenses.choices(from: [front, back, ultra]).map(\.lens), [.front, .back, .ultraWide])
    }

    func testEachLensOnceAndOnlyTheOnesAPhoneHas() {
        let twin = F(id: "b2", placement: .back, glass: .wide)
        XCTAssertEqual(CameraLenses.choices(from: [back, twin]).map(\.id), ["b"], "the first camera found for a lens")
        let odd = [F(id: "x", placement: .other, glass: .wide), F(id: "y", placement: .front, glass: .ultraWide), F(id: "z", placement: .back, glass: .other)]
        XCTAssertTrue(CameraLenses.choices(from: odd).isEmpty, "external, combined and unknown cameras are not offered")
        XCTAssertTrue(CameraLenses.choices(from: []).isEmpty)
    }

    func testTheLensInUseAndFlippingFromAnyLens() {
        let list = CameraLenses.choices(from: [front, back, ultra, tele])
        XCTAssertEqual(CameraLenses.current(id: "u", in: list)?.lens, .ultraWide)
        XCTAssertNil(CameraLenses.current(id: "gone", in: list)); XCTAssertNil(CameraLenses.current(id: nil, in: list))
        XCTAssertEqual(CameraLenses.flipped(from: "u", in: list)?.lens, .front, "flipping from a back lens goes to the front")
        XCTAssertEqual(CameraLenses.flipped(from: "f", in: list)?.lens, .back)
    }

    func testEveryLensHasAName() {
        XCTAssertEqual(CameraLens.allCases.count, 4)
        for l in CameraLens.allCases { XCTAssertFalse(l.name.isEmpty, "\(l)") }
    }
}
