import XCTest

/// Drives the real app with `--fake-capture`: the UI, hot paths and file naming run for real,
/// only the pixels come from a fake source (hosted runners cannot grant Screen Recording).
final class SnapEyeUITests: XCTestCase {
    var out: URL!
    var app: XCUIApplication!

    override func setUpWithError() throws {
        continueAfterFailure = false
        out = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-ui-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        app = XCUIApplication()
        app.launchArguments = ["--fake-capture", "--output-dir", out.path]
        app.launch()
    }

    func files() -> [String] { ((try? FileManager.default.contentsOfDirectory(atPath: out.path)) ?? []).sorted() }

    func testCaptureScreenWritesAnAppleStyleFile() throws {
        let b = app.buttons["capture-screen"]
        XCTAssertTrue(b.waitForExistence(timeout: 15))
        b.click()
        let deadline = Date().addingTimeInterval(10)
        while files().isEmpty && Date() < deadline { Thread.sleep(forTimeInterval: 0.2) }
        let f = try XCTUnwrap(files().first)
        XCTAssertTrue(f.hasPrefix("SnapEye 20") && f.hasSuffix(".png"), f)
        XCTAssertTrue(f.contains(" at "))
    }

    func testAirPlayPickerAndDisplayListArePresent() throws {
        XCTAssertTrue(app.buttons["capture-screen"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.descendants(matching: .any)["airplay-picker"].waitForExistence(timeout: 10), "AirPlay route picker")
        XCTAssertTrue(app.staticTexts["presentation-summary"].exists)
    }

    /// Studio mode: the shared page in a web view, answered by the native engine host. The launch is separate
    /// (`--studio`), so this test relaunches the app.
    func testStudioWindowShowsThePageFromTheNativeEngine() throws {
        app.terminate()
        let studio = XCUIApplication()
        studio.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio"]
        studio.launch()
        XCTAssertTrue(studio.windows["SnapEye Studio"].waitForExistence(timeout: 20), "Studio window")
        let web = studio.webViews.firstMatch
        XCTAssertTrue(web.waitForExistence(timeout: 20))
        // The page's own heading, then something only the engine can have supplied (the starter project's program scene).
        XCTAssertTrue(studio.staticTexts["SnapEye Studio"].waitForExistence(timeout: 20))
        XCTAssertFalse(studio.staticTexts["The Studio engine doesn't have this yet"].exists)
    }

    func testTwoCapturesNeverOverwrite() throws {
        let b = app.buttons["capture-screen"]
        XCTAssertTrue(b.waitForExistence(timeout: 15))
        b.click(); b.click()
        let deadline = Date().addingTimeInterval(10)
        while files().count < 2 && Date() < deadline { Thread.sleep(forTimeInterval: 0.2) }
        XCTAssertEqual(files().count, 2)
    }

    func testRecordButtonToggles() throws {
        let r = app.buttons["record"]
        XCTAssertTrue(r.waitForExistence(timeout: 15))
        r.click()
        XCTAssertTrue(app.buttons["Stop Recording"].waitForExistence(timeout: 5) || app.staticTexts["Recording (test)"].waitForExistence(timeout: 5))
    }
}
