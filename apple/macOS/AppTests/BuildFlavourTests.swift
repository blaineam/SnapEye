import XCTest
@testable import SnapEye

final class BuildFlavourTests: XCTestCase {
    func testAppStoreBuildCannotLoadCodeItDidNotShip() {
        let c = BuildFlavour.macAppStore.capabilities
        XCTAssertFalse(c.ndi); XCTAssertFalse(c.userPlugins); XCTAssertFalse(c.downloadedSpeechEngine)
        XCTAssertTrue(c.onDeviceSpeech, "Apple's recogniser is the speech path in both builds")
        let note = BuildFlavour.macAppStore.limitationsNote ?? ""
        for word in ["NDI", "plug-ins", "speech"] { XCTAssertTrue(note.contains(word), word) }
    }
    func testDirectBuildHasEverythingAndNoNote() {
        let c = BuildFlavour.direct.capabilities
        XCTAssertTrue(c.ndi && c.userPlugins && c.downloadedSpeechEngine)
        XCTAssertNil(BuildFlavour.direct.limitationsNote)
    }
    func testTestHostIsTheDirectDebugBuild() {
        XCTAssertEqual(BuildFlavour.current, .direct, "Debug and ReleaseDirect are not sandboxed")
    }
}
