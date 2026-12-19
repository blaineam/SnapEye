import XCTest

/// The Effects panel in the Mac Studio window (design/STUDIO-EFFECTS.md): it floats inside the window, holds the stage above the
/// tools with nothing to scroll, and Rotate right reaches the engine. Leaves `effects-mac-app` for the effects-gallery-mac artifact.
final class StudioEffectsUITests: XCTestCase {
    var app: XCUIApplication!

    override func setUpWithError() throws {
        continueAfterFailure = false
        let out = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-fx-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        app = XCUIApplication()
        app.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio"]
        app.launch()
    }

    override func tearDown() { app?.terminate() }

    override func record(_ issue: XCTIssue) {
        print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(app.debugDescription)")
        super.record(issue)
    }

    func shot(_ name: String, _ window: XCUIElement) {
        let a = XCTAttachment(screenshot: window.screenshot())
        a.name = name; a.lifetime = .keepAlways
        add(a)
    }

    func testTheEffectsPanelFitsTheWindowAndTurnsASource() throws {
        let studio = app.windows["SnapEye Studio"]
        XCTAssertTrue(studio.waitForExistence(timeout: 20), "Studio window")
        let rail = studio.descendants(matching: .any)["studio-rail-effects"]
        XCTAssertTrue(rail.waitForExistence(timeout: 30), "the Effects rail item")
        rail.click()
        let panel = studio.descendants(matching: .any)["studio-panel-effects"]
        XCTAssertTrue(panel.waitForExistence(timeout: 10), "the Effects panel")
        let w = studio.frame
        XCTAssertGreaterThanOrEqual(panel.frame.minY, w.minY - 1)
        XCTAssertLessThanOrEqual(panel.frame.maxY, w.maxY + 1, "the panel stays inside the window")
        let stage = studio.descendants(matching: .any)["studio-picture-stage"]
        let none = studio.descendants(matching: .any)["studio-picture-none"]
        let either = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in stage.exists || none.exists }, object: nil)
        XCTAssertEqual(XCTWaiter().wait(for: [either], timeout: 20), .completed, "the stage, or the empty state")
        if stage.exists {
            let right = studio.buttons["studio-picture-right"]
            XCTAssertTrue(right.exists && right.isHittable, "Rotate right is in reach")
            XCTAssertLessThanOrEqual(stage.frame.maxY, right.frame.minY + 1, "the stage is above the tools")
            let summary = studio.staticTexts["studio-picture-summary"]
            right.click()
            // A Mac static text carries its words in value (iOS: label).
            let turned = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label CONTAINS 'turned 90' OR value CONTAINS 'turned 90'"), object: summary)
            XCTAssertEqual(XCTWaiter().wait(for: [turned], timeout: 15), .completed, "rotate right reaches the engine")
            Thread.sleep(forTimeInterval: 1)
            shot("effects-mac-app", studio)
            studio.buttons["studio-picture-reset"].click()
        } else {
            XCTAssertTrue(studio.buttons["studio-picture-open-scenes"].exists, "the empty state offers Scenes")
            shot("effects-mac-app-empty", studio)
        }
    }
}
