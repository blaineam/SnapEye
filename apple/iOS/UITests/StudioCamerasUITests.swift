import XCTest

/// Several Studio cameras at once. The simulator has no camera, so `-SNAPEYE_TEST_CAMERA_SETS` gives the Studio three generated
/// cameras that go through the same rig and director as device cameras, with a device rule: the first runs with the second
/// or with the third, never the second with the third. What this proves on a simulator: a camera the device cannot run beside the others says so in words, under its
/// switch and on its scene's tile, the two that can run keep their scenes, and the waiting one starts by itself when one of
/// the others is switched off. (That real cameras all keep delivering is proved by the director's unit tests and, on hardware,
/// only on a device.)
final class StudioCamerasUITests: XCTestCase {
    var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        executionTimeAllowance = 600
        app = XCUIApplication()
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_TEST_CAMERA_SETS"]
        app.launch()
    }

    override func record(_ issue: XCTIssue) {
        let note = XCTAttachment(string: app.debugDescription); note.name = "element tree"; note.lifetime = .keepAlways
        add(note)
        print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(app.debugDescription)")
        super.record(issue)
    }

    func openStudio() {
        let tab = app.buttons.matching(NSPredicate(format: "label == 'Studio'")).firstMatch
        XCTAssertTrue(tab.waitForExistence(timeout: 20), "the Studio tab")
        for _ in 0..<3 where !tab.isSelected {
            tab.tap()
            _ = XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "isSelected == true"), evaluatedWith: tab)], timeout: 4)
        }
    }

    func openScenesPanel() {
        let rail = app.buttons["studio-rail-scenes"]
        XCTAssertTrue(rail.waitForExistence(timeout: 20), "the Scenes rail button")
        rail.tap()
    }

    func closePanel() {
        let close = app.buttons.matching(NSPredicate(format: "identifier == 'studio-panel-close' OR label == 'Close panel' OR (label == 'Done' AND NOT identifier BEGINSWITH 'studio-')")).firstMatch
        if close.waitForExistence(timeout: 3) { close.tap() }
    }

    /// Brings an element of the panel into reach by scrolling the panel.
    func reach(_ e: XCUIElement) {
        XCTAssertTrue(e.waitForExistence(timeout: 30), "\(e) exists")
        for _ in 0..<10 where !e.isHittable { app.scrollViews.containing(.switch, identifier: "studio-camera-cam-test").firstMatch.swipeUp(velocity: .slow) }
    }

    /// Switches a camera on or off, pressing the switch itself (a tap on the label does not flip it), until its value says so.
    func set(_ id: String, on: Bool) {
        let s = app.switches["studio-camera-" + id]
        reach(s)
        let want = on ? "1" : "0"
        for offset in [0.93, 0.85, 0.5] where (s.value as? String) != want {
            s.coordinate(withNormalizedOffset: CGVector(dx: offset, dy: 0.5)).tap()
            _ = XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "value == %@", want), evaluatedWith: s)], timeout: 6)
        }
        XCTAssertEqual(s.value as? String, want, "\(id) is \(on ? "on" : "off")")
    }

    func note(_ id: String) -> XCUIElement { app.descendants(matching: .any)["studio-camera-note-" + id] }

    func testACameraTheDeviceCannotRunWithTheOthersSaysSoAndStartsWhenItCan() {
        openStudio()
        openScenesPanel()
        set("cam-test", on: true)
        set("cam-test-2", on: true)
        set("cam-test-3", on: true)
        let waiting = note("cam-test-3")
        XCTAssertTrue(waiting.waitForExistence(timeout: 20), "the third camera says why it gives no picture")
        XCTAssertTrue(waiting.label.contains("cannot run at the same time as the others"), waiting.label)
        XCTAssertFalse(note("cam-test").exists, "the first camera is live")
        XCTAssertFalse(note("cam-test-2").exists, "the second camera is live")
        closePanel()

        // Three scenes; the waiting one carries the words on its tile, the live ones do not.
        for id in ["cam-test", "cam-test-2", "cam-test-3"] {
            XCTAssertTrue(app.buttons["studio-strip-" + id].waitForExistence(timeout: 30), "the scene of \(id)")
        }
        XCTAssertTrue((app.buttons["studio-strip-cam-test-3"].value as? String ?? "").contains("cannot run at the same time"))
        XCTAssertFalse((app.buttons["studio-strip-cam-test"].value as? String ?? "").contains("cannot run"))

        // Switching off the camera in its way makes room: the waiting one starts by itself beside the first.
        openScenesPanel()
        set("cam-test-2", on: false)
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: note("cam-test-3"))
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 20), .completed, "the third camera started when there was room")
        XCTAssertFalse(note("cam-test").exists)
    }
}
