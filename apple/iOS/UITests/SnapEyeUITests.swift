import XCTest

/// Every text entry goes through here: tap the field, wait until it really has keyboard focus (a tap on a slow runner can
/// land before the field is ready), tap again if it does not, and only then type.
@discardableResult
func enterText(_ text: String, in field: XCUIElement, file: StaticString = #filePath, line: UInt = #line) -> Bool {
    for _ in 0..<5 {
        if field.exists, field.isHittable { field.tap() }
        let focused = NSPredicate(format: "hasKeyboardFocus == true")
        let e = XCTNSPredicateExpectation(predicate: focused, object: field)
        if XCTWaiter().wait(for: [e], timeout: 4) == .completed { field.typeText(text); return true }
    }
    XCTFail("the field never took keyboard focus", file: file, line: line)
    return false
}

final class SnapEyeUITests: XCTestCase {
    var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        executionTimeAllowance = 900   // a hung query ends this test after 15 minutes, never after an hour and a half (needs -test-timeouts-enabled YES)
        app = XCUIApplication()
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"   // cheap software-GPU ticks (engine override)
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"   // program file only: simulators encode in software, six encoders starve a 3-cpu runner
        app.launchArguments = ["-SNAPEYE_UITEST"]
        app.launch()
    }

    /// Camera layout tests and the gallery turn the device; every later test expects it upright.
    override func tearDown() {
        if XCUIDevice.shared.orientation != .portrait { XCUIDevice.shared.orientation = .portrait }
        super.tearDown()
    }

    /// On any failed assertion, print the element tree and every accessibility id found, so a CI log says what exists.
    override func record(_ issue: XCTIssue) {
        // The system's priority-inversion notes are not failures, and reading the whole tree while the app is busy can itself fail
        // (an element goes away between listing and reading); leave them as they are.
        if issue.compactDescription.contains("Thread running at") { super.record(issue); return }
        let tree = app.debugDescription
        print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(tree)")
        let note = XCTAttachment(string: tree); note.name = "element tree"; note.lifetime = .keepAlways
        add(note)
        super.record(issue)
    }

    /// iPhone has a bottom tab bar; iPad has a floating top bar (which pages with a "Next Page" button when the
    /// tabs do not fit, as on iPad mini) or a sidebar. Look everywhere, paging the bar if needed.
    func openTab(_ name: String) {
        // Slides are the Studio's own panel (there is no Studio/Slides switch): "Present" opens it from the rail.
        if name == "Present" {
            openTab("Studio")
            openPanel("slides")
            XCTAssertEqual(app.segmentedControls.buttons.matching(identifier: "Slides").count, 0, "no Studio/Slides switch")
            return
        }
        let byLabel = NSPredicate(format: "label == %@", name)
        // On the camera screen the screens are its word strip (the tab bar is not drawn there): tap the word.
        let word = app.buttons["mode-" + name.lowercased()]
        _ = app.buttons.matching(byLabel).firstMatch.waitForExistence(timeout: 5)   // the strip's word or the tab bar's button
        if word.exists, word.isHittable {
            word.tap()
            if name != "Camera" {
                XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: word)], timeout: 8), .completed, "left the camera screen for \(name)")
            }
            return
        }
        for _ in 0..<6 {
            // The first hittable one: under the camera screen the tab bar's own buttons are covered.
            let all = app.buttons.matching(byLabel)
            let button = all.allElementsBoundByIndex.first { $0.isHittable } ?? all.firstMatch
            if button.waitForExistence(timeout: 2), button.isHittable {
                // A tap on a slow runner can be lost (the page stayed on Camera): tap again until the tab reports it is selected.
                for _ in 0..<3 {
                    button.tap()
                    if XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "isSelected == true"), evaluatedWith: button)], timeout: 4) == .completed { break }
                }
                return
            }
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

    /// Studio's panels open from the rail: a floating panel on every device (under the picture on an upright iPhone, beside it on
    /// its side, over the picture's right side on iPad).
    func rail(_ id: String) -> XCUIElement { app.buttons["studio-rail-" + id] }
    func openPanel(_ id: String) {
        let r = rail(id)
        if !r.waitForExistence(timeout: 10) { print("UIDUMP", app.debugDescription) }
        XCTAssertTrue(r.exists, "the \(id) rail button")
        r.tap()
        let opened = panelCloseButton.waitForExistence(timeout: 8) || app.descendants(matching: .any)["studio-panel-" + id].exists
        if !opened { print("UIDUMP-PANEL", app.debugDescription) }
        XCTAssertTrue(opened, "the \(id) panel opened")
    }
    /// The panel's own close control: the close cross in the panel's header (every device).
    var panelCloseButton: XCUIElement {
        app.buttons.matching(NSPredicate(format: "identifier == 'studio-panel-close' OR label == 'Close panel' OR (label == 'Done' AND NOT identifier BEGINSWITH 'studio-')")).firstMatch
    }
    /// Bring a control of a long panel into reach the way a person does: by scrolling the panel (the countdown and the banner
    /// are at the end of the "Add a title or overlay" grid, far below the fold).
    /// `marker` is the identifier of something inside the panel's list (the list itself has none).
    @discardableResult func scrollPanel(to element: XCUIElement, listWith marker: String, dx: CGFloat = 0.5, timeout: TimeInterval = 30) -> Bool {
        PanelReach.reach(app, element, listWith: marker, dx: dx, timeout: timeout)
    }
    /// A Toggle's element spans its whole row and a tap at the middle lands on the label, which does not flip it: press the
    /// switch itself, at the trailing edge.
    func flip(_ toggle: XCUIElement) {
        toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
    }
    func closePanel() {
        let close = panelCloseButton
        guard close.exists else { return }
        close.tap()
        // The panel slides away; a tap on the strip while it still covers it lands on the panel, not the scene.
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: close)], timeout: 20), .completed, "the panel has closed")
    }
    /// The Record button: its value is the engine's recording phase (idle, preparing, recording, stopping).
    /// The app's own diary (dispatch timings, file writers, main-thread watchdog), line by line so the CI log filter keeps it.
    func dumpDiag(_ why: String) {
        let e = app.staticTexts["bridge-trace"]
        let text = e.exists ? e.label : "(no trace element)"
        print("RECDIAG ---- \(why) ----")
        for l in text.split(separator: "\n") { print("RECDIAG " + l) }
    }

    var recordButton: XCUIElement {
        app.buttons["studio-record"]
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
        enterText("https://blaineam.github.io/SnapEye/app/camera/#o=" + (try offerCode()), in: field)
        app.buttons["start-camera"].tap()
        XCTAssertTrue(app.staticTexts["answer-code"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["copy-code"].exists)
        app.buttons["stop-camera"].tap()
        XCTAssertTrue(app.textFields["camera-input"].waitForExistence(timeout: 5))
    }

    /// A reviewer or a new person with only a phone: the Camera tab shows the phone's own picture and says what a computer would get.
    func testCameraCanBeTriedWithoutAComputer() {
        let tryIt = app.buttons["try-camera"]
        XCTAssertTrue(tryIt.waitForExistence(timeout: 10), "a way to try the camera without a computer")
        tryIt.tap()
        XCTAssertTrue(app.descendants(matching: .any)["try-camera-picture"].waitForExistence(timeout: 20), "the local picture")
        XCTAssertTrue(app.descendants(matching: .any)["try-camera-badge"].exists, "labelled as a sample")
        XCTAssertTrue(app.buttons["try-camera-flip"].exists, "Flip camera, as the review path says")
        XCTAssertFalse(app.switches["try-camera-mic"].exists, "no microphone switch: Try opens no microphone, so a switch would change nothing")
        let badge = app.descendants(matching: .any)["try-camera-badge"]
        XCTAssertTrue(badge.isHittable, "the sample label is on screen, not covered")
        app.buttons["try-camera-back"].tap()
        XCTAssertTrue(app.buttons["scan-camera"].waitForExistence(timeout: 5), "one tap back to the pairing card")
    }

    /// The Remote tab without a computer: the same surface a paired computer gets, on a sample show on this device.
    func testRemoteSampleShowRespondsToTheButtons() {
        openTab("Remote")
        let tryIt = app.buttons["try-remote"]
        XCTAssertTrue(tryIt.waitForExistence(timeout: 10), "a way to try the remote without a computer")
        tryIt.tap()
        XCTAssertTrue(app.staticTexts["remote-subtitle"].waitForExistence(timeout: 30), "labelled as a sample")
        let single = app.buttons["studio-strip-demo-single"]
        XCTAssertTrue(single.waitForExistence(timeout: 60), "the sample scenes are in the strip")
        single.tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "value == 'on air'"), evaluatedWith: app.buttons["studio-strip-demo-single"])], timeout: 20), .completed, "tapping a scene puts it on air")
        app.buttons["remote-studio-done"].tap()
        XCTAssertTrue(app.buttons["scan-remote"].waitForExistence(timeout: 10), "one tap back to pairing")
    }

    func testCameraRejectsGarbage() {
        let field = app.textFields["camera-input"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        enterText("hello", in: field)
        app.buttons["start-camera"].tap()
        XCTAssertTrue(app.staticTexts["camera-error"].waitForExistence(timeout: 5))
    }

    func testRemotePairsShowsButtonsAndPresses() {
        openTab("Remote")
        let field = app.textFields["remote-link"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        enterText("snapeye://pair?v=2&h=192.168.1.5&p=7878&k=uitest&c=0123456789abcdef0123456789abcdef", in: field)
        app.buttons["pair"].tap()
        XCTAssertTrue(app.staticTexts["pair-number"].waitForExistence(timeout: 10), "the number the computer shows")
        XCTAssertTrue(app.staticTexts["pair-number"].label.contains("4821"))
        XCTAssertTrue(app.staticTexts["remote-title"].waitForExistence(timeout: 20), "paired once the computer allows")
        let record = app.buttons["btn-record"]
        XCTAssertTrue(record.waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["btn-shot"].exists)
        record.tap()
        let live = NSPredicate(format: "label CONTAINS[c] 'recording'")
        XCTAssertTrue(app.staticTexts.matching(live).firstMatch.waitForExistence(timeout: 6))
        app.buttons["unpair"].tap()
        XCTAssertTrue(app.textFields["remote-link"].waitForExistence(timeout: 5))
    }

    func testCaptureScreenStartsTheBroadcastAndListsRecordings() {
        openTab("Capture")
        XCTAssertTrue(app.buttons["record-screen"].waitForExistence(timeout: 5), "one large Record screen action")
        XCTAssertTrue(app.descendants(matching: .any)["capture-state"].exists, "a clear recording state")
        XCTAssertTrue(app.descendants(matching: .any)["recordings-empty"].exists || app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'recording-'")).count > 0)
        XCTAssertFalse(app.buttons["screenshot"].exists, "no card for capturing SnapEye's own window")
    }

    /// A finished recording (a generated one is placed in an emptied library): mark three moments, see their three ticks on
    /// the filmstrip, remove one, trim a copy with a handle, and find the copy listed beside the original.
    func testARecordingCanBeMarkedForStillsAndTrimmed() {
        app.terminate()
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_RESET_LIBRARY", "-SNAPEYE_SEED_RECORDING"]
        app.launch()
        openTab("Capture")
        let original = app.buttons["recording-SnapEye Recording sample.mp4"], copy = app.buttons["recording-SnapEye Recording sample (trimmed).mp4"]
        XCTAssertTrue(original.waitForExistence(timeout: 60), "the recording is listed")
        XCTAssertFalse(copy.exists, "no copy yet")
        original.tap()
        let play = app.buttons["player-play"]
        XCTAssertTrue(play.waitForExistence(timeout: 30))
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: play)], timeout: 60), .completed, "the recording is ready")
        func control(_ id: String) -> XCUIElement { app.descendants(matching: .any).matching(identifier: id).firstMatch }
        // The filmstrip is the scrubber: time runs between its two 16 pt insets, and a tap seeks there.
        let scrub = control("player-scrub"), mark = control("player-mark")
        func place(_ fraction: Double) -> XCUICoordinate {
            let w = Double(scrub.frame.width)
            return scrub.coordinate(withNormalizedOffset: CGVector(dx: (16 + fraction * (w - 32)) / w, dy: 0.5))
        }
        for (i, p) in [0.2, 0.5, 0.8].enumerated() {
            place(p).tap()
            mark.tap()
            XCTAssertTrue(app.buttons["player-mark-\(i)"].waitForExistence(timeout: 10), "mark \(i + 1) shows as a tick on the filmstrip")
        }
        XCTAssertEqual(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'player-mark-'")).count, 3, "three marked moments are listed")
        // Remove the middle one: its tick takes the playhead to it, and there the same button removes it.
        app.buttons["player-mark-1"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label == 'Remove mark'"), evaluatedWith: mark)], timeout: 10), .completed, "on a mark the button removes it")
        mark.tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: app.buttons["player-mark-2"])], timeout: 10), .completed, "a mark can be removed")
        XCTAssertTrue(app.buttons["player-mark-1"].exists, "the other two stay")
        XCTAssertTrue(app.buttons["player-save-marked"].exists && control("player-save-frame").exists, "save all marked, and one quick frame")
        control("player-trim").tap()
        let save = app.buttons["player-trim-save"]
        XCTAssertTrue(save.waitForExistence(timeout: 10), "Trim has its own row")
        XCTAssertFalse(save.isEnabled, "nothing to save until a handle moves")
        control("player-trim-start").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 0.2, thenDragTo: place(0.4))
        XCTAssertTrue(save.isEnabled, "a moved handle gives a copy to save")
        save.tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label CONTAINS 'trimmed'"), evaluatedWith: app.staticTexts["player-note"])], timeout: 90), .completed, "the trimmed copy is saved")
        app.buttons["player-done"].tap()
        XCTAssertTrue(copy.waitForExistence(timeout: 20), "the copy is listed")
        XCTAssertTrue(original.exists, "beside the original")
    }

    /// Position label of the Slides panel ("2 / 3"); waits for it to begin with `prefix`.
    private func slidesPosition(is prefix: String, timeout: TimeInterval = 10) -> Bool {
        XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label BEGINSWITH %@", prefix), evaluatedWith: app.staticTexts["studio-slides-position"])], timeout: timeout) == .completed
    }

    func testSlidesPanelHasAirPlayPickerAndMovesThroughSlides() {
        openTab("Present")
        let picker = app.otherElements["airplay-picker"].exists ? app.otherElements["airplay-picker"] : app.buttons["airplay-picker"]
        XCTAssertTrue(picker.waitForExistence(timeout: 5), "AirPlay route picker is in the Slides panel")
        XCTAssertTrue(app.staticTexts["studio-slides-position"].waitForExistence(timeout: 5))
        app.buttons["studio-slides-next"].tap()
        XCTAssertTrue(slidesPosition(is: "1 /"), "Next shows the first slide")
        app.buttons["studio-slides-next"].tap()
        XCTAssertTrue(slidesPosition(is: "2 / 3"), "and the second of three")
        // No second screen in the simulator, so the slide fills this screen.
        app.buttons["present-start"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["audience-fullscreen"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.descendants(matching: .any)["audience-fullscreen"].label, "How SnapEye presents")
        app.descendants(matching: .any)["audience-fullscreen"].doubleTap()
        XCTAssertTrue(app.buttons["present-start"].waitForExistence(timeout: 5), "ending the show returns to the Studio's Slides panel")
    }

    /// Presenting on the phone itself: the edges and swipes step through the deck, a middle tap shows a control strip, and the
    /// double tap is no longer the only way out.
    func testPresentingOnThisDeviceCanMoveThroughTheSlides() {
        openTab("Present")
        app.buttons["present-start"].tap()
        let full = app.descendants(matching: .any)["audience-fullscreen"]
        XCTAssertTrue(full.waitForExistence(timeout: 10))
        func shows(_ title: String) -> Bool {
            XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label == %@", title), evaluatedWith: app.descendants(matching: .any)["audience-fullscreen"])], timeout: 5) == .completed
        }
        XCTAssertTrue(shows("Welcome"))
        full.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)).tap()          // right edge: next
        XCTAssertTrue(shows("How SnapEye presents"))
        full.swipeLeft()                                                                    // swipe left: next
        XCTAssertTrue(shows("Thank you"))
        full.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.5)).tap()          // left edge: previous
        XCTAssertTrue(shows("How SnapEye presents"))
        full.swipeRight()                                                                   // swipe right: previous
        XCTAssertTrue(shows("Welcome"))
        full.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()          // middle: the control strip
        XCTAssertTrue(app.buttons["overlay-next"].waitForExistence(timeout: 5), "the control strip appears")
        app.buttons["overlay-next"].tap()
        XCTAssertTrue(shows("How SnapEye presents"))
        app.buttons["overlay-end"].tap()
        XCTAssertTrue(app.buttons["present-start"].waitForExistence(timeout: 5), "ending the show returns to the Slides panel")
        // The slides are small pictures to jump around by, in the panel.
        app.buttons["studio-slides-next"].tap()
        XCTAssertTrue(slidesPosition(is: "1 /"), "a slide is chosen")
        app.buttons["presenter-thumb-2"].tap()
        XCTAssertTrue(slidesPosition(is: "3 / 3"), "a thumbnail jumps to its slide")
    }

    private func decksDir() -> URL {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { url.deleteLastPathComponent() }
        return url.appendingPathComponent("crates/studio-slides/tests/decks")
    }
    private func launch(opening file: String) {
        app.terminate()
        app = XCUIApplication()
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"   // cheap software-GPU ticks (engine override)
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"   // program file only: simulators encode in software, six encoders starve a 3-cpu runner
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_OPEN_DECK", decksDir().appendingPathComponent(file).path]
        app.launch()
        openTab("Present")
    }

    func testOpensARealPptx() {
        launch(opening: "basic.pptx")
        XCTAssertTrue(app.staticTexts["deck-name"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.staticTexts["deck-name"].label, "basic")
        XCTAssertFalse(app.staticTexts["deck-error"].exists)
        XCTAssertFalse(app.staticTexts["studio-slides-none"].exists, "the deck has slides")
        app.buttons["studio-slides-next"].tap()
        XCTAssertTrue(slidesPosition(is: "1 /"), "Next shows its first slide")
        XCTAssertFalse(app.staticTexts["studio-slides-position"].label.hasSuffix("/ 3"), "not the sample deck")
        app.buttons["present-start"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["audience-fullscreen"].waitForExistence(timeout: 5))
    }

    func testOpensAPdf() {
        launch(opening: "text.pdf")
        XCTAssertTrue(app.staticTexts["deck-name"].waitForExistence(timeout: 10))
        XCTAssertEqual(app.staticTexts["deck-name"].label, "text")
        XCTAssertFalse(app.staticTexts["deck-error"].exists)
        XCTAssertFalse(app.staticTexts["studio-slides-none"].exists, "the deck has slides")
    }

    func testBadDeckShowsAnError() {
        launch(opening: "does-not-exist.pptx")
        // The error appears once the app has opened the missing file after launch; on a loaded runner the launch and tab switch
        // alone took ~30 s of this test's 36 s (run 47671728915), so give the error itself a settled 20 s.
        let shown = app.staticTexts["deck-error"].waitForExistence(timeout: 20)
        if !shown { dumpDiag("no deck-error; deck-name \(app.staticTexts["deck-name"].exists ? app.staticTexts["deck-name"].label : "absent")") }
        XCTAssertTrue(shown, "a missing deck file shows an error (deck-name: \(app.staticTexts["deck-name"].exists ? app.staticTexts["deck-name"].label : "absent"))")
        XCTAssertEqual(app.staticTexts["deck-name"].label, "Sample slides")
    }

    func testStudioShowsScenesAndTheControlsWork() {
        openTab("Studio")
        // The strip lists the scenes; the first is on air. Tapping another takes it (Preview first is off).
        let tiles = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND NOT identifier == 'studio-strip-add'"))
        XCTAssertTrue(tiles.element(boundBy: 1).waitForExistence(timeout: 10), "at least two scenes in the strip")
        let first = tiles.element(boundBy: 0), second = tiles.element(boundBy: 1)
        XCTAssertEqual(first.value as? String, "on air")
        let secondID = second.identifier
        second.tap()
        let onAir = expectation(for: NSPredicate(format: "value == 'on air'"), evaluatedWith: app.buttons[secondID])
        XCTAssertEqual(XCTWaiter().wait(for: [onAir], timeout: 10), .completed, "the second scene is on air: \(String(describing: app.buttons[secondID].value))")
        // Record: the phase goes preparing, recording, and back to idle after Stop (which finishes the files).
        func waitForPhase(_ phase: String, _ seconds: TimeInterval) -> Bool {
            let e = expectation(for: NSPredicate(format: "value == %@", phase), evaluatedWith: recordButton)
            return XCTWaiter().wait(for: [e], timeout: seconds) == .completed
        }
        recordButton.tap()
        let recording = waitForPhase("recording", 60)
        if !recording { dumpDiag("recording never started") }
        XCTAssertTrue(recording, "recording started: \(String(describing: recordButton.value))")
        let stopTapped = Date()
        // The button swaps from Record to Stop as the phase changes, and a tap in the middle of that swap can be lost (the 14:58
        // run: one "record" press in the app diary, never a second): tap again only while the phase is still "recording".
        for attempt in 1...3 {
            _ = recordButton.waitForExistence(timeout: 5)
            recordButton.tap()
            let left = expectation(for: NSPredicate(format: "value != 'recording'"), evaluatedWith: recordButton)
            if XCTWaiter().wait(for: [left], timeout: 15) == .completed { break }
            print("RECDIAG UI stop tap \(attempt) left the phase at recording")
        }
        let stopped = waitForPhase("idle", 90)
        print("RECDIAG UI stop took \(String(format: "%.1f", Date().timeIntervalSince(stopTapped))) s, phase \(String(describing: recordButton.value))")
        dumpDiag("after Stop, phase \(String(describing: recordButton.value))")
        XCTAssertTrue(stopped, "stopping returns to idle: \(String(describing: recordButton.value))")
        // The mixer is in the Audio panel.
        openPanel("audio")
        XCTAssertTrue(app.buttons["studio-mute-mic1"].waitForExistence(timeout: 5))
        app.buttons["studio-mute-mic1"].tap()
        // The press goes to the engine off the main thread, so the button renames itself a moment after the tap.
        let muted = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == 'Unmute'"), object: app.buttons["studio-mute-mic1"])
        XCTAssertEqual(XCTWaiter().wait(for: [muted], timeout: 15), .completed, "muting renames the button: \(app.buttons["studio-mute-mic1"].label)")
        closePanel()
    }

    func testStudioOffersACameraAsAScene() {
        openTab("Studio")
        openPanel("scenes")
        let cam = app.switches["studio-camera-cam-test"]
        XCTAssertTrue(cam.waitForExistence(timeout: 30), "the test pattern camera is offered")
        // A Toggle's element spans its whole row and a tap at the middle lands on the label, which does not flip it: press the
        // switch itself at the trailing edge, and look at its value to be sure.
        for offset in [0.93, 0.85, 0.5] where (cam.value as? String) != "1" {
            XCTAssertTrue(cam.isHittable || cam.waitForExistence(timeout: 5))
            cam.coordinate(withNormalizedOffset: CGVector(dx: offset, dy: 0.5)).tap()
            _ = XCTWaiter.wait(for: [XCTestExpectation(description: "settle")], timeout: 1.5)
        }
        closePanel()
        let scene = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND label CONTAINS 'camera'")).firstMatch
        let appeared = scene.waitForExistence(timeout: 45)
        if !appeared { dumpDiag("camera scene missing; strip: \(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-'")).allElementsBoundByIndex.map { $0.identifier + "=" + $0.label }.joined(separator: " | "))") }
        XCTAssertTrue(appeared, "the camera became a scene in the strip")
    }

    /// Settings (MillerKit's support, feedback, version and privacy sections) opens from the gear on every tab.
    func testSettingsShowsSupportFeedbackVersionAndPrivacy() {
        let gear = app.buttons["open-settings"]
        XCTAssertTrue(gear.waitForExistence(timeout: 10), "the settings gear on the Camera tab")
        gear.tap()
        XCTAssertTrue(app.descendants(matching: .any)["settings-version"].waitForExistence(timeout: 10), "the version row")
        XCTAssertTrue(app.descendants(matching: .any)["settings-privacy"].exists, "the privacy row")
        XCTAssertTrue(app.buttons["Report an Issue"].exists || app.staticTexts["Report an Issue"].exists, "Report an Issue")
        XCTAssertTrue(app.buttons["My Other Apps"].exists || app.staticTexts["My Other Apps"].exists, "My Other Apps")
        app.buttons["settings-done"].tap()
        XCTAssertTrue(gear.waitForExistence(timeout: 5))
        // About is also in the Studio's Settings panel (there is no Studio / Slides row to carry it).
        openTab("Studio")
        openPanel("settings")
        let about = app.buttons["studio-about"]
        // The drag starts in the panel's side margin (dx 0.02): the Settings list has a menu Picker ("When Studio starts") right where
        // a centred drag begins, and a press-and-drag that starts on it moves nothing (run 51463672798: scroll bar 0% after two drags).
        XCTAssertTrue(PanelReach.reach(app, about, listWith: "studio-settings-how", dx: 0.02, timeout: 30), "About in the Studio's Settings panel")
        about.tap()
        XCTAssertTrue(app.descendants(matching: .any)["settings-version"].waitForExistence(timeout: 10), "it opens About")
        app.buttons["settings-done"].tap()
    }

    /// Every tab is reachable in one tap, without paging the tab bar, at any width.
    func testEveryTabIsReachableWithoutPaging() {
        XCTAssertFalse(app.buttons["Next Page"].exists, "the tab bar does not page")
        XCTAssertFalse(app.buttons["More"].exists, "nothing hides behind More")
        for name in ["Camera", "Remote", "Capture", "Studio"] {
            let byLabel = NSPredicate(format: "label == %@", name)
            XCTAssertTrue(app.buttons.matching(byLabel).firstMatch.waitForExistence(timeout: 5), "\(name) is there")
            XCTAssertTrue(app.buttons.matching(byLabel).allElementsBoundByIndex.contains { $0.isHittable }, "\(name) is one tap away")
        }
    }

    /// NDI needs a runtime a phone or tablet cannot load, so the Destinations panel (and the brand mark card in the scenes
    /// panel) never mention it: no toggle, no note, no install hint. The panel starts with the service picker.
    func testDestinationsSheetNeverMentionsNDI() {
        openTab("Studio")
        openPanel("destinations")
        XCTAssertTrue(app.buttons["studio-preset-rtmp"].waitForExistence(timeout: 8), "the service picker offers Custom")
        XCTAssertFalse(app.switches["studio-stream-ndi"].exists, "no NDI toggle on iPhone or iPad")
        // NDI as a word (or an identifier segment such as `studio-stream-ndi`), never as letters inside another word: "pending",
        // "standard" and "handing" all contain "ndi". The `bridge-trace` element is the app's diagnostic diary (a test-only text of
        // every start step and "animations pending" line, not something a person sees), so it is not part of the panel.
        let word = "(?is).*\\bNDI\\b.*"
        let mentions = NSPredicate(format: "identifier != 'bridge-trace' AND (label MATCHES %@ OR identifier MATCHES %@ OR value MATCHES %@)", word, word, word)
        XCTAssertEqual(app.descendants(matching: .any).matching(mentions).count, 0, "nothing in the Destinations panel says NDI")
        app.buttons["studio-preset-rtmp"].tap()
        XCTAssertTrue(app.textFields["studio-dest-url"].waitForExistence(timeout: 5), "Custom is the address and key form")
        XCTAssertEqual(app.descendants(matching: .any).matching(mentions).count, 0, "nor in the form")
        closePanel()
        openPanel("titles")
        XCTAssertEqual(app.descendants(matching: .any).matching(mentions).count, 0, "nor in the titles panel (brand mark outputs)")
    }

    /// The Studio is usable soon after a cold launch, every time. The app is launched from nothing several times
    /// (`SNAPEYE_COLD_OPENS` in the test runner's environment, 3 without it) and the Studio tab is opened. Three things are held:
    ///
    /// 1. From the tap on the tab until the program picture is there and a rail button can be pressed is at most
    ///    `coldOpenBound` (45 s, on this test's clock). On a CI simulator 8 to 9 s of that is the test runner's own waiting,
    ///    and 18 to 22 s when one of its element queries is slow and it taps the tab a second time, so this bound only
    ///    catches a Studio that stands still for tens of seconds; the next two are the exact ones.
    /// 2. The app's main thread has taken the Studio's first picture turn at most `answeringBound` (10 s) after the Studio was
    ///    built, by the app's own diary. This is the app's side alone, without the test runner's waiting.
    /// 3. None of the questions the Studio asks the system at start (speech recogniser, cameras, sound inputs and outputs) was
    ///    asked on the main thread: the diary brackets each one and says which thread it ran on.
    ///
    /// This is the guard for a start that waits for a system service on the main thread. The speech recogniser's availability
    /// check did: about a second every time, and on a simulator that was slow to start the service the Studio stood still for
    /// minutes. Every open is printed (COLDOPEN lines), so a CI log shows the spread and not only the verdict.
    static let coldOpenBound: TimeInterval = 45
    static let answeringBound = 10_000   // ms
    func testTheStudioIsUsableSoonAfterEveryColdLaunch() {
        let opens = max(1, Int(ProcessInfo.processInfo.environment["SNAPEYE_COLD_OPENS"] ?? "") ?? 3)
        executionTimeAllowance = TimeInterval(max(900, opens * 150))   // a long repeat run needs more than the 15 minutes of setUp
        var times: [TimeInterval] = [], answering: [Int] = [], problems: [String] = []
        for n in 1...opens {
            if n > 1 { app.terminate(); app.launch() }      // setUp made the first launch
            let studio = app.buttons.matching(NSPredicate(format: "label == %@", "Studio")).firstMatch
            _ = studio.waitForExistence(timeout: 30)          // the app is up; the clock starts at the tap
            let began = Date()
            openTab("Studio")
            let scenes = rail("scenes")
            let usable = app.descendants(matching: .any)["studio-program-picture"].waitForExistence(timeout: 120)
                && scenes.waitForExistence(timeout: 120) && scenes.isHittable
            let took = Date().timeIntervalSince(began)
            times.append(usable ? took : .infinity)
            if !usable { problems.append("open \(n): never usable (gave up after \(Int(took)) s)") }
            else if took > Self.coldOpenBound { problems.append("open \(n): \(String(format: "%.1f", took)) s from the tap to a usable Studio") }

            // The app's own account of this launch (simulator processes share /tmp with the app).
            var diary = Self.diaryOfTheLastLaunch()
            let mark = "first picture turn "
            let waitUntil = Date().addingTimeInterval(15)
            while diary != nil, !(diary ?? []).contains(where: { $0.contains(mark) }), Date() < waitUntil { Thread.sleep(forTimeInterval: 0.5); diary = Self.diaryOfTheLastLaunch() }
            var note = "no app diary"
            if let diary {
                let ms = diary.first { $0.contains(mark) }.flatMap { line in Int(line.components(separatedBy: mark).last?.split(separator: " ").first ?? "") }
                if let ms { answering.append(ms); if ms > Self.answeringBound { problems.append("open \(n): the main thread took its first picture turn \(ms) ms after the Studio was built") } }
                else { problems.append("open \(n): the main thread had not taken a picture turn 15 s after the Studio was usable") }
                let onMain = diary.filter { $0.contains("start step") && $0.contains("left after") && $0.contains("ON THE MAIN THREAD") }
                    .map { $0.components(separatedBy: "start step ").last ?? $0 }
                if !onMain.isEmpty { problems.append("open \(n): asked the system on the main thread: \(onMain.joined(separator: "; "))") }
                let silences = diary.filter { $0.contains("WATCHDOG main thread answering again after") }.compactMap { Double($0.components(separatedBy: "after ").last?.split(separator: " ").first ?? "") }
                note = "answering \(ms.map { "\($0) ms" } ?? "never") after the Studio was built, \(onMain.count) system questions on the main thread, longest main-thread silence \(String(format: "%.1f", silences.max() ?? 0)) s"
            } else if ProcessInfo.processInfo.environment["SIMULATOR_UDID"] != nil {
                problems.append("open \(n): the app diary (/tmp/snapeye-diag.log) could not be read")
            }
            print("COLDOPEN \(n)/\(opens): \(usable ? String(format: "%.1f s", took) : "NEVER USABLE (gave up after \(Int(took)) s)"); \(note)")
        }
        let slowest = times.max() ?? 0, sorted = times.sorted()
        print("COLDOPEN-SUMMARY opens=\(opens) slowest=\(String(format: "%.1f", slowest)) s median=\(String(format: "%.1f", sorted[sorted.count / 2])) s bound=\(Int(Self.coldOpenBound)) s; answering slowest=\(answering.max() ?? -1) ms median=\(answering.sorted().dropFirst(answering.count / 2).first ?? -1) ms bound=\(Self.answeringBound) ms; problems=\(problems.count)")
        XCTAssertTrue(problems.isEmpty, "the Studio was not usable soon after every cold launch: " + problems.joined(separator: " | "))
    }

    /// The lines the app wrote to its diary since it was last launched, or nil if the diary cannot be read from here.
    static func diaryOfTheLastLaunch() -> [String]? {
        guard let text = try? String(contentsOfFile: "/tmp/snapeye-diag.log", encoding: .utf8) else { return nil }
        return text.components(separatedBy: "---- app launch\n").last?.split(separator: "\n").map(String.init)
    }

    /// A generated clip is imported (the system pickers cannot be driven), made into a scene, taken, played, paused and seeked.
    func testAClipPlaysWithTransportControls() {
        app.terminate()
        app = XCUIApplication()
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"   // cheap software-GPU ticks (engine override)
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"   // program file only: simulators encode in software, six encoders starve a 3-cpu runner
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TEST_CLIP"]
        app.launch()
        openTab("Studio")
        openPanel("media")
        XCTAssertTrue(app.buttons["studio-media-files"].waitForExistence(timeout: 10), "the import buttons")
        XCTAssertTrue(app.buttons["studio-media-photos"].exists || app.otherElements["studio-media-photos"].exists)
        let toggle = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-clip-toggle-'")).firstMatch
        XCTAssertTrue(toggle.waitForExistence(timeout: 30), "the imported clip appears with its controls")
        let id = String(toggle.identifier.dropFirst("studio-clip-toggle-".count))
        XCTAssertTrue(app.staticTexts["studio-clip-state-" + id].exists)
        // A slow runner prepares the clip (opens it, decodes the first pictures) for a while: wait for Ready, however long that takes.
        let ready = expectation(for: NSPredicate(format: "exists == true AND label == 'Ready'"), evaluatedWith: app.staticTexts["studio-clip-state-" + id])
        XCTAssertEqual(XCTWaiter().wait(for: [ready], timeout: 120), .completed, "the clip becomes ready: \(app.staticTexts["studio-clip-state-" + id].exists ? app.staticTexts["studio-clip-state-" + id].label : "(the clip row is gone)")")
        // Take its scene from the strip: it starts playing. (The panel is closed for that and reopened for the controls.)
        closePanel()
        let scene = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND label CONTAINS 'Test clip'")).firstMatch
        XCTAssertTrue(scene.waitForExistence(timeout: 5)); scene.tap()
        let taken = Date()
        openPanel("media")
        func state() -> String { let e = app.staticTexts["studio-clip-state-" + id]; return e.exists ? e.label : "(the clip row is gone)" }
        func waitFor(_ s: String) -> Bool {
            let e = expectation(for: NSPredicate(format: "exists == true AND label == %@", s), evaluatedWith: app.staticTexts["studio-clip-state-" + id])
            return XCTWaiter().wait(for: [e], timeout: 10) == .completed
        }
        let playing = waitFor("Playing")
        let since = "\(Int(Date().timeIntervalSince(taken))) s after the take, of a 180 s clip"
        if !playing { dumpDiag("not playing \(since): \(state())") }
        XCTAssertTrue(playing, "taking the scene plays the clip: \(state()), \(since)")
        // The panel has just opened and may still be settling: a lost tap leaves the clip playing, so tap again only while it is.
        var paused = false
        for attempt in 1...3 where !paused {
            let t = app.buttons["studio-clip-toggle-" + id]; _ = t.waitForExistence(timeout: 5)
            t.tap()
            paused = waitFor("Paused")
            if !paused { dumpDiag("pause tap \(attempt): state \(state())") }
        }
        XCTAssertTrue(paused, "pause: \(state())")
        let seek = app.sliders["studio-clip-seek-" + id]
        XCTAssertTrue(seek.exists)
        let progress = app.descendants(matching: .any)["studio-clip-progress-" + id]
        XCTAssertTrue(progress.waitForExistence(timeout: 5))
        // An adjust can also miss altogether on a busy runner (0.8 asked, the slider stayed at 3%): ask again until the slider really
        // moved well past the start. What is then checked, that the progress follows the slider, is unchanged.
        for _ in 0..<4 {
            seek.adjust(toNormalizedSliderPosition: 0.8)
            Thread.sleep(forTimeInterval: 0.5)
            if let v = (seek.value as? String).flatMap({ Int($0.replacingOccurrences(of: "%", with: "")) }), v >= 40 { break }
        }
        // XCUI's slider adjust lands near the asked position, not on it (0.8 asked gave 87% and 90% on different runs), so ask
        // what the slider itself settled on and expect the progress to follow it.
        func percent(_ v: Any?) -> Int? { (v as? String).flatMap { Int($0.replacingOccurrences(of: "%", with: "")) } }
        var last = "nothing yet"
        let deadline = Date().addingTimeInterval(10)
        var sought = false
        while Date() < deadline && !sought {
            if progress.exists, let got = percent(progress.value), let asked = percent(seek.value) {
                last = "progress \(got)%, slider \(asked)%"
                sought = got >= 30 && abs(got - asked) <= 6
            }
            if !sought { Thread.sleep(forTimeInterval: 0.5) }
        }
        if !sought { dumpDiag("seek: \(last), state \(state())") }
        XCTAssertTrue(sought, "seeking moves the progress to where the slider is: \(last)")
        app.buttons["studio-clip-stop-" + id].tap()
        XCTAssertTrue(waitFor("Ready"), "stop returns to ready: \(state())")
    }

    /// The shared rundown editor and the brand-mark card are on the Studio tab (the pickers themselves are manual).
    /// The Audio panel offers the phone's inputs and a way to add a mixer channel for one of them.
    func testAudioPanelOffersInputsAndAddingAChannel() {
        openTab("Studio")
        openPanel("audio")
        XCTAssertTrue(app.descendants(matching: .any)["studio-input-device"].waitForExistence(timeout: 20), "the input picker")
        let add = app.buttons["studio-add-channel"]
        XCTAssertTrue(add.waitForExistence(timeout: 5), "an Add channel button")
        add.tap()
        XCTAssertTrue(app.buttons["studio-addchannel-input-0"].waitForExistence(timeout: 10), "the sheet offers the inputs to choose from")
        XCTAssertFalse(app.textFields["studio-addchannel-name"].exists, "and asks for no name")
        app.buttons["studio-addchannel-cancel"].tap()
        XCTAssertTrue(add.waitForExistence(timeout: 5))
    }

    /// A new start-up opens a realistic sample production (not flat colours); one action clears the samples.
    func testStartingStudioShowsSamplesThatOneActionClears() {
        app.terminate()
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_DEMO_STUDIO"]
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"; app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launch()
        openTab("Studio")
        let samples = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'"))
        XCTAssertTrue(samples.firstMatch.waitForExistence(timeout: 60), "the sample scenes are in the strip")
        XCTAssertGreaterThanOrEqual(samples.count, 3, "several sample scenes, not one")
        openPanel("scenes")
        let clear = app.buttons["studio-clear-samples"]
        XCTAssertTrue(clear.waitForExistence(timeout: 10), "one action clears the samples")
        clear.tap()
        let gone = expectation(for: NSPredicate(format: "count == 0"), evaluatedWith: samples)
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 30), .completed, "no sample scene is left")
    }

    private func launchStudio(_ extra: [String]) {
        app.terminate()
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST"] + extra
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"; app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launch()
        openTab("Studio")
    }

    /// The paid plan (design/studio-paid.md): without it Studio is fully playable but Record opens the paywall instead of recording.
    func testRecordWithoutThePlanOpensThePaywall() {
        launchStudio(["-SNAPEYE_STUDIO_PLAN", "free"])
        let record = app.buttons["studio-record"]
        XCTAssertTrue(record.waitForExistence(timeout: 30), "Record is drawn, not hidden")
        record.tap()
        XCTAssertTrue(app.staticTexts["SuiteShowcaseMessage"].waitForExistence(timeout: 20), "the paywall opens and says why")
        XCTAssertEqual(app.staticTexts["SuiteShowcaseMessage"].label, "Recording and going live need SnapEye Studio. You can try everything else.")
        XCTAssertTrue(app.buttons["SuiteShowcaseRestore"].exists, "Restore purchases is there")
        XCTAssertTrue(app.descendants(matching: .any)["SuiteShowcaseTerms"].exists && app.descendants(matching: .any)["SuiteShowcasePrivacy"].exists, "with the terms and the privacy policy")
        XCTAssertTrue(app.staticTexts["SuiteSupportNote"].exists, "so is the optional-support line")
        XCTAssertTrue(app.descendants(matching: .any)["SuiteShowcaseFree"].exists, "and what stays free")
        app.buttons["SuiteShowcaseClose"].tap()
        XCTAssertTrue(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: app.staticTexts["SuiteShowcaseMessage"])], timeout: 10) == .completed, "the close button closes it")
        XCTAssertEqual(record.value as? String, "idle", "nothing was recorded")
    }

    /// The paywall sells everything SnapEye has in the App Store: Studio's three purchases first, then the two plans of each bundle.
    /// The products come from SnapEye.storekit.
    func testThePaywallSellsAllSevenPurchases() throws {
        launchStudio(["-SNAPEYE_STUDIO_PLAN", "free", "-SNAPEYE_STORE_PRODUCTS"])
        let record = app.buttons["studio-record"]
        XCTAssertTrue(record.waitForExistence(timeout: 30))
        record.tap()
        let own = "com.blainemiller.snapeye.studio.", suite = "com.blainemiller.snapeye.suite."
        func offer(_ id: String) -> XCUIElement { app.buttons["SuiteOffer." + id] }
        XCTAssertTrue(offer(own + "yearly").waitForExistence(timeout: 30), "the store's products loaded")
        for period in ["monthly", "yearly", "lifetime"] { XCTAssertTrue(offer(own + period).exists, period) }
        XCTAssertTrue(offer(own + "yearly").isSelected, "a locked feature opens on Studio's yearly plan")
        XCTAssertTrue(app.buttons["SuiteShowcaseBuy"].isEnabled)
        XCTAssertTrue(app.staticTexts["SuiteRenewalLine"].exists, "the renewal terms are beside the button")
        try paywallPicture("studio")
        for tier in ["suite", "ultimate"] {
            let card = app.buttons["SuiteBundle." + tier]
            XCTAssertTrue(card.waitForExistence(timeout: 10), tier)
            // The buy panel floats over the bottom of the page (a phone) or sits under it in a sheet (an iPad): the card must be above it to be tapped.
            // Swipes start inside the scrolling page, high up: from the screen's middle they would land on the fixed buy panel on an iPad.
            let found = app.descendants(matching: .any)["SuiteShowcasePage"].firstMatch
            let page = found.exists ? found : app.windows.firstMatch
            let panelTop = { () -> CGFloat in let buy = self.app.buttons["SuiteShowcaseBuy"]; return buy.exists ? buy.frame.minY - 16 : self.app.frame.height }
            var last = card.frame
            for _ in 0..<12 where !card.isHittable || card.frame.midY > panelTop() {
                let from = page.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)), to = page.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.05))
                from.press(forDuration: 0.05, thenDragTo: to)
                // Wait until the card stands still: a tap while the scroll coasts only stops it.
                var still = 0, now = card.frame
                for _ in 0..<40 where still < 3 { Thread.sleep(forTimeInterval: 0.25); let f = card.frame; still = f == now ? still + 1 : 0; now = f }
                if now == last { break }      // the page cannot scroll further
                last = now
            }
            XCTAssertTrue(card.isHittable, "\(tier) card is in reach once the scroll has settled (frame \(card.frame), buy panel top \(panelTop()))")
            XCTAssertLessThan(card.frame.midY, panelTop(), "\(tier) card is above the buy panel")
            card.tap()
            XCTAssertTrue(offer(suite + tier + ".yearly").waitForExistence(timeout: 10), "\(tier) yearly")
            XCTAssertTrue(offer(suite + tier + ".monthly").exists, "\(tier) monthly")
            try paywallPicture(tier)
            app.buttons["SuiteShowcaseBack"].tap()
            XCTAssertTrue(offer(own + "lifetime").waitForExistence(timeout: 10), "back to SnapEye's own")
        }
        app.buttons["SuiteShowcaseClose"].tap()
    }

    /// Owner request: the plans are one tap from the Studio itself, not only in a panel. The same button leads to managing a held plan.
    func testThePlansButtonOpensThePlansFromTheStudio() {
        launchStudio(["-SNAPEYE_STUDIO_PLAN", "free"])
        let plans = app.buttons["StudioPlansButton"]
        XCTAssertTrue(plans.waitForExistence(timeout: 30), "the Plans button is on the Studio screen")
        XCTAssertTrue(plans.isHittable); XCTAssertEqual(plans.label, "Plans", "a gem to look at, a word to hear")
        XCTAssertGreaterThanOrEqual(min(plans.frame.width, plans.frame.height), 43.5, "large enough for a finger")
        XCTAssertFalse(app.buttons["studio-free-preview"].exists, "one way to the plans in the bar, not two")
        try? paywallPicture("gem-unpaid")   // the gem's unpaid look, for the gallery
        plans.tap()
        XCTAssertTrue(app.buttons["SuiteShowcaseRestore"].waitForExistence(timeout: 20), "one tap opens the paywall")
        XCTAssertFalse(app.staticTexts["SuiteShowcaseMessage"].exists, "nothing was refused, so it says nothing of the kind")
        app.buttons["SuiteShowcaseClose"].tap()

        launchStudio(["-SNAPEYE_STUDIO_PLAN", "active"])
        let held = app.buttons["StudioPlansButton"]
        XCTAssertTrue(held.waitForExistence(timeout: 30), "it stays in its place with a plan")
        XCTAssertEqual(held.label, "Plans")
        held.tap()
        XCTAssertTrue(app.buttons["studio-manage"].waitForExistence(timeout: 20), "and leads to managing the plan")
    }

    /// Owner report 2027-01-01: members got a short plain sheet instead of the paywall. They get the same screen as everyone,
    /// with a thank-you card naming what gives them Studio, none of their own plans for sale and one way to close.
    func testMembersGetThePaywallWithAThankYouAndNothingOfTheirsForSale() throws { try memberScreens(.light, "light") }
    func testMembersGetThePaywallInDarkModeToo() throws { try memberScreens(.dark, "dark") }

    private func memberScreens(_ appearance: XCUIDevice.Appearance, _ look: String) throws {
        defer { XCUIDevice.shared.appearance = .light }
        let own = "com.blainemiller.snapeye.studio.", suite = "com.blainemiller.snapeye.suite.suite."
        let device = UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        func offer(_ id: String) -> XCUIElement { app.buttons["SuiteOffer." + id] }
        func item(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }
        func open(_ arguments: [String]) {
            launchStudio(arguments + ["-SNAPEYE_STORE_PRODUCTS"])
            // Set with the app running: set before the launch, a fresh simulator kept the old look.
            XCUIDevice.shared.appearance = appearance
            let plans = app.buttons["StudioPlansButton"]
            XCTAssertTrue(plans.waitForExistence(timeout: 30))
            plans.tap()
            XCTAssertTrue(app.buttons["SuiteShowcaseRestore"].waitForExistence(timeout: 20), "everyone gets the paywall")
        }

        open(["-SNAPEYE_STUDIO_PLAN", "active", "-SNAPEYE_STUDIO_HELD", suite + "yearly"])
        XCTAssertTrue(item("studio-member-heading").waitForExistence(timeout: 20), "a Suite member is thanked")
        XCTAssertEqual(app.staticTexts["studio-member-source"].label, "Included with Miller Suite")
        XCTAssertTrue(app.buttons["studio-manage"].exists)
        XCTAssertTrue(offer("com.blainemiller.snapeye.suite.ultimate.yearly").waitForExistence(timeout: 30), "only what is larger is for sale")
        for id in [own + "monthly", own + "yearly", own + "lifetime", suite + "monthly", suite + "yearly"] { XCTAssertFalse(offer(id).exists, id) }
        XCTAssertFalse(app.buttons["SuiteShowcaseClose"].exists); XCTAssertFalse(app.buttons["Done"].exists, "one way to close: the ✕")
        try paywallPicture("\(device)-member-suite-\(look)")
        app.buttons["studio-paywall-done"].tap()
        XCTAssertTrue(app.buttons["SuiteShowcaseRestore"].waitForNonExistence(timeout: 10), "it closes")

        open(["-SNAPEYE_STUDIO_PLAN", "active", "-SNAPEYE_STUDIO_HELD", own + "lifetime"])
        XCTAssertTrue(item("studio-member-heading").waitForExistence(timeout: 20), "someone who bought it here is thanked")
        let source = app.staticTexts["studio-member-source"]
        XCTAssertTrue(source.waitForExistence(timeout: 30), "with the App Store's name for it")
        // The App Store's own name: "Studio Lifetime" from the store itself, "SnapEye Studio Lifetime" from the local StoreKit file
        // (which of the two the simulator uses depends on whether a purchase test ran on it before).
        XCTAssertTrue(["Studio Lifetime", "SnapEye Studio Lifetime"].contains(source.label), source.label)
        XCTAssertFalse(app.buttons["studio-manage"].exists, "nothing to manage")
        XCTAssertTrue(offer(suite + "yearly").waitForExistence(timeout: 30))
        for id in [own + "monthly", own + "yearly", own + "lifetime"] { XCTAssertFalse(offer(id).exists, id) }
        try paywallPicture("\(device)-member-bought-\(look)")
        app.buttons["studio-paywall-done"].tap()

        open(["-SNAPEYE_STUDIO_PLAN", "free"])
        XCTAssertTrue(offer(own + "yearly").waitForExistence(timeout: 30))
        XCTAssertFalse(item("studio-member-heading").exists, "no thank-you without a plan")
        XCTAssertFalse(app.buttons["studio-paywall-done"].exists)
        try paywallPicture("\(device)-not-bought-\(look)")
        app.buttons["SuiteShowcaseClose"].tap()
    }

    /// A picture for the gallery the CI run uploads (`SNAPEYE_GALLERY`); nothing is written in an ordinary run.
    private func paywallPicture(_ name: String) throws {
        guard let folder = ProcessInfo.processInfo.environment["SNAPEYE_GALLERY"], !folder.isEmpty else { return }
        Thread.sleep(forTimeInterval: 1)
        try FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)
        try app.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: folder).appendingPathComponent("paywall-\(name).png"))
    }

    /// Owner report 2026-12-24: with Studio on, the plan sheet still offered "Keep trying everything else", was mostly empty and ended in a
    /// hard-edged grey slab. With a plan the screen shows the plan and offers Manage subscription and nothing offers to keep trying; since
    /// 2027-01-01 it is the paywall itself, closed by its ✕.
    func testThePlanSheetWithStudioOnSaysDoneAndNeverOffersToKeepTrying() {
        launchStudio(["-SNAPEYE_STUDIO_PLAN", "active"])
        openPanel("settings")
        let plan = app.buttons["studio-plan-open"]
        XCTAssertTrue(plan.waitForExistence(timeout: 20), "Settings has the plan row")
        if !plan.isHittable { scrollPanel(to: plan, listWith: "studio-settings-how") }
        plan.tap()
        XCTAssertTrue(app.buttons["studio-manage"].waitForExistence(timeout: 10), "a held plan offers Manage subscription")
        XCTAssertTrue(app.buttons["studio-paywall-done"].exists, "and a way out")
        XCTAssertTrue(app.buttons["SuiteShowcaseRestore"].exists, "on the paywall itself")
        XCTAssertFalse(app.buttons["studio-paywall-close"].exists, "never Keep trying everything else while Studio is on")
        XCTAssertFalse(app.buttons["studio-subscribe"].exists, "nothing to subscribe to")
        XCTAssertTrue(app.otherElements["studio-plan-row"].exists || app.staticTexts["SnapEye Studio is on"].exists, "the plan is shown")
        app.buttons["studio-paywall-done"].tap()
        XCTAssertTrue(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: app.buttons["studio-manage"])], timeout: 10) == .completed, "Done closes the sheet")
    }

    /// Owner could not find capture size, frame rate or output size: a chip beside Record and Go Live says what the program is recorded at
    /// and opens all the choices.
    func testTheOutputChipBesideRecordShowsTheSizeAndRateAndOpensTheChoices() {
        launchStudio(["-SNAPEYE_STUDIO_PLAN", "active"])
        let chip = app.buttons["studio-quality-chip"]
        XCTAssertTrue(chip.waitForExistence(timeout: 30), "the chip is beside Record and Go Live")
        // The program's size and rate are what the engine reports (a runner without cameras is told 360p 15), so the test reads the shape
        // "<lines>p <rate>", never one fixed value.
        XCTAssertNotNil(chip.label.range(of: #"Output \d{3,4}p \d{2}"#, options: .regularExpression), "it says the size and rate: \(chip.label)")
        chip.tap()
        XCTAssertTrue(app.staticTexts["studio-quality-summary"].waitForExistence(timeout: 10), "the sheet states what is recorded now")
        XCTAssertTrue(app.buttons["studio-quality-size-auto"].waitForExistence(timeout: 10), "capture size is there")
        XCTAssertTrue(app.buttons["studio-quality-rate-auto"].exists, "and frame rate")
        XCTAssertTrue(app.buttons["studio-quality-output-p720"].exists, "and the size of the recording and stream")
        XCTAssertTrue(app.switches["studio-record-each-source"].exists, "and whether each source is recorded on its own")
        app.buttons["studio-quality-done"].tap()
        XCTAssertTrue(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: app.buttons["studio-quality-done"])], timeout: 10) == .completed)
    }

    /// Studio recordings are listed where the person looks: the Outputs panel and the Capture tab.
    func testStudioRecordingsCanBeOpenedFromTheOutputsPanel() {
        launchStudio(["-SNAPEYE_STUDIO_PLAN", "active"])
        openPanel("destinations")
        let open = app.buttons["studio-outputs-recordings"]
        XCTAssertTrue(open.waitForExistence(timeout: 20), "the Outputs panel has the list")
        if !open.isHittable { scrollPanel(to: open, listWith: "studio-recording-state") }
        open.tap()
        XCTAssertTrue(app.buttons["studio-recordings-done"].waitForExistence(timeout: 10), "the list opens")
        app.buttons["studio-recordings-done"].tap()
    }

    /// Help and the plan open over an open panel (on iPhone they used to wait behind the panel's sheet).
    func testSettingsOpensHelpAndThePlanOverThePanel() {
        launchStudio(["-SNAPEYE_STUDIO_PLAN", "free"])
        openPanel("settings")
        let how = app.buttons["studio-settings-how"]
        XCTAssertTrue(how.waitForExistence(timeout: 10), "Settings offers How Studio works")
        how.tap()
        let done = app.buttons["studio-how-done"]
        XCTAssertTrue(done.waitForExistence(timeout: 10), "the help opens while the Settings panel is up")
        done.tap()
        let plan = app.buttons["studio-plan-open"]
        XCTAssertTrue(plan.waitForExistence(timeout: 10), "Settings has the plan row")
        if !plan.isHittable { scrollPanel(to: plan, listWith: "studio-settings-how") }
        plan.tap()
        XCTAssertTrue(app.buttons["SuiteShowcaseRestore"].waitForExistence(timeout: 10), "the plan sheet opens while the Settings panel is up")
    }

    /// First launch: the welcome offers the sample studio or a blank one, in words; the choice is made once.
    func testFirstLaunchOffersASampleOrABlankStudio() {
        launchStudio(["-SNAPEYE_FIRST_RUN"])
        XCTAssertTrue(app.buttons["studio-welcome-samples"].waitForExistence(timeout: 30), "the welcome shows on a first launch")
        XCTAssertTrue(app.buttons["studio-welcome-blank"].exists)
        app.buttons["studio-welcome-help"].tap()
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "studio-guide-page-start").firstMatch.waitForExistence(timeout: 15), "the help opens the guide at Start here")
        app.buttons["studio-how-done"].tap()
        app.buttons["studio-welcome-samples"].tap()
        let samples = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'"))
        XCTAssertTrue(samples.firstMatch.waitForExistence(timeout: 60), "choosing the sample studio loads it")
        XCTAssertFalse(app.buttons["studio-welcome-blank"].exists, "the welcome is gone once chosen")
    }

    func testABlankChoiceLeavesNoSamplesAndNoWelcome() {
        launchStudio(["-SNAPEYE_FIRST_RUN"])
        XCTAssertTrue(app.buttons["studio-welcome-blank"].waitForExistence(timeout: 30))
        app.buttons["studio-welcome-blank"].tap()
        let gone = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: app.buttons["studio-welcome-blank"])
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 15), .completed)
        XCTAssertEqual(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'")).count, 0)
    }

    /// Save a project under a name, rename it, choose what opens at launch, open it again and delete it.
    func testProjectsCanBeSavedRenamedOpenedAndDeleted() {
        launchStudio([])
        openPanel("settings")
        let name = app.textFields["studio-project-name"]
        XCTAssertTrue(name.waitForExistence(timeout: 30), "the projects card is in the Settings panel")
        XCTAssertTrue(enterText("Friday show", in: name))
        app.buttons["studio-project-save"].tap()
        let row = app.buttons["studio-project-open-friday-show"]
        XCTAssertTrue(row.waitForExistence(timeout: 15), "the saved project is listed")
        XCTAssertTrue(app.staticTexts["studio-project-current"].waitForExistence(timeout: 5))
        app.buttons["studio-project-rename-friday-show"].tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        XCTAssertTrue(enterText(" two", in: field))
        app.alerts.buttons["Rename"].tap()
        XCTAssertTrue(app.staticTexts["Friday show two"].waitForExistence(timeout: 10), "the new name shows")
        row.tap()
        XCTAssertTrue(app.staticTexts["Friday show two"].waitForExistence(timeout: 20), "opening keeps the project")
        app.buttons["studio-project-delete-friday-show"].tap()
        let sure = app.buttons.matching(NSPredicate(format: "label == 'Delete' AND NOT identifier BEGINSWITH 'studio-project-'")).firstMatch
        XCTAssertTrue(sure.waitForExistence(timeout: 10), "it asks first")
        sure.tap()
        XCTAssertTrue(app.staticTexts["Nothing saved yet."].waitForExistence(timeout: 10), "the deleted project is gone")
    }

    /// A scene and a title can each be deleted after a question; both leave at once.
    func testASceneAndATitleCanBeDeleted() {
        launchStudio(["-SNAPEYE_DEMO_STUDIO"])
        let strip = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'"))
        XCTAssertTrue(strip.firstMatch.waitForExistence(timeout: 60))
        let before = strip.count
        // A scene's "…" (on the tile that is on air or next) offers Edit scene and Delete scene…; deleting asks first.
        let more = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-scene-more-demo-'")).firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 15), "the selected scene has a menu")
        let victimID = more.identifier.replacingOccurrences(of: "studio-scene-more-", with: "")
        more.tap()
        var opened = Date()
        XCTAssertTrue(app.buttons["Edit scene"].waitForExistence(timeout: 10), "the menu offers Edit scene")
        chooseFromOpenMenu("Delete scene…")
        let confirm = app.buttons.matching(NSPredicate(format: "label == 'Delete scene'")).firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 10), "it asks first")
        assertTheMenuCameToRest(since: opened, "the scene's menu")
        confirm.tap()
        let gone = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: app.buttons["studio-strip-" + victimID])
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 30), .completed, "the scene is gone from the strip")
        XCTAssertEqual(strip.count, before - 1)

        openPanel("titles")
        // Every row has Edit, Show or Hide and a "…" menu whose Delete… asks first.
        let menus = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-more-'"))
        XCTAssertTrue(menus.firstMatch.waitForExistence(timeout: 15), "each title in the show has a menu")
        let n = menus.count
        XCTAssertEqual(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-edit-'")).count, n, "every row has Edit")
        // The first row's menu, by its own id (the count above is of every row's).
        let rowMenu = app.descendants(matching: .any)[menus.firstMatch.identifier]
        rowMenu.tap()
        opened = Date()
        chooseFromOpenMenu("Delete…")
        let sure = app.buttons.matching(NSPredicate(format: "label == 'Delete'")).firstMatch
        XCTAssertTrue(sure.waitForExistence(timeout: 10), "it asks first")
        assertTheMenuCameToRest(since: opened, "a title's menu, in the panel")
        sure.tap()
        let fewer = expectation(for: NSPredicate(format: "count == %d", n - 1), evaluatedWith: menus)
        XCTAssertEqual(XCTWaiter().wait(for: [fewer], timeout: 30), .completed, "the title is gone from the list")
    }

    /// Press an item of the menu that was just opened. It has to be there and in reach first: an item of a menu that is still
    /// opening, or of one that is on screen but has no place to be pressed, fails here and says so, instead of a tap that is
    /// tried again for minutes.
    private func chooseFromOpenMenu(_ title: String, file: StaticString = #filePath, line: UInt = #line) {
        let item = app.buttons[title]
        let ready = expectation(for: NSPredicate(format: "exists == true AND isHittable == true"), evaluatedWith: item)
        XCTAssertEqual(XCTWaiter().wait(for: [ready], timeout: 10), .completed, "\"\(title)\" is in the open menu and can be pressed", file: file, line: line)
        item.tap()
    }

    /// From an open menu to the question its item asks is a few seconds, even on a slow runner (15 s at the worst seen). An app
    /// that does not come to rest while the menu is open makes the press wait out a full minute first, and then the item often
    /// has no place to be pressed: that was the fault of a SwiftUI menu in a view that is redrawn under it (worst inside a
    /// phone's panel sheet), and this test passed with it twice, in three and four minutes. It must not pass unnoticed again.
    private func assertTheMenuCameToRest(since opened: Date, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        let took = Date().timeIntervalSince(opened)
        XCTAssertLessThan(took, 45, "\(what): from the open menu to the question took \(Int(took)) s; the app did not come to rest with the menu open", file: file, line: line)
    }

    /// The Picture card turns, mirrors, crops and resets a source, and says what it now shows.
    func testThePictureCardTurnsMirrorsAndCropsASource() {
        launchStudio(["-SNAPEYE_DEMO_STUDIO"])
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'")).firstMatch.waitForExistence(timeout: 60))
        openPanel("effects")
        let right = app.buttons["studio-picture-right"]
        XCTAssertTrue(right.waitForExistence(timeout: 20), "the rotate and crop card is in the Effects panel")
        /// An upright phone's panel is short and its Effects column scrolls: expand it, then scroll from its side margin
        /// (a swipe on the stage would be a drag on the picture).
        func reach(_ e: XCUIElement) {
            guard !e.isHittable else { return }
            let grabber = app.buttons["studio-panel-grabber"]
            if grabber.exists, grabber.isHittable, grabber.label == "Expand panel" { grabber.tap(); Thread.sleep(forTimeInterval: 0.6) }
            let list = app.scrollViews.containing(.any, identifier: "studio-picture").firstMatch
            let low = list.coordinate(withNormalizedOffset: CGVector(dx: 0.02, dy: 0.7)), high = list.coordinate(withNormalizedOffset: CGVector(dx: 0.02, dy: 0.2))
            for _ in 0..<5 where !e.isHittable { low.press(forDuration: 0.1, thenDragTo: high); Thread.sleep(forTimeInterval: 0.3) }
            for _ in 0..<8 where !e.isHittable { high.press(forDuration: 0.1, thenDragTo: low); Thread.sleep(forTimeInterval: 0.3) }
        }
        reach(right)
        let summary = app.staticTexts["studio-picture-summary"]
        func said(_ part: String) -> Bool {
            let p = expectation(for: NSPredicate(format: "label CONTAINS %@", part), evaluatedWith: summary)
            return XCTWaiter().wait(for: [p], timeout: 15) == .completed
        }
        right.tap()
        XCTAssertTrue(said("turned 90"), "rotate right turns the picture a quarter")
        reach(app.buttons["studio-picture-mirror"])
        app.buttons["studio-picture-mirror"].tap()
        XCTAssertTrue(said("mirrored"), "mirror shows in the summary")
        let reset = app.buttons["studio-picture-reset"]
        reach(reset)
        reset.tap()
        XCTAssertTrue(said("turned 0"), "reset puts it back")
    }

    /// A countdown is added from the Titles panel, set up, started, and deleted after a question.
    func testACountdownOverlayCanBeAddedStartedAndDeleted() {
        launchStudio([])
        openPanel("titles")
        let add = app.buttons["studio-title-add-countdown-corner"]
        XCTAssertTrue(scrollPanel(to: add, listWith: "studio-title-presets"), "a countdown can be added")
        add.tap()
        // Adding opens its editor: the picture of it (not on air), the time in Text, the clock and Start in Timing.
        XCTAssertTrue(app.descendants(matching: .any)["studio-title-preview-badge"].waitForExistence(timeout: 20), "its editor opens with the preview")
        XCTAssertTrue(app.textFields["studio-title-countdown-time"].waitForExistence(timeout: 10), "the time can be set")
        app.buttons["studio-title-tab-timing"].tap()
        let left = app.staticTexts["studio-title-countdown-left"]
        XCTAssertTrue(left.waitForExistence(timeout: 15), "the time left shows")
        app.buttons["studio-title-toggle"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["studio-title-live-note"].waitForExistence(timeout: 15), "on air, the editor says changes show to viewers")
        app.buttons["studio-title-countdown-toggle"].tap()
        let running = expectation(for: NSPredicate(format: "label != %@", "05:00"), evaluatedWith: left)
        XCTAssertEqual(XCTWaiter().wait(for: [running], timeout: 20), .completed, "the clock counts down once started")
        app.buttons["studio-title-delete"].tap()
        let sure = app.buttons.matching(NSPredicate(format: "label == 'Delete' AND NOT identifier BEGINSWITH 'studio-'")).firstMatch
        XCTAssertTrue(sure.waitForExistence(timeout: 10), "it asks first")
        sure.tap()
        let gone = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: left)
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 20), .completed, "the countdown is gone")
    }

    /// Edit on a banner's row opens the one editor with the WYSIWYG picture of it; nothing goes on air; Done closes it.
    func testEditingABannerShowsItsPreviewWithoutPuttingItOnAir() {
        launchStudio([])
        openPanel("titles")
        let add = app.buttons["studio-title-add-banner-top"]
        XCTAssertTrue(scrollPanel(to: add, listWith: "studio-title-presets"), "a banner can be added")
        add.tap()
        XCTAssertTrue(app.buttons["studio-title-done"].waitForExistence(timeout: 20), "adding opens its editor")
        app.buttons["studio-title-done"].tap()
        let edit = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-edit-'")).firstMatch
        XCTAssertTrue(edit.waitForExistence(timeout: 15), "the banner's row has Edit")
        XCTAssertEqual(edit.label, "Edit")
        let id = edit.identifier.replacingOccurrences(of: "studio-title-edit-", with: "")
        edit.tap()
        XCTAssertTrue(app.descendants(matching: .any)["studio-title-preview"].waitForExistence(timeout: 20), "the edit canvas")
        let badge = app.descendants(matching: .any)["studio-title-preview-badge"]
        XCTAssertTrue(badge.waitForExistence(timeout: 10), "the badge on the picture")
        XCTAssertNotEqual(badge.value as? String, "on-air", "editing does not put it on air")
        for tab in ["text", "look", "position", "timing"] { XCTAssertTrue(app.buttons["studio-title-tab-" + tab].exists, "the \(tab) group") }
        XCTAssertFalse(app.buttons["studio-title-tab-layers"].exists, "Layers is for designed titles only")
        app.buttons["studio-title-done"].tap()
        let show = app.buttons["studio-title-show-" + id]
        XCTAssertTrue(show.waitForExistence(timeout: 15), "Done returns to the list")
        XCTAssertEqual(show.value as? String, "off", "the banner is still off air")
        XCTAssertFalse(app.descendants(matching: .any)["studio-title-preview"].exists, "the edit canvas is gone")
    }

    /// A title belongs to the scene that is on air when it is added, so it never lands on another scene's corner picture; "Show on every
    /// stage" makes it one of the titles every scene shows. (The pictures are the engine's: crates/studio-integration/tests/stages.rs and
    /// crates/studio-video/tests/stages.rs; this is what a person sees and can reach.)
    func testATitleStaysWithItsSceneUntilItIsShownOnEveryStage() {
        launchStudio(["-SNAPEYE_DEMO_STUDIO"])
        let strip = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'"))
        XCTAssertTrue(strip.firstMatch.waitForExistence(timeout: 60), "the sample scenes are in the strip")
        XCTAssertGreaterThanOrEqual(strip.count, 2)
        let first = strip.element(boundBy: 0), second = strip.element(boundBy: 1)
        func onAir(_ scene: XCUIElement) {
            XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "isHittable == true"), evaluatedWith: scene)], timeout: 20), .completed, "the scene's tile is in reach")
            scene.tap()
            XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "value == 'on air'"), evaluatedWith: scene)], timeout: 20), .completed, "tapping a scene puts it on air")
        }
        func editIDs() -> Set<String> {
            Set(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-edit-'")).allElementsBoundByIndex.map(\.identifier))
        }
        onAir(first)
        openPanel("titles")
        let before = editIDs()
        let add = app.buttons["studio-title-add-banner-top"]
        XCTAssertTrue(scrollPanel(to: add, listWith: "studio-title-presets"), "a banner can be added")
        add.tap()
        XCTAssertTrue(app.buttons["studio-title-done"].waitForExistence(timeout: 20), "adding opens its editor")
        app.buttons["studio-title-done"].tap()
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-edit-'")).firstMatch.waitForExistence(timeout: 15))
        let mine = editIDs().subtracting(before)
        XCTAssertEqual(mine.count, 1, "the new banner is listed on the scene it was added on")
        let edit = mine.first ?? ""
        closePanel()

        // On the other scene the banner is not listed: it belongs to the first one, and the panel says so.
        onAir(second)
        openPanel("titles")
        XCTAssertTrue(app.staticTexts["studio-title-elsewhere"].waitForExistence(timeout: 20), "the panel counts the titles that belong to other scenes")
        XCTAssertFalse(app.buttons[edit].exists, "another scene's banner is not in this scene's list")
        closePanel()

        // Back on the first scene it is there, and its editor has the switch (off).
        onAir(first)
        openPanel("titles")
        let row = app.buttons[edit]
        XCTAssertTrue(row.waitForExistence(timeout: 20), "the banner is back with its scene")
        row.tap()
        app.buttons["studio-title-tab-position"].tap()
        let every = app.switches["studio-title-every-stage"].exists ? app.switches["studio-title-every-stage"] : app.descendants(matching: .any)["studio-title-every-stage"]
        // The drag starts in the panel's side margin (dx 0.02): from the middle of the list on a phone it begins on the Opacity slider (the tree
        // at the failure shows it there), which takes the drag and moves nothing, so the list never brought the switch up out of the bottom.
        XCTAssertTrue(scrollPanel(to: every, listWith: "studio-title-anchor", dx: 0.02), "Show on every stage is in the editor")
        XCTAssertEqual(every.value as? String, "0", "a new title is kept with its scene")
        flip(every)
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "value == '1'"), evaluatedWith: every)], timeout: 20), .completed, "the switch is on")
        app.buttons["studio-title-done"].tap()
        closePanel()

        // Now the other scene lists it too.
        onAir(second)
        openPanel("titles")
        XCTAssertTrue(app.buttons[edit].waitForExistence(timeout: 20), "a title shown on every stage is listed on every scene")
    }

    /// A title starts from a preset, takes a circle from the engine's list of parts, and the circle's shape can be changed.
    func testATitleTakesACircleAndItsShapeCanBeChanged() {
        launchStudio([])
        openPanel("titles")
        let use = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-use-'")).firstMatch
        XCTAssertTrue(use.waitForExistence(timeout: 30), "the presets are offered")
        use.tap()
        let layers = app.buttons["studio-title-tab-layers"]
        XCTAssertTrue(layers.waitForExistence(timeout: 30), "the editor opens")
        layers.tap()
        let circle = app.buttons["studio-title-layer-kind-circle"]
        XCTAssertTrue(circle.waitForExistence(timeout: 30), "the engine offers a circle")
        circle.tap()
        XCTAssertTrue(app.descendants(matching: .any)["studio-title-shape"].waitForExistence(timeout: 90), "the new layer is selected and shows its shape")
    }

    /// Slides are stepped from inside the Studio: the position follows Next and Back and the broadcast stays on screen.
    func testSlidesCanBeSteppedFromTheStudio() {
        launchStudio([])
        openPanel("slides")
        let position = app.staticTexts["studio-slides-position"]
        XCTAssertTrue(position.waitForExistence(timeout: 20), "the deck is offered in the Studio")
        let next = app.buttons["studio-slides-next"]
        next.tap()
        XCTAssertTrue(NSPredicate(format: "label BEGINSWITH '1 /'").evaluate(with: position) || XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label BEGINSWITH '1 /'"), evaluatedWith: position)], timeout: 10) == .completed, "Next goes to the first slide")
        next.tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label BEGINSWITH '2 /'"), evaluatedWith: position)], timeout: 10), .completed, "Next goes on")
        app.buttons["studio-slides-back"].tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label BEGINSWITH '1 /'"), evaluatedWith: position)], timeout: 10), .completed, "Back goes back")
        XCTAssertTrue(app.buttons["studio-record"].exists, "the broadcast controls are still on screen")
    }

    /// Every layout works on the engine's starting scene and on a sample scene: no banner refuses it (the owner's report was
    /// "scene 'wide' has no slots filled in"; the engine now fills the positions itself).
    func testEveryLayoutAppliesToAStartingSceneAndASampleScene() {
        func applyAll(_ what: String) {
            openTab("Studio")
            for layout in ["pip-br", "side-by-side", "gallery-4", "full-content"] {
                openPanel("scenes")
                let b = app.buttons["studio-layout-" + layout]
                // The Scenes panel floats under the picture on a phone: the layouts are below its fold, so scroll it as a person does.
                XCTAssertTrue(scrollPanel(to: b, listWith: "studio-transition"), "\(layout) is offered (\(what))")
                b.tap()
                closePanel()
                XCTAssertFalse(app.staticTexts["studio-message"].waitForExistence(timeout: 3), "\(layout) on \(what): \(app.staticTexts["studio-message"].exists ? app.staticTexts["studio-message"].label : "")")
            }
        }
        applyAll("the starting scene")
        app.terminate()
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_DEMO_STUDIO"]
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"; app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launch()
        openTab("Studio")
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'")).firstMatch.waitForExistence(timeout: 60))
        applyAll("a sample scene")
    }

    /// The title designer on this device: start from a preset, see the engine's own preview, type a name, save, show it on air.
    func testATitleCanBeMadeFromAPresetEditedAndShown() {
        openTab("Studio")
        openPanel("titles")
        let use = app.buttons["studio-title-use-lower-third-bar"]
        XCTAssertTrue(use.waitForExistence(timeout: 30), "the preset gallery")
        use.tap()
        XCTAssertTrue(app.descendants(matching: .any)["studio-title-preview"].waitForExistence(timeout: 20), "the editor's preview")
        XCTAssertTrue(app.buttons["studio-title-play"].exists, "entrance and exit can be previewed")
        app.buttons["studio-title-tab-text"].tap()
        let name = app.textFields["studio-title-word-name"]
        XCTAssertTrue(name.waitForExistence(timeout: 10), "the named fields")
        enterText("Alex", in: name)
        app.buttons["studio-title-done"].tap()
        let show = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-show-'")).firstMatch
        XCTAssertTrue(show.waitForExistence(timeout: 20), "the new title is in the gallery")
        show.tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "value == 'on air'"), evaluatedWith: show)], timeout: 20), .completed, "the title is on air")
    }

    /// Paired with a computer that runs Studio, the Remote tab opens its scenes and mixer in the shared Studio view.
    func testRemoteOpensTheComputersStudio() {
        openTab("Remote")
        let field = app.textFields["remote-link"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        enterText("snapeye://pair?v=2&h=192.168.1.5&p=7878&k=uitest&c=0123456789abcdef0123456789abcdef", in: field)
        app.buttons["pair"].tap()
        let open = app.buttons["remote-open-studio"]
        XCTAssertTrue(open.waitForExistence(timeout: 20), "the computer's Studio is offered")
        open.tap()
        XCTAssertTrue(app.buttons["studio-strip-wide"].waitForExistence(timeout: 20), "its scenes are in the strip")
        app.buttons["remote-studio-done"].tap()
        XCTAssertTrue(open.waitForExistence(timeout: 5))
        app.buttons["unpair"].tap()
    }

    /// A tall phone shows the next picture under the program instead of an empty lower third.
    func testATallPhoneShowsThePreviewUnderTheProgram() throws {
        try XCTSkipUnless(app.windows.firstMatch.frame.width < 600, "phones only: the iPad has the wide layout")
        openTab("Studio")
        let program = app.descendants(matching: .any)["studio-program-picture"]
        let next = app.descendants(matching: .any)["studio-next-picture"]
        XCTAssertTrue(next.waitForExistence(timeout: 20), "the preview picture is there")
        XCTAssertGreaterThan(next.frame.minY, program.frame.maxY - 1, "under the program")
        XCTAssertLessThan(next.frame.maxY, app.buttons["studio-record"].frame.minY + 1, "and above the controls")
    }

    /// Panels float on the iPad's wide layout (owner decision 2026-12-17): opening one leaves the picture where it was and as
    /// large, and Record and Go Live are beside the panel, not under it. (A phone's panel rests under the picture instead:
    /// StudioPhonePanelTests.)
    func testOnIPadAnOpenPanelFloatsOverThePicture() throws {
        try XCTSkipUnless(app.windows.firstMatch.frame.width >= 600, "wide layout only: a phone's panel rests under the picture")
        openTab("Studio")
        let program = app.descendants(matching: .any)["studio-program-picture"]
        XCTAssertTrue(program.waitForExistence(timeout: 30), "the program picture")
        let before = program.frame
        openPanel("scenes")
        let panel = app.descendants(matching: .any)["studio-panel-scenes"]
        XCTAssertTrue(panel.waitForExistence(timeout: 3), "the panel floats in the shell")
        Thread.sleep(forTimeInterval: 0.6)      // the slide-in has ended
        let after = program.frame
        XCTAssertEqual(after.minX, before.minX, accuracy: 1, "the picture did not move")
        XCTAssertEqual(after.minY, before.minY, accuracy: 1, "the picture did not move")
        XCTAssertEqual(after.width, before.width, accuracy: 1, "the picture did not shrink for the panel")
        XCTAssertEqual(after.height, before.height, accuracy: 1, "the picture did not shrink for the panel")
        for id in ["studio-go-live", "studio-record"] {
            XCTAssertLessThanOrEqual(app.buttons[id].frame.maxX, panel.frame.minX + 1, "\(id) is beside the panel, not under it")
        }
        closePanel()
    }

    /// A link from before the secure remote is not accepted, and says what to do.
    func testAnOldRemoteLinkAsksForTheNewCode() {
        openTab("Remote")
        let unpair = app.buttons["unpair"]
        if unpair.waitForExistence(timeout: 3) { unpair.tap() }
        let field = app.textFields["remote-link"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        enterText("http://192.168.1.5:7878/?t=old", in: field)
        app.buttons["pair"].tap()
        let error = app.staticTexts["remote-error"]
        XCTAssertTrue(error.waitForExistence(timeout: 10))
        XCTAssertEqual(error.label, "Update SnapEye on the computer and scan the new code.")
    }

    func testStudioHasTheRundownEditorAndTheBrandMarkCard() {
        openTab("Studio")
        openPanel("rundown")
        let edit = app.buttons["studio-cues-edit"]
        XCTAssertTrue(edit.waitForExistence(timeout: 10), "the rundown has an Edit mode")
        XCTAssertEqual(edit.label, "Edit")
        edit.tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "label == 'Finish editing'"), evaluatedWith: app.buttons["studio-cues-edit"])], timeout: 5), .completed)
        app.buttons["studio-cues-edit"].tap()
        closePanel()
        openPanel("titles")
        let logo = app.buttons["Choose logo…"]
        XCTAssertTrue(logo.waitForExistence(timeout: 5) || app.buttons["Change logo…"].exists, "the brand mark card offers a logo")
    }
}
