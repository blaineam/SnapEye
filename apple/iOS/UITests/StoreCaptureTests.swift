import XCTest

/// Real full-screen captures for the store listings (demo data only). Skipped unless `SNAPEYE_STORE_SHOTS` names a folder:
///   apple/scripts/store-captures.sh   (boots one simulator per size, sets a clean status bar, runs this, shuts it down)
final class StoreCaptureTests: XCTestCase {
    var app: XCUIApplication!
    var dir: URL!
    var device: String { UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone" }

    override func setUpWithError() throws {
        let path = (ProcessInfo.processInfo.environment["SNAPEYE_STORE_SHOTS"] ?? "").trimmingCharacters(in: .whitespaces)
        try XCTSkipIf(path.isEmpty, "not capturing store shots (SNAPEYE_STORE_SHOTS is not set)")
        dir = URL(fileURLWithPath: path); try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_DEMO"]
        app.launch()
    }

    func shot(_ name: String) throws {
        Thread.sleep(forTimeInterval: 1.0)
        try XCUIScreen.main.screenshot().pngRepresentation.write(to: dir.appendingPathComponent("\(device)-\(name).png"))
    }

    func offerCode() throws -> String {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { url.deleteLastPathComponent() }
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url.appendingPathComponent("web-tests/fixtures/codes.json"))) as! [String: Any]
        return ((json["cases"] as! [[String: Any]]).first { ($0["name"] as! String) == "js-offer-compressed" }!["code"]) as! String
    }

    func startPhoneCamera() throws {
        let field = app.textFields["camera-input"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.tap(); field.typeText("https://blaineam.github.io/SnapEye/app/camera/#o=" + (try offerCode()))
        app.buttons["start-camera"].tap()
        XCTAssertTrue(app.staticTexts["answer-code"].waitForExistence(timeout: 10))
    }

    func testPhoneCameraPairingAndRunning() throws {
        try startPhoneCamera()
        try shot("phone-camera-running")
        // The pairing card (answer code and QR) is below the picture.
        let code = app.staticTexts["answer-code"]
        for _ in 0..<4 where !code.isHittable { app.swipeUp() }
        try shot("phone-camera-pairing")
    }

    func testRemoteControl() throws {
        app.buttons.matching(NSPredicate(format: "label == 'Remote'")).firstMatch.tap()
        // A pairing from an earlier run is kept in the keychain: start from the unpaired screen.
        let unpair = app.buttons["unpair"]
        if unpair.waitForExistence(timeout: 3) { unpair.tap() }
        let field = app.textFields["remote-link"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.tap(); field.typeText("http://192.168.1.5:7878/?t=uitest")
        app.buttons["pair"].tap()
        XCTAssertTrue(app.buttons["btn-record"].waitForExistence(timeout: 10))
        try shot("remote-control")
    }

    func testStudioWithACamera() throws {
        app.buttons.matching(NSPredicate(format: "label == 'Studio'")).firstMatch.tap()
        app.buttons["studio-rail-scenes"].tap()
        let cam = app.switches["studio-camera-cam-test"]
        XCTAssertTrue(cam.waitForExistence(timeout: 15))
        cam.tap()
        let close = app.buttons.matching(NSPredicate(format: "identifier == 'studio-panel-close' OR label == 'Close panel' OR label == 'Done'")).firstMatch
        if close.exists { close.tap() }
        let scene = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-' AND label CONTAINS 'camera'")).firstMatch
        XCTAssertTrue(scene.waitForExistence(timeout: 15))
        scene.tap()
        try shot("studio")
    }

    func testSettings() throws {
        app.buttons["open-settings"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["settings-version"].waitForExistence(timeout: 10))
        try shot("settings")
    }
}
