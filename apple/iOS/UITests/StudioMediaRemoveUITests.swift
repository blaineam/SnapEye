import XCTest

/// Removing a video from a Studio project (the Media panel's Remove video button). A generated clip is imported at launch
/// (`-SNAPEYE_TEST_CLIP`; the system pickers cannot be driven), then removed through the confirmation, kept when the person
/// cancels, and refused in words while it is on air. Every wait is on a value (an element's presence or label), never a delay.
extension SnapEyeUITests {
    private func launchWithTestClip() -> String {
        app.terminate()
        app = XCUIApplication()
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TEST_CLIP"]
        app.launch()
        openTab("Studio")
        openPanel("media")
        let toggle = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-clip-toggle-'")).firstMatch
        XCTAssertTrue(toggle.waitForExistence(timeout: 60), "the imported clip appears with its controls")
        return String(toggle.identifier.dropFirst("studio-clip-toggle-".count))
    }

    private func waitUntil(_ predicate: String, _ element: XCUIElement, timeout: TimeInterval = 30) -> Bool {
        XCTWaiter().wait(for: [expectation(for: NSPredicate(format: predicate), evaluatedWith: element)], timeout: timeout) == .completed
    }

    /// The clip's Remove video button, brought into reach in the panel.
    private func removeButton(_ id: String) -> XCUIElement {
        let b = app.buttons["studio-clip-remove-" + id]
        XCTAssertTrue(b.waitForExistence(timeout: 20), "the clip's Remove video button")
        scrollPanel(to: b, listWith: "studio-clip-toggle-" + id)
        return b
    }

    /// SwiftUI gives a confirmation button's identifier to the button and to the button inside it (the tree shows two nested buttons
    /// with the same id), so the query takes the outer one.
    private var removeConfirm: XCUIElement { app.buttons.matching(identifier: "studio-media-remove-confirm").firstMatch }

    /// Says no to the question the way the system offers it: an action sheet has a Cancel button; a popover (what iOS draws for a
    /// dialog on a card, on iPhone and iPad alike: the tree shows a Popover with only Remove) has none and is dismissed by a tap outside.
    private func declineRemoval() {
        let cancel = app.buttons["studio-media-remove-cancel"]
        if cancel.exists { cancel.tap(); return }
        let outside = app.otherElements["PopoverDismissRegion"]
        XCTAssertTrue(outside.exists, "the question can be declined: a Cancel, or a tap outside its popover")
        // A point of the dismiss region that the popover does not cover (the popover sits near the Remove button, which can be
        // anywhere in the panel, so the point is chosen from where the popover is, not fixed).
        let region = outside.frame, pop = app.popovers.firstMatch.frame
        // Points well inside the screen: the top strip of an iPhone is the status bar and Dynamic Island (a tap at the top centre
        // does not reach the app's dismiss region) and the bottom strip is the home indicator, so the edges are not tried first.
        let candidates: [CGPoint] = [CGPoint(x: 0.5, y: 0.12), CGPoint(x: 0.5, y: 0.86), CGPoint(x: 0.1, y: 0.5), CGPoint(x: 0.9, y: 0.5),
                                     CGPoint(x: 0.1, y: 0.12), CGPoint(x: 0.9, y: 0.12), CGPoint(x: 0.1, y: 0.86), CGPoint(x: 0.9, y: 0.86)]
        let free = candidates.first { c in
            !pop.insetBy(dx: -8, dy: -8).contains(CGPoint(x: region.minX + c.x * region.width, y: region.minY + c.y * region.height))
        } ?? candidates[0]
        outside.coordinate(withNormalizedOffset: CGVector(dx: free.x, dy: free.y)).tap()
    }

    func testRemovingAVideoAsksFirstAndTakesItOut() {
        let id = launchWithTestClip()
        let toggle = app.buttons["studio-clip-toggle-" + id]
        // Cancel keeps it.
        removeButton(id).tap()
        let confirm = removeConfirm
        XCTAssertTrue(confirm.waitForExistence(timeout: 10), "the person is asked before a video is removed")
        declineRemoval()
        XCTAssertTrue(waitUntil("exists == false", confirm), "the question goes away")
        XCTAssertTrue(toggle.exists, "Cancel keeps the video")
        // Remove takes it out: its card and its scene tile go, and the panel says there is nothing here yet.
        removeButton(id).tap()
        XCTAssertTrue(confirm.waitForExistence(timeout: 10))
        confirm.tap()
        XCTAssertTrue(waitUntil("exists == false", app.buttons["studio-clip-remove-" + id]), "the video's card is gone")
        XCTAssertTrue(waitUntil("exists == false", toggle), "its controls are gone")
        XCTAssertFalse(app.staticTexts["studio-message"].exists, "nothing went wrong")
        XCTAssertTrue(app.buttons["studio-media-files"].exists, "the import buttons are still there for the next video")
        closePanel()
        let tile = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND label CONTAINS 'Test clip'")).firstMatch
        XCTAssertTrue(waitUntil("exists == false", tile), "its tile is gone from the strip")
        XCTAssertTrue(app.descendants(matching: .any)["studio-root"].exists, "Studio carries on")
    }

    func testAVideoOnAirIsKeptAndSaysWhy() {
        let id = launchWithTestClip()
        let state = app.staticTexts["studio-clip-state-" + id]
        XCTAssertTrue(waitUntil("exists == true AND label == 'Ready'", state, timeout: 120), "the clip is ready")
        closePanel()
        let strip = NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND NOT identifier BEGINSWITH 'studio-strip-add'")
        let tiles = app.buttons.matching(strip)
        let clipTile = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND label CONTAINS 'Test clip'")).firstMatch
        XCTAssertTrue(clipTile.waitForExistence(timeout: 10)); clipTile.tap()
        openPanel("media")
        XCTAssertTrue(waitUntil("exists == true AND label == 'Playing'", state, timeout: 60), "taking its scene plays it")
        // On air: refused in words, no question, nothing removed.
        removeButton(id).tap()
        let message = app.staticTexts["studio-message"]
        XCTAssertTrue(message.waitForExistence(timeout: 10), "the reason is said")
        XCTAssertTrue(message.label.contains("on air"), message.label)
        XCTAssertFalse(removeConfirm.exists, "a video on air is not even offered for removal")
        XCTAssertTrue(app.buttons["studio-clip-toggle-" + id].exists, "it is still there")
        // Take two other scenes, so the clip's scene is neither on air nor picked next, and it has stopped.
        closePanel()
        var others: [XCUIElement] = []
        for t in tiles.allElementsBoundByIndex where !t.label.contains("Test clip") { others.append(t) }
        XCTAssertGreaterThanOrEqual(others.count, 2, "two other scenes to take")
        for t in others.prefix(2) { t.tap() }
        openPanel("media")
        XCTAssertTrue(waitUntil("exists == true AND label == 'Ready'", state, timeout: 60), "off air the clip is stopped")
        removeButton(id).tap()
        let confirm = removeConfirm
        XCTAssertTrue(confirm.waitForExistence(timeout: 10), "off air it can be removed, after asking")
        confirm.tap()
        XCTAssertTrue(waitUntil("exists == false", app.buttons["studio-clip-toggle-" + id]), "the video is gone")
    }
}
