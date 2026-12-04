import XCTest
@testable import SnapEye

final class KeyChordTests: XCTestCase {
    func testChordsAreSpelledTheWayTheEnginesKeyMapReadsThem() {
        XCTAssertEqual(KeyChord(characters: " ", keyCode: 49).chord, "Space")
        XCTAssertEqual(KeyChord(characters: "\r", keyCode: 36).chord, "Enter")
        XCTAssertEqual(KeyChord(characters: "\u{1b}", keyCode: 53).chord, "Escape")
        XCTAssertEqual(KeyChord(characters: "p", keyCode: 35, control: true).chord, "Ctrl+P")
        XCTAssertEqual(KeyChord(characters: "p", keyCode: 35, control: true, shift: true).chord, "Ctrl+Shift+P")
        XCTAssertEqual(KeyChord(characters: ".", keyCode: 47, control: true).chord, "Ctrl+.")
        XCTAssertEqual(KeyChord(characters: "3", keyCode: 20).chord, "3")
        XCTAssertEqual(KeyChord(characters: "x", keyCode: 7, control: true, option: true, shift: true, command: true).chord, "Ctrl+Alt+Shift+Meta+X")
        XCTAssertEqual(KeyChord(characters: "\u{f704}", keyCode: 96).chord, "F5")
        XCTAssertNil(KeyChord(characters: "", keyCode: 255).chord, "no name for the key")
    }
}
