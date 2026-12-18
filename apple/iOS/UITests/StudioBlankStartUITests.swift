import XCTest

/// A Studio nobody set up holds nothing nobody added: no sample scenes, no made-up microphones. The mixer says it is empty and
/// offers the one thing to do, and adding an input is choosing it (the channel takes the input's name, nothing is typed). The
/// sample production is still there for whoever asks for it.
final class StudioBlankStartUITests: XCTestCase {
    var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        executionTimeAllowance = 900
    }

    /// On a failed assertion, print the element tree so the CI log says what was on screen.
    override func record(_ issue: XCTIssue) {
        if issue.compactDescription.contains("Thread running at") { super.record(issue); return }
        if let app { print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(app.debugDescription)") }
        super.record(issue)
    }

    private func launch(_ extra: [String]) {
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TAB", "studio"] + extra
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"; app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launch()
    }

    /// A first launch, answered with "Start a blank studio".
    private func launchBlank() {
        launch(["-SNAPEYE_FIRST_RUN"])
        let blank = app.buttons["studio-welcome-blank"]
        XCTAssertTrue(blank.waitForExistence(timeout: 60), "the welcome shows on a first launch")
        blank.tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: blank)], timeout: 20), .completed, "the welcome goes once chosen")
    }

    private var panelCloseButton: XCUIElement {
        app.buttons.matching(NSPredicate(format: "identifier == 'studio-panel-close' OR label == 'Close panel' OR (label == 'Done' AND NOT identifier BEGINSWITH 'studio-')")).firstMatch
    }
    private func openPanel(_ id: String) {
        let rail = app.buttons["studio-rail-" + id]
        XCTAssertTrue(rail.waitForExistence(timeout: 20), "the \(id) rail button")
        rail.tap()
        XCTAssertTrue(panelCloseButton.waitForExistence(timeout: 10) || app.descendants(matching: .any)["studio-panel-" + id].exists, "the \(id) panel opened")
    }
    private func closePanel() { let close = panelCloseButton; if close.exists { close.tap() } }

    /// The scene tiles of the strip (not its Add button), as "id=label".
    private func stripTiles() -> [String] {
        app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND NOT identifier == 'studio-strip-add'")).allElementsBoundByIndex.map { $0.identifier + "=" + $0.label }
    }

    func testABlankStudioHasAnEmptyMixerAndAddingAnInputIsOneChoice() {
        launchBlank()
        // the strip: the one empty scene, no sample, none of the old colour placeholders
        XCTAssertTrue(app.buttons["studio-strip-scene-1"].waitForExistence(timeout: 30), "one empty scene to start in: \(stripTiles())")
        XCTAssertEqual(stripTiles().count, 1, "nothing else is in the strip: \(stripTiles())")

        openPanel("audio")
        let addInput = app.buttons["studio-mixer-add-input"]
        XCTAssertTrue(addInput.waitForExistence(timeout: 20), "an empty mixer offers the one thing to do")
        XCTAssertTrue(app.staticTexts["studio-mixer-empty"].exists, "and says it is empty")
        for made in ["Host mic", "Guest mic", "Music bed", "Clip sound", "Room mic"] {
            XCTAssertFalse(app.staticTexts[made].exists, "no channel the person did not add: \(made)")
        }
        XCTAssertEqual(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-mute-' AND NOT identifier BEGINSWITH 'studio-mutebus-'")).count, 0, "no channel strip at all")
        XCTAssertFalse(app.buttons["studio-add-channel"].exists, "one action, not two")

        // choosing an input adds its channel under the input's own name, with nothing to type
        addInput.tap()
        let first = app.buttons["studio-addchannel-input-0"]
        XCTAssertTrue(first.waitForExistence(timeout: 10), "the inputs to choose from")
        XCTAssertEqual(first.label, "Test Microphone")
        XCTAssertFalse(app.textFields["studio-addchannel-name"].exists, "no name is asked for")
        first.tap()
        XCTAssertTrue(app.buttons["studio-mute-test-microphone"].waitForExistence(timeout: 20), "the channel is there")
        XCTAssertTrue(app.staticTexts["Test Microphone"].exists, "named after its input")
        XCTAssertFalse(addInput.exists, "the empty state is gone")
        XCTAssertTrue(app.buttons["studio-rename-test-microphone"].exists, "renaming stays on the channel")

        // a second channel from the same input is told apart by a number
        let add = app.buttons["studio-add-channel"]
        XCTAssertTrue(add.waitForExistence(timeout: 10), "Add channel, now that the mixer has one")
        add.tap()
        XCTAssertTrue(first.waitForExistence(timeout: 10))
        XCTAssertEqual(app.buttons["studio-addchannel-input-1"].label, "Test Interface, input 1", "an input of several is named with its number")
        first.tap()
        XCTAssertTrue(app.buttons["studio-mute-test-microphone-2"].waitForExistence(timeout: 20), "a second channel from the same input")
        XCTAssertTrue(app.staticTexts["Test Microphone 2"].exists)
        closePanel()
    }

    func testOnlyTheCameraThePersonAddsIsListed() {
        launchBlank()
        XCTAssertTrue(app.buttons["studio-strip-scene-1"].waitForExistence(timeout: 30))
        openPanel("scenes")
        XCTAssertFalse(app.buttons["studio-clear-samples"].exists, "there are no samples to clear")
        let cam = app.switches["studio-camera-cam-test"]
        XCTAssertTrue(cam.waitForExistence(timeout: 30), "the test pattern camera is offered")
        // a Toggle's element spans its row: press the switch itself, and look at its value to be sure
        for offset in [0.93, 0.85, 0.5] where (cam.value as? String) != "1" {
            XCTAssertTrue(cam.isHittable || cam.waitForExistence(timeout: 5))
            cam.coordinate(withNormalizedOffset: CGVector(dx: offset, dy: 0.5)).tap()
            _ = XCTWaiter.wait(for: [XCTestExpectation(description: "settle")], timeout: 1.5)
        }
        closePanel()
        let scene = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND label CONTAINS 'camera'")).firstMatch
        XCTAssertTrue(scene.waitForExistence(timeout: 45), "the camera became a scene: \(stripTiles())")
        let tiles = stripTiles()
        XCTAssertEqual(tiles.count, 2, "the empty scene and the camera the person added, nothing else: \(tiles)")
        for made in ["studio-strip-demo-", "studio-strip-c-demo-", "studio-strip-wide=", "studio-strip-closeup=", "studio-strip-standby="] {
            XCTAssertFalse(tiles.contains { $0.hasPrefix(made) }, "nothing made up is listed: \(tiles)")
        }
    }

    /// A capture or test that asks for the samples still gets the whole staged studio.
    func testTheSamplesAreThereWhenAskedFor() {
        launch(["-SNAPEYE_DEMO_STUDIO"])
        XCTAssertTrue(app.buttons["studio-strip-demo-two-up"].waitForExistence(timeout: 90), "the sample scenes: \(stripTiles())")
        XCTAssertFalse(app.buttons["studio-strip-scene-1"].exists, "the blank studio's empty scene made way for them")
        openPanel("audio")
        XCTAssertTrue(app.buttons["studio-mute-demo-mic-host"].waitForExistence(timeout: 20), "the sample microphones")
        XCTAssertTrue(app.buttons["studio-mute-demo-music"].exists)
        XCTAssertFalse(app.buttons["studio-mixer-add-input"].exists, "a mixer with channels has no empty state")
        closePanel()
    }
}
