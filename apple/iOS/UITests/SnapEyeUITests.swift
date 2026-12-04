import XCTest

final class SnapEyeUITests: XCTestCase {
    var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST"]
        app.launch()
    }

    /// On any failed assertion, print the element tree and every accessibility id found, so a CI log says what exists.
    override func record(_ issue: XCTIssue) {
        let ids = Set(app.descendants(matching: .any).allElementsBoundByIndex.prefix(400).map { $0.identifier }.filter { !$0.isEmpty }).sorted()
        print("UITREE-ON-FAILURE: \(issue.compactDescription)\nids found (\(ids.count)): \(ids.joined(separator: ", "))\n\(app.debugDescription)")
        let note = XCTAttachment(string: app.debugDescription); note.name = "element tree"; note.lifetime = .keepAlways
        add(note)
        super.record(issue)
    }

    /// iPhone has a bottom tab bar; iPad has a floating top bar (which pages with a "Next Page" button when the
    /// tabs do not fit, as on iPad mini) or a sidebar. Look everywhere, paging the bar if needed.
    func openTab(_ name: String) {
        // Slides (the presenter) lives behind a switch inside the Studio tab.
        if name == "Present" {
            openTab("Studio")
            let slides = app.segmentedControls.buttons["Slides"]
            XCTAssertTrue(slides.waitForExistence(timeout: 5), "the Slides switch")
            slides.tap()
            return
        }
        let byLabel = NSPredicate(format: "label == %@", name)
        for _ in 0..<6 {
            let button = app.buttons.matching(byLabel).firstMatch
            if button.waitForExistence(timeout: 2), button.isHittable { button.tap(); return }
            let text = app.staticTexts.matching(byLabel).firstMatch
            if text.exists, text.isHittable { text.tap(); return }
            let next = app.buttons["Next Page"]
            if next.exists, next.isHittable { next.tap() } else { break }
        }
        // Last resort: the sidebar lists every tab.
        let toggle = app.buttons["ToggleSideBar"]
        if toggle.exists { toggle.tap() }
        let anywhere = app.descendants(matching: .any).matching(byLabel).firstMatch
        if !anywhere.waitForExistence(timeout: 5) { print("UIDUMP", app.debugDescription) }
        XCTAssertTrue(anywhere.exists, "no \(name) tab")
        anywhere.tap()
    }

    /// A real code made by the browser client (shared fixture with the web and Android tests).
    func offerCode() throws -> String {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { url.deleteLastPathComponent() }
        let data = try Data(contentsOf: url.appendingPathComponent("web-tests/fixtures/codes.json"))
        let json = try JSONSerialization.jsonObject(with: data) as! [String: Any]
        return ((json["cases"] as! [[String: Any]]).first { ($0["name"] as! String) == "js-offer-compressed" }!["code"]) as! String
    }

    func testCameraAnswersAnOfferLink() throws {
        let field = app.textFields["camera-input"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("https://blaineam.github.io/SnapEye/app/camera/#o=" + (try offerCode()))
        app.buttons["start-camera"].tap()
        XCTAssertTrue(app.staticTexts["answer-code"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["copy-code"].exists)
        app.buttons["stop-camera"].tap()
        XCTAssertTrue(app.textFields["camera-input"].waitForExistence(timeout: 5))
    }

    func testCameraRejectsGarbage() {
        let field = app.textFields["camera-input"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap(); field.typeText("hello")
        app.buttons["start-camera"].tap()
        XCTAssertTrue(app.staticTexts["camera-error"].waitForExistence(timeout: 5))
    }

    func testRemotePairsShowsButtonsAndPresses() {
        openTab("Remote")
        let field = app.textFields["remote-link"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap(); field.typeText("http://192.168.1.5:7878/?t=uitest")
        app.buttons["pair"].tap()
        XCTAssertTrue(app.staticTexts["remote-title"].waitForExistence(timeout: 5))
        let record = app.buttons["btn-record"]
        XCTAssertTrue(record.waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["btn-shot"].exists)
        record.tap()
        let live = NSPredicate(format: "label CONTAINS[c] 'recording'")
        XCTAssertTrue(app.staticTexts.matching(live).firstMatch.waitForExistence(timeout: 6))
        app.buttons["unpair"].tap()
        XCTAssertTrue(app.textFields["remote-link"].waitForExistence(timeout: 5))
    }

    func testCaptureScreenHasRecordAndScreenshot() {
        openTab("Capture")
        XCTAssertTrue(app.buttons["record"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["screenshot"].exists)
    }

    func testPresentTabHasAirPlayPickerAndMovesThroughSlides() {
        openTab("Present")
        let picker = app.otherElements["airplay-picker"].exists ? app.otherElements["airplay-picker"] : app.buttons["airplay-picker"]
        XCTAssertTrue(picker.waitForExistence(timeout: 5), "AirPlay route picker is present")
        let title = app.staticTexts["stage-title"]
        XCTAssertTrue(title.waitForExistence(timeout: 5))
        XCTAssertEqual(title.label, "Welcome")
        app.buttons["slide-next"].tap()
        XCTAssertEqual(app.staticTexts["stage-title"].label, "How SnapEye presents")
        XCTAssertEqual(app.staticTexts["stage-progress"].label, "2 of 3")
        // No second screen in the simulator, so the slide fills this screen.
        app.buttons["present-start"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["audience-fullscreen"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.descendants(matching: .any)["audience-fullscreen"].label, "How SnapEye presents")
        app.descendants(matching: .any)["audience-fullscreen"].doubleTap()
        XCTAssertTrue(app.buttons["present-start"].waitForExistence(timeout: 5))
    }

    private func decksDir() -> URL {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { url.deleteLastPathComponent() }
        return url.appendingPathComponent("crates/studio-slides/tests/decks")
    }
    private func launch(opening file: String) {
        app.terminate()
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_OPEN_DECK", decksDir().appendingPathComponent(file).path]
        app.launch()
        openTab("Present")
    }

    func testOpensARealPptx() {
        launch(opening: "basic.pptx")
        XCTAssertTrue(app.staticTexts["deck-name"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.staticTexts["deck-name"].label, "basic")
        XCTAssertFalse(app.staticTexts["deck-error"].exists)
        XCTAssertNotEqual(app.staticTexts["stage-title"].label, "No slides")
        XCTAssertFalse(app.staticTexts["stage-progress"].label.hasPrefix("1 of 3"), "not the sample deck")
        app.buttons["present-start"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["audience-fullscreen"].waitForExistence(timeout: 5))
    }

    func testOpensAPdf() {
        launch(opening: "text.pdf")
        XCTAssertEqual(app.staticTexts["deck-name"].label, "text")
        XCTAssertFalse(app.staticTexts["deck-error"].exists)
        XCTAssertNotEqual(app.staticTexts["stage-title"].label, "No slides")
    }

    func testBadDeckShowsAnError() {
        launch(opening: "does-not-exist.pptx")
        XCTAssertTrue(app.staticTexts["deck-error"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.staticTexts["deck-name"].label, "Sample slides")
    }

    func testStudioShowsScenesAndTheControlsWork() {
        openTab("Studio")
        let status = app.staticTexts["studio-status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        XCTAssertTrue(status.label.contains("Wide"), "program is Wide: \(status.label)")
        // The second scene (the first is on air): pick it, cut to it, and the status names it.
        let scenes = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-'"))
        XCTAssertTrue(scenes.element(boundBy: 1).waitForExistence(timeout: 5))
        let second = scenes.element(boundBy: 1)
        let secondName = second.label.replacingOccurrences(of: " · preview", with: "")
        second.tap()
        let cut = app.buttons["studio-cut"]
        cut.tap()
        let now = NSPredicate(format: "label CONTAINS %@", secondName)
        XCTAssertTrue(app.staticTexts.matching(identifier: "studio-status").matching(now).firstMatch.waitForExistence(timeout: 5), "cut put the second scene on air")
        let record = app.buttons["studio-record"]
        record.tap()
        // Starting takes a moment ("Starting…"); wait for the phase, not for an instant change.
        func waitForLabel(_ label: String, _ seconds: TimeInterval = 20) -> Bool {
            let e = expectation(for: NSPredicate(format: "label == %@", label), evaluatedWith: app.buttons["studio-record"])
            return XCTWaiter().wait(for: [e], timeout: seconds) == .completed
        }
        XCTAssertTrue(waitForLabel("Stop recording"), "recording started: \(app.buttons["studio-record"].label)")
        let stopTapped = Date()
        app.buttons["studio-record"].tap()
        // Stop finishes the files (a slow runner can take a while): the button says "Stopping…" until the engine is idle.
        let stopped = waitForLabel("Record", 90)
        print("RECDIAG UI stop took \(String(format: "%.1f", Date().timeIntervalSince(stopTapped))) s, label \(app.buttons["studio-record"].label)")
        XCTAssertTrue(stopped, "stopping returns to Record: \(app.buttons["studio-record"].label)")
        XCTAssertTrue(app.buttons["studio-mute-mic1"].exists)
        app.buttons["studio-mute-mic1"].tap()
        XCTAssertEqual(app.buttons["studio-mute-mic1"].label, "Unmute")
    }

    func testStudioOffersACameraAsAScene() {
        openTab("Studio")
        let cam = app.switches["studio-camera-cam-test"]
        XCTAssertTrue(cam.waitForExistence(timeout: 10), "the test pattern camera is offered")
        cam.tap()
        let scene = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND label CONTAINS 'camera'")).firstMatch
        XCTAssertTrue(scene.waitForExistence(timeout: 8), "the camera became a scene")
    }

    /// Every tab is reachable in one tap, without paging the tab bar, at any width.
    func testEveryTabIsReachableWithoutPaging() {
        XCTAssertFalse(app.buttons["Next Page"].exists, "the tab bar does not page")
        XCTAssertFalse(app.buttons["More"].exists, "nothing hides behind More")
        for name in ["Camera", "Remote", "Capture", "Studio"] {
            let byLabel = NSPredicate(format: "label == %@", name)
            let tab = app.buttons.matching(byLabel).firstMatch
            XCTAssertTrue(tab.waitForExistence(timeout: 5) && tab.isHittable, "\(name) is one tap away")
        }
    }

    /// A generated clip is imported (the system pickers cannot be driven), made into a scene, taken, played, paused and seeked.
    func testAClipPlaysWithTransportControls() {
        app.terminate()
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TEST_CLIP"]
        app.launch()
        openTab("Studio")
        XCTAssertTrue(app.buttons["studio-media-files"].waitForExistence(timeout: 10), "the import buttons")
        XCTAssertTrue(app.buttons["studio-media-photos"].exists || app.otherElements["studio-media-photos"].exists)
        let toggle = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-clip-toggle-'")).firstMatch
        XCTAssertTrue(toggle.waitForExistence(timeout: 30), "the imported clip appears with its controls")
        let id = String(toggle.identifier.dropFirst("studio-clip-toggle-".count))
        XCTAssertTrue(app.staticTexts["studio-clip-state-" + id].exists)
        XCTAssertEqual(app.staticTexts["studio-clip-state-" + id].label, "Ready")
        // Take its scene: it starts playing.
        let scene = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND label CONTAINS 'Test clip'")).firstMatch
        XCTAssertTrue(scene.waitForExistence(timeout: 5)); scene.tap()
        app.buttons["studio-cut"].tap()
        func state() -> String { app.staticTexts["studio-clip-state-" + id].label }
        func waitFor(_ s: String) -> Bool {
            let e = expectation(for: NSPredicate(format: "label == %@", s), evaluatedWith: app.staticTexts["studio-clip-state-" + id])
            return XCTWaiter().wait(for: [e], timeout: 10) == .completed
        }
        XCTAssertTrue(waitFor("Playing"), "taking the scene plays the clip: \(state())")
        app.buttons["studio-clip-toggle-" + id].tap()
        XCTAssertTrue(waitFor("Paused"), "pause: \(state())")
        let seek = app.sliders["studio-clip-seek-" + id]
        XCTAssertTrue(seek.exists)
        seek.adjust(toNormalizedSliderPosition: 0.8)
        let progress = app.progressIndicators["studio-clip-progress-" + id]
        XCTAssertTrue(progress.waitForExistence(timeout: 5))
        let p = expectation(for: NSPredicate(format: "value BEGINSWITH '7' OR value BEGINSWITH '8'"), evaluatedWith: progress)
        XCTAssertEqual(XCTWaiter().wait(for: [p], timeout: 10), .completed, "seeking moves the progress: \(String(describing: progress.value))")
        app.buttons["studio-clip-stop-" + id].tap()
        XCTAssertTrue(waitFor("Ready"), "stop returns to ready: \(state())")
    }

    /// The shared rundown editor and the brand-mark card are on the Studio tab (the pickers themselves are manual).
    func testStudioHasTheRundownEditorAndTheBrandMarkCard() {
        openTab("Studio")
        let edit = app.buttons["studio-cues-edit"]
        XCTAssertTrue(edit.waitForExistence(timeout: 10), "the cue card has an Edit mode")
        XCTAssertEqual(edit.label, "Edit")
        edit.tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label == 'Done'"), evaluatedWith: app.buttons["studio-cues-edit"])], timeout: 5), .completed)
        app.buttons["studio-cues-edit"].tap()
        let logo = app.buttons["Choose logo…"]
        XCTAssertTrue(logo.waitForExistence(timeout: 5) || app.buttons["Change logo…"].exists, "the brand mark card offers a logo")
    }
}
