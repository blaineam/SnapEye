import XCTest
import UIKit

/// The Effects panel (design/STUDIO-EFFECTS.md 11): sources chosen by picture, the stage on top and whole, every tool in reach
/// without a swipe in portrait and in landscape, handles that follow the finger at any turn, and the summary read from the
/// engine. Each test also leaves named screenshots (`effects-…`) that CI collects into the `effects-gallery-<device>` artifact.
final class StudioEffectsUITests: XCTestCase {
    var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        executionTimeAllowance = 900
        XCUIDevice.shared.orientation = .portrait
    }

    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
        app?.terminate()
    }

    override func record(_ issue: XCTIssue) {
        if let app, !issue.compactDescription.contains("Thread running at") {
            let tree = app.debugDescription
            print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(tree)")
            let note = XCTAttachment(string: tree); note.name = "element tree"; note.lifetime = .keepAlways
            add(note)
            shot("failure-" + name.replacingOccurrences(of: " ", with: "_"))
        }
        super.record(issue)
    }

    // MARK: helpers

    var isPhone: Bool { UIDeviceIsPhone.value }
    var device: String { isPhone ? "iphone" : "ipad" }

    /// The sample studio, the Studio tab, and the Effects panel open on its stage.
    func openEffects(_ extra: [String] = []) {
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST", "-SNAPEYE_DEMO_STUDIO"] + extra
        app.launchEnvironment["SNAPEYE_STUDIO_CANVAS"] = "640x360"; app.launchEnvironment["SNAPEYE_STUDIO_FPS"] = "15"
        app.launchEnvironment["SNAPEYE_STUDIO_LIGHT"] = "1"
        app.launch()
        openStudioTab()
        let sample = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-strip-demo-'")).firstMatch
        XCTAssertTrue(sample.waitForExistence(timeout: 90), "the sample scenes are in the strip")
        let rail = app.buttons["studio-rail-effects"]
        XCTAssertTrue(rail.waitForExistence(timeout: 20), "the Effects rail button")
        rail.tap()
        XCTAssertTrue(stage.waitForExistence(timeout: 20), "the Effects panel opens on its stage")
    }

    /// The Studio tab: a bottom tab bar on iPhone; on iPad a floating top bar that may page ("Next Page") or a sidebar.
    func openStudioTab() {
        let byLabel = NSPredicate(format: "label == 'Studio'")
        for _ in 0..<6 {
            let b = app.buttons.matching(byLabel).firstMatch
            if b.waitForExistence(timeout: 5), b.isHittable {
                for _ in 0..<3 {
                    b.tap()
                    if XCTWaiter().wait(for: [expectation(for: NSPredicate(format: "isSelected == true"), evaluatedWith: b)], timeout: 4) == .completed { break }
                }
                return
            }
            let next = app.buttons["Next Page"]
            if next.exists, next.isHittable { next.tap() } else { break }
        }
        let toggle = app.buttons["ToggleSideBar"]
        if toggle.exists { toggle.tap() }
        let anywhere = app.descendants(matching: .any).matching(byLabel).firstMatch
        XCTAssertTrue(anywhere.waitForExistence(timeout: 5), "no Studio tab")
        anywhere.tap()
    }

    var stage: XCUIElement { app.descendants(matching: .any)["studio-picture-stage"] }
    var summary: XCUIElement { app.staticTexts["studio-picture-summary"] }
    var tiles: XCUIElementQuery { app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'studio-picture-source-'")) }
    func tile(_ id: String) -> XCUIElement { app.buttons["studio-picture-source-" + id] }
    func button(_ id: String) -> XCUIElement { reached(app.buttons["studio-picture-" + id]) }
    func edge(_ side: String) -> XCUIElement { reached(app.descendants(matching: .any)["studio-picture-edge-" + side]) }

    /// A phone's panel floats (under the picture upright, beside it on its side) and is shorter than the Effects column
    /// (STUDIO-PHONE-PANELS: the long panels scroll and expand), so a control is brought into reach the way a person does: expand the
    /// panel, scroll it. On iPad and the Mac the panel holds the whole column and this does nothing.
    var upright: Bool { isPhone }
    @discardableResult func reached(_ e: XCUIElement) -> XCUIElement {
        guard upright, e.waitForExistence(timeout: 10) else { return e }
        // A swipe starts in the panel's own side margin, and PanelReach moves its start clear of the picture stage and its handles
        // (44 pt squares reaching 22 pt beyond the stage, so the margin itself is theirs beside the picture): a swipe that began on
        // a handle cropped the picture, in landscape the bottom 90%.
        PanelReach.reach(app, e, dx: 0.005)
        return e
    }
    var selectedTile: XCUIElement { tiles.matching(NSPredicate(format: "isSelected == true")).firstMatch }

    func said(_ part: String, _ timeout: TimeInterval = 15) -> Bool {
        let p = expectation(for: NSPredicate(format: "label CONTAINS %@", part), evaluatedWith: summary)
        return XCTWaiter().wait(for: [p], timeout: timeout) == .completed
    }
    /// "Showing 75 by 100 percent…" as (75, 100).
    func kept() -> (w: Int, h: Int)? {
        let n = summary.label.split(whereSeparator: { !$0.isNumber }).compactMap { Int($0) }
        return n.count >= 2 ? (n[0], n[1]) : nil
    }
    /// The simulator's screenshot is always in the portrait buffer; a landscape one is turned upright so the gallery reads.
    func shot(_ name: String) {
        let image = XCUIScreen.main.screenshot().image
        let o = XCUIDevice.shared.orientation
        guard o.isLandscape, image.size.width < image.size.height else {
            keep(image, name); return
        }
        let size = CGSize(width: image.size.height, height: image.size.width)
        let format = UIGraphicsImageRendererFormat(); format.scale = image.scale
        let upright = UIGraphicsImageRenderer(size: size, format: format).image { c in
            c.cgContext.translateBy(x: size.width / 2, y: size.height / 2)
            c.cgContext.rotate(by: o == .landscapeLeft ? -.pi / 2 : .pi / 2)
            image.draw(in: CGRect(x: -image.size.width / 2, y: -image.size.height / 2, width: image.size.width, height: image.size.height))
        }
        keep(upright, name)
    }
    func keep(_ image: UIImage, _ name: String) {
        let a = XCTAttachment(data: image.pngData() ?? Data(), uniformTypeIdentifier: "public.png")
        a.name = name; a.lifetime = .keepAlways
        add(a)
    }
    /// Wait out a turn of the device (the sheet lays itself out again).
    func turn(_ o: UIDeviceOrientation) {
        XCUIDevice.shared.orientation = o
        Thread.sleep(forTimeInterval: 1.5)
    }
    /// Choosing the source is the first thing a person does in Effects, so the source tiles are the top of the panel and must be
    /// in reach the moment it opens, before anything is scrolled (STUDIO-EFFECTS: sources first, then stage, then tools). The rest
    /// of the column is brought into reach the way a person does it on a phone's panel (see `reached`).
    func assertSourcesInReachAtRest(_ how: String, file: StaticString = #filePath, line: UInt = #line) {
        let tile = selectedTile
        XCTAssertTrue(tile.waitForExistence(timeout: 10), "\(how): a source tile is selected", file: file, line: line)
        XCTAssertTrue(tile.isHittable, "\(how): \(tile.identifier) \(tile.frame) is in reach at rest, before any swipe", file: file, line: line)
    }
    /// `a` lies above `b` in the column. Both frames are read together, with `b` in reach: a scrolling panel moves them both, so
    /// frames read before and after a scroll are not comparable.
    func assertAbove(_ a: XCUIElement, _ b: XCUIElement, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        reached(b)
        if !a.exists { reached(a) }
        let fa = a.frame, fb = b.frame
        XCTAssertTrue(a.exists && b.exists, "\(what): both can be measured (\(fa), \(fb))", file: file, line: line)
        XCTAssertLessThanOrEqual(fa.maxY, fb.minY + 1, what, file: file, line: line)
    }
    /// Every part of the panel a person needs, in reach (the tiles at rest, the rest by scrolling the panel on a phone).
    func assertEverythingInReach(_ how: String, file: StaticString = #filePath, line: UInt = #line) {
        assertSourcesInReachAtRest(how, file: file, line: line)
        for e in [stage, button("left"), button("right"), button("mirror"), button("original"), button("reset"),
                  app.descendants(matching: .any)["studio-picture-straighten"]] {
            XCTAssertTrue(e.waitForExistence(timeout: 5), "\(how): \(e) is there", file: file, line: line)
            reached(e)
            XCTAssertTrue(e.isHittable, "\(how): \(e.identifier) is in reach", file: file, line: line)
        }
        reached(stage)
        let window = app.windows.firstMatch.frame
        XCTAssertTrue(window.contains(stage.frame.insetBy(dx: 1, dy: 1)), "\(how): the stage is whole on screen (\(stage.frame) in \(window))", file: file, line: line)
        if !isPhone {
            XCTAssertEqual(app.scrollViews.containing(.any, identifier: "studio-picture-straighten").count, 0,
                           "\(how): the tools are not in a scrolling list", file: file, line: line)
        }
    }
    /// Drag from the middle of `e` by (dx, dy) points.
    func drag(_ e: XCUIElement, dx: CGFloat, dy: CGFloat) {
        let start = e.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        start.press(forDuration: 0.15, thenDragTo: start.withOffset(CGVector(dx: dx, dy: dy)))
    }
    func reset() {
        let r = button("reset")
        if r.isEnabled { r.tap() }
        XCTAssertTrue(said("Showing 100 by 100"), "reset puts it back")
        XCTAssertTrue(said("turned 0°"), "reset puts it back")
    }

    // MARK: tests

    /// The line under Straighten ("Used in ..." and Reset) is the end of the panel's content: scrolled to the end it lies whole
    /// inside the panel, clear of its rounded bottom (it was cut off at the edge: the panel's content was given a guessed height).
    /// Same rules as every panel test (PanelReach): a swipe starts clear of the crop handles, the line ends 40 pt above the bottom.
    private func assertTheLastLineIsWhole(_ what: String) {
        let panel = app.descendants(matching: .any)["studio-panel-effects"]
        let used = app.descendants(matching: .any)["studio-picture-used"], reset = app.buttons["studio-picture-reset"]
        XCTAssertTrue(used.waitForExistence(timeout: 20), "\(what): the line under Straighten exists")
        XCTAssertTrue(PanelReach.reach(app, used, dx: 0.02), "\(what): the line under Straighten can be scrolled into reach")
        XCTAssertTrue(PanelReach.reach(app, reset, dx: 0.02), "\(what): Reset can be scrolled into reach")
        // Then all the way to the end: nothing more to reveal, and the last line still whole with room under it.
        let list = app.scrollViews.containing(.any, identifier: "studio-picture-used").firstMatch
        if list.exists { for _ in 0..<3 { PanelReach.scroll(list, by: 400, dx: 0.02, avoiding: PanelReach.hazards(app)) } }
        Thread.sleep(forTimeInterval: 0.6)
        let pf = panel.frame
        for e in [used, reset] {
            let f = e.frame
            XCTAssertGreaterThanOrEqual(f.minY, pf.minY, "\(what): \(e.identifier) \(f) is not above the panel \(pf)")
            XCTAssertLessThanOrEqual(f.maxY, pf.maxY - 16, "\(what): \(e.identifier) \(f) is whole, with room under it, inside the panel \(pf)")
            XCTAssertTrue(PanelReach.isInside(e, panel), "\(what): \(e.identifier) is inside the panel in reach")
        }
        shot("effects-last-line-" + what.replacingOccurrences(of: " ", with: "-"))
    }

    func testTheLineUnderStraightenIsWholeAtTheEndOfTheScroll() {
        openEffects()
        assertTheLastLineIsWhole("default")
    }

    func testTheLineUnderStraightenIsWholeWithLargeText() {
        openEffects(["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityL"])
        assertTheLastLineIsWhole("large text")
    }

    func testTheLineUnderStraightenIsWholeInGerman() {
        openEffects(["-AppleLanguages", "(de)", "-AppleLocale", "de"])
        assertTheLastLineIsWhole("german")
    }

    /// 1 and 2: only sources worth framing, by picture; the Next one chosen; in portrait everything is in reach, the stage above the tools.
    func testSourcesAreChosenByPictureAndEverythingFitsInPortrait() {
        openEffects()
        for id in ["demo-wide", "demo-host", "demo-guest", "demo-desk"] {
            XCTAssertTrue(tile(id).waitForExistence(timeout: 10), "a tile for the sample camera \(id)")
        }
        for id in ["pause_card", "visualizer", "demo-single", "demo-wide-s", "demo-two-up", "demo-pip", "demo-screen", "demo-title"] {
            XCTAssertFalse(tile(id).exists, "no tile for \(id): it is not a picture to frame")
        }
        XCTAssertEqual(tiles.matching(NSPredicate(format: "label == 'Title card'")).count, 1, "Title card is offered once")
        // Every camera tile shows its own picture within a minute.
        for id in ["demo-wide", "demo-host", "demo-guest", "demo-desk"] {
            let has = expectation(for: NSPredicate(format: "NOT (value CONTAINS 'no picture yet')"), evaluatedWith: tile(id))
            XCTAssertEqual(XCTWaiter().wait(for: [has], timeout: 60), .completed, "\(id) shows its picture")
        }
        if tiles.matching(NSPredicate(format: "value CONTAINS 'next'")).count > 0 {
            XCTAssertTrue((selectedTile.value as? String ?? "").contains("next"), "the panel opens on the Next source")
        }
        assertEverythingInReach("portrait")
        assertAbove(stage, app.buttons["studio-picture-left"], "the stage is above the tools")
        assertAbove(selectedTile, stage, "the tiles are above the stage")
        Thread.sleep(forTimeInterval: 1)
        shot("effects-\(device)-portrait")
    }

    /// 3: landscape is a layout of its own: on a phone the stage on the left and the tools on the right, everything in reach,
    /// Done there, and turning back keeps the pick.
    func testLandscapeKeepsEverythingInReach() {
        openEffects()
        let other = tiles.matching(NSPredicate(format: "isSelected == false")).firstMatch
        XCTAssertTrue(other.waitForExistence(timeout: 10))
        let picked = other.identifier
        other.tap()
        XCTAssertTrue(tile(String(picked.dropFirst("studio-picture-source-".count))).isSelected, "the pick took")
        turn(.landscapeLeft)
        XCTAssertTrue(stage.waitForExistence(timeout: 10))
        assertEverythingInReach("landscape")
        if isPhone {
            // The floating panel beside the picture is 248 to 340 wide (STUDIO-PHONE-PANELS 4), too narrow for the two-column form:
            // it holds the portrait column, which scrolls like the upright one.
            assertAbove(stage, app.buttons["studio-picture-left"], "the stage is above the tools")
        } else {
            assertAbove(stage, app.buttons["studio-picture-left"], "the floating panel keeps its column")
        }
        let done = app.buttons["studio-panel-close"]
        XCTAssertTrue(done.exists && done.isHittable, "Done or Close is in reach")
        Thread.sleep(forTimeInterval: 1)
        shot("effects-\(device)-landscape")
        // Crop on the landscape stage, from the right edge as seen.
        let l = edge("left"), r = edge("right")
        drag(r, dx: -(r.frame.midX - l.frame.midX) * 0.2, dy: 0)
        let cropped = expectation(for: NSPredicate { _, _ in (75...85).contains(self.kept()?.w ?? 0) && self.kept()?.h == 100 }, evaluatedWith: nil)
        XCTAssertEqual(XCTWaiter().wait(for: [cropped], timeout: 15), .completed, "the right edge trims a fifth: \(summary.label)")
        Thread.sleep(forTimeInterval: 1)
        shot("effects-\(device)-landscape-cropped")
        turn(.portrait)
        XCTAssertTrue(app.buttons[picked].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons[picked].isSelected, "the pick survives the turn")
        reset()
    }

    /// 4 to 7: an edge drag crops; after Rotate right the edge on top trims the width; Rotate, Mirror and Reset say so in the
    /// summary; Original compares without sending anything.
    func testHandlesFollowTheFingerAndTheToolsDoWhatTheySay() {
        openEffects()
        XCTAssertTrue(said("Showing"), "the summary is there")
        reset()
        // 4: the left edge in by a quarter of the picture.
        let l = edge("left"), r = edge("right")
        XCTAssertTrue(l.waitForExistence(timeout: 10) && r.exists, "the edges are there")
        drag(l, dx: (r.frame.midX - l.frame.midX) * 0.25, dy: 0)
        let first = expectation(for: NSPredicate { _, _ in (self.kept()?.w ?? 100) < 90 }, evaluatedWith: nil)
        XCTAssertEqual(XCTWaiter().wait(for: [first], timeout: 15), .completed, "the crop arrived: \(summary.label)")
        let k = kept()
        XCTAssertTrue((70...80).contains(k?.w ?? 0), "a quarter in keeps 70 to 80 percent: \(summary.label)")
        XCTAssertEqual(k?.h, 100)
        XCTAssertTrue(app.descendants(matching: .any)["studio-picture-readout"].exists, "the readout says what is kept")
        Thread.sleep(forTimeInterval: 1)
        shot("effects-\(device)-portrait-cropped")
        reset()

        // 5: Rotate right, then the edge seen on top, dragged down, trims what is now on top: the source's left, so the kept width.
        button("right").tap()
        XCTAssertTrue(said("turned 90"), "rotate right turns it a quarter")
        let top = edge("top"), bottom = edge("bottom")
        XCTAssertTrue(top.waitForExistence(timeout: 5))
        drag(top, dx: 0, dy: (bottom.frame.midY - top.frame.midY) * 0.25)
        let trimmed = expectation(for: NSPredicate { _, _ in (self.kept()?.w ?? 100) < 90 }, evaluatedWith: nil)
        XCTAssertEqual(XCTWaiter().wait(for: [trimmed], timeout: 15), .completed, "after Rotate right the top edge trims the width: \(summary.label)")
        XCTAssertEqual(kept()?.h, 100, "and not the height")
        reset()

        // 6: Rotate, Mirror (a button with a selected state), Reset (then disabled).
        button("right").tap()
        XCTAssertTrue(said("turned 90"))
        button("mirror").tap()
        XCTAssertTrue(said("mirrored"), "mirror shows in the summary")
        let on = expectation(for: NSPredicate(format: "isSelected == true"), evaluatedWith: button("mirror"))
        XCTAssertEqual(XCTWaiter().wait(for: [on], timeout: 10), .completed, "Mirror shows it is on")
        reset()
        let off = expectation(for: NSPredicate(format: "isEnabled == false"), evaluatedWith: button("reset"))
        XCTAssertEqual(XCTWaiter().wait(for: [off], timeout: 10), .completed, "nothing to reset")

        // 7: Original changes the stage only.
        let before = summary.label
        button("original").tap()
        XCTAssertTrue(button("original").isSelected)
        Thread.sleep(forTimeInterval: 1)
        XCTAssertEqual(summary.label, before, "Original sends nothing")
        button("original").tap()
        XCTAssertFalse(button("original").isSelected)

        // The source on air: its badge says when a change lands.
        let live = tiles.matching(NSPredicate(format: "value CONTAINS 'on air'")).firstMatch
        if live.exists {
            live.tap()
            let badge = app.descendants(matching: .any)["studio-picture-badge"]
            XCTAssertTrue(badge.waitForExistence(timeout: 5), "an on-air badge")
            XCTAssertTrue(badge.label.contains("when you let go"), "it says when a change lands: \(badge.label)")
            Thread.sleep(forTimeInterval: 1)
            if isPhone { shot("effects-onair") }
        }
    }

    /// The panel at the largest text sizes and in German: labels wrap, the tools reflow, nothing is cut off (gallery only on a phone).
    func testLargeTypeAndGermanStillFit() throws {
        try XCTSkipUnless(isPhone, "the phone sheet is the tight case")
        openEffects(["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityL"])
        XCTAssertTrue(button("right").waitForExistence(timeout: 10))
        XCTAssertTrue(reached(stage).isHittable, "the stage is on screen at large type")
        Thread.sleep(forTimeInterval: 2)
        shot("effects-large-type")
        app.terminate()
        openEffects(["-AppleLanguages", "(de)", "-AppleLocale", "de_DE"])
        assertEverythingInReach("German")
        Thread.sleep(forTimeInterval: 2)
        shot("effects-german-portrait")
    }
}

/// Whether the tests run on a phone (decided once from the simulator's own idiom).
enum UIDeviceIsPhone {
    static let value: Bool = UIDevice.current.userInterfaceIdiom == .phone
}
