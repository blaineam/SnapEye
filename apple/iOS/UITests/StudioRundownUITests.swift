import XCTest

/// The Rundown panel (design/STUDIO-RUNDOWN.md): a rundown that explains itself. The show is planned as steps; one button,
/// Next, puts the next step on air; a row tap only chooses what is next. Every test but one starts with no steps
/// (`-SNAPEYE_EMPTY_RUNDOWN`: the starter project has three).
/// Pictures for the owner's gallery are written to /tmp/snapeye-rundown-gallery (the workflow uploads them every run).
final class StudioRundownUITests: XCTestCase {
    var app: XCUIApplication!
    var device: String { UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone" }
    var phone: Bool { UIDevice.current.userInterfaceIdiom == .phone }

    override func setUp() {
        continueAfterFailure = false
        executionTimeAllowance = 900
        launch(["-SNAPEYE_EMPTY_RUNDOWN"])
    }

    func launch(_ extra: [String]) {
        app?.terminate()
        app = XCUIApplication()
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TAB", "studio"] + extra
        app.launch()
        openStudio()
    }

    override func record(_ issue: XCTIssue) {
        if issue.compactDescription.contains("Thread running at") { super.record(issue); return }
        print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(app.debugDescription)")
        super.record(issue)
    }

    // MARK: getting about

    func openStudio() {
        let rail = app.buttons["studio-rail-rundown"]
        if rail.waitForExistence(timeout: 20) { return }
        let tab = app.buttons.matching(NSPredicate(format: "label == 'Studio'")).firstMatch
        XCTAssertTrue(tab.waitForExistence(timeout: 20), "the Studio tab")
        tab.tap()
        XCTAssertTrue(rail.waitForExistence(timeout: 30), "the rail has Rundown")
    }
    var closeButton: XCUIElement {
        app.buttons.matching(NSPredicate(format: "identifier == 'studio-panel-close' OR label == 'Close panel' OR (label == 'Done' AND NOT identifier BEGINSWITH 'studio-')")).firstMatch
    }
    func openRundown() {
        if any("studio-rundown").exists { return }
        app.buttons["studio-rail-rundown"].tap()
        XCTAssertTrue(any("studio-rundown").waitForExistence(timeout: 15), "the Rundown panel opened")
    }
    func closeRundown() {
        let c = closeButton
        if c.exists { c.tap() }
        _ = wait(until: "exists == false", any("studio-rundown"), 10)
    }
    func any(_ id: String) -> XCUIElement { app.descendants(matching: .any).matching(identifier: id).firstMatch }
    func row(_ n: Int) -> XCUIElement { any("studio-cue-cue-\(n)") }
    var next: XCUIElement { app.buttons["studio-cue-go"] }
    var edit: XCUIElement { app.buttons["studio-cues-edit"] }

    @discardableResult func wait(until predicate: String, _ e: XCUIElement, _ seconds: TimeInterval = 15) -> Bool {
        XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate(format: predicate), object: e)], timeout: seconds) == .completed
    }
    func value(_ e: XCUIElement) -> String { (e.value as? String) ?? "" }

    /// Bring a control of the panel into reach the way a person does, by scrolling the panel.
    func reach(_ e: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(e.waitForExistence(timeout: 15), "\(e) exists", file: file, line: line)
        // A phone's long panel rests under the picture: make it taller first, as a person would before going through a list.
        let grabber = app.buttons["studio-panel-grabber"]
        if !e.isHittable, grabber.exists, grabber.isHittable, grabber.label == "Expand panel" { grabber.tap(); Thread.sleep(forTimeInterval: 0.5) }
        let list = app.scrollViews.containing(.any, identifier: "studio-rundown").firstMatch
        for _ in 0..<10 where !e.isHittable { if list.exists { list.swipeUp(velocity: .slow) } else { app.swipeUp(velocity: .slow) } }
        for _ in 0..<10 where !e.isHittable { if list.exists { list.swipeDown(velocity: .slow) } else { app.swipeDown(velocity: .slow) } }
        XCTAssertTrue(e.isHittable, "\(e) can be reached by scrolling the panel", file: file, line: line)
    }
    func press(_ e: XCUIElement, file: StaticString = #filePath, line: UInt = #line) { reach(e, file: file, line: line); e.tap() }

    /// The strip's tiles: the scenes of the project. The one on air has the value "on air".
    var tiles: XCUIElementQuery { app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND NOT identifier == 'studio-strip-add' AND NOT identifier CONTAINS 'failed' AND NOT identifier CONTAINS 'preparing'")) }
    func onAir() -> String {
        func read() -> String? {
            for i in 0..<tiles.count where value(tiles.element(boundBy: i)) == "on air" { return tiles.element(boundBy: i).label }
            return nil
        }
        if let name = read() { return name }
        // A phone's panel is a sheet over the strip: look under it, then come back (the rundown keeps its place in the engine).
        closeRundown()
        var name = ""
        for _ in 0..<20 { if let n = read() { name = n; break }; Thread.sleep(forTimeInterval: 0.5) }
        openRundown()
        return name
    }
    /// Take the scene at `index` of the strip by hand (the panel is closed for it: on a phone it is a sheet over the strip).
    @discardableResult func take(scene index: Int) -> String {
        closeRundown()
        let t = tiles.element(boundBy: index)
        XCTAssertTrue(t.waitForExistence(timeout: 20), "scene \(index) is in the strip")
        // A tap just as the panel has gone can land while the strip settles: tap again until the scene is on air.
        var live = value(t) == "on air"
        for _ in 0..<3 where !live {
            t.tap()
            live = wait(until: "value == 'on air'", t, 6)
        }
        XCTAssertTrue(live || wait(until: "value == 'on air'", t, 15), "scene \(index) is on air")
        return t.label
    }

    /// A step from the scene at `index` of the strip: the first with the empty panel's primary, the rest from edit mode.
    @discardableResult func addStep(scene index: Int) -> String {
        let name = take(scene: index)
        openRundown()
        if app.buttons["studio-rundown-add-first"].waitForExistence(timeout: 3) { app.buttons["studio-rundown-add-first"].tap() }
        else {
            press(edit)
            press(app.buttons["studio-cue-add"])
            press(edit)
        }
        return name
    }

    func keep(_ name: String) {
        Thread.sleep(forTimeInterval: 0.8)
        let dir = URL(fileURLWithPath: "/tmp/snapeye-rundown-gallery")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: dir.appendingPathComponent("\(device)-\(name).png"))
    }

    // MARK: the tests

    /// 0. The rundown a new project starts with already says, row by row, what Next will do.
    func testTheStarterRundownSaysWhatEachStepDoes() {
        launch([])
        openRundown()
        let first = any("studio-cue-welcome"), second = any("studio-cue-message")
        XCTAssertTrue(first.waitForExistence(timeout: 15), "the starter rundown's first step")
        XCTAssertEqual(first.label, "Step 1, Welcome")
        XCTAssertTrue(value(first).hasPrefix("Next, "), "it is next, in words: \(value(first))")
        XCTAssertFalse(value(second).hasPrefix("Next") || value(second).hasPrefix("Now"), "only one step is next")
        let scene = String(value(first).dropFirst("Next, ".count))
        XCTAssertFalse(scene.isEmpty, "and it says the scene it puts on air")
        XCTAssertEqual(next.label, "Next: Welcome", "the one primary names the step")
        XCTAssertEqual(any("studio-rundown-takes").label, "Next puts the step on air.")
        XCTAssertFalse(app.buttons["studio-cue-back"].exists, "Previous is not drawn before the show has started")
        XCTAssertFalse(any("studio-rundown-empty").exists)
        keep("00-starter-rundown")
        press(next)
        XCTAssertTrue(wait(until: "value BEGINSWITH 'Now'", first), "Next put step 1 on air: \(value(first))")
        XCTAssertTrue(wait(until: "value BEGINSWITH 'Next'", second))
        XCTAssertEqual(onAir(), scene, "its scene is the one on air")
    }

    /// 1. Empty: why a rundown, one primary that is ready to press, and no run control at all. Nothing in the panel is disabled.
    func testAnEmptyRundownSaysWhatItIsForAndOffersTheFirstStep() {
        openRundown()
        let why = any("studio-rundown-empty")
        XCTAssertTrue(why.waitForExistence(timeout: 15))
        XCTAssertTrue(why.label.contains("Plan your show as steps."), why.label)
        XCTAssertTrue(why.label.contains("run the whole show with one button, Next."), "it says why: \(why.label)")
        let add = app.buttons["studio-rundown-add-first"]
        XCTAssertTrue(add.exists && add.isEnabled, "Add the first step is there and never disabled")
        XCTAssertTrue(add.isHittable, "and in reach without scrolling, on this size of screen")
        for e in ["interview", "demo", "class"] {
            let b = app.buttons["studio-rundown-example-" + e]
            XCTAssertTrue(b.exists && b.isEnabled, "the \(e) example is in view, not behind another tap")
        }
        for gone in ["studio-cue-go", "studio-cue-back", "studio-cues-edit", "studio-rundown-undo"] { XCTAssertFalse(app.buttons[gone].exists, "\(gone) is not drawn on an empty panel") }
        let mine = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-rundown' OR identifier BEGINSWITH 'studio-cue' OR identifier BEGINSWITH 'studio-follow'"))
        for i in 0..<mine.count { XCTAssertTrue(mine.element(boundBy: i).isEnabled, "\(mine.element(boundBy: i).identifier) is not disabled") }
        // The short phone panel: the whole card fits, and the primary is near its top.
        let card = any("studio-rundown")
        if phone {
            XCTAssertLessThanOrEqual(card.frame.height, 440, "the empty card is short (was \(card.frame.height))")
            XCTAssertLessThanOrEqual(add.frame.maxY - card.frame.minY, 200, "the primary is near the top of the card")
        }
        keep("01-empty")
        // Follow speech is one closed row until the words of the slides are loaded: nothing that looks as if it runs.
        let setUp = app.buttons["studio-follow-setup"]
        XCTAssertTrue(setUp.exists, "Follow speech is a closed row with Set up")
        for live in ["studio-follow-arm", "studio-follow-sensitivity", "studio-follow-state", "studio-follow-position"] { XCTAssertFalse(any(live).exists, "\(live) is not drawn with no words loaded") }
        reach(setUp); keep("09-follow-speech-closed")
        setUp.tap()
        XCTAssertTrue(app.buttons["studio-follow-load"].waitForExistence(timeout: 10), "Set up shows what to do first: load the words")
        XCTAssertFalse(any("studio-follow-arm").exists, "and still no switch")
        XCTAssertFalse(any("studio-follow-sensitivity").exists)
        reach(app.buttons["studio-follow-load"]); keep("10-follow-speech-set-up")
    }

    /// 2. "Add the first step" saves what is on air: one row that names the scene, and Next names the step.
    func testAddTheFirstStepSavesWhatIsOnAir() {
        let scene = addStep(scene: 0)
        XCTAssertFalse(scene.isEmpty)
        XCTAssertTrue(row(1).waitForExistence(timeout: 15), "one row")
        XCTAssertTrue(row(1).label.hasPrefix("Step 1, " + scene), row(1).label)
        XCTAssertTrue(value(row(1)).contains("Puts this scene on air"), "the step is named after its scene, so the row says what it does instead of repeating the name: \(value(row(1)))")
        XCTAssertTrue(value(row(1)).hasPrefix("Next"), "and that it is next")
        XCTAssertTrue(next.waitForExistence(timeout: 10))
        XCTAssertTrue(next.label.hasPrefix("Next: " + scene), next.label)
        XCTAssertTrue(next.isEnabled)
        XCTAssertEqual(any("studio-rundown-takes").label, "Next puts the step on air.")
        XCTAssertFalse(app.buttons["studio-cue-back"].exists, "Previous is not drawn before the show has started")
        XCTAssertFalse(row(2).exists)
    }

    /// 3. Running: Next puts the next step on air; a row tap chooses the next step and never changes what is on air; the end
    /// has no primary, and Back to the start makes step 1 next again.
    func testNextRunsTheShowAndARowTapOnlyChoosesWhatIsNext() {
        let a = addStep(scene: 0), b = addStep(scene: 1), c = addStep(scene: 0)
        XCTAssertNotEqual(a, b)
        XCTAssertTrue(row(3).waitForExistence(timeout: 15), "three steps")
        let nameA = String(row(1).label.dropFirst("Step 1, ".count)), nameB = String(row(2).label.dropFirst("Step 2, ".count)), nameC = String(row(3).label.dropFirst("Step 3, ".count))
        XCTAssertEqual(c, a); XCTAssertNotEqual(nameA, nameC, "a second step from the same scene gets a number")
        XCTAssertEqual(next.label, "Next: " + nameA)
        press(next)
        XCTAssertTrue(wait(until: "value BEGINSWITH 'Now'", row(1)), "step 1 is Now: \(value(row(1)))")
        XCTAssertTrue(wait(until: "value BEGINSWITH 'Next'", row(2)), "step 2 is Next")
        XCTAssertEqual(onAir(), a, "step 1's scene is on air")
        XCTAssertTrue(wait(until: "label == 'Next: \(nameB)'", next), next.label)
        XCTAssertFalse(app.buttons["studio-cue-back"].exists, "nothing before the first step")
        press(next)
        XCTAssertTrue(wait(until: "value BEGINSWITH 'Now'", row(2)))
        XCTAssertEqual(onAir(), b)
        XCTAssertTrue(wait(until: "value BEGINSWITH 'Next'", row(3)))
        let back = app.buttons["studio-cue-back"]
        XCTAssertTrue(back.waitForExistence(timeout: 10), "Previous is there once it can do something")
        XCTAssertTrue(back.label.contains(nameA), "and says which step it puts on air: \(back.label)")
        keep("03-running-step-2-now-step-3-next"); if !phone { keep("11-floating-panel-running") }
        // A row tap makes the step next. Nothing changes on air.
        press(row(1))
        XCTAssertTrue(wait(until: "value BEGINSWITH 'Next'", row(1)), "the tapped step is Next: \(value(row(1)))")
        XCTAssertTrue(wait(until: "label == 'Next: \(nameA)'", next), "and the button names it: \(next.label)")
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(onAir(), b, "the scene on air did not change")
        XCTAssertTrue(value(row(2)).hasPrefix("Now"), "and Now did not move")
        keep("04-a-row-tapped-to-be-next")
        // Tapping the step that follows anyway puts the plain order back; then run to the end.
        press(row(3))
        XCTAssertTrue(wait(until: "label == 'Next: \(nameC)'", next), next.label)
        XCTAssertEqual(onAir(), b)
        press(next)
        XCTAssertTrue(wait(until: "value BEGINSWITH 'Now'", row(3)))
        XCTAssertEqual(onAir(), c)
        XCTAssertTrue(wait(until: "exists == false", next), "at the end there is no primary")
        XCTAssertTrue(any("studio-rundown-end").exists, "the end is said in words")
        let restart = app.buttons["studio-rundown-restart"]
        XCTAssertTrue(restart.exists && restart.isEnabled)
        keep("05-end-of-the-rundown")
        press(restart)
        XCTAssertTrue(next.waitForExistence(timeout: 10), "Back to the start brings Next back")
        XCTAssertEqual(next.label, "Next: " + nameA)
        XCTAssertEqual(onAir(), c, "and changes nothing on air")
        XCTAssertTrue(value(row(3)).hasPrefix("Now"))
    }

    /// 4 and 5. Edit mode: Move down swaps the first two steps; Remove asks first, Cancel keeps the step, Remove takes it away,
    /// and Undo brings it back.
    func testStepsAreReorderedAndRemoveAsksFirst() {
        addStep(scene: 0); addStep(scene: 1)
        XCTAssertTrue(row(2).waitForExistence(timeout: 15))
        XCTAssertLessThan(row(1).frame.minY, row(2).frame.minY)
        press(edit)
        XCTAssertEqual(edit.label, "Finish editing")
        XCTAssertFalse(app.buttons["studio-cue-up-cue-1"].exists, "a move that cannot be made is not drawn")
        press(app.buttons["studio-cue-down-cue-1"])
        XCTAssertTrue(wait(until: "label BEGINSWITH 'Step 2, '", row(1)), "the first step is now the second: \(row(1).label)")
        XCTAssertLessThan(row(2).frame.minY, row(1).frame.minY, "read from the rows' order")
        if phone { XCTAssertFalse(any("studio-cue-handle-cue-1").exists, "no drag handle on a phone: the panel is a sheet that drags itself") }
        // Remove is in the step's editor, and asks.
        press(row(1))
        XCTAssertTrue(any("studio-step-editor").waitForExistence(timeout: 10), "a row tap opens the step's editor in place")
        press(app.buttons["studio-cue-remove-cue-1"])
        let sure = app.buttons.matching(NSPredicate(format: "label == 'Remove' AND NOT identifier BEGINSWITH 'studio-'")).firstMatch
        XCTAssertTrue(sure.waitForExistence(timeout: 10), "removing asks first")
        keep("08-remove-asks-first")
        let cancel = app.buttons.matching(NSPredicate(format: "label == 'Cancel'")).firstMatch
        // Shown as a popover (iPad, and an iPhone's panel sheet) the question has no Cancel button: a tap outside it is Cancel.
        if cancel.exists && cancel.isHittable { cancel.tap() }
        else {
            let pop = app.popovers.firstMatch, window = app.windows.firstMatch.frame
            let low = pop.exists && pop.frame.midY > window.midY      // tap well away from the popover, on the side it is not
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: low ? 0.12 : 0.97)).tap()
        }
        XCTAssertTrue(wait(until: "exists == false", sure, 10))
        XCTAssertTrue(row(1).exists, "Cancel keeps the step")
        press(app.buttons["studio-cue-remove-cue-1"])
        XCTAssertTrue(sure.waitForExistence(timeout: 10))
        sure.tap()
        XCTAssertTrue(wait(until: "exists == false", row(1), 15), "Remove takes it away")
        XCTAssertTrue(row(2).exists, "and only it")
        let undo = app.buttons["studio-rundown-undo"]
        XCTAssertTrue(undo.waitForExistence(timeout: 10), "Undo is offered after an edit")
        press(undo)
        XCTAssertTrue(row(1).waitForExistence(timeout: 15), "Undo brings the step back")
    }

    /// 6. An example adds named steps that say they do nothing yet, and opens the first one; choosing a scene there fills it.
    /// One Undo takes the whole example away.
    func testAnExampleAddsNamedEmptyStepsAndOpensTheFirst() {
        openRundown()
        let interview = app.buttons["studio-rundown-example-interview"]
        XCTAssertTrue(interview.waitForExistence(timeout: 10), "the examples are in the empty panel")
        XCTAssertTrue(app.buttons["studio-rundown-example-demo"].exists && app.buttons["studio-rundown-example-class"].exists)
        keep("02-the-three-examples")
        interview.tap()
        XCTAssertTrue(row(4).waitForExistence(timeout: 20), "four steps: this project has no clip, so no step called Clip")
        XCTAssertFalse(row(5).exists)
        for (i, name) in ["Opening", "Welcome", "Interview", "Goodbye"].enumerated() {
            XCTAssertEqual(row(i + 1).label, "Step \(i + 1), \(name)")
            XCTAssertTrue(value(row(i + 1)).contains("Empty. Nothing happens yet."), value(row(i + 1)))
        }
        XCTAssertEqual(edit.label, "Finish editing", "edit mode")
        XCTAssertTrue(any("studio-step-editor").waitForExistence(timeout: 10), "with the first step's editor open")
        XCTAssertEqual(app.textFields["studio-step-name"].value as? String, "Opening")
        keep("06-edit-mode-editor-open")
        let tile = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-step-scene-' AND NOT identifier == 'studio-step-scene-none'")).firstMatch
        XCTAssertTrue(tile.waitForExistence(timeout: 10), "the scenes, by their pictures")
        let scene = tile.label
        press(tile)
        XCTAssertTrue(wait(until: "value CONTAINS %@".replacingOccurrences(of: "%@", with: "'\(scene)'"), row(1)), "the row now says the scene: \(value(row(1)))")
        XCTAssertFalse(value(row(1)).contains("Empty. Nothing happens yet."))
        // Running, an empty step still says so, and the line under Next does not promise what is not true.
        press(app.buttons["studio-step-done"])
        press(edit)
        press(next)
        XCTAssertTrue(wait(until: "label == 'Next: Welcome'", next))
        XCTAssertTrue(wait(until: "label CONTAINS 'This step is empty'", any("studio-rundown-takes")), any("studio-rundown-takes").label)
        XCTAssertTrue(any("studio-rundown-takes").exists, "the one line under Next offers to fill the empty step")
        XCTAssertFalse(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-cue-fill-'")).firstMatch.exists, "and the rows do not repeat it")
        keep("07-an-examples-empty-steps")
        press(app.buttons["studio-rundown-takes"])
        XCTAssertTrue(any("studio-step-editor").waitForExistence(timeout: 10), "which opens its editor")
        XCTAssertEqual(app.textFields["studio-step-name"].value as? String, "Welcome")
        // Undo: the scene choice, then the whole example in one.
        let undo = app.buttons["studio-rundown-undo"]
        press(undo)
        XCTAssertTrue(wait(until: "value CONTAINS 'Empty. Nothing happens yet.'", row(1)), "the scene choice is undone")
        press(undo)
        XCTAssertTrue(any("studio-rundown-empty").waitForExistence(timeout: 15), "one Undo takes the whole example away")
    }

    /// 7. The step editor: "Go on by itself" is said in the row; Duplicate makes a copy. The last step has no "Go on by itself".
    func testAStepCanGoOnByItselfAndBeDuplicated() {
        addStep(scene: 0); addStep(scene: 1)
        XCTAssertTrue(row(2).waitForExistence(timeout: 15))
        press(edit)
        press(row(2))
        XCTAssertTrue(any("studio-step-editor").waitForExistence(timeout: 10))
        XCTAssertFalse(any("studio-step-auto").exists, "nothing follows the last step, so it cannot go on by itself")
        press(row(1))
        let auto = app.switches.matching(identifier: "studio-step-auto").firstMatch
        reach(auto)
        auto.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
        XCTAssertTrue(wait(until: "value CONTAINS 'Goes on after 10 s'", row(1)), "the row says it: \(value(row(1)))")
        XCTAssertTrue(any("studio-step-auto-seconds").waitForExistence(timeout: 10), "and the time can be set")
        press(app.buttons["studio-step-duplicate"])
        let copy = any("studio-cue-cue-3")
        XCTAssertTrue(copy.waitForExistence(timeout: 15), "Duplicate adds a step")
        XCTAssertTrue(copy.label.hasSuffix(" copy"), copy.label)
        XCTAssertTrue(copy.label.hasPrefix("Step 2, "), "after the step it copies")
        XCTAssertTrue(value(copy).contains("Goes on after 10 s"), "with what it does and its time")
    }

    // MARK: more of the gallery (states the first tests do not reach)

    /// 8. A show of five steps, part way through: the phone keeps Next in reach and says how many more steps there are.
    func testAFiveStepShowKeepsNextInReach() {
        for i in 0..<5 { addStep(scene: i % 2) }
        XCTAssertTrue(row(5).waitForExistence(timeout: 20) || app.buttons["studio-rundown-all"].exists, "five steps")
        press(next); press(next)
        XCTAssertTrue(wait(until: "label BEGINSWITH 'Next: '", next))
        keep("11-five-steps-running")
        press(edit)
        keep("12-five-steps-editing")
    }

    /// 9. Large text: the empty panel and an example's steps stay whole (nothing cut off, nothing overlapping).
    func testLargeTextKeepsThePanelWhole() {
        launch(["-SNAPEYE_EMPTY_RUNDOWN", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityL"])
        openRundown()
        XCTAssertTrue(any("studio-rundown-empty").waitForExistence(timeout: 15))
        let add = app.buttons["studio-rundown-add-first"]
        XCTAssertTrue(add.exists && add.isEnabled)
        keep("13-large-text-empty")
        press(app.buttons["studio-rundown-example-class"])
        XCTAssertTrue(row(5).waitForExistence(timeout: 20), "the class example's five steps")
        keep("14-large-text-example-steps")
    }

    /// 10. Follow speech with the words of some slides loaded: the card as it works.
    func testFollowSpeechWithSlidesLoaded() {
        openRundown()
        let setUp = app.buttons["studio-follow-setup"]
        reach(setUp); setUp.tap()
        let box = app.textViews["studio-follow-text"]
        reach(box); box.tap()
        box.typeText("Welcome to the class\n\nToday we learn about light\n\nQuestions")
        let hide = app.buttons["studio-follow-keyboard-hide"]
        XCTAssertTrue(hide.waitForExistence(timeout: 10), "the keyboard has a way to be put away, so Load is not left under it")
        hide.tap()
        press(app.buttons["studio-follow-load"])
        XCTAssertTrue(any("studio-follow-position").waitForExistence(timeout: 15), "loaded: the card shows the slide it follows")
        reach(any("studio-follow-position"))
        keep("15-follow-speech-loaded")
    }
}
