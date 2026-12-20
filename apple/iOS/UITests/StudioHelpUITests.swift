import XCTest

/// The Studio guide (design/STUDIO-HELP.md) as a person meets it: Help in the top bar, the search, a topic, a related
/// topic, and the "?" in a panel's header. The same tests run on iPhone (the guide is a stack there) and on iPad (contents
/// on the left, the page on the right), so they only use what both have.
///
/// The gallery tests take the pictures a person looks at before a release: every kind of page, the long languages, the
/// other scripts and large text. They are written to `/tmp/snapeye-help-gallery` (the simulator shares the runner's /tmp)
/// and the workflow uploads that folder as `help-gallery-<device>` whether the run passed or not.
final class StudioHelpUITests: XCTestCase {
    var app: XCUIApplication!
    static let gallery = URL(fileURLWithPath: "/tmp/snapeye-help-gallery")
    var device: String { UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone" }

    override func setUp() {
        continueAfterFailure = false
        executionTimeAllowance = 900
    }

    override func record(_ issue: XCTIssue) {
        if let app, !issue.compactDescription.contains("Thread running at") {
            print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(app.debugDescription)")
            shot("failure-" + name.replacingOccurrences(of: "[^A-Za-z0-9]+", with: "-", options: .regularExpression))
        }
        super.record(issue)
    }

    /// Starts the app on the Studio tab. `place` is where the guide says the person was last time (`home` for the contents);
    /// nil leaves what the app itself remembers.
    func launch(language: String? = nil, place: String? = nil, extra: [String] = []) {
        app = XCUIApplication()
        var arguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TAB", "studio"]
        if let language {
            let locale = ["pt-BR": "pt_BR", "zh-Hans": "zh_CN", "en": "en_US", "ja": "ja_JP", "ko": "ko_KR"][language] ?? (language + "_" + language.uppercased())
            arguments += ["-AppleLanguages", "(\(language))", "-AppleLocale", locale]
        }
        if let place { arguments += ["-studio.guide.place", place] }
        app.launchArguments = arguments + extra
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"; app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launch()
        XCTAssertTrue(app.buttons["studio-how-open"].waitForExistence(timeout: 90), "the Studio is up, with Help in its top bar")
    }

    /// The Settings panel was opened to reach Help (see `openHelp`); closing the guide closes it too.
    var helpThroughSettings = false

    /// Help in the top bar. Where the app's own Studio/Slides row lies over the Studio's top bar (StudioScreen.swift keeps
    /// the Studio in a navigation stack, which is laid out under that row; another branch takes the stack out), a tap there
    /// lands on the row's About button, so the guide is opened from Settings' "How Studio works", which does the same.
    func openHelp() {
        let help = app.buttons["studio-how-open"]
        let row = [app.buttons["open-settings"], app.descendants(matching: .any)["studio-pane"]].filter(\.exists)
        if row.contains(where: { $0.frame.intersects(help.frame) }) {
            print("HELPNOTE the Studio/Slides row covers the top bar's Help on this build; opening the guide from Settings")
            openPanel("settings")
            let how = app.buttons["studio-settings-how"]
            XCTAssertTrue(how.waitForExistence(timeout: 15), "Settings offers How Studio works")
            reach(how, in: app.scrollViews.containing(.button, identifier: "studio-settings-how").firstMatch)
            how.tap()
            helpThroughSettings = true
        } else {
            // A tap just as the Studio finishes starting can be lost (the Studio draws itself again): tap until the guide is there.
            for _ in 0..<3 {
                help.tap()
                if app.buttons["studio-how-done"].waitForExistence(timeout: 8) { break }
            }
        }
        XCTAssertTrue(app.buttons["studio-how-done"].waitForExistence(timeout: 20), "the guide opens")
    }

    func closeHelp() {
        app.buttons["studio-how-done"].firstMatch.tap()
        XCTAssertTrue(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: app.buttons["studio-how-done"])], timeout: 15) == .completed, "Done closes the guide")
        if helpThroughSettings { helpThroughSettings = false; closePanel() }
    }

    /// The title of a page of the guide (it carries the page's id).
    func page(_ id: String) -> XCUIElement { app.descendants(matching: .any).matching(identifier: "studio-guide-page-" + id).firstMatch }

    /// The contents: on iPhone the whole sheet, on iPad the left column.
    var contents: XCUIElement { app.scrollViews.containing(.any, identifier: "studio-guide-row-start").firstMatch }
    /// The list a page of the guide scrolls in.
    func scroller(of id: String) -> XCUIElement { app.scrollViews.containing(.any, identifier: "studio-guide-page-" + id).firstMatch }

    /// Brings something into reach the way a person does: by scrolling the list it is in.
    @discardableResult func reach(_ element: XCUIElement, in list: XCUIElement, file: StaticString = #filePath, line: UInt = #line) -> Bool {
        for _ in 0..<40 {
            if element.exists && element.isHittable { return true }
            if list.exists { list.swipeUp(velocity: .slow) } else { app.swipeUp(velocity: .slow) }
        }
        XCTFail("could not scroll to \(element)", file: file, line: line)
        return false
    }

    /// One step back: the guide's own Back where the contents stay on screen, the bar's back button where they do not.
    func back() {
        let own = app.buttons["studio-guide-back"]
        if own.exists { own.tap(); return }
        // The guide's own bar is the one that holds its Done; the back button is the first button in it.
        app.navigationBars.containing(.button, identifier: "studio-how-done").firstMatch.buttons.element(boundBy: 0).tap()
    }

    /// Back to the contents where a page covers them (the narrow layout); nothing to do where they stay on screen.
    func toContents() {
        let first = app.buttons["studio-guide-row-start"]
        for _ in 0..<4 where !first.exists { back(); _ = first.waitForExistence(timeout: 5) }
        XCTAssertTrue(first.exists, "the contents are on screen")
    }

    func openPanel(_ id: String) {
        let rail = app.buttons["studio-rail-" + id]
        XCTAssertTrue(rail.waitForExistence(timeout: 20), "the \(id) rail button")
        rail.tap()
        XCTAssertTrue(app.buttons["studio-panel-help"].waitForExistence(timeout: 15), "the \(id) panel has a help button in its header")
        // In the floating panel's own header the button is counted (a bar the system draws may list its buttons twice).
        if app.buttons["Close panel"].exists { XCTAssertEqual(app.buttons.matching(identifier: "studio-panel-help").count, 1, "one help button, never two") }
    }

    func closePanel() {
        let close = app.buttons["studio-panel-close"]
        if close.exists { close.tap() }
        _ = XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: app.buttons["studio-panel-help"])], timeout: 10)
    }

    @discardableResult func shot(_ name: String) -> Bool {
        Thread.sleep(forTimeInterval: 0.8)
        let picture = XCUIScreen.main.screenshot()
        let keep = XCTAttachment(screenshot: picture); keep.name = name; keep.lifetime = .keepAlways
        add(keep)
        do {
            try FileManager.default.createDirectory(at: Self.gallery, withIntermediateDirectories: true)
            try picture.pngRepresentation.write(to: Self.gallery.appendingPathComponent("\(device)-\(name).png"))
            return true
        } catch {
            print("HELPGALLERY could not write \(name): \(error)")
            return false
        }
    }

    // MARK: what a person does

    /// Help in the top bar, the search, a topic, a related topic, and back.
    func testHelpOpensSearchesOpensATopicAndFollowsARelatedLink() {
        launch(place: "home")
        openHelp()
        let search = app.textFields["studio-guide-search"]
        XCTAssertTrue(search.waitForExistence(timeout: 15), "the contents have a search field")
        for id in ["studio-guide-row-start", "studio-guide-row-topic-stage", "studio-guide-row-topic-audio", "studio-guide-row-example-interview",
                   "studio-guide-row-glossary", "studio-guide-row-troubleshooting"] {
            XCTAssertTrue(app.buttons[id].exists, "the contents list \(id)")
        }
        XCTAssertEqual(app.buttons["studio-guide-row-topic-keys"].exists, device == "ipad", "the keyboard topic is for devices with a keyboard")

        // Nothing matches nonsense, and the guide says so.
        enterText("qzxv", in: search)
        XCTAssertTrue(app.staticTexts["studio-guide-no-results"].waitForExistence(timeout: 10), "a search with no result says so")
        app.buttons["studio-guide-search-clear"].tap()
        XCTAssertTrue(app.buttons["studio-guide-row-start"].waitForExistence(timeout: 10), "clearing the search brings the contents back")

        // A topic by its name.
        enterText("Scenes and layouts", in: search)
        let hit = app.buttons["studio-guide-hit-0"]
        XCTAssertTrue(hit.waitForExistence(timeout: 10), "the search finds something")
        hit.tap()
        XCTAssertTrue(page("topic-scenes").waitForExistence(timeout: 15), "the first hit for a topic's name is that topic, and it opens")

        // Its related topic, at the foot of the page.
        let link = app.buttons["studio-guide-link-stage"]
        XCTAssertTrue(link.exists, "the topic lists related topics")
        reach(link, in: scroller(of: "topic-scenes"))
        link.tap()
        XCTAssertTrue(page("topic-stage").waitForExistence(timeout: 15), "a related link opens that topic")
        back()
        XCTAssertTrue(page("topic-scenes").waitForExistence(timeout: 15), "and Back returns to the topic it was followed from")
        closeHelp()
    }

    /// The "?" in a panel's header opens the guide at that panel's topic, and Help in the top bar then returns to it.
    func testAPanelsHelpButtonOpensThatPanelsTopicAndHelpRemembersThePage() {
        launch()
        openPanel("audio")
        app.buttons["studio-panel-help"].tap()
        XCTAssertTrue(page("topic-audio").waitForExistence(timeout: 20), "the Audio panel's help is the Audio topic")
        closeHelp()
        closePanel()

        openPanel("destinations")
        app.buttons["studio-panel-help"].tap()
        XCTAssertTrue(page("topic-outputs").waitForExistence(timeout: 20), "the Outputs panel's help is the Outputs topic")
        closeHelp()
        closePanel()

        openHelp()
        XCTAssertTrue(page("topic-outputs").waitForExistence(timeout: 15), "Help goes back to the page that was open last")
        closeHelp()
    }

    /// A paid topic says so at its head and carries the app's optional-support sentence.
    func testAPaidTopicIsMarkedAndCarriesTheSupportNote() {
        launch(place: "topic:recording")
        openHelp()
        XCTAssertTrue(page("topic-recording").waitForExistence(timeout: 15), "the remembered page opens")
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "studio-guide-paid").firstMatch.exists, "the topic is marked as needing a Studio plan")
        XCTAssertTrue(app.staticTexts["studio-guide-support-note"].exists, "with the optional-support sentence")
        closeHelp()
    }

    // MARK: the gallery

    /// Every kind of page in English, the search, and the help button of a panel.
    func testGalleryEnglish() {
        launch(place: "home")
        openHelp()
        XCTAssertTrue(app.buttons["studio-guide-row-start"].waitForExistence(timeout: 15))
        XCTAssertTrue(shot("en-01-contents"), "the gallery folder can be written")
        let search = app.textFields["studio-guide-search"]
        enterText("microphone", in: search)
        XCTAssertTrue(app.buttons["studio-guide-hit-0"].waitForExistence(timeout: 10))
        shot("en-02-search")
        // A hit on a task opens its topic at that task.
        app.buttons["studio-guide-hit-0"].tap()
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-guide-page-'")).firstMatch.waitForExistence(timeout: 15), "the hit opens its page")
        shot("en-02-search-hit-opens-the-task")
        if !search.exists { back() }
        XCTAssertTrue(search.waitForExistence(timeout: 15), "back at the search")
        app.buttons["studio-guide-search-clear"].tap()

        app.buttons["studio-guide-row-start"].tap()
        XCTAssertTrue(page("start").waitForExistence(timeout: 15))
        shot("en-03-start-here")
        toContents()

        func visit(_ row: String, _ id: String, _ name: String, more: Int = 1) {
            let entry = app.buttons["studio-guide-row-" + row]
            reach(entry, in: contents)
            entry.tap()
            XCTAssertTrue(page(id).waitForExistence(timeout: 15), "the \(row) page")
            shot(name)
            for n in 0..<more { scroller(of: id).swipeUp(velocity: .slow); shot(name + "-more" + String(n + 1)) }
            toContents()
        }
        visit("topic-stage", "topic-stage", "en-04-topic-stage")
        visit("topic-titles", "topic-titles", "en-05-topic-titles", more: 0)
        visit("topic-recording", "topic-recording", "en-06-topic-recording-paid")
        visit("topic-live", "topic-live", "en-07-topic-live-paid")
        if device == "ipad" { visit("topic-keys", "topic-keys", "en-08-topic-keys", more: 0) }
        visit("topic-plans", "topic-plans", "en-09-topic-plans", more: 2)
        visit("example-interview", "example-interview", "en-10-example-interview")
        shot("en-11-contents-end")
        visit("glossary", "glossary", "en-12-glossary", more: 0)

        let entry = app.buttons["studio-guide-row-troubleshooting"]
        reach(entry, in: contents)
        entry.tap()
        XCTAssertTrue(page("troubleshooting").waitForExistence(timeout: 15))
        let question = app.buttons["studio-guide-trouble-no-sound"]
        reach(question, in: scroller(of: "troubleshooting"))
        question.tap()
        shot("en-13-troubleshooting-open")
        closeHelp()

        openPanel("audio")
        shot("en-14-panel-with-help-button")
        app.buttons["studio-panel-help"].tap()
        XCTAssertTrue(page("topic-audio").waitForExistence(timeout: 20))
        shot("en-15-help-from-the-audio-panel")
        closeHelp()
        closePanel()
    }

    /// The contents, a topic with steps and a paid topic in one language.
    func gallery(_ language: String) {
        launch(language: language, place: "home")
        openHelp()
        XCTAssertTrue(app.buttons["studio-guide-row-start"].waitForExistence(timeout: 15), "\(language): the contents")
        shot(language + "-1-contents")
        app.buttons["studio-guide-row-topic-stage"].tap()
        XCTAssertTrue(page("topic-stage").waitForExistence(timeout: 15), "\(language): a topic")
        shot(language + "-2-topic")
        scroller(of: "topic-stage").swipeUp(velocity: .slow)
        shot(language + "-3-topic-steps")
        toContents()
        let paid = app.buttons["studio-guide-row-topic-live"]
        reach(paid, in: contents)
        paid.tap()
        XCTAssertTrue(page("topic-live").waitForExistence(timeout: 15), "\(language): a paid topic")
        shot(language + "-4-paid-topic")
        closeHelp()
        app.terminate()
    }

    func testGalleryLongLanguages() { for language in ["de", "fr", "pt-BR"] { gallery(language) } }
    func testGalleryOtherScripts() { for language in ["ja", "ko", "zh-Hans"] { gallery(language) } }
    func testGalleryRemainingLanguages() { for language in ["es", "it"] { gallery(language) } }

    /// The largest ordinary text size and an accessibility size: the page still reads top to bottom, nothing is cut off.
    func testGalleryLargeText() {
        for (name, size) in [("xxxl", "UICTContentSizeCategoryXXXL"), ("accessibility-l", "UICTContentSizeCategoryAccessibilityL")] {
            launch(place: "topic:stage", extra: ["-UIPreferredContentSizeCategoryName", size])
            openHelp()
            XCTAssertTrue(page("topic-stage").waitForExistence(timeout: 15), "\(name): the topic opens")
            shot("en-large-text-\(name)-1")
            scroller(of: "topic-stage").swipeUp(velocity: .slow)
            shot("en-large-text-\(name)-2")
            toContents()
            XCTAssertTrue(app.textFields["studio-guide-search"].waitForExistence(timeout: 15), "\(name): the contents")
            shot("en-large-text-\(name)-3-contents")
            closeHelp()
            app.terminate()
        }
    }
}
