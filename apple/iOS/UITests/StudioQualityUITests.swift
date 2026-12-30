import XCTest

/// The Studio's quality setting (Settings panel): camera picture size and rate, the detail of the pictures on screen, and the size of
/// what is recorded and streamed. The simulator has no camera, so `-SNAPEYE_TEST_QUALITY_FORMATS` gives the menus the formats of a
/// made-up pair of cameras (a back one with 4K that runs only alone, a front one with no 4K). What this proves on a simulator: the
/// menus offer what the device offers and say why a size is not, a choice is kept across a relaunch, and Automatic comes back. That
/// a real camera then runs at the chosen size is proved by the unit tests of the plan and, on hardware, only on a device.
final class StudioQualityUITests: XCTestCase {
    var app: XCUIApplication!

    /// `openSettings` false leaves every panel closed: the Output sheet test needs that, because the Settings panel holds the same
    /// switch (same identifier) and sits behind the sheet, covered, where `firstMatch` found it instead of the sheet's.
    func launch(keep: Bool = false, openSettings: Bool = true) {
        app = XCUIApplication()
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TEST_QUALITY_FORMATS"] + (keep ? ["-SNAPEYE_KEEP_QUALITY"] : [])
        app.launch()
        let tab = app.buttons.matching(NSPredicate(format: "label == 'Studio'")).firstMatch
        XCTAssertTrue(tab.waitForExistence(timeout: 20), "the Studio tab")
        for _ in 0..<3 where !tab.isSelected {
            tab.tap()
            _ = XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "isSelected == true"), evaluatedWith: tab)], timeout: 4)
        }
        let rail = app.buttons["studio-rail-settings"]
        XCTAssertTrue(rail.waitForExistence(timeout: 20), "the Settings rail button")
        guard openSettings else { return }
        rail.tap()
        PanelReach.expand(app)
    }

    override func setUp() { continueAfterFailure = false; executionTimeAllowance = 600 }

    override func record(_ issue: XCTIssue) {
        if let app { print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(app.debugDescription)") }
        super.record(issue)
    }

    func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }

    /// Scrolls the panel until the element is whole inside it.
    func reach(_ id: String) -> XCUIElement {
        let e = element(id)
        XCTAssertTrue(e.waitForExistence(timeout: 30), "\(id) exists")
        // The innermost scroll view that holds the control (the panel's list). `scrollViews.element(boundBy: 0)` is the scene strip
        // now that it is first in the tree: 25 drags on it per control moved nothing and one test ran past its 10 minutes.
        // Drags start in the panel's side margin so none begins on a switch.
        PanelReach.reach(app, e, dx: 0.02)
        XCTAssertTrue(e.isHittable, "\(id) can be reached by scrolling the panel")
        return e
    }

    func testTheMenusOfferWhatTheDeviceOffersAndSayWhyNot() {
        launch()
        let auto = reach("studio-quality-size-auto")
        XCTAssertTrue(auto.isSelected, "Automatic is the default")
        // 4K: offered, with the caution that it runs one camera at a time (the made-up back camera has it only alone).
        let k4 = reach("studio-quality-size-2160")
        XCTAssertTrue(k4.isEnabled, "4K is offered where a camera has it")
        XCTAssertTrue(element("studio-quality-size-2160-note").exists, "and says it works with one camera at a time")
        XCTAssertTrue(reach("studio-quality-size-1080").isEnabled)
        XCTAssertTrue(reach("studio-quality-size-720").isEnabled)
        // 540: no camera of the pair has it. It is shown, switched off, with the reason; it is not swapped for another size.
        let p540 = reach("studio-quality-size-540")
        XCTAssertFalse(p540.isEnabled, "540p is not offered by these cameras")
        XCTAssertTrue(element("studio-quality-size-540-note").exists, "and says why")
        // Rates: 15, 24, 30 and 60 are all shown; 60 is a choice, never the selected one until the person taps it.
        for r in [15, 24, 30, 60] { XCTAssertTrue(reach("studio-quality-rate-\(r)").exists, "\(r)") }
        XCTAssertTrue(reach("studio-quality-rate-auto").isSelected, "Automatic stays the default")
        XCTAssertFalse(reach("studio-quality-rate-60").isSelected, "60 is never the default")
    }

    func testAChoiceIsKeptAndAutomaticComesBack() {
        launch()
        reach("studio-quality-size-1080").tap()
        XCTAssertTrue(reach("studio-quality-size-1080").isSelected); XCTAssertFalse(reach("studio-quality-size-auto").isSelected)
        reach("studio-quality-rate-24").tap()
        XCTAssertTrue(reach("studio-quality-rate-24").isSelected)
        reach("studio-quality-detail-full").tap()
        XCTAssertTrue(reach("studio-quality-detail-full").isSelected)
        app.terminate()
        launch(keep: true)
        XCTAssertTrue(reach("studio-quality-size-1080").isSelected, "the size is kept")
        XCTAssertTrue(reach("studio-quality-rate-24").isSelected, "the rate is kept")
        XCTAssertTrue(reach("studio-quality-detail-full").isSelected, "the picture detail is kept")
        // Back to Automatic.
        reach("studio-quality-size-auto").tap(); reach("studio-quality-rate-auto").tap(); reach("studio-quality-detail-auto").tap()
        XCTAssertTrue(reach("studio-quality-size-auto").isSelected); XCTAssertTrue(reach("studio-quality-rate-auto").isSelected)
        XCTAssertTrue(reach("studio-quality-detail-auto").isSelected)
        app.terminate()
        launch()   // a test starts from Automatic whatever was chosen
        XCTAssertTrue(reach("studio-quality-size-auto").isSelected)
    }

    /// Heat: "Preview at full quality" is a plain switch next to the picture detail, off by default, and kept across a relaunch.
    func testPreviewAtFullQualityIsAnOffByDefaultSwitchThatIsKept() {
        launch()
        let sw = reach("studio-preview-full-quality")
        XCTAssertEqual(sw.value as? String, "0", "off by default")
        sw.tap()
        XCTAssertEqual(reach("studio-preview-full-quality").value as? String, "1")
        app.terminate()
        launch(keep: true)
        XCTAssertEqual(reach("studio-preview-full-quality").value as? String, "1", "kept")
        reach("studio-preview-full-quality").tap()
        XCTAssertEqual(reach("studio-preview-full-quality").value as? String, "0")
    }

    /// The recording and streaming size: 4K is a choice here where the device can make it, and where it cannot the row is switched off
    /// with the reason. A choice applies while Studio runs; nothing in the sheet tells the person to reopen the app.
    func testTheOutputSizeAppliesLiveAndSaysWhyItIsNotOffered() {
        launch()
        XCTAssertTrue(reach("studio-quality-output-automatic").isSelected)
        XCTAssertFalse(element("studio-quality-output-later").exists, "nothing says a new size waits for a relaunch")
        XCTAssertFalse(element("studio-quality-output-pending").exists)
        let k4 = reach("studio-quality-output-p2160")
        if k4.isEnabled {
            k4.tap()
            XCTAssertTrue(reach("studio-quality-output-p2160").isSelected)
            reach("studio-quality-output-automatic").tap()
            XCTAssertTrue(reach("studio-quality-output-automatic").isSelected)
        } else {
            XCTAssertTrue(element("studio-quality-output-p2160-note").exists, "a size this device cannot make says why")
        }
        XCTAssertTrue(reach("studio-quality-output-p1080").isEnabled)
    }
    // MARK: Record each source separately: the one switch is reachable from Settings, from the Outputs panel and from the Output sheet.

    func testTheSeparateFilesSwitchIsInSettings() {
        launch()
        let t = reach("studio-record-each-source")
        XCTAssertTrue(t.exists, "Settings > Recording files")
    }

    func testTheSeparateFilesSwitchIsInTheOutputsPanelRecordingCard() {
        launch()
        let rail = app.buttons["studio-rail-destinations"]
        XCTAssertTrue(rail.waitForExistence(timeout: 20), "the Outputs rail button")
        rail.tap()
        let t = reach("studio-record-each-source")
        XCTAssertTrue(t.exists, "Outputs > Recording")
        let before = t.value as? String
        t.tap()
        XCTAssertNotEqual(t.value as? String, before, "tapping it changes it")
        t.tap()
    }

    func testTheSeparateFilesSwitchIsFirstInTheOutputSheet() {
        // No panel open: the Settings panel holds a switch with this same identifier, and behind a sheet it is covered (iPad) or off
        // the sheet's screen area (iPhone), so a query by identifier would find that one, not the sheet's, and it is never hittable.
        launch(openSettings: false)
        let chip = app.buttons["studio-quality-chip"]
        XCTAssertTrue(chip.waitForExistence(timeout: 20), "the Output chip")
        chip.tap()
        let done = app.buttons["studio-quality-done"]
        XCTAssertTrue(done.waitForExistence(timeout: 10), "the Output sheet")
        let all = app.descendants(matching: .any).matching(identifier: "studio-record-each-source")
        let t = all.firstMatch
        XCTAssertTrue(t.waitForExistence(timeout: 10), "the switch is in the Output sheet")
        XCTAssertEqual(all.count, 1, "one such switch while the sheet is open: the sheet's")
        // The sheet slides up: wait until the switch has stopped moving and is on screen, then judge it where it rests.
        let resting = NSPredicate(format: "isHittable == true")
        XCTAssertEqual(XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: resting, object: t)], timeout: 15), .completed, "visible without scrolling")
        let sheetTop = done.frame.minY
        XCTAssertLessThan(t.frame.maxY, sheetTop, "above Done, with no scrolling: \(t.frame) vs Done at \(sheetTop)")
    }
}
