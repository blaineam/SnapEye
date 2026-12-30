import XCTest

/// How a Studio panel is presented on a phone, upright and on its side (design/STUDIO-PHONE-PANELS.md 7), and the review
/// pictures of it. Runs where `SNAPEYE_PANELS` names a folder for the pictures (apple.yml job `panels`, one job per device:
/// TEST_RUNNER_SNAPEYE_PANELS and TEST_RUNNER_SNAPEYE_PANELS_DEVICE); elsewhere it is skipped, so the main UI-test run is not
/// doubled. Pictures are `<device>-<orientation>-<what>.png`.
final class StudioPhonePanelTests: XCTestCase {
    var app: XCUIApplication!
    var dir: URL!
    var device = "phone"
    static let panels = ["scenes", "titles", "audio", "effects", "media", "slides", "rundown", "destinations", "settings"]

    override func setUpWithError() throws {
        let env = ProcessInfo.processInfo.environment
        let path = (env["SNAPEYE_PANELS"] ?? "").trimmingCharacters(in: .whitespaces)
        try XCTSkipIf(path.isEmpty, "the phone panel suite runs in the apple.yml panels job (SNAPEYE_PANELS is not set)")
        dir = URL(fileURLWithPath: path)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        device = env["SNAPEYE_PANELS_DEVICE"].flatMap { $0.isEmpty ? nil : $0 } ?? (UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone")
        continueAfterFailure = false
        executionTimeAllowance = 900
        XCUIDevice.shared.orientation = .portrait
    }

    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
        super.tearDown()
    }

    override func record(_ issue: XCTIssue) {
        if let app, !issue.compactDescription.contains("Thread running at") {
            print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(app.debugDescription)")
        }
        super.record(issue)
    }

    // MARK: helpers

    var isPhone: Bool { UIDevice.current.userInterfaceIdiom == .phone }

    func launch(_ extra: [String] = [], demo: Bool = true) {
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TAB", "studio"] + (demo ? ["-SNAPEYE_DEMO_STUDIO"] : []) + extra
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launch()
        XCTAssertTrue(program.waitForExistence(timeout: 60), "the Studio is open")
        if demo { XCTAssertTrue(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'")).firstMatch.waitForExistence(timeout: 60), "the sample scenes") }
    }

    func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id] }
    var program: XCUIElement { element("studio-program-picture") }
    var window: CGRect { app.windows.firstMatch.frame }
    func rail(_ id: String) -> XCUIElement { app.buttons["studio-rail-" + id] }
    func panel(_ id: String) -> XCUIElement { element("studio-panel-" + id) }
    var close: XCUIElement { app.buttons["studio-panel-close"] }
    var visiblePanels: [String] { Self.panels.filter { rail($0).exists } }

    func same(_ a: CGRect, _ b: CGRect) -> Bool {
        abs(a.minX - b.minX) <= 1 && abs(a.minY - b.minY) <= 1 && abs(a.width - b.width) <= 1 && abs(a.height - b.height) <= 1
    }

    /// Let the panel's rise and height change end before a frame is read or a picture taken.
    func settle(_ s: TimeInterval = 0.8) { Thread.sleep(forTimeInterval: s) }

    func shot(_ name: String) {
        settle(1.0)
        let file = dir.appendingPathComponent("\(device)-\(name).png")
        do { try XCUIScreen.main.screenshot().pngRepresentation.write(to: file) } catch { XCTFail("could not write \(file.path): \(error)") }
    }

    func open(_ id: String, file: StaticString = #filePath, line: UInt = #line) {
        let r = rail(id)
        XCTAssertTrue(r.waitForExistence(timeout: 10), "the \(id) rail button", file: file, line: line)
        r.tap()
        // The recording of a failed iPad run showed the rail button pressed (dimmed for a moment) and released with no panel and the
        // button not selected: the touch was cancelled, nothing was asked of the app. Only then, and once, the tap is made again;
        // a panel that did open (or a button that shows it is selected) is never tapped twice, which would close it.
        if !panel(id).waitForExistence(timeout: 4), !r.isSelected {
            print("PANELNOTE \(device): the tap on the \(id) rail button was not taken (no panel, button not selected); tapping once more")
            r.tap()
        }
        XCTAssertTrue(panel(id).waitForExistence(timeout: 10), "the \(id) panel opened", file: file, line: line)
        settle()
    }

    /// The first button with this label that a tap would reach. `hittable` is not a key an NSPredicate can use (XCTest throws
    /// XCTElementQueryInvalidPredicate), so the label is matched in one query and only those few matches are asked.
    func hittableButton(labelled label: String) -> XCUIElement? {
        let matches = app.buttons.matching(NSPredicate(format: "label == %@", label))
        for i in 0..<matches.count {
            let b = matches.element(boundBy: i)
            if b.isHittable { return b }
        }
        return nil
    }

    /// Tap a control of the bars by its identifier: wait (generously, a loaded runner stalls the app's main thread for a second at a
    /// time) until it exists and is hittable, then tap that one element. No predicate scan over the tree: the one that looked for the
    /// End stream button by label took 470 s in a busy recording Studio, and a bare `.tap()` gave up on its query after 539 s.
    func tapWhenReady(_ id: String, timeout: TimeInterval = 90, file: StaticString = #filePath, line: UInt = #line) {
        let b = app.buttons[id]
        XCTAssertTrue(b.waitForExistence(timeout: timeout), "the \(id) button exists", file: file, line: line)
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "isHittable == true"), evaluatedWith: b)], timeout: timeout), .completed, "the \(id) button is in reach", file: file, line: line)
        b.tap()
    }

    /// Turn a switch on and wait for its VALUE to say so, not for a fixed time. Right after a rotation the layout is still settling
    /// (Liquid Glass morphs keep the app from idling for seconds on a loaded runner) and a tap can land on the switch's old place
    /// and do nothing; the value then still reads off, so the tap is made again from where the switch stands now. It is never
    /// tapped once it reads on, so it cannot be switched back off.
    func turnOn(_ toggle: XCUIElement, _ what: String, attempts: Int = 5, settle: TimeInterval = 6, file: StaticString = #filePath, line: UInt = #line) {
        func isOn() -> Bool { (toggle.value as? String) == "1" }
        for _ in 0..<attempts where !isOn() {
            toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
            _ = XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "value == '1'"), evaluatedWith: toggle)], timeout: settle)
        }
        XCTAssertTrue(isOn(), "\(what) is on", file: file, line: line)
    }

    /// Move a slider and wait for its VALUE to arrive, not for a fixed time: the value is shown a moment after the thumb moves, and
    /// `adjust(toNormalizedSliderPosition:)` can end before the thumb is at its place when the app is slow to answer. Each time the
    /// value is not accepted within `settle` the adjust is made again from where the slider stands (so a short adjust is finished at its
    /// cause, not waited out). Returns the last percentage read and how many adjusts it took.
    @discardableResult
    func adjustSlider(_ slider: XCUIElement, to position: CGFloat, accepting accepted: ClosedRange<Int>, attempts: Int = 6, settle: TimeInterval = 4) -> (percent: Int, adjusts: Int) {
        func percent() -> Int { Int((slider.value as? String ?? "").filter(\.isNumber)) ?? -1 }
        var adjusts = 0
        for _ in 0..<attempts {
            slider.adjust(toNormalizedSliderPosition: position); adjusts += 1
            let arrived = NSPredicate { _, _ in accepted.contains(percent()) }
            if XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: arrived, object: nil)], timeout: settle) == .completed { break }
        }
        if adjusts > 1 { print("PANELNOTE \(device): the slider needed \(adjusts) adjusts to reach \(accepted); now \(slider.value ?? "?")") }
        return (percent(), adjusts)
    }

    func closeOpenPanel() {
        if close.exists { close.tap() }
        _ = XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: close)], timeout: 5)
    }

    func hittable(_ e: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(e.exists && e.isHittable, "\(what) is in reach", file: file, line: line)
    }

    /// Record and Go Live are ONE row, side by side, with equal widths (the lock marks do not change that); they stack only at
    /// accessibility text sizes, which `stacked` allows.
    func assertRecordAndGoLiveShareARow(_ what: String, stacked: Bool = false, file: StaticString = #filePath, line: UInt = #line) {
        let rec = app.buttons["studio-record"].frame, live = app.buttons["studio-go-live"].frame
        if stacked { XCTAssertFalse(rec.intersects(live), "\(what): stacked at accessibility sizes, never overlapping", file: file, line: line); return }
        XCTAssertEqual(rec.midY, live.midY, accuracy: 4, "\(what): Record \(rec) and Go Live \(live) are in one row", file: file, line: line)
        XCTAssertEqual(rec.width, live.width, accuracy: 3, "\(what): Record and Go Live are equally wide", file: file, line: line)
        XCTAssertLessThan(rec.maxX, live.minX + 1, "\(what): Record is first, Go Live second", file: file, line: line)
    }

    func assertBarsWhole(_ what: String, file: StaticString = #filePath, line: UInt = #line) {
        let rec = app.buttons["studio-record"].frame, live = app.buttons["studio-go-live"].frame
        hittable(app.buttons["studio-record"], "\(what): Record", file: file, line: line)
        hittable(app.buttons["studio-go-live"], "\(what): Go Live", file: file, line: line)
        XCTAssertFalse(rec.intersects(live), "\(what): Record \(rec) and Go Live \(live) do not overlap", file: file, line: line)
        let inner = window.insetBy(dx: 7, dy: 7)
        XCTAssertTrue(inner.contains(rec) && inner.contains(live), "\(what): Record \(rec) and Go Live \(live) are whole, 8 from the edge of \(window)", file: file, line: line)
    }

    // MARK: upright

    /// 1. Each panel at rest: the program picture stays whole and uncovered, Record, Go Live and the rail stay in reach, and
    /// nothing behind the panel moved or shrank. One panel swaps to the next from the rail, without closing.
    func testUprightEveryPanelRestsUnderTheProgram() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        let before = program.frame
        var heights: [String] = []
        for id in visiblePanels {
            rail(id).tap()
            XCTAssertTrue(panel(id).waitForExistence(timeout: 10), "\(id) opened")
            settle()
            let p = panel(id).frame
            hittable(program, "\(id): the program picture")
            XCTAssertFalse(p.intersects(program.frame), "\(id): the panel \(p) is not over the program \(program.frame)")
            XCTAssertEqual(p.minY, program.frame.maxY + 8, accuracy: 2, "\(id): it rests 8 under the program picture")
            XCTAssertTrue(same(program.frame, before), "\(id): the program picture did not move or shrink: \(program.frame) was \(before)")
            assertBarsWhole(id)
            assertRecordAndGoLiveShareARow(id)
            let controlsTop = min(app.buttons["studio-record"].frame.minY, app.buttons["studio-go-live"].frame.minY)
            XCTAssertLessThanOrEqual(p.maxY, controlsTop, "\(id): the panel ends above the controls")
            for r in visiblePanels { hittable(rail(r), "\(id): the \(r) rail button") }
            XCTAssertTrue(rail(id).isSelected, "\(id): its rail button is drawn selected")
            heights.append("\(id)=\(Int(p.height))")
            shot("portrait-\(id)")
        }
        print("PANELHEIGHTS \(device) portrait program=\(Int(before.width))x\(Int(before.height)) \(heights.joined(separator: " "))")
        closeOpenPanel()
    }

    /// 2. Slides is a short panel: no taller than its content, every control in reach without scrolling, and Next and Back step
    /// the deck with the panel open and the program in view.
    func testUprightSlidesIsCompactAndSteps() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        open("slides")
        let slides = element("studio-slides"), p = panel("slides")
        XCTAssertTrue(slides.waitForExistence(timeout: 10))
        XCTAssertLessThanOrEqual(p.frame.maxY - slides.frame.maxY, 16 + 2, "the panel \(p.frame) is no taller than its content \(slides.frame)")
        for c in ["studio-slides-next", "studio-slides-back", "studio-slides-black", "studio-slides-stop"] { XCTAssertTrue(element(c).exists, c) }
        for c in ["studio-slides-next", "studio-slides-back"] { hittable(app.buttons[c], c) }
        let black = element("studio-slides-black").firstMatch   // a pressed-style toggle button upright
        XCTAssertTrue(black.exists && black.frame.maxY <= p.frame.maxY && black.frame.minY >= p.frame.minY, "Black is in view without scrolling")
        let stop = app.buttons["studio-slides-stop"]
        XCTAssertTrue(stop.exists && stop.frame.maxY <= p.frame.maxY && stop.frame.minY >= p.frame.minY, "Stop is in view without scrolling")
        let position = app.staticTexts["studio-slides-position"]
        func expect(_ n: Int, _ what: String) {
            let e = expectation(for: NSPredicate(format: "label BEGINSWITH %@", "\(n) /"), evaluatedWith: position)
            XCTAssertEqual(XCTWaiter().wait(for: [e], timeout: 10), .completed, "\(what): \(position.label)")
            hittable(program, "\(what): the program picture")
            XCTAssertTrue(p.exists, "\(what): the panel is still open")
        }
        app.buttons["studio-slides-next"].tap(); expect(1, "Next")
        app.buttons["studio-slides-next"].tap(); expect(2, "Next again")
        shot("portrait-slides-after-next")
        if black.isEnabled {
            black.tap()
            shot("portrait-slides-black")
            black.tap()
        } else {
            print("PANELNOTE \(device): Black is off while no second screen shows the slides; picture taken with it unavailable")
            shot("portrait-slides-black-unavailable")
        }
        app.buttons["studio-slides-back"].tap(); expect(1, "Back")
    }

    /// The Slides panel with no deck: the sentence alone, a short panel.
    func testUprightSlidesWithNoDeck() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch(["-SNAPEYE_NO_DECK"])
        open("slides")
        XCTAssertTrue(element("studio-slides-none").waitForExistence(timeout: 10), "the no-deck sentence")
        // Still a short panel, as tall as its content and no more. The content is the sentence, Open slides…, and the host's
        // AirPlay row under them (the panel carries the host controls since the Slides switch went), about 160 pt under the 49 pt
        // header: 208 pt on the iPhone SE and the 17 Pro Max, not the 169 of the sentence alone.
        let p = panel("slides").frame, content = element("studio-slides").frame
        XCTAssertLessThanOrEqual(p.maxY - content.maxY, 16 + 2, "the panel \(p) is no taller than its content \(content)")
        XCTAssertLessThanOrEqual(p.height, 49 + 176, "a short panel: \(p)")
        XCTAssertTrue(app.descendants(matching: .any)["airplay-picker"].exists, "the host's AirPlay choice is in the empty panel too")
        shot("portrait-slides-no-deck")
    }

    /// 3. With Slides open the Studio behind stays live: Preview first brings Cut and Take, and the panel stays.
    func testUprightTheStudioBehindAnOpenPanelStaysLive() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        open("slides")
        let preview = app.switches["studio-preview-mode"]
        hittable(preview, "Preview first")
        // The switch itself (the Toggle's element also spans its label, and where the switch sits in it depends on the label's width).
        let knob = preview.switches.firstMatch
        if knob.exists && knob.isHittable { knob.tap() } else { preview.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap() }
        XCTAssertTrue(app.buttons["studio-take"].waitForExistence(timeout: 10), "Take appears (Preview first is \(preview.value ?? "?"))")
        hittable(app.buttons["studio-cut"], "Cut"); hittable(app.buttons["studio-take"], "Take")
        XCTAssertTrue(panel("slides").exists, "the Slides panel is still open")
        XCTAssertFalse(panel("slides").frame.intersects(program.frame), "and still under the program")
    }

    /// 4. The open panel's rail button closes it; another one swaps the content in place (the close button never goes away).
    func testUprightTheRailClosesAndSwapsThePanel() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        open("slides")
        if device.contains("max") { shot("portrait-swap-1-slides") }
        rail("audio").tap()
        XCTAssertTrue(close.exists, "the close button stayed through the swap")
        XCTAssertTrue(panel("audio").waitForExistence(timeout: 10), "the Audio panel")
        XCTAssertFalse(panel("slides").exists, "the Slides panel left")
        settle()
        if device.contains("max") { shot("portrait-swap-2-audio") }
        rail("audio").tap()
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: panel("audio"))], timeout: 5), .completed, "tapping the open panel's button closes it")
    }

    /// 5. A long panel grows by its grabber (then it may cover the picture); opened again, it starts at rest.
    func testUprightALongPanelExpandsByItsGrabber() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        open("titles")
        let grabber = app.buttons["studio-panel-grabber"]
        XCTAssertTrue(grabber.waitForExistence(timeout: 5), "a long panel has the grabber")
        XCTAssertEqual(grabber.label, "Expand panel")
        grabber.tap(); settle()
        let p = panel("titles").frame
        XCTAssertLessThan(p.minY, program.frame.maxY, "expanded, it covers the pictures")
        assertBarsWhole("expanded")
        shot("portrait-titles-expanded")
        XCTAssertEqual(grabber.label, "Shrink panel")
        closeOpenPanel()
        open("titles")
        XCTAssertFalse(panel("titles").frame.intersects(program.frame), "opened again, it is at rest")
    }

    /// 6. Editing a title's words: the field is in reach with the keyboard up.
    func testUprightTitleFieldIsInReachWithTheKeyboard() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        open("titles")
        let use = app.buttons["studio-title-use-lower-third-bar"]
        XCTAssertTrue(use.waitForExistence(timeout: 30), "the preset gallery")
        use.tap()
        let text = app.buttons["studio-title-tab-text"]
        XCTAssertTrue(text.waitForExistence(timeout: 20)); text.tap()
        let name = app.textFields["studio-title-word-name"]
        XCTAssertTrue(name.waitForExistence(timeout: 10))
        // The short panel of the smallest phone: scroll the field fully into view before tapping it.
        PanelReach.reach(app, name)
        // A tap on a field the panel has only just scrolled to can be lost: tap again until the keyboard comes up.
        for _ in 0..<3 {
            name.tap()
            if app.keyboards.firstMatch.waitForExistence(timeout: 6) { break }
        }
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10), "the keyboard is up")
        settle()
        hittable(name, "the focused field")
        XCTAssertLessThanOrEqual(panel("titles").frame.maxY, app.keyboards.firstMatch.frame.minY + 1, "the panel ends above the keyboard")
        shot("portrait-titles-keyboard")
    }

    // MARK: on its side

    func rotate() {
        XCUIDevice.shared.orientation = .landscapeLeft
        settle(1.5)
        XCTAssertGreaterThan(window.width, window.height, "the phone is on its side")
    }

    /// The landscape rules for the Studio as it stands (no panel, or `id` open).
    func assertLandscape(_ what: String, panel id: String?, file: StaticString = #filePath, line: UInt = #line) {
        hittable(program, "\(what): the program picture", file: file, line: line)
        if let id {
            XCTAssertFalse(panel(id).frame.intersects(program.frame), "\(what): the panel \(panel(id).frame) is beside the program \(program.frame)", file: file, line: line)
        }
        for r in Self.panels where rail(r).exists { hittable(rail(r), "\(what): the \(r) rail button", file: file, line: line) }
        hittable(app.buttons["studio-how-open"], "\(what): Help", file: file, line: line)
        hittable(element("studio-goto"), "\(what): the Studio menu", file: file, line: line)
        assertBarsWhole(what, file: file, line: line)
        let strip = element("studio-scenes-strip")
        XCTAssertTrue(strip.exists && window.contains(strip.frame), "\(what): the scene strip \(strip.frame) is whole in \(window)", file: file, line: line)
        let bar = app.tabBars.firstMatch
        XCTAssertFalse(bar.exists && bar.isHittable, "\(what): no tab bar over the Studio", file: file, line: line)
        for b in app.tabBars.buttons.allElementsBoundByIndex where b.exists && b.isHittable {
            XCTAssertFalse(b.frame.intersects(strip.frame) || b.frame.intersects(app.buttons["studio-go-live"].frame), "\(what): a tab button \(b.label) over the Studio", file: file, line: line)
        }
    }

    /// 7. On its side: the picture is never covered, the rail is whole, Record and Go Live are whole and apart, the strip is whole
    /// and there is no tab bar, with no panel and with each panel. The program keeps its size with a panel except on the
    /// 667 x 375 class. The Studio menu leads back to the other tabs.
    func testLandscapeEveryPanelBesideThePicture() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        rotate()
        assertLandscape("no panel", panel: nil)
        let before = program.frame
        shot("landscape-none")
        var widths: [String] = []
        for id in visiblePanels {
            rail(id).tap()
            XCTAssertTrue(panel(id).waitForExistence(timeout: 10), "\(id) opened")
            settle()
            assertLandscape(id, panel: id)
            // The picture keeps its size, except where the panel's own content needs more than the least width (a title's row of
            // buttons asks for up to 340): then the picture gives way by exactly that much, never more, and never over the panel.
            if window.height > 375 {
                let gaveWay = panel(id).frame.width > 248.5 && program.frame.width < before.width && program.frame.height < before.height
                XCTAssertTrue(same(program.frame, before) || gaveWay, "\(id): opening a panel resized nothing: \(program.frame) was \(before)")
            }
            widths.append("\(id)=\(Int(panel(id).frame.width))x\(Int(panel(id).frame.height))")
            shot("landscape-\(id)")
        }
        print("PANELHEIGHTS \(device) landscape program=\(Int(before.width))x\(Int(before.height)) open=\(Int(program.frame.width))x\(Int(program.frame.height)) \(widths.joined(separator: " "))")
        closeOpenPanel()
        settle()
        XCTAssertTrue(same(program.frame, before), "closing gives the picture back its size: \(program.frame) was \(before)")
        // The Studio menu: Camera takes the app to the camera screen, which has the word strip of screens (design/CAMERA-SCREEN.md 1.2) and no tab bar.
        element("studio-goto").tap()
        let camera = hittableButton(labelled: "Camera")
        XCTAssertNotNil(camera, "the Studio menu offers Camera")
        // There is no Studio/Slides switch anywhere (Slides is the rail's panel, About is in Settings), so the menu carries neither.
        XCTAssertFalse(element("studio-pane").firstMatch.exists, "no Studio/Slides switch")
        XCTAssertEqual(app.buttons.matching(identifier: "open-settings").count, 0, "About is in the Settings panel, not on the picture")
        XCTAssertNil(hittableButton(labelled: "About and support"), "the Studio menu does not repeat About")
        XCTAssertNil(hittableButton(labelled: "Slides"), "the Studio menu does not repeat Slides")
        shot("landscape-menu")
        camera?.tap()
        XCTAssertTrue(app.buttons["mode-studio"].waitForExistence(timeout: 10), "the camera screen has its word strip of screens")
        XCTAssertTrue(app.buttons["mode-studio"].isHittable && app.buttons["mode-remote"].isHittable, "the strip's words can be tapped on its side")
        XCTAssertTrue(app.buttons["mode-camera"].isSelected, "Camera is the selected word")
    }

    /// Landscape with Preview first on: the Next picture beside the program; then Slides open (two rows of controls on the
    /// smallest phone).
    func testLandscapePreviewFirstAndSlides() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        rotate()
        let preview = app.switches["studio-preview-mode"]
        hittable(preview, "Preview first at the strip's start")
        turnOn(preview, "Preview first")
        XCTAssertTrue(app.buttons["studio-take"].waitForExistence(timeout: 10), "Take appears")
        let next = element("studio-next-picture")
        XCTAssertTrue(next.waitForExistence(timeout: 10))
        XCTAssertFalse(next.frame.intersects(program.frame), "the Next picture is beside the program")
        assertLandscape("preview first", panel: nil)
        for b in ["studio-cut", "studio-take"] { hittable(app.buttons[b], b) }
        shot("landscape-preview-first")
        open("slides")
        assertLandscape("slides with preview first", panel: "slides")
        for b in ["studio-cut", "studio-take", "studio-slides-next", "studio-slides-back"] { hittable(app.buttons[b], b) }
        for (a, b) in [("studio-cut", "studio-take"), ("studio-record", "studio-take"), ("studio-go-live", "studio-cut")] {
            XCTAssertFalse(app.buttons[a].frame.intersects(app.buttons[b].frame), "\(a) and \(b) apart")
        }
        shot("landscape-slides-preview-first")
    }

    /// Landscape while live and recording: the pills on the picture; End stream and Stop recording whole. Going live needs an
    /// ingest on the runner (`SNAPEYE_PANELS_RTMP`, an ffmpeg listener in the job); without one only recording is shown.
    func testLandscapeLiveAndRecording() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        let ingest = ProcessInfo.processInfo.environment["SNAPEYE_PANELS_RTMP"] ?? ""
        if !ingest.isEmpty {
            open("destinations")
            let custom = app.buttons["studio-preset-rtmp"]
            XCTAssertTrue(custom.waitForExistence(timeout: 10)); custom.tap()
            for (id, text) in [("studio-dest-name", "Test ingest"), ("studio-dest-url", ingest)] {
                let f = app.textFields[id]; XCTAssertTrue(f.waitForExistence(timeout: 10))
                // The panel moves up when the keyboard comes: bring the field into reach, then wait for real keyboard focus before typing.
                PanelReach.reach(app, f)
                XCTAssertTrue(enterText(text, in: f), "typed into \(id)")
            }
            let key = app.secureTextFields["studio-dest-key"]; XCTAssertTrue(key.waitForExistence(timeout: 10))
            PanelReach.reach(app, key)
            XCTAssertTrue(enterText("k", in: key), "typed into the key")
            app.buttons["studio-dest-add"].tap()
            XCTAssertTrue(element("studio-dest-test-ingest").waitForExistence(timeout: 10) || app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-dest-state-'")).firstMatch.waitForExistence(timeout: 10), "the destination is saved")
            closeOpenPanel()
        }
        rotate()
        var wentLive = false
        if !ingest.isEmpty {
            tapWhenReady("studio-go-live")
            let live = XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == true"), evaluatedWith: element("studio-pill-live"))], timeout: 45) == .completed
            wentLive = live
            if !live { print("PANELNOTE \(device): the stream did not reach the ingest: \(app.buttons["studio-go-live"].label)") }
        }
        let record = app.buttons["studio-record"]
        tapWhenReady("studio-record")
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "value == 'recording'"), evaluatedWith: record)], timeout: 60), .completed, "recording")
        XCTAssertTrue(element("studio-pill-rec").waitForExistence(timeout: 10), "the Recording pill is on the picture")
        let pill = element("studio-pill-rec").frame
        XCTAssertTrue(program.frame.insetBy(dx: -1, dy: -1).contains(pill), "the pill \(pill) is on the program picture \(program.frame)")
        assertLandscape("live and recording", panel: nil)
        shot("landscape-live-recording")
        tapWhenReady("studio-record")
        _ = XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "value == 'idle'"), evaluatedWith: record)], timeout: 90)
        // Only if this test went live: a scan for the Live pill over the whole tree of a busy recording Studio timed out (470 s on the SE).
        if wentLive {
            tapWhenReady("studio-go-live")
            // The confirmation is an action sheet: look in the sheet only (never over the whole tree), and wait for its button.
            let end = app.sheets.buttons["End stream"]
            if end.waitForExistence(timeout: 20) { end.tap() } else if let b = hittableButton(labelled: "End stream"), b.identifier != "studio-go-live" { b.tap() }
        }
    }

    // MARK: layouts: set up on a phone (design/STUDIO-LAYOUTS-PHONE.md)

    /// Bring a control of the Scenes panel into reach the way a person does: scrolled until it lies whole in the panel's list and at
    /// least `PanelReach.bottomClear` above its bottom.
    @discardableResult
    /// The drag starts in the panel's side margin (dx 0.02): a drag that starts on a source menu or a slider is taken by it, not by the list.
    func reachInScenes(_ id: String, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        let e = element(id)
        XCTAssertTrue(PanelReach.reach(app, e, listWith: id, inPanel: "scenes", dx: 0.02), "\(id) is in reach in the Scenes panel", file: file, line: line)
        return e
    }

    /// A choice's words are whole: its text lies inside the control, the control is a finger tall and inside the panel's width.
    func assertChoiceWhole(_ id: String, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        let b = reachInScenes(id, file: file, line: line)
        let f = b.frame, p = panel("scenes").frame
        XCTAssertGreaterThanOrEqual(f.height, 43.5, "\(what): \(id) is a finger tall", file: file, line: line)
        XCTAssertTrue(p.insetBy(dx: -1, dy: 0).contains(CGRect(x: f.minX, y: p.minY, width: f.width, height: 1)), "\(what): \(id) \(f) is inside the panel width \(p)", file: file, line: line)
        let words = b.staticTexts.firstMatch
        if words.exists {
            // The words wrap to more lines instead of ending in an ellipsis: their frame is inside the control's and the label is the whole name.
            XCTAssertTrue(f.insetBy(dx: -1, dy: -1).contains(words.frame), "\(what): the words of \(id) \(words.frame) lie inside it \(f)", file: file, line: line)
            XCTAssertFalse(words.label.hasSuffix("…"), "\(what): \(id) is not cut off: \(words.label)", file: file, line: line)
            XCTAssertEqual(words.label, b.label, "\(what): \(id) shows its whole name", file: file, line: line)
        }
    }

    /// The layout names and the transition names ("Picture in pict…" and "Dip to bl…" were cut) are whole.
    func assertLayoutAndTransitionNamesWhole(_ what: String) {
        open("scenes")
        for id in ["studio-layout-full-content", "studio-layout-pip-br", "studio-layout-side-by-side", "studio-layout-gallery-4"] { assertChoiceWhole(id, what) }
        for t in ["cut", "fade", "dip", "slide", "wipe"] where element("studio-transition-" + t).exists || t == "dip" { assertChoiceWhole("studio-transition-" + t, what) }
        shot("layout-names-\(what.replacingOccurrences(of: " ", with: "-"))")
        closeOpenPanel()
    }

    func testUprightLayoutAndTransitionNamesAreWhole() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        assertLayoutAndTransitionNamesWhole("upright")
    }

    func testUprightLayoutAndTransitionNamesAreWholeAtLargeTextAndInGerman() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch(["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityL"])
        assertLayoutAndTransitionNamesWhole("large text")
        app.terminate()
        launch(["-AppleLanguages", "(de)", "-AppleLocale", "de_DE"])
        assertLayoutAndTransitionNamesWhole("german")
    }

    /// Side by side can be set up: a source in each pane, the panes swapped, the split moved, a picture zoomed and moved.
    func checkSideBySideSetup(_ what: String) {
        open("scenes")
        reachInScenes("studio-layout-side-by-side").tap()
        settle()
        XCTAssertFalse(app.staticTexts["studio-message"].waitForExistence(timeout: 2), "\(what): the layout is taken without a refusal")
        XCTAssertTrue(element("studio-layout-setup").waitForExistence(timeout: 10), "\(what): the set-up card appears under the layouts")
        hittable(reachInScenes("studio-pane-source-content"), "\(what): the left picture's source")
        hittable(reachInScenes("studio-pane-source-cam1"), "\(what): the right picture's source")
        let swap = reachInScenes("studio-layout-swap"); swap.tap(); settle()
        XCTAssertFalse(app.staticTexts["studio-message"].exists, "\(what): swapping is not refused")
        let split = reachInScenes("studio-layout-split")
        adjustSlider(split, to: 0.75, accepting: 60...80)
        let shown = Int((split.value as? String ?? "").filter(\.isNumber)) ?? 0
        XCTAssertTrue((60...80).contains(shown), "\(what): the split follows the slider (\(split.value ?? "")), kept within 20 to 80")
        XCTAssertFalse(app.staticTexts["studio-message"].exists, "\(what): the split is saved without a refusal")
        for pane in ["content", "cam1"] { hittable(reachInScenes("studio-frame-pane-" + pane), "\(what): the \(pane) picture can be chosen to adjust") }
        reachInScenes("studio-frame-pane-cam1").tap()
        let zoom = reachInScenes("studio-frame-zoom"); zoom.adjust(toNormalizedSliderPosition: 0.5); settle()
        reachInScenes("studio-frame-x").adjust(toNormalizedSliderPosition: 0.3)
        reachInScenes("studio-frame-y").adjust(toNormalizedSliderPosition: 0.6)
        let reset = reachInScenes("studio-frame-reset")
        XCTAssertTrue(reset.isEnabled, "\(what): a framed picture can be reset")
        reset.tap(); settle()
        XCTAssertFalse(reachInScenes("studio-frame-reset").isEnabled, "\(what): the reset picture is as it came")
        reachInScenes("studio-layout-reset").tap(); settle()
        XCTAssertFalse(app.staticTexts["studio-message"].exists, "\(what): back to the standard layout is not refused")
        shot("layout-side-by-side-\(what.replacingOccurrences(of: " ", with: "-"))")
        closeOpenPanel()
    }

    func testUprightSideBySideCanBeSetUp() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        checkSideBySideSetup("upright")
    }

    func testLandscapeSideBySideCanBeSetUp() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        rotate()
        checkSideBySideSetup("landscape")
    }

    func testUprightSideBySideSetupInGermanAtLargeText() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch(["-AppleLanguages", "(de)", "-AppleLocale", "de_DE", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityL"])
        checkSideBySideSetup("german large text")
    }

    /// Picture in picture: a source for the large and the small picture, a corner, a size.
    func testUprightPictureInPictureCanBeSetUp() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        open("scenes")
        reachInScenes("studio-layout-pip-br").tap(); settle()
        XCTAssertFalse(app.staticTexts["studio-message"].waitForExistence(timeout: 2), "picture in picture is taken without a refusal")
        hittable(reachInScenes("studio-pane-source-content"), "the large picture's source")
        hittable(reachInScenes("studio-pane-source-cam1"), "the small picture's source")
        for corner in ["tl", "tr", "bl", "br"] {
            let c = reachInScenes("studio-pip-corner-" + corner)
            c.tap(); settle()
            XCTAssertTrue(reachInScenes("studio-pip-corner-" + corner).isSelected, "the \(corner) corner is the chosen one")
            XCTAssertFalse(app.staticTexts["studio-message"].exists, "the \(corner) corner is not refused")
        }
        let size = reachInScenes("studio-pip-size")
        adjustSlider(size, to: 1, accepting: 50...60)
        XCTAssertTrue((50...60).contains(Int((size.value as? String ?? "").filter(\.isNumber)) ?? 0), "the size follows the slider and stops at 60 (\(size.value ?? ""))")
        // Drag the small picture across its preview to the top left: the Top left chip follows, and a pinch resizes it with the shape kept.
        let preview = reachInScenes("studio-pip-preview")
        preview.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 0.1, thenDragTo: preview.coordinate(withNormalizedOffset: CGVector(dx: -4, dy: -4))); settle()
        XCTAssertTrue(reachInScenes("studio-pip-corner-tl").isSelected, "dragging to the top left selects the Top left chip")
        hittable(reachInScenes("studio-pip-preview"), "the preview is still there after a drag (at least 44 pt)")
        reachInScenes("studio-pip-preview").pinch(withScale: 0.6, velocity: -1); settle()
        XCTAssertFalse(app.staticTexts["studio-message"].exists, "a drag and a pinch are saved without a refusal")
        XCTAssertFalse(app.staticTexts["studio-message"].exists, "the size is saved without a refusal")
        XCTAssertTrue(reachInScenes("studio-layout-swap").exists, "the two pictures can be swapped")
        shot("layout-pip")
        closeOpenPanel()
    }

    /// Four across: a source in each of the four places, each picture can be framed. (The grid has no split or swap.)
    func testUprightFourAcrossCanBeSetUp() throws {
        try XCTSkipUnless(isPhone, "phones only")
        launch()
        open("scenes")
        reachInScenes("studio-layout-gallery-4").tap(); settle()
        XCTAssertFalse(app.staticTexts["studio-message"].waitForExistence(timeout: 2), "four across is taken without a refusal")
        for slot in ["cam1", "cam2", "cam3", "cam4"] { hittable(reachInScenes("studio-pane-source-" + slot), "the source of \(slot)") }
        XCTAssertFalse(element("studio-layout-swap").exists, "four across has no swap")
        reachInScenes("studio-frame-pane-cam3").tap()
        reachInScenes("studio-frame-zoom").adjust(toNormalizedSliderPosition: 0.4); settle()
        XCTAssertFalse(app.staticTexts["studio-message"].exists, "framing a picture is not refused")
        shot("layout-four-across")
        closeOpenPanel()
    }

    // MARK: iPad

    /// The iPad keeps its floating panel: Slides open, on its side, as before.
    func testIPadSlidesUnchanged() throws {
        try XCTSkipUnless(UIDevice.current.userInterfaceIdiom == .pad, "iPad only")
        launch()
        XCUIDevice.shared.orientation = .landscapeLeft
        settle(1.5)
        open("slides")
        XCTAssertFalse(app.buttons["studio-panel-grabber"].exists, "no grabber on the iPad")
        shot("landscape-slides")
    }
}
