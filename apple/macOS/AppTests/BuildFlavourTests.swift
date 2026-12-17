import XCTest
@testable import SnapEye

final class BuildFlavourTests: XCTestCase {
    func testAppStoreBuildCannotLoadCodeItDidNotShip() {
        let c = BuildFlavour.macAppStore.capabilities
        XCTAssertFalse(c.ndi); XCTAssertFalse(c.userPlugins); XCTAssertFalse(c.downloadedSpeechEngine)
        XCTAssertTrue(c.onDeviceSpeech, "Apple's recogniser is the speech path in both builds")
        let note = BuildFlavour.macAppStore.limitationsNote ?? ""
        for word in ["network video", "plug-ins", "speech"] { XCTAssertTrue(note.contains(word), word) }
        XCTAssertFalse(note.contains("NDI"), "the note names no other company's product")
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

/// The download build's plan: the licence layer tells the engine at launch even with no plan, and the test arguments fix a plan.
@MainActor
final class DirectStudioPlanTests: XCTestCase {
    func testLaunchWithNoLicenceTellsTheEngineNull() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-direct-plan-" + UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        let plan = DirectStudioPlan(arguments: [], supportDirectory: dir)
        var told: [String] = []
        plan.start { told.append($0) }
        let deadline = Date().addingTimeInterval(5)
        while told.isEmpty && Date() < deadline { RunLoop.current.run(until: Date().addingTimeInterval(0.05)) }
        XCTAssertEqual(told, ["null"], "the gate is on from launch, with no plan")
        XCTAssertFalse(plan.grant.isPaid)
    }
    func testTestArgumentsFixThePlan() {
        let plan = DirectStudioPlan(arguments: ["-SNAPEYE_UITEST", "-SNAPEYE_STUDIO_PLAN", "trial"], supportDirectory: nil)
        var told: [String] = []
        plan.start { told.append($0) }
        XCTAssertEqual(plan.grant.plan, "trial")
        XCTAssertTrue(told.first?.contains("\"trial\"") ?? false)
    }
}
