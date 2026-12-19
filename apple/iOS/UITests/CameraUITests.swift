import XCTest

/// The camera screen built as a camera (design/CAMERA-SCREEN.md 10.2 and 10.3): the picture fills the window, one fixed edge holds
/// the controls, nothing scrolls, in portrait and landscape on iPhone and iPad. The simulator has no camera: these prove the
/// layout and the flows; which way up a real picture is rests on the kit's CameraUprightTests.
/// A window smaller than the screen (`-SNAPEYE_WINDOW`), for the tests of the smallest phones: nil is the whole screen.
var uiWindowSize: CGSize?

extension SnapEyeUITests {
    func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id] }

    /// The window the app is laid out in: the whole screen, or the smaller one asked for, in the middle of it.
    func appWindow() -> CGRect {
        let full = app.windows.firstMatch.frame
        guard let s = uiWindowSize else { return full }
        return CGRect(x: full.midX - s.width / 2, y: full.midY - s.height / 2, width: s.width, height: s.height)
    }

    /// A fresh start of the app with extra launch arguments (the environment set up in `setUp` is kept).
    func relaunch(_ extra: [String] = []) {
        app.terminate()
        app.launchArguments = ["-SNAPEYE_UITEST"] + extra + (uiWindowSize.map { ["-SNAPEYE_WINDOW", "\(Int($0.width))x\(Int($0.height))"] } ?? [])
        app.launch()
    }

    /// Turn the device and wait until the window has taken the new shape.
    func turn(_ o: UIDeviceOrientation) {
        XCUIDevice.shared.orientation = o
        let wide = o.isLandscape
        for _ in 0..<20 {
            let w = app.windows.firstMatch.frame
            if w.width > 0, (w.width > w.height) == wide { break }
            Thread.sleep(forTimeInterval: 0.25)
        }
        Thread.sleep(forTimeInterval: 0.8)   // the rotation has ended and the controls have moved to their edge
    }

    func startWithTheOfferLink() throws {
        let field = app.textFields["camera-input"]
        XCTAssertTrue(field.waitForExistence(timeout: 10), "the link field")
        enterText("https://blaineam.github.io/SnapEye/app/camera/#o=" + (try offerCode()), in: field)
        app.buttons["start-camera"].tap()
    }

    func waitGone(_ e: XCUIElement, _ timeout: TimeInterval = 15) -> Bool {
        XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: e)], timeout: timeout) == .completed
    }

    func waitStreaming(_ timeout: TimeInterval = 20) -> Bool {
        let p = NSPredicate(format: "label BEGINSWITH 'Streaming'")
        return XCTWaiter().wait(for: [expectation(for: p, evaluatedWith: element("status"))], timeout: timeout) == .completed
    }

    /// The checks of design/CAMERA-SCREEN.md 10.2 for one state.
    /// `picture`: the id the picture has in this state (`camera-preview`, `try-camera-picture` or `demo-picture`).
    func assertCameraLayout(_ state: String, picture pictureID: String, round: String, sides: [String], panel: Bool, file: StaticString = #filePath, line: UInt = #line) {
        let w = appWindow()
        let landscape = w.width > w.height
        let what = "\(state), \(landscape ? "landscape" : "portrait")\(uiWindowSize.map { " in a \(Int($0.width))x\(Int($0.height)) window" } ?? "")"
        // 1. Nothing scrolls.
        XCTAssertEqual(app.scrollViews.count, 0, "\(what): no scroll view", file: file, line: line)
        XCTAssertEqual(app.tables.count + app.collectionViews.count, 0, "\(what): no list", file: file, line: line)
        // 2. The picture is the window.
        let picture = element(pictureID)
        XCTAssertTrue(picture.exists, "\(what): the picture", file: file, line: line)
        // It covers every point of the window (no band of another colour at any edge). It may bleed a few points past an edge,
        // where the window clips it (an iPhone held sideways lays it out 3 pt above the top), but never more than 8.
        let p = picture.frame
        XCTAssertTrue(p.insetBy(dx: -1, dy: -1).contains(w), "\(what): picture \(p) covers the window \(w)", file: file, line: line)
        XCTAssertTrue(w.insetBy(dx: -8, dy: -8).contains(p), "\(what): picture \(p) is the window \(w), not bigger", file: file, line: line)
        // 3. The round control and the side controls: there, hittable, big enough, inside the safe area.
        let safe = element("camera-safe-area").frame
        XCTAssertFalse(safe.isEmpty, "\(what): the safe area marker", file: file, line: line)
        var controls: [(String, CGRect)] = []
        for id in [round] + sides {
            let e = element(id)
            XCTAssertTrue(e.exists && e.isHittable, "\(what): \(id) is there and can be tapped", file: file, line: line)
            let f = e.frame
            XCTAssertGreaterThanOrEqual(f.width, 44, "\(what): \(id) at least 44 wide", file: file, line: line)
            XCTAssertGreaterThanOrEqual(f.height, 44, "\(what): \(id) at least 44 high", file: file, line: line)
            XCTAssertTrue(safe.insetBy(dx: -1, dy: -1).contains(f), "\(what): \(id) \(f) inside the safe area \(safe)", file: file, line: line)
            controls.append((id, f))
        }
        // 4. The strip's words can be tapped and touch no control and no panel; a panel touches no control.
        let panelFrame: CGRect? = element("camera-panel").exists ? element("camera-panel").frame : nil
        XCTAssertEqual(panelFrame != nil, panel, "\(what): \(panel ? "a panel" : "no panel")", file: file, line: line)
        for name in ["camera", "remote", "capture", "studio"] {
            let b = app.buttons["mode-" + name]
            XCTAssertTrue(b.exists && b.isHittable, "\(what): the strip's \(name)", file: file, line: line)
            for (id, f) in controls { XCTAssertFalse(b.frame.intersects(f), "\(what): strip \(name) meets \(id)", file: file, line: line) }
            if let panelFrame { XCTAssertFalse(b.frame.intersects(panelFrame), "\(what): strip \(name) meets the panel", file: file, line: line) }
        }
        if let panelFrame { XCTAssertFalse(panelFrame.intersects(element("camera-controls").frame), "\(what): the panel meets the controls", file: file, line: line) }
        // 5. The tab bar is not drawn over the camera: every hittable screen button is the strip's.
        for name in ["Camera", "Remote", "Capture", "Studio"] {
            for b in app.buttons.matching(NSPredicate(format: "label == %@", name)).allElementsBoundByIndex where b.isHittable {
                XCTAssertTrue(b.identifier.hasPrefix("mode-"), "\(what): a tab bar button \(name) can be tapped over the camera", file: file, line: line)
            }
        }
        XCTAssertFalse(app.tabBars.buttons.allElementsBoundByIndex.contains { $0.isHittable }, "\(what): no tab bar", file: file, line: line)
        // 7. A swipe on the picture moves nothing.
        let before = element(round).frame
        picture.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 0.05, thenDragTo: picture.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)))
        XCTAssertEqual(element(round).frame, before, "\(what): a swipe moved the controls", file: file, line: line)
        // 8. The round control is at the control edge: the bottom quarter when tall, the outer part of the side when wide.
        let c = CGPoint(x: before.midX, y: before.midY)
        if landscape {
            XCTAssertLessThanOrEqual(min(c.x - w.minX, w.maxX - c.x), w.width * 0.3, "\(what): the round control is at a side edge", file: file, line: line)
        } else {
            XCTAssertGreaterThan(c.y, w.minY + w.height * 0.75, "\(what): the round control is in the bottom quarter", file: file, line: line)
        }
    }

    /// Every state of the camera screen in one orientation.
    func cameraLayout(_ o: UIDeviceOrientation) throws {
        turn(o)
        relaunch()
        turn(o)
        XCTAssertTrue(app.buttons["scan-camera"].waitForExistence(timeout: 15))
        assertCameraLayout("first screen", picture: "camera-preview", round: "scan-camera", sides: [], panel: true)

        app.buttons["scan-camera"].tap()
        XCTAssertTrue(app.buttons["scan-cancel"].waitForExistence(timeout: 5))
        assertCameraLayout("scanning", picture: "demo-picture", round: "scan-cancel", sides: ["flip"], panel: false)
        app.buttons["scan-cancel"].tap()

        XCTAssertTrue(app.buttons["try-camera"].waitForExistence(timeout: 5))
        app.buttons["try-camera"].tap()
        XCTAssertTrue(app.buttons["try-camera-back"].waitForExistence(timeout: 20))
        assertCameraLayout("try", picture: "try-camera-picture", round: "try-camera-back", sides: ["try-camera-flip", "camera-fit"], panel: false)
        XCTAssertTrue(element("try-camera-badge").isHittable, "try: the sample label is on screen and uncovered")
        app.buttons["try-camera-back"].tap()

        try startWithTheOfferLink()
        XCTAssertTrue(app.staticTexts["answer-code"].waitForExistence(timeout: 10))
        assertCameraLayout("waiting", picture: "demo-picture", round: "stop-camera", sides: ["flip", "camera-fit", "camera-mic", "camera-dim"], panel: true)
        XCTAssertTrue(app.buttons["copy-code"].isHittable, "waiting: Copy can be tapped")
        app.buttons["stop-camera"].tap()

        relaunch(["-SNAPEYE_CAMERA_CONNECT_AFTER", "1"])
        turn(o)
        try startWithTheOfferLink()
        XCTAssertTrue(waitStreaming(), "streaming")
        assertCameraLayout("streaming", picture: "demo-picture", round: "stop-camera", sides: ["flip", "camera-fit", "camera-mic", "camera-dim"], panel: false)
        app.buttons["stop-camera"].tap()
        XCTAssertTrue(app.textFields["camera-input"].waitForExistence(timeout: 5))
    }

    func testCameraLayoutPortrait() throws { try cameraLayout(.portrait) }

    /// Both landscapes on an iPhone (the controls follow the home indicator); one on an iPad (they are on the right either way).
    func testCameraLayoutLandscape() throws {
        try cameraLayout(.landscapeLeft)
        if UIDevice.current.userInterfaceIdiom == .phone {
            try cameraLayout(.landscapeRight)
            let w = app.windows.firstMatch.frame
            XCTAssertLessThan(element("scan-camera").frame.midX, w.midX, "home indicator on the left: the controls are on the left")
        }
    }

    /// The smallest phones, on whichever simulator there is: a 375x667 window upright and a 667x375 one on its side (every state, every
    /// check of the layout), photographed into the gallery.
    func testSmallPhoneWindow() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .phone, "phone windows only")
        defer { uiWindowSize = nil }
        uiWindowSize = CGSize(width: 375, height: 667)
        try cameraLayout(.portrait)
        uiWindowSize = CGSize(width: 667, height: 375)
        try cameraLayout(.landscapeLeft)
    }

    /// The strip takes the camera to another screen, the tab bar brings it back; a drag along the strip moves one word.
    func testStripSwitchesScreensAndBack() {
        func selectedInTheTabBar(_ name: String) -> Bool {
            let p = NSPredicate(format: "label == %@ AND isSelected == true AND NOT (identifier BEGINSWITH 'mode-')", name)
            return app.buttons.matching(p).firstMatch.waitForExistence(timeout: 10)
        }
        XCTAssertTrue(app.buttons["mode-remote"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["mode-camera"].isSelected, "Camera is the selected word")
        app.buttons["mode-remote"].tap()
        XCTAssertTrue(waitGone(app.buttons["mode-remote"]), "the camera screen left")
        XCTAssertTrue(selectedInTheTabBar("Remote"), "Remote, with the tab bar back")
        openTab("Camera")
        XCTAssertTrue(app.buttons["mode-studio"].waitForExistence(timeout: 10), "back on the camera screen")
        app.buttons["mode-studio"].tap()
        XCTAssertTrue(selectedInTheTabBar("Studio"))
        openTab("Camera")
        let strip = element("mode-strip")
        XCTAssertTrue(strip.waitForExistence(timeout: 10))
        let from = strip.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: -56, dy: 0)))
        XCTAssertTrue(selectedInTheTabBar("Remote"), "a drag of one word to the left is the next screen")
        openTab("Camera")
        XCTAssertTrue(app.buttons["scan-camera"].waitForExistence(timeout: 10))
    }

    /// The code to send back leaves when the computer connects; the streaming controls are there and Dim covers the window.
    func testAnswerPanelLeavesWhenStreaming() throws {
        relaunch(["-SNAPEYE_CAMERA_CONNECT_AFTER", "4"])
        try startWithTheOfferLink()
        let code = app.staticTexts["answer-code"]
        XCTAssertTrue(code.waitForExistence(timeout: 5), "the code to send back")
        XCTAssertTrue(waitGone(code, 20), "gone once the computer connects")
        XCTAssertTrue(waitStreaming(5), "the pill says Streaming")
        XCTAssertTrue(app.switches["camera-mic"].isHittable, "the microphone is a switch")
        XCTAssertTrue(app.buttons["flip"].isHittable)
        let dimButton = app.buttons["camera-dim"]
        XCTAssertTrue(dimButton.isHittable)
        dimButton.tap()
        let dim = element("dim-overlay")
        XCTAssertTrue(dim.waitForExistence(timeout: 5))
        let w = app.windows.firstMatch.frame
        XCTAssertEqual(dim.frame.width, w.width, accuracy: 1, "dim covers the window")
        XCTAssertEqual(dim.frame.height, w.height, accuracy: 1, "dim covers the window")
        dim.tap()
        XCTAssertTrue(waitGone(dim, 5), "one tap wakes it")
        app.buttons["stop-camera"].tap()
        XCTAssertTrue(app.textFields["camera-input"].waitForExistence(timeout: 5))
    }

    /// A bad code keeps the person on the first screen with the reason; the half-made session is never shown.
    func testBadCodeStaysOnTheFirstScreen() {
        let field = app.textFields["camera-input"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        enterText("hello", in: field)
        app.buttons["start-camera"].tap()
        XCTAssertTrue(app.staticTexts["camera-error"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.textFields["camera-input"].exists, "still the first screen")
        XCTAssertFalse(app.buttons["stop-camera"].exists, "no session")
        XCTAssertFalse(element("status").exists, "no status pill on the first screen")
    }

    /// With the keyboard up in landscape, the field and its button stay where they can be seen and tapped.
    func testKeyboardKeepsTheFieldVisible() {
        turn(.landscapeLeft)
        let field = app.textFields["camera-input"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        enterText("x", in: field)
        Thread.sleep(forTimeInterval: 1)
        XCTAssertTrue(field.isHittable, "the field is not under the keyboard")
        XCTAssertTrue(app.buttons["start-camera"].isHittable, "Start camera is not under the keyboard")
    }

    /// Scan code reads in the viewfinder, not in a sheet; Cancel is the round control.
    func testScanIsInTheViewfinder() {
        let scan = app.buttons["scan-camera"]
        XCTAssertTrue(scan.waitForExistence(timeout: 10))
        scan.tap()
        XCTAssertTrue(app.buttons["scan-cancel"].waitForExistence(timeout: 5), "Cancel is the round control")
        XCTAssertTrue(element("status").exists, "the pill says what to scan")
        XCTAssertFalse(app.navigationBars["Scan SnapEye's code"].exists, "no sheet")
        app.buttons["scan-cancel"].tap()
        XCTAssertTrue(app.buttons["scan-camera"].waitForExistence(timeout: 5))
    }

    // MARK: Gallery (design/CAMERA-SCREEN.md 10.3)

    /// Pictures of every state of the camera screen in portrait and landscape, written to the folder `SNAPEYE_GALLERY` names
    /// (CI uploads it on every run), upright, as `<iphone|ipad>-<name>-<portrait|landscape>.png`.
    func testGalleryOfTheCameraScreen() throws {
        let path = (ProcessInfo.processInfo.environment["SNAPEYE_GALLERY"] ?? "").trimmingCharacters(in: .whitespaces)
        try XCTSkipIf(path.isEmpty, "no gallery asked for (SNAPEYE_GALLERY is not set)")
        let dir = URL(fileURLWithPath: path)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let device = UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        let demo = ["-SNAPEYE_DEMO", "-SNAPEYE_TAB", "camera"]

        for o in [UIDeviceOrientation.portrait, .landscapeLeft] {
            let way = o.isLandscape ? "landscape" : "portrait"
            func shot(_ name: String) throws {
                Thread.sleep(forTimeInterval: 1.2)
                var image = XCUIScreen.main.screenshot().image
                // A turned device's picture comes in the panel's portrait pixels with a rotation mark: draw it upright.
                if o.isLandscape, image.size.width < image.size.height || image.imageOrientation != .up {
                    let size = CGSize(width: max(image.size.width, image.size.height), height: min(image.size.width, image.size.height))
                    let format = UIGraphicsImageRendererFormat(); format.scale = image.scale
                    let source = image
                    image = UIGraphicsImageRenderer(size: size, format: format).image { ctx in
                        if source.size.width > source.size.height { source.draw(in: CGRect(origin: .zero, size: size)) }
                        else {
                            ctx.cgContext.translateBy(x: 0, y: size.height); ctx.cgContext.rotate(by: -.pi / 2)
                            source.draw(in: CGRect(x: 0, y: 0, width: size.height, height: size.width))
                        }
                    }
                }
                let file = "\(device)-\(name)-\(way)"
                try image.pngData()!.write(to: dir.appendingPathComponent(file + ".png"))
                let a = XCTAttachment(image: image); a.name = file; a.lifetime = .keepAlways; add(a)
            }

            turn(o)
            relaunch(demo)
            turn(o)
            let field = app.textFields["camera-input"]
            XCTAssertTrue(app.buttons["try-camera"].waitForExistence(timeout: 15))
            try shot("camera-start")

            enterText("hello", in: field)
            try shot("camera-start-keyboard")
            app.buttons["start-camera"].tap()
            XCTAssertTrue(app.staticTexts["camera-error"].waitForExistence(timeout: 5))
            try shot("camera-start-error")

            app.buttons["scan-camera"].tap()
            XCTAssertTrue(app.buttons["scan-cancel"].waitForExistence(timeout: 5))
            try shot("camera-scan")
            app.buttons["scan-cancel"].tap()

            XCTAssertTrue(app.buttons["try-camera"].waitForExistence(timeout: 5))
            app.buttons["try-camera"].tap()
            XCTAssertTrue(element("try-camera-badge").waitForExistence(timeout: 20))
            try shot("camera-try")
            app.buttons["try-camera-back"].tap()

            let about = app.buttons["open-settings"]
            XCTAssertTrue(about.waitForExistence(timeout: 5))
            about.tap()
            // The sheet's Done button, not a row: on an iPhone held sideways the version row is below the fold of a lazy list.
            XCTAssertTrue(app.buttons["settings-done"].waitForExistence(timeout: 10), "About opens")
            try shot("camera-about")
            app.buttons["settings-done"].tap()

            relaunch(demo + ["-SNAPEYE_CAMERA_CONNECT_AFTER", "8"])
            turn(o)
            try startWithTheOfferLink()
            XCTAssertTrue(app.staticTexts["answer-code"].waitForExistence(timeout: 5))
            try shot("camera-pairing")
            XCTAssertTrue(waitStreaming(25))
            try shot("camera-live")
            app.buttons["camera-fit"].tap()
            try shot("camera-live-fit")
            app.buttons["camera-fit"].tap()   // Fit is remembered: back to fill for every later run
            app.buttons["camera-dim"].tap()
            XCTAssertTrue(element("dim-overlay").waitForExistence(timeout: 5))
            try shot("camera-dim")
            element("dim-overlay").tap()
            XCTAssertTrue(app.buttons["mode-remote"].waitForExistence(timeout: 5))
            app.buttons["mode-remote"].tap()
            XCTAssertTrue(waitGone(app.buttons["mode-remote"]))
            try shot("remote-after-camera")

            relaunch(demo + ["-AppleLanguages", "(de)", "-AppleLocale", "de"])
            turn(o)
            XCTAssertTrue(app.buttons["try-camera"].waitForExistence(timeout: 15))
            try shot("camera-start-de")

            // Large text (Dynamic Type, an accessibility size): the first screen and Try must still hold together.
            relaunch(demo + ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityL"])
            turn(o)
            XCTAssertTrue(app.buttons["try-camera"].waitForExistence(timeout: 15))
            try shot("camera-start-bigtext")
            app.buttons["try-camera"].tap()
            XCTAssertTrue(element("try-camera-badge").waitForExistence(timeout: 20))
            try shot("camera-try-bigtext")
        }
        relaunch()
    }

    /// The smallest phones (375x667 upright, 667x375 on its side), laid out in a window of that size on whichever simulator there is:
    /// the first screen, Try, the code to send back and streaming, as `<iphone>-small-<name>-<portrait|landscape>.png`.
    func testGalleryOfTheSmallestPhone() throws {
        let path = (ProcessInfo.processInfo.environment["SNAPEYE_GALLERY"] ?? "").trimmingCharacters(in: .whitespaces)
        try XCTSkipIf(path.isEmpty, "no gallery asked for (SNAPEYE_GALLERY is not set)")
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .phone, "phone windows only")
        let dir = URL(fileURLWithPath: path)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { uiWindowSize = nil }
        let demo = ["-SNAPEYE_DEMO", "-SNAPEYE_TAB", "camera"]
        for (o, size) in [(UIDeviceOrientation.portrait, CGSize(width: 375, height: 667)), (.landscapeLeft, CGSize(width: 667, height: 375))] {
            let way = o.isLandscape ? "landscape" : "portrait"
            uiWindowSize = size
            func shot(_ name: String) throws {
                Thread.sleep(forTimeInterval: 1.2)
                var image = XCUIScreen.main.screenshot().image
                if o.isLandscape, image.size.width < image.size.height || image.imageOrientation != .up {
                    let upright = CGSize(width: max(image.size.width, image.size.height), height: min(image.size.width, image.size.height))
                    let format = UIGraphicsImageRendererFormat(); format.scale = image.scale
                    let source = image
                    image = UIGraphicsImageRenderer(size: upright, format: format).image { ctx in
                        if source.size.width > source.size.height { source.draw(in: CGRect(origin: .zero, size: upright)) }
                        else {
                            ctx.cgContext.translateBy(x: 0, y: upright.height); ctx.cgContext.rotate(by: -.pi / 2)
                            source.draw(in: CGRect(x: 0, y: 0, width: upright.height, height: upright.width))
                        }
                    }
                }
                let file = "iphone-small-\(name)-\(way)"
                try image.pngData()!.write(to: dir.appendingPathComponent(file + ".png"))
                let a = XCTAttachment(image: image); a.name = file; a.lifetime = .keepAlways; add(a)
            }
            turn(o)
            relaunch(demo)
            turn(o)
            XCTAssertTrue(app.buttons["try-camera"].waitForExistence(timeout: 15))
            try shot("camera-start")
            app.buttons["try-camera"].tap()
            XCTAssertTrue(element("try-camera-badge").waitForExistence(timeout: 20))
            try shot("camera-try")
            app.buttons["try-camera-back"].tap()

            relaunch(demo + ["-SNAPEYE_CAMERA_CONNECT_AFTER", "8"])
            turn(o)
            try startWithTheOfferLink()
            XCTAssertTrue(app.staticTexts["answer-code"].waitForExistence(timeout: 5))
            try shot("camera-pairing")
            XCTAssertTrue(waitStreaming(25))
            try shot("camera-live")

            relaunch(demo + ["-AppleLanguages", "(de)", "-AppleLocale", "de"])
            turn(o)
            XCTAssertTrue(app.buttons["try-camera"].waitForExistence(timeout: 15))
            try shot("camera-start-de")
        }
        uiWindowSize = nil
        relaunch()
    }
}