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
        enterText("https://blaineam.github.io/SnapEye/app/camera/#o=" + (try offerCode()), in: field)
        app.buttons["start-camera"].tap()
        XCTAssertTrue(app.staticTexts["answer-code"].waitForExistence(timeout: 10))
    }

    /// App Review pictures for the in-app products: the paywall over the sample Studio with the store configuration's own plans
    /// (`-SNAPEYE_STORE_PRODUCTS`), one picture per plan with that plan selected. Files: <out>/iap/studio.<plan>.png, suite.<plan>.png and ultimate.<plan>.png.
    func testIapReviewShots() throws {
        guard UIDevice.current.userInterfaceIdiom == .phone else { throw XCTSkip("phone only") }
        app.terminate()
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_CRISP", "-SNAPEYE_DEMO_STUDIO", "-SNAPEYE_TAB", "studio",
                               "-SNAPEYE_STUDIO_PLAN", "free", "-SNAPEYE_STORE_PRODUCTS"]
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"
        app.launch()
        let record = app.buttons["studio-record"]
        XCTAssertTrue(record.waitForExistence(timeout: 60))
        Thread.sleep(forTimeInterval: 4)
        record.tap()
        XCTAssertTrue(app.staticTexts["SuiteShowcaseMessage"].waitForExistence(timeout: 30))
        func offer(_ id: String) -> XCUIElement { app.buttons["SuiteOffer.com.blainemiller.snapeye." + id] }
        XCTAssertTrue(offer("studio.yearly").waitForExistence(timeout: 30), "the store's plans loaded")
        XCTAssertTrue(offer("studio.yearly").label.contains("7 days free"), "the trial is shown on the yearly plan")
        XCTAssertEqual(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'SuiteOffer.' AND label CONTAINS '7 days free'")).count, 1, "and only there")
        let folder = dir.appendingPathComponent("iap"); try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        func take(_ name: String) throws {
            Thread.sleep(forTimeInterval: 1.0)
            try XCUIScreen.main.screenshot().pngRepresentation.write(to: folder.appendingPathComponent(name + ".png"))
        }
        for plan in ["lifetime", "monthly", "yearly"] {
            offer("studio." + plan).tap()
            try take("studio." + plan)
        }
        for tier in ["suite", "ultimate"] {
            let card = app.buttons["SuiteBundle." + tier]
            for _ in 0..<8 where !card.isHittable { app.swipeUp() }
            card.tap()
            for period in ["monthly", "yearly"] {
                XCTAssertTrue(offer("suite.\(tier).\(period)").waitForExistence(timeout: 10))
                offer("suite.\(tier).\(period)").tap()
                try take("\(tier).\(period)")
            }
            app.buttons["SuiteShowcaseBack"].tap()
        }
    }

    /// The camera screen waiting for the computer (the code to send back floats over the picture), then streaming once the
    /// pretend computer connects (the code panel has gone).
    func testPhoneCameraPairingAndRunning() throws {
        app.terminate()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_DEMO", "-SNAPEYE_CAMERA_CONNECT_AFTER", "6"]
        app.launch()
        try startPhoneCamera()
        try shot("phone-camera-pairing")
        let streaming = NSPredicate(format: "label BEGINSWITH 'Streaming'")
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: streaming, evaluatedWith: app.descendants(matching: .any)["status"])], timeout: 20), .completed)
        try shot("phone-camera-running")
    }

    func testRemoteControl() throws {
        app.buttons["mode-remote"].tap()   // the camera screen's strip of screens
        // A pairing from an earlier run is kept in the keychain: start from the unpaired screen.
        let unpair = app.buttons["unpair"]
        if unpair.waitForExistence(timeout: 3) { unpair.tap() }
        let field = app.textFields["remote-link"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        enterText("snapeye://pair?v=2&h=192.168.1.5&p=7878&k=uitest&c=0123456789abcdef0123456789abcdef", in: field)
        app.buttons["pair"].tap()
        XCTAssertTrue(app.buttons["btn-record"].waitForExistence(timeout: 10))
        try shot("remote-control")
    }

    /// The Studio set for the App Store: the real app with the sample production, in one language (SNAPEYE_LANG, e.g. "ja").
    /// Files: <out>/<lang>/<device>-<scene>.png
    func testStudioStoreSet() throws {
        let lang = (ProcessInfo.processInfo.environment["SNAPEYE_LANG"] ?? "en").trimmingCharacters(in: .whitespaces)
        // The iPad set is landscape: Studio fills the screen there (portrait leaves the program in a band).
        if UIDevice.current.userInterfaceIdiom == .pad { XCUIDevice.shared.orientation = .landscapeLeft }
        let folder = dir.appendingPathComponent(lang)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        func launch(_ tab: String) {
            app.terminate()
            app = XCUIApplication()
            app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_CRISP", "-SNAPEYE_DEMO_STUDIO", "-SNAPEYE_SEED_RECORDING", "-SNAPEYE_TAB", tab,
                                   "-AppleLanguages", "(\(lang))", "-AppleLocale", lang]
            app.launch()
        }
        func picture(_ name: String, wait: TimeInterval = 2) throws {
            Thread.sleep(forTimeInterval: wait)
            var shot = XCUIScreen.main.screenshot().image
            // A rotated device's picture comes in the panel's portrait pixels with a rotation mark: draw it upright.
            if shot.imageOrientation != .up || (device == "ipad" && shot.size.width < shot.size.height) {
                let size = CGSize(width: max(shot.size.width, shot.size.height), height: min(shot.size.width, shot.size.height))
                let format = UIGraphicsImageRendererFormat(); format.scale = shot.scale
                let upright = shot
                shot = UIGraphicsImageRenderer(size: size, format: format).image { ctx in
                    if upright.size.width > upright.size.height { upright.draw(in: CGRect(origin: .zero, size: size)) }
                    else {
                        ctx.cgContext.translateBy(x: 0, y: size.height); ctx.cgContext.rotate(by: -.pi / 2)
                        upright.draw(in: CGRect(x: 0, y: 0, width: size.height, height: size.width))
                    }
                }
            }
            try shot.pngData()!.write(to: folder.appendingPathComponent("\(device)-\(name).png"))
        }
        launch("studio")
        XCTAssertTrue(app.buttons["studio-strip-demo-two-up"].waitForExistence(timeout: 90), "the sample production is in")
        try picture("studio", wait: 12)      // pictures, thumbnails and meters have settled
        app.buttons["studio-rail-audio"].tap()
        try picture("audio", wait: 4)
        // A fresh start for the titles: the panel's close button has a translated label, so it is not looked for.
        launch("studio")
        XCTAssertTrue(app.buttons["studio-strip-demo-two-up"].waitForExistence(timeout: 90))
        Thread.sleep(forTimeInterval: 3)
        app.buttons["studio-rail-titles"].tap()
        let use = app.buttons["studio-title-use-lower-third-bar"]
        XCTAssertTrue(use.waitForExistence(timeout: 30))
        reveal(use)      // a phone's panel is as tall as its content, at most the room under the picture: the rest scrolls
        use.tap()
        XCTAssertTrue(app.descendants(matching: .any)["studio-title-preview"].waitForExistence(timeout: 30))
        try picture("titles", wait: 6)
        launch("capture")
        let row = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'recording-' AND NOT identifier BEGINSWITH 'recording-more-'")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 60))
        row.tap()
        // The viewer's filmstrip is the scrubber: a tap on it seeks there (time runs between its two 16 pt insets).
        let scrub = app.descendants(matching: .any).matching(identifier: "player-scrub").firstMatch
        XCTAssertTrue(scrub.waitForExistence(timeout: 30))
        XCTAssertEqual(XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "isEnabled == true"), evaluatedWith: app.buttons["player-play"])], timeout: 60), .completed)
        let mark = app.descendants(matching: .any).matching(identifier: "player-mark").firstMatch
        for p in [0.2, 0.7, 0.45] {
            let w = Double(scrub.frame.width)
            scrub.coordinate(withNormalizedOffset: CGVector(dx: (16 + p * (w - 32)) / w, dy: 0.5)).tap()
            mark.tap()
        }
        try picture("stills", wait: 3)
        launch("remote")
        let unpair = app.buttons["unpair"]
        if unpair.waitForExistence(timeout: 3) { unpair.tap() }
        let tryIt = app.buttons["try-remote"]
        XCTAssertTrue(tryIt.waitForExistence(timeout: 20))
        tryIt.tap()
        XCTAssertTrue(app.buttons["studio-strip-demo-two-up"].waitForExistence(timeout: 90))
        // The remote picture should not look like the Studio one: another scene is put on air from the phone, and on an iPad
        // the titles are open beside it (a phone's panel would lie over the strip and the controls this picture shows).
        Thread.sleep(forTimeInterval: 4)
        app.buttons["studio-strip-demo-screen"].tap()
        if UIDevice.current.userInterfaceIdiom == .pad { app.buttons["studio-rail-titles"].tap() }
        try picture("remote-control", wait: 10)
    }

    /// A control in a phone panel's scrolling body may sit below the panel's clip: scroll the body up until it can be tapped.
    private func reveal(_ e: XCUIElement) {
        var tries = 0
        while !e.isHittable && tries < 6 { app.swipeUp(velocity: .slow); tries += 1 }
    }

    func testStudioWithACamera() throws {
        app.buttons["mode-studio"].tap()   // the camera screen's strip of screens
        app.buttons["studio-rail-scenes"].tap()
        let cam = app.switches["studio-camera-cam-test"]
        XCTAssertTrue(cam.waitForExistence(timeout: 15))
        reveal(cam)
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
