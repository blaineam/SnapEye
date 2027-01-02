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

    /// On any failed assertion, print the element tree and every accessibility id found, so a CI log says what exists.
    override func record(_ issue: XCTIssue) {
        let ids = Set(app.descendants(matching: .any).allElementsBoundByIndex.prefix(400).map { $0.identifier }.filter { !$0.isEmpty }).sorted()
        print("UITREE-ON-FAILURE: \(issue.compactDescription)\nids found (\(ids.count)): \(ids.joined(separator: ", "))\n\(app.debugDescription)")
        let note = XCTAttachment(string: app.debugDescription); note.name = "element tree"; note.lifetime = .keepAlways
        add(note)
        super.record(issue)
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

    /// Without the Studio plan the Mac's own outputs are all there, say they are part of the plan, and turning one on opens the
    /// paywall instead of starting (the same as Go Live). With the plan (the default fixed plan of a UI test) the monitor opens.
    func testTheMacsOwnOutputsOpenThePaywallWithoutThePlan() throws {
        func studio(_ plan: String) -> XCUIApplication {
            app.terminate()
            let s = XCUIApplication()
            s.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio", "-SNAPEYE_STUDIO_PLAN", plan]
            s.launch(); app = s
            XCTAssertTrue(s.windows["SnapEye Studio"].waitForExistence(timeout: 20), "Studio window")
            let rail = s.descendants(matching: .any)["studio-rail-destinations"]
            XCTAssertTrue(rail.waitForExistence(timeout: 20), "the rail"); rail.click()
            return s
        }
        let free = studio("free")
        XCTAssertTrue(free.descendants(matching: .any)["studio-free-preview"].waitForExistence(timeout: 20), "the download build keeps its Free preview mark")
        XCTAssertFalse(free.descendants(matching: .any)["StudioPlansButton"].exists, "the Plans button belongs to the App Store build")
        XCTAssertTrue(free.descendants(matching: .any)["studio-outputs-paid-note"].waitForExistence(timeout: 20), "labelled as part of the plan")
        for id in ["studio-mic-toggle", "studio-vcam-toggle", "program-monitor-toggle"] {
            let toggle = free.descendants(matching: .any)[id]
            XCTAssertTrue(toggle.waitForExistence(timeout: 20), id)
            toggle.click()
            XCTAssertTrue(free.descendants(matching: .any)["studio-paywall-sentence"].waitForExistence(timeout: 15), "\(id) opens the paywall")
            XCTAssertFalse(free.windows["program-monitor"].exists, "no monitor window without the plan")
            let close = free.descendants(matching: .any)["studio-paywall-close"]
            XCTAssertTrue(close.waitForExistence(timeout: 10)); close.click()
            XCTAssertTrue(free.descendants(matching: .any)["studio-paywall-sentence"].waitForNonExistence(timeout: 10), "the paywall closes")
        }
        let paid = studio("active")
        let monitor = paid.descendants(matching: .any)["program-monitor-toggle"]
        XCTAssertTrue(monitor.waitForExistence(timeout: 20)); monitor.click()
        XCTAssertTrue(paid.windows["program-monitor"].waitForExistence(timeout: 15), "with the plan the monitor opens")
        XCTAssertFalse(paid.descendants(matching: .any)["studio-paywall-sentence"].exists)
    }

    /// The App Store build's paywall on the Mac: a refused output opens the picture paywall, which says why, has Restore, the terms and
    /// the optional-support line, and closes.
    func testTheAppStorePaywallOpensOnARefusedOutput() throws {
        app.terminate()
        let s = XCUIApplication()
        s.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio", "-SNAPEYE_STUDIO_PLAN", "free", "-SNAPEYE_APP_STORE_PLAN"]
        s.launch(); app = s
        func item(_ id: String) -> XCUIElement { s.descendants(matching: .any)[id] }
        XCTAssertTrue(s.windows["SnapEye Studio"].waitForExistence(timeout: 20), "Studio window")
        XCTAssertTrue(item("studio-rail-destinations").waitForExistence(timeout: 20), "the rail"); item("studio-rail-destinations").click()
        XCTAssertTrue(item("program-monitor-toggle").waitForExistence(timeout: 20)); item("program-monitor-toggle").click()
        XCTAssertTrue(item("SuiteShowcaseMessage").waitForExistence(timeout: 15), "the paywall opens and says why")
        for id in ["SuiteShowcaseHeadline", "SuiteShowcaseRestore", "SuiteShowcaseTerms", "SuiteShowcasePrivacy", "SuiteSupportNote", "SuiteShowcaseFree"] { XCTAssertTrue(item(id).exists, id) }
        XCTAssertFalse(s.windows["program-monitor"].exists, "no monitor window without the plan")
        let picture = XCTAttachment(screenshot: s.screenshot()); picture.name = "paywall-mac"; picture.lifetime = .keepAlways; add(picture)
        item("SuiteShowcaseClose").click()
        XCTAssertTrue(item("SuiteShowcaseMessage").waitForNonExistence(timeout: 10), "the paywall closes")
        // The same screen from the top bar, with nothing refused.
        XCTAssertFalse(item("studio-free-preview").exists, "one way to the plans in the bar, not two")
        XCTAssertTrue(item("StudioPlansButton").waitForExistence(timeout: 10), "the Plans button is in the top bar"); item("StudioPlansButton").click()
        XCTAssertTrue(item("SuiteShowcaseRestore").waitForExistence(timeout: 15), "one click opens the paywall")
        XCTAssertFalse(item("SuiteShowcaseMessage").exists)
        item("SuiteShowcaseClose").click()
    }

    /// Studio mode: the native SwiftUI Studio (SnapEyeKit.StudioView) over the engine host. The launch is separate
    /// (`--studio`), so this test relaunches the app.
    /// A member gets the same picture paywall on the Mac, with the thank-you card and one way to close.
    func testAMemberGetsThePaywallWithAThankYouOnTheMac() throws {
        let suite = "com.blainemiller.snapeye.suite.suite.yearly", own = "com.blainemiller.snapeye.studio."
        for (name, plan, held) in [("member-suite", "active", suite), ("member-bought", "active", own + "lifetime"), ("not-bought", "free", "")] {
            for look in ["light", "dark"] {
                app?.terminate()
                let s = XCUIApplication()
                s.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio", "-SNAPEYE_STUDIO_PLAN", plan, "-SNAPEYE_APP_STORE_PLAN",
                                     "-SNAPEYE_STORE_PRODUCTS", "-AppleInterfaceStyle", look == "dark" ? "Dark" : "Light"] + (held.isEmpty ? [] : ["-SNAPEYE_STUDIO_HELD", held])
                s.launch(); s.activate(); app = s
                func item(_ id: String) -> XCUIElement { s.descendants(matching: .any)[id].firstMatch }
                XCTAssertTrue(item("StudioPlansButton").waitForExistence(timeout: 60)); item("StudioPlansButton").click()
                XCTAssertTrue(item("SuiteShowcaseRestore").waitForExistence(timeout: 20), "\(name): everyone gets the paywall")
                if held.isEmpty {
                    XCTAssertFalse(item("studio-member-heading").exists, "no thank-you without a plan")
                } else {
                    XCTAssertTrue(item("studio-member-heading").waitForExistence(timeout: 20), "\(name): thanked")
                    XCTAssertEqual(item("studio-manage").exists, held == suite, name)
                    XCTAssertFalse(item("SuiteOffer." + own + "yearly").exists, "\(name): their own plans are not for sale")
                    XCTAssertFalse(s.buttons["Done"].exists, "one way to close")
                }
                Thread.sleep(forTimeInterval: 3)
                let picture = XCTAttachment(screenshot: s.windows.firstMatch.screenshot()); picture.name = "mac-\(name)-\(look)"; picture.lifetime = .keepAlways; add(picture)
                item(held.isEmpty ? "SuiteShowcaseClose" : "studio-paywall-done").click()
                XCTAssertTrue(item("SuiteShowcaseRestore").waitForNonExistence(timeout: 10), "\(name): it closes")
            }
        }
    }

    func testStudioWindowIsNativeAndTheEngineAnswers() throws {
        app.terminate()
        let studio = XCUIApplication()
        studio.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio"]
        studio.launch(); app = studio   // failures dump the Studio tree
        XCTAssertTrue(studio.windows["SnapEye Studio"].waitForExistence(timeout: 20), "Studio window")
        XCTAssertEqual(studio.webViews.count, 0, "Studio is native, never a web view")
        // The new layout: a rail of panels on the right; the Mac's own outputs are in Outputs.
        XCTAssertTrue(studio.descendants(matching: .any)["studio-go-live"].waitForExistence(timeout: 20), "the Go Live button")
        let rail = studio.descendants(matching: .any)["studio-rail-destinations"]
        XCTAssertTrue(rail.waitForExistence(timeout: 20), "the rail")
        rail.click()
        XCTAssertTrue(studio.descendants(matching: .any)["studio-vcam-toggle"].waitForExistence(timeout: 20), "Mac output controls")
        XCTAssertTrue(studio.descendants(matching: .any)["studio-mic-toggle"].exists)
        // Titles: start from a design, edit it in the designer, see it in the show.
        let titlesRail = studio.descendants(matching: .any)["studio-rail-titles"]
        XCTAssertTrue(titlesRail.waitForExistence(timeout: 20)); titlesRail.click()
        let use = studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-use-'")).firstMatch
        XCTAssertTrue(use.waitForExistence(timeout: 20), "designs to start from"); use.click()
        XCTAssertTrue(studio.descendants(matching: .any)["studio-title-preview"].waitForExistence(timeout: 20), "the edit canvas on the picture")
        XCTAssertTrue(studio.descendants(matching: .any)["studio-title-play"].exists, "play the animation")
        studio.descendants(matching: .any)["studio-title-tab-timing"].click()
        XCTAssertTrue(studio.descendants(matching: .any)["studio-title-anim_in-kind"].waitForExistence(timeout: 10), "entrance picker")
        studio.descendants(matching: .any)["studio-title-tab-text"].click()
        let word = studio.textFields.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-word-'")).firstMatch
        XCTAssertTrue(word.waitForExistence(timeout: 10), "a field to retype")
        studio.buttons["studio-title-done"].click()
        let show = studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-title-show-'")).firstMatch
        XCTAssertTrue(show.waitForExistence(timeout: 10), "the title is in the show with Show/Hide")
        // The mixer: editing controls and the input picker with the Add channel sheet.
        let audio = studio.descendants(matching: .any)["studio-rail-audio"]
        XCTAssertTrue(audio.waitForExistence(timeout: 20), "the Audio rail item")
        audio.click()
        XCTAssertTrue(studio.descendants(matching: .any)["studio-input-device"].waitForExistence(timeout: 20), "the input device picker")
        let add = studio.buttons["studio-add-channel"]
        XCTAssertTrue(add.waitForExistence(timeout: 10), "Add channel")
        add.click()
        XCTAssertTrue(studio.buttons["studio-addchannel-cancel"].waitForExistence(timeout: 10), "the add-channel sheet")
        XCTAssertFalse(studio.descendants(matching: .any)["studio-addchannel-name"].exists, "it asks for no name: choosing an input adds the channel")
        studio.buttons["studio-addchannel-cancel"].click()
        let solo = studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-solo-'")).firstMatch
        XCTAssertTrue(solo.waitForExistence(timeout: 20), "Solo on a channel strip from the engine's state")
        // (Mixer first: clearing the samples also removes their microphones.)
        // The sample studio: marked, and one action clears it.
        let scenesRail = studio.descendants(matching: .any)["studio-rail-scenes"]
        XCTAssertTrue(scenesRail.waitForExistence(timeout: 20))
        scenesRail.click()
        // The layouts panel: every choice is there and one can be pressed.
        for layout in ["full-content", "pip-br", "side-by-side", "gallery-4"] {
            // The panel's layouts must be reachable at the window's default size without scrolling; on failure say where everything is.
            let choice = studio.descendants(matching: .any)["studio-layout-" + layout]
            let found = choice.waitForExistence(timeout: 10)
            let clear = studio.descendants(matching: .any)["studio-clear-samples"]
            let railFrame = studio.descendants(matching: .any)["studio-rail-scenes"].frame
            let facts = "window \(studio.windows["SnapEye Studio"].frame) | rail \(railFrame) | clear-samples \(clear.exists ? "\(clear.frame)" : "absent") | layout \(found ? "\(choice.frame)" : "absent") | screen \(XCUIScreen.main.screenshot().image.size)"
            if layout == "full-content" { let shot = XCTAttachment(screenshot: studio.screenshot()); shot.name = "scenes panel"; shot.lifetime = .keepAlways; self.add(shot) }
            FileHandle.standardError.write(Data("LAYOUTS-REACHABLE \(layout) \(found): \(facts)\n".utf8))
            XCTAssertTrue(found, "layout choice \(layout): \(facts)")
        }
        studio.descendants(matching: .any)["studio-layout-side-by-side"].click()
        let sample = studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-' AND label CONTAINS[c] 'sample'")).firstMatch
        XCTAssertTrue(sample.waitForExistence(timeout: 20), "a SAMPLE badge on a sample scene")
        let clear = studio.buttons["studio-clear-samples"]
        XCTAssertTrue(clear.waitForExistence(timeout: 10), "Clear samples")
        clear.click()
        XCTAssertTrue(NSPredicate(format: "exists == false").evaluate(with: clear) || !clear.waitForExistence(timeout: 5), "samples cleared")
        // Something only the engine can have supplied: the starter project's scenes, with the shared view's ids.
        let scene = studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-'")).firstMatch
        XCTAssertTrue(scene.waitForExistence(timeout: 20), "a scene tile in the strip from the engine's state")
        // With the samples gone nothing made up is left: the mixer is empty, says so, and offers the one thing to do.
        XCTAssertEqual(studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'")).count, 0, "no sample scene is left")
        audio.click()
        XCTAssertTrue(studio.buttons["studio-mixer-add-input"].waitForExistence(timeout: 20), "an empty mixer offers Add a microphone or input")
        XCTAssertEqual(studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-solo-'")).count, 0, "and has no channel nobody added")
    }

    /// Whatever the window size, a Studio panel stays inside the window and scrolls from its top: nothing is cut off above the window.
    func testAStudioPanelStaysInsideTheWindowAndStartsAtItsTop() throws {
        app.terminate()
        let launched = XCUIApplication()
        launched.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio"]
        launched.launch(); app = launched
        let studio = launched.windows["SnapEye Studio"]
        XCTAssertTrue(studio.waitForExistence(timeout: 20), "Studio window")
        let rail = studio.descendants(matching: .any)["studio-rail-scenes"]
        XCTAssertTrue(rail.waitForExistence(timeout: 30), "the Scenes rail item")
        rail.click()
        let panel = studio.descendants(matching: .any)["studio-panel-scenes"]
        XCTAssertTrue(panel.waitForExistence(timeout: 10), "the Scenes panel")
        let w = studio.frame
        XCTAssertGreaterThanOrEqual(panel.frame.minY, w.minY - 1, "the panel does not start above the window")
        XCTAssertLessThanOrEqual(panel.frame.maxY, w.maxY + 1, "the panel does not run below the window")
        let first = studio.descendants(matching: .any)["studio-layout-full-content"]
        XCTAssertTrue(first.waitForExistence(timeout: 10), "the first layout is in the panel")
        XCTAssertGreaterThanOrEqual(first.frame.minY, w.minY, "the top of the panel's content is on screen")
    }

    /// Panels float (owner decision 2026-12-17): opening one leaves the picture exactly where it was and as large, the panel lies
    /// over it, and Record, Go Live and the strip are still there to press beside the panel.
    func testAnOpenPanelFloatsOverThePictureAndLeavesItsSizeAlone() throws {
        app.terminate()
        let launched = XCUIApplication()
        launched.launchArguments = ["--fake-capture", "--output-dir", out.path, "--studio"]
        launched.launch(); app = launched
        let studio = launched.windows["SnapEye Studio"]
        XCTAssertTrue(studio.waitForExistence(timeout: 20), "Studio window")
        let picture = studio.descendants(matching: .any)["studio-program-picture"]
        XCTAssertTrue(picture.waitForExistence(timeout: 30), "the program picture")
        let rail = studio.descendants(matching: .any)["studio-rail-scenes"]
        XCTAssertTrue(rail.waitForExistence(timeout: 30), "the Scenes rail item")
        let before = picture.frame
        rail.click()
        let panel = studio.descendants(matching: .any)["studio-panel-scenes"]
        XCTAssertTrue(panel.waitForExistence(timeout: 10), "the Scenes panel")
        Thread.sleep(forTimeInterval: 0.6)      // the slide-in has ended
        let after = picture.frame
        XCTAssertEqual(after.minX, before.minX, accuracy: 1, "the picture did not move")
        XCTAssertEqual(after.minY, before.minY, accuracy: 1, "the picture did not move")
        XCTAssertEqual(after.width, before.width, accuracy: 1, "the picture did not shrink for the panel")
        XCTAssertEqual(after.height, before.height, accuracy: 1, "the picture did not shrink for the panel")
        XCTAssertLessThanOrEqual(panel.frame.maxX, rail.frame.minX + 1, "the panel is left of the rail, which stays uncovered")
        for id in ["studio-go-live", "studio-record"] {
            let control = studio.descendants(matching: .any)[id]
            XCTAssertTrue(control.exists, id)
            XCTAssertLessThanOrEqual(control.frame.maxX, panel.frame.minX + 1, "\(id) is beside the panel, not under it")
        }
        let tile = studio.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-'")).firstMatch
        XCTAssertTrue(tile.waitForExistence(timeout: 20), "a scene tile")
        XCTAssertLessThanOrEqual(tile.frame.maxX, panel.frame.minX + 1, "the strip is beside the panel")
        // Closing it the obvious way changes nothing about the picture either.
        studio.descendants(matching: .any)["studio-panel-close"].click()
        // The panel leaves with a short move-and-fade and is still in the tree meanwhile: wait for it to be gone.
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: panel)
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 5), .completed, "the panel closed")
        XCTAssertEqual(picture.frame.width, before.width, accuracy: 1)
    }

    /// Settings carries the shared MillerKit rows: feedback, rate/other apps, version and privacy.
    func testSettingsHasFeedbackOtherAppsAndVersion() throws {
        XCTAssertTrue(app.buttons["capture-screen"].waitForExistence(timeout: 15))
        app.typeKey(",", modifierFlags: .command)
        XCTAssertTrue(app.descendants(matching: .any)["settings-version"].waitForExistence(timeout: 15), "version row in Settings")
        XCTAssertTrue(app.descendants(matching: .any)["settings-privacy"].exists, "privacy link")
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Report an Issue'")).firstMatch.exists, "feedback row from MillerKit")
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label CONTAINS 'My Other Apps'")).firstMatch.exists, "other-apps row from MillerKit")
    }

    /// The phone camera can be tried with no phone: a marked sample picture, then closed.
    func testPhoneCameraCanBeTriedWithoutAPhone() throws {
        XCTAssertTrue(app.buttons["capture-screen"].waitForExistence(timeout: 15))
        let tryIt = app.buttons["phone-try"]
        XCTAssertTrue(tryIt.waitForExistence(timeout: 10)); tryIt.click()
        XCTAssertTrue(app.descendants(matching: .any)["phone-try-picture"].waitForExistence(timeout: 10), "a sample picture")
        app.buttons["phone-try-close"].click()
        XCTAssertFalse(app.descendants(matching: .any)["phone-try-picture"].waitForExistence(timeout: 3))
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
