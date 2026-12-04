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

    /// Studio mode: the native SwiftUI Studio (SnapEyeKit.StudioView) over the engine host. The launch is separate
    /// (`--studio`), so this test relaunches the app.
    func testStudioWindowIsNativeAndTheEngineAnswers() throws {
        app.terminate()
        let studio = XCUIApplication()
        studio.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio"]
        studio.launch()
        XCTAssertTrue(studio.windows["SnapEye Studio"].waitForExistence(timeout: 20), "Studio window")
        XCTAssertEqual(studio.webViews.count, 0, "Studio is native, never a web view")
        // The new layout: a rail of panels on the right; the Mac's own outputs are in Destinations.
        XCTAssertTrue(studio.descendants(matching: .any)["studio-go-live"].waitForExistence(timeout: 20), "the Go Live button")
        let rail = studio.descendants(matching: .any)["studio-rail-destinations"]
        XCTAssertTrue(rail.waitForExistence(timeout: 20), "the rail")
        rail.click()
        XCTAssertTrue(studio.descendants(matching: .any)["studio-vcam-toggle"].waitForExistence(timeout: 20), "Mac output controls")
        XCTAssertTrue(studio.descendants(matching: .any)["studio-mic-toggle"].exists)
        // Something only the engine can have supplied: the starter project's scenes, with the shared view's ids.
        let scene = studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-'")).firstMatch
        XCTAssertTrue(scene.waitForExistence(timeout: 20), "a scene tile in the strip from the engine's state")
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
