import XCTest
import UIKit

/// The recording viewer (design/RECORDING-VIEWER.md, 13.3), on the iPhone and the iPad lanes, upright and on its side.
/// Every test starts from an emptied library with its own generated recordings (`-SNAPEYE_RESET_LIBRARY` and the seed
/// arguments) and opens rows by their exact names. The pictures it takes on the way go to the folder named by SNAPEYE_VIEWER_SHOTS
/// (the CI job uploads it as the gallery `recording-gallery-<device>`), named `<device>-<orientation>-<state>.png`.
final class RecordingViewerUITests: XCTestCase {
    var app: XCUIApplication!
    let wide = "SnapEye Recording sample.mp4"      // 320 x 180, 6 s: red, green, blue, white, red, green
    let tall = "SnapEye Recording tall.mp4"        // 180 x 390, 6 s: three seconds of near-black, then green, blue, white
    let broken = "SnapEye Recording broken.mp4"    // not a video at all
    /// The tall clip's first moment that is not dark.
    let tallPoster = 3.0

    override func setUp() {
        continueAfterFailure = false
        executionTimeAllowance = 900
        XCUIDevice.shared.orientation = .portrait
    }

    override func tearDown() {
        // Later tests assume an upright device.
        XCUIDevice.shared.orientation = .portrait
        app?.terminate()
    }

    /// On any failed assertion, print the element tree, so a CI log says what exists.
    override func record(_ issue: XCTIssue) {
        if issue.compactDescription.contains("Thread running at") || app == nil { super.record(issue); return }
        let tree = app.debugDescription
        print("UITREE-ON-FAILURE: \(issue.compactDescription)\n\(tree)")
        let note = XCTAttachment(string: tree); note.name = "element tree"; note.lifetime = .keepAlways
        add(note)
        super.record(issue)
    }

    // MARK: Helpers

    func launch(_ seeds: [String] = ["-SNAPEYE_SEED_RECORDING", "-SNAPEYE_SEED_TALL"], reset: Bool = true, extra: [String] = []) {
        app?.terminate()
        app = XCUIApplication()
        app.launchArguments = ["-SNAPEYE_UITEST"] + (reset ? ["-SNAPEYE_RESET_LIBRARY"] : []) + seeds + ["-SNAPEYE_TAB", "capture"] + extra
        app.launch()
        XCTAssertTrue(app.buttons["record-screen"].waitForExistence(timeout: 60), "the Capture tab")
    }

    func el(_ id: String) -> XCUIElement { app.descendants(matching: .any).matching(identifier: id).firstMatch }
    func row(_ file: String) -> XCUIElement { app.buttons["recording-" + file] }
    var rows: XCUIElementQuery { app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'recording-' AND NOT identifier BEGINSWITH 'recording-more-'")) }
    var window: CGRect { app.windows.firstMatch.frame }
    var landscape: Bool { window.width > window.height }
    var device: String { UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone" }

    @discardableResult
    func wait(_ what: String, timeout: TimeInterval = 20, file: StaticString = #filePath, line: UInt = #line, until condition: () -> Bool) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end { if condition() { return true }; Thread.sleep(forTimeInterval: 0.2) }
        let ok = condition()
        XCTAssertTrue(ok, what, file: file, line: line)
        return ok
    }

    /// Opens a recording from the list and waits until it can be played (or says why it cannot).
    func open(_ file: String, playable: Bool = true, line: UInt = #line) {
        XCTAssertTrue(row(file).waitForExistence(timeout: 90), "\(file) is listed", line: line)
        row(file).tap()
        XCTAssertTrue(app.buttons["player-done"].waitForExistence(timeout: 30), "the viewer opened", line: line)
        if playable { wait("the recording is ready to play", timeout: 60, line: line) { self.app.buttons["player-play"].isEnabled } }
    }

    func done() {
        app.buttons["player-done"].tap()
        wait("the viewer closed") { !self.app.buttons["player-done"].exists }
    }

    /// Where a moment sits on the filmstrip: time runs linearly between the strip's two 16 pt insets.
    func stripX(_ fraction: Double) -> CGVector {
        let w = Double(el("player-scrub").frame.width)
        return CGVector(dx: (16 + fraction * (w - 32)) / w, dy: 0.5)
    }
    func seek(_ fraction: Double) { el("player-scrub").coordinate(withNormalizedOffset: stripX(fraction)).tap() }
    /// A touch in the strip's leading inset is the very start.
    func seekToStart() { let strip = el("player-scrub"); strip.coordinate(withNormalizedOffset: CGVector(dx: 6 / Double(strip.frame.width), dy: 0.5)).tap() }
    /// Where the last Play began (the app gives it as the play button's value under UI test).
    func playedFrom() -> Double { Double((app.buttons["player-play"].value as? String) ?? "") ?? -2 }
    /// The playhead's exact time (the app gives it as the time text's value under UI test).
    func time() -> Double { Double((el("player-time").value as? String) ?? "") ?? -1 }
    func press(_ id: String) { el(id).coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap() }
    func noteContains(_ text: String, timeout: TimeInterval = 30, line: UInt = #line) {
        wait("the note says \"\(text)\" (it says \"\(app.staticTexts["player-note"].exists ? app.staticTexts["player-note"].label : "nothing")\")", timeout: timeout, line: line) {
            self.app.staticTexts["player-note"].exists && self.app.staticTexts["player-note"].label.contains(text)
        }
    }

    func turn(_ orientation: UIDeviceOrientation) {
        XCUIDevice.shared.orientation = orientation
        let wantLandscape = orientation != .portrait
        wait("the window turned", timeout: 20) { self.landscape == wantLandscape }
        Thread.sleep(forTimeInterval: 1)
    }

    /// The screen as it is seen: a device on its side hands its picture over in upright pixels.
    func screen() -> UIImage {
        var shot = XCUIScreen.main.screenshot().image
        let format = UIGraphicsImageRendererFormat(); format.scale = shot.scale
        if shot.imageOrientation != .up {
            let marked = shot
            shot = UIGraphicsImageRenderer(size: marked.size, format: format).image { _ in marked.draw(in: CGRect(origin: .zero, size: marked.size)) }
        }
        if landscape, shot.size.width < shot.size.height {
            let tall = shot, size = CGSize(width: tall.size.height, height: tall.size.width)
            shot = UIGraphicsImageRenderer(size: size, format: format).image { ctx in
                ctx.cgContext.translateBy(x: 0, y: size.height); ctx.cgContext.rotate(by: -.pi / 2)
                tall.draw(in: CGRect(x: 0, y: 0, width: size.height, height: size.width))
            }
        }
        return shot
    }

    /// Saves a gallery picture (and attaches it to the result).
    func shot(_ state: String, wait seconds: TimeInterval = 1) {
        Thread.sleep(forTimeInterval: seconds)
        let image = screen()
        let name = "\(device)-\(landscape ? "landscape" : "portrait")-\(state)"
        let attachment = XCTAttachment(image: image); attachment.name = name; attachment.lifetime = .keepAlways
        add(attachment)
        guard let path = ProcessInfo.processInfo.environment["SNAPEYE_VIEWER_SHOTS"], !path.isEmpty, let png = image.pngData() else { return }
        let dir = URL(fileURLWithPath: path)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try? png.write(to: dir.appendingPathComponent(name + ".png"))
    }

    /// The colour on screen at a point of the window, 0...255.
    func colour(at point: CGPoint) -> (r: Int, g: Int, b: Int) {
        let image = screen()
        guard let cg = image.cgImage else { return (0, 0, 0) }
        let sx = CGFloat(cg.width) / window.width, sy = CGFloat(cg.height) / window.height
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        // The bitmap's origin is its bottom-left corner; the screen's is its top-left.
        ctx.draw(cg, in: CGRect(x: -point.x * sx, y: -(CGFloat(cg.height) - point.y * sy - 1), width: CGFloat(cg.width), height: CGFloat(cg.height)))
        return (Int(px[0]), Int(px[1]), Int(px[2]))
    }
    func luma(_ c: (r: Int, g: Int, b: Int)) -> Double { (0.2126 * Double(c.r) + 0.7152 * Double(c.g) + 0.0722 * Double(c.b)) / 255 }
    var centre: CGPoint { CGPoint(x: window.midX, y: window.midY) }

    let toolbar = ["player-share", "player-mark", "player-save-frame", "player-trim", "player-save-photos", "player-delete"]

    /// The whole chrome is on screen, in reach, and nothing lies over anything else; the video is the size of the window.
    func assertTheViewerFitsTheWindow(_ what: String, line: UInt = #line) {
        let w = window
        let scrolling = app.scrollViews.allElementsBoundByIndex.filter { $0.exists && $0.isHittable }
        XCTAssertTrue(scrolling.isEmpty, "\(what): nothing in the viewer scrolls", line: line)
        let video = el("player-video").frame
        // The element's reported frame stops at the safe area on some systems although the picture is drawn to every edge (the
        // chrome-hidden gallery pictures show it): the frame must lie in the window and miss it by no more than the system's bars.
        XCTAssertTrue(w.insetBy(dx: -0.5, dy: -0.5).contains(video), "\(what): the video is inside the window (\(video) in \(w))", line: line)
        XCTAssertTrue(video.insetBy(dx: -64, dy: -64).contains(w), "\(what): the video fills the window to its safe area (\(video) in \(w))", line: line)
        var frames: [(String, CGRect)] = []
        for id in ["player-done", "player-play", "player-frame-back", "player-frame-forward", "player-scrub"] + toolbar {
            let e = el(id)
            XCTAssertTrue(e.exists, "\(what): \(id) is there", line: line)
            XCTAssertTrue(e.isHittable, "\(what): \(id) can be pressed", line: line)
            XCTAssertTrue(w.insetBy(dx: -0.5, dy: -0.5).contains(e.frame), "\(what): \(id) is inside the window (\(e.frame))", line: line)
            if id != "player-scrub" { XCTAssertGreaterThanOrEqual(min(e.frame.width, e.frame.height), 43.5, "\(what): \(id) is large enough to press (\(e.frame))", line: line) }
            frames.append((id, e.frame))
        }
        frames.append(("player-time", el("player-time").frame))
        for i in frames.indices { for j in frames.indices where j > i {
            let over = frames[i].1.intersection(frames[j].1)
            XCTAssertFalse(!over.isNull && over.width > 0.5 && over.height > 0.5, "\(what): \(frames[i].0) and \(frames[j].0) overlap (\(frames[i].1), \(frames[j].1))", line: line)
        } }
        let top = el("player-top-bar").frame, panel = el("player-bottom-panel").frame
        XCTAssertFalse(top.isEmpty || panel.isEmpty, "\(what): both bars are there", line: line)
        XCTAssertGreaterThanOrEqual(panel.minY - top.maxY, 0, "\(what): the top bar and the bottom panel do not meet", line: line)
        XCTAssertTrue(w.insetBy(dx: -0.5, dy: -0.5).contains(top) && w.insetBy(dx: -0.5, dy: -0.5).contains(panel), "\(what): both bars are inside the window", line: line)
        // Delete stands apart from its neighbour.
        let delete = el("player-delete").frame, neighbour = el("player-save-photos").frame
        XCTAssertGreaterThanOrEqual(delete.minX - neighbour.maxX, 8, "\(what): Delete does not touch the button beside it", line: line)
    }

    // MARK: Tests

    func testTheViewerFillsTheScreenAndNeverScrolls() {
        launch()
        open(tall)
        assertTheViewerFitsTheWindow("tall, upright")
        shot("tall-open")
        turn(.landscapeLeft)
        XCTAssertTrue(app.buttons["player-done"].exists, "turning the device keeps the viewer open")
        assertTheViewerFitsTheWindow("tall, on its side")
        shot("tall-open")
        turn(.portrait)
        // Playing: the playhead runs along the strip.
        app.buttons["player-play"].tap()
        wait("it plays", timeout: 30) { self.time() > 3.5 }
        XCTAssertEqual(app.buttons["player-play"].label, "Pause")
        shot("tall-playing", wait: 0)
        app.buttons["player-play"].tap()
        wait("it pauses") { self.app.buttons["player-play"].label == "Play" }
        done()

        open(wide)
        assertTheViewerFitsTheWindow("wide, upright")
        shot("wide-open")
        turn(.landscapeLeft)
        assertTheViewerFitsTheWindow("wide, on its side")
        shot("wide-open")
        // Playing to the end pauses there; Play then starts again from the beginning.
        seek(0.9)
        app.buttons["player-play"].tap()
        wait("it stops at the end", timeout: 30) { self.app.buttons["player-play"].label == "Play" && self.time() > 5.9 }
        shot("wide-end")
        app.buttons["player-play"].tap()
        wait("Play at the end starts again from the beginning", timeout: 20) { let t = self.time(); return t >= 0 && t < 3 }
        app.buttons["player-play"].tap()
    }

    /// The standing proof for the black-preview finding: a recording that begins on a dark screen opens on its first moment
    /// that is not dark, drawn large, and its true first frame is still there to see.
    func testTheViewerOpensOnAPictureNotABlackFrame() {
        launch()
        open(tall)
        XCTAssertEqual(time(), tallPoster, accuracy: 0.05, "it opens past the dark lead, at the poster moment")
        var opened = colour(at: centre)
        wait("the picture it opens on is not a black frame but the clip's green (it is \(opened))") { opened = self.colour(at: self.centre); return self.luma(opened) > 0.25 && opened.g > 120 }
        // The first Play after opening shows the recording from its beginning, not from the poster moment.
        app.buttons["player-play"].tap()
        XCTAssertEqual(playedFrom(), 0, accuracy: 0.0005, "the first Play began at 0:00, not at the poster moment")
        wait("it is playing", timeout: 20) { self.time() > 0.2 }
        app.buttons["player-play"].tap()
        wait("it pauses") { self.app.buttons["player-play"].label == "Play" }
        // The true first frame, for comparison: dark, as the recording really begins.
        seekToStart()
        wait("the playhead is at the start") { self.time() == 0 }
        var start = colour(at: centre)
        wait("the recording's own first frame is dark (it is \(start))") { start = self.colour(at: self.centre); return self.luma(start) < 0.10 }
        shot("tall-first-frame")
        // After a touch, Play runs from the playhead as usual.
        seek(0.75)
        let from = time()
        app.buttons["player-play"].tap()
        XCTAssertEqual(playedFrom(), from, accuracy: 0.0005, "after a touch, Play runs from the playhead")
        wait("it plays from the playhead", timeout: 20) { self.time() > from }
        app.buttons["player-play"].tap()
        done()

        // A recording that starts on a picture opens on it, at 0.
        open(wide)
        XCTAssertEqual(time(), 0, accuracy: 0.001)
        var red = colour(at: centre)
        wait("the wide clip opens on its red first frame (it is \(red))") { red = self.colour(at: self.centre); return red.r > 150 && red.g < 110 && red.b < 110 }
    }

    func testTappingTheVideoHidesAndShowsTheControls() {
        launch()
        open(tall)
        let before = el("player-video").frame
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        wait("the controls are gone") { !self.app.buttons["player-done"].exists && !self.el("player-toolbar").exists && !self.el("player-scrub").exists }
        XCTAssertEqual(el("player-video").frame.width, before.width, accuracy: 1, "the video did not change width")
        // The picture is drawn to every edge, under the status bar and the home indicator too (paused: one flat colour).
        let mid = colour(at: centre)
        for corner in [CGPoint(x: window.midX, y: 3), CGPoint(x: window.midX, y: window.maxY - 4)] {
            let c = colour(at: corner)
            XCTAssertLessThan(abs(c.r - mid.r) + abs(c.g - mid.g) + abs(c.b - mid.b), 40, "the picture reaches the edge at \(corner): \(c) against \(mid)")
        }
        shot("chrome-hidden")
        turn(.landscapeLeft)
        XCTAssertFalse(app.buttons["player-done"].exists, "still hidden after turning")
        shot("chrome-hidden")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(app.buttons["player-done"].waitForExistence(timeout: 10), "a tap brings the controls back")
        XCTAssertTrue(el("player-toolbar").exists)
    }

    func testTheTitleIsShortAndReadable() {
        launch()
        XCTAssertTrue(row(wide).waitForExistence(timeout: 90))
        XCTAssertTrue(row(wide).label.contains("Screen recording"), "the list names it plainly: \(row(wide).label)")
        XCTAssertFalse(row(wide).label.contains("SnapEye Recording"), "not by its file name")
        wait("the row shows how long it is", timeout: 60) { self.row(self.wide).label.contains("0:06") }
        open(wide)
        let title = el("player-title").label
        XCTAssertTrue(title.contains("Screen recording"), title)
        XCTAssertTrue(title.contains("0:06"), "with its length: \(title)")
        XCTAssertFalse(title.contains(".mp4") || title.contains("SnapEye Recording sample"), title)
    }

    func testAMarkShowsATickAndTheTickJumpsToIt() {
        launch()
        open(wide)
        seek(0.3)
        let marked = time()
        XCTAssertEqual(marked, 1.8, accuracy: 0.1, "a tap on the strip seeks to that place")
        press("player-mark")
        let tick = app.buttons["player-mark-0"]
        XCTAssertTrue(tick.waitForExistence(timeout: 10), "a tick appears on the filmstrip")
        let strip = el("player-scrub").frame
        XCTAssertEqual(tick.frame.midX, strip.minX + 16 + 0.3 * (strip.width - 32), accuracy: 3, "the tick is where the moment is")
        noteContains("Marked")
        XCTAssertEqual(el("player-mark").label, "Remove mark", "on a mark the button removes it")
        seek(0.8)
        wait("away from the mark the button adds") { self.el("player-mark").label == "Mark this moment" }
        // The tick takes the playhead exactly back to the mark.
        tick.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        wait("the tick jumps to its mark (\(marked))") { abs(self.time() - marked) < 0.002 }
        XCTAssertEqual(el("player-mark").label, "Remove mark")
        for f in [0.55, 0.8] { seek(f); press("player-mark") }
        XCTAssertTrue(app.buttons["player-mark-2"].waitForExistence(timeout: 10), "three marks, three ticks")
        XCTAssertTrue(app.buttons["player-save-marked"].exists, "the marked frames can be saved in one go")
        shot("marks")
        turn(.landscapeLeft)
        XCTAssertTrue(app.buttons["player-mark-2"].exists, "the marks are kept when the device is turned")
        XCTAssertTrue(app.buttons["player-save-marked"].isHittable)
        XCTAssertGreaterThan(app.buttons["player-save-marked"].frame.width, 150, "on its side the chip still has its words, not an icon and a number")
        shot("marks")
        turn(.portrait)
        // Remove one: land on its tick, press the same button.
        seek(0.95); press("player-mark")
        XCTAssertTrue(app.buttons["player-mark-3"].waitForExistence(timeout: 10), "a fourth tick")
        app.buttons["player-mark-3"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        wait("on the last mark") { self.el("player-mark").label == "Remove mark" }
        press("player-mark")
        wait("the tick is gone") { !self.app.buttons["player-mark-3"].exists }
        noteContains("Mark removed")
        XCTAssertTrue(app.buttons["player-mark-2"].exists)
    }

    func testAMarkMadeWhilePlayingAddsAndDoesNotPauseIt() {
        launch(["-SNAPEYE_SEED_LONG"])
        open("SnapEye Recording long.mp4")
        app.buttons["player-play"].tap()
        wait("it plays", timeout: 30) { self.app.buttons["player-play"].label == "Pause" }
        press("player-mark")
        XCTAssertEqual(app.buttons["player-play"].label, "Pause", "marking does not pause playback")
        // Judged once paused, so the check does not race a moving playhead or a snapshot of a busy screen.
        app.buttons["player-play"].tap()
        wait("it pauses") { self.app.buttons["player-play"].label == "Play" }
        let count = el("player-save-marked").value as? String ?? "none"
        XCTAssertTrue(app.buttons["player-mark-0"].waitForExistence(timeout: 20), "a mark made while playing (the chip counts \(count), the playhead is at \(time()))")
        XCTAssertGreaterThan(time(), 0, "it was playing")
    }

    func testFrameStepsMoveOneFrame() {
        launch()
        open(wide)
        seek(0.5)
        let from = time()
        app.buttons["player-frame-forward"].tap()
        wait("forward moves on") { self.time() > from + 0.005 }
        let stepped = time()
        XCTAssertLessThan(stepped - from, 0.1, "by one frame, not more")
        app.buttons["player-frame-back"].tap()
        wait("back returns to the frame it left") { self.time() < stepped - 0.005 && abs(self.time() - from) < 0.04 }
    }

    func testTrimWithTheHandlesSavesACopy() {
        launch()
        open(wide)
        press("player-trim")
        let save = app.buttons["player-trim-save"]
        XCTAssertTrue(save.waitForExistence(timeout: 10), "Trim mode has its own row")
        XCTAssertFalse(save.isEnabled, "nothing to save until a handle moves")
        XCTAssertFalse(app.buttons["player-done"].exists, "Done is hidden in Trim mode")
        XCTAssertFalse(el("player-toolbar").exists, "the toolbar gave way")
        XCTAssertTrue(el("player-trim-length").label.contains("Keeps"), el("player-trim-length").label)
        /// The two handles and the playhead (the app gives them as the length text's value under UI test).
        func handles() -> (start: Double, end: Double, playhead: Double) {
            let n = ((el("player-trim-length").value as? String) ?? "").split(separator: " ").compactMap { Double($0) }
            return n.count == 3 ? (n[0], n[1], n[2]) : (-1, -1, -1)
        }
        func drag(_ id: String, to fraction: Double) {
            let strip = el("player-scrub")
            el(id).coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 0.2, thenDragTo: strip.coordinate(withNormalizedOffset: stripX(fraction)))
        }
        drag("player-trim-start", to: 0.25)
        drag("player-trim-end", to: 0.75)
        var h = handles()
        XCTAssertEqual(h.start, 1.5, accuracy: 0.25, "the start handle went where it was dragged"); XCTAssertEqual(h.end, 4.5, accuracy: 0.25)
        XCTAssertTrue(save.isEnabled, "a moved handle gives something to save")
        XCTAssertEqual(h.playhead, h.end, accuracy: 0.001, "the playhead rides on the handle and stays where it is let go")
        // The frame-step buttons nudge the handle last touched by one frame.
        app.buttons["player-frame-forward"].tap()
        wait("the end handle moved one frame") { abs(handles().end - (h.end + 1.0 / 30)) < 0.004 }
        XCTAssertEqual(handles().start, h.start, accuracy: 0.0005, "the other handle did not move")
        XCTAssertTrue(el("player-trim-original").exists, "the screen says the original is kept")
        XCTAssertEqual(el("player-trim-original").label, "The original is kept.")
        shot("trim")
        turn(.landscapeLeft)
        h = handles()
        XCTAssertEqual(h.start, 1.5, accuracy: 0.25, "Trim mode and its handles are kept when the device is turned")
        XCTAssertTrue(save.isHittable && app.buttons["player-trim-cancel"].isHittable)
        XCTAssertTrue(el("player-trim-original").exists, "also in a short window, between Cancel and Save")
        shot("trim")
        turn(.portrait)
        // Cancel leaves the mode and saves nothing.
        app.buttons["player-trim-cancel"].tap()
        XCTAssertTrue(el("player-toolbar").waitForExistence(timeout: 10), "the toolbar is back")
        XCTAssertTrue(app.buttons["player-done"].exists)
        // Again, and save.
        press("player-trim")
        XCTAssertTrue(save.waitForExistence(timeout: 10))
        XCTAssertFalse(save.isEnabled, "the handles start at the two ends again")
        drag("player-trim-start", to: 0.5)
        save.tap()
        noteContains("trimmed", timeout: 90)
        shot("trim-saved", wait: 0.3)
        XCTAssertTrue(el("player-toolbar").waitForExistence(timeout: 10), "saving ends Trim mode")
        XCTAssertFalse(el("player-unplayable").exists)
        done()
        let copy = row("SnapEye Recording sample (trimmed).mp4")
        XCTAssertTrue(copy.waitForExistence(timeout: 20), "the copy is listed")
        XCTAssertTrue(copy.label.contains("Trimmed copy"), copy.label)
        XCTAssertTrue(row(wide).exists, "beside the original")
        XCTAssertFalse(row("SnapEye Recording sample (trimmed 2).mp4").exists, "Cancel saved nothing")
        wait("the copy's row shows its own length", timeout: 60) { copy.label.contains("0:03") || copy.label.contains("0:02") }
    }

    func testDeleteAsksFirstAndCancelKeepsTheRecording() {
        launch()
        open(tall)
        press("player-delete")
        // The question is the viewer's own dark card (a system alert is light and takes the app's other accent).
        let card = el("player-delete-question")
        XCTAssertTrue(card.waitForExistence(timeout: 10), "Delete asks first")
        func words() -> String { card.staticTexts.allElementsBoundByIndex.map(\.label).joined(separator: " | ") }
        XCTAssertTrue(words().contains("Delete this recording?"), words())
        XCTAssertTrue(words().contains("The screen recording from"), "it says which recording: \(words())")
        XCTAssertFalse(words().contains("Screen recording,"), "as a sentence, not a comma-joined list: \(words())")
        XCTAssertTrue(words().contains("0:06"), "and how long it is: \(words())")
        XCTAssertTrue(words().contains("removed from this device") && words().contains("trimmed copies, are kept"), "what is lost and what is kept: \(words())")
        XCTAssertTrue(words().contains("cannot be undone"), words())
        XCTAssertFalse(words().contains("Marks"), "no word about marks when there are none")
        XCTAssertTrue(app.buttons["player-delete-confirm"].exists && app.buttons["player-delete-cancel"].exists)
        XCTAssertEqual(app.buttons["player-delete-confirm"].label, "Delete recording"); XCTAssertEqual(app.buttons["player-delete-cancel"].label, "Cancel")
        shot("delete-confirm")
        app.buttons["player-delete-cancel"].tap()
        wait("the question closed") { !card.exists }
        XCTAssertTrue(app.buttons["player-done"].waitForExistence(timeout: 10), "Cancel leaves the viewer open")
        XCTAssertTrue(app.buttons["player-play"].isEnabled, "and the recording playable")
        // With a mark, the question says the mark goes too.
        press("player-mark")
        XCTAssertTrue(app.buttons["player-mark-0"].waitForExistence(timeout: 10))
        press("player-delete")
        XCTAssertTrue(card.waitForExistence(timeout: 10))
        XCTAssertTrue(words().contains("Marks you have not saved as stills are lost too."), words())
        shot("delete-confirm-marks")
        app.buttons["player-delete-cancel"].tap()
        wait("the question closed") { !card.exists }
        XCTAssertTrue(app.buttons["player-mark-0"].waitForExistence(timeout: 10), "the mark is still there")
        done()
        XCTAssertTrue(row(tall).exists, "the recording is still listed")
    }

    func testDeleteRemovesTheRecordingFromTheListAndTheDisk() {
        launch()
        XCTAssertTrue(row(tall).waitForExistence(timeout: 90) && row(wide).waitForExistence(timeout: 30))
        let before = rows.count
        open(tall)
        press("player-delete")
        let confirm = app.buttons["player-delete-confirm"]
        XCTAssertTrue(confirm.waitForExistence(timeout: 10))
        confirm.tap()
        // The viewer closes by itself, and never shows the recording as broken or missing on the way.
        let end = Date().addingTimeInterval(30)
        while Date() < end, app.buttons["player-done"].exists {
            XCTAssertFalse(el("player-unplayable").exists, "the viewer never draws a recording whose file is gone")
            Thread.sleep(forTimeInterval: 0.1)
        }
        XCTAssertFalse(app.buttons["player-done"].exists, "the viewer closed")
        wait("the row is gone") { !self.row(self.tall).exists }
        XCTAssertEqual(rows.count, before - 1, "one row fewer")
        XCTAssertTrue(row(wide).exists, "the other recording is untouched")
        XCTAssertFalse(app.staticTexts["capture-message"].exists, "no complaint")
        // Start again without placing the tall recording: the list is read from the folder, so the file really left the disk.
        launch(["-SNAPEYE_SEED_RECORDING"], reset: false)
        XCTAssertTrue(row(wide).waitForExistence(timeout: 90))
        XCTAssertFalse(row(tall).exists, "the deleted recording is not on the disk")
    }

    func testDeleteFromTheListAsksFirst() {
        launch()
        XCTAssertTrue(row(tall).waitForExistence(timeout: 90) && row(wide).waitForExistence(timeout: 30))
        // Each row shows the recording's poster: the wide clip's red, the tall clip's green from past its dark lead.
        func thumbnail(_ file: String) -> (r: Int, g: Int, b: Int) { let f = row(file).frame; return colour(at: CGPoint(x: f.minX + 24, y: f.midY)) }
        wait("the rows show their pictures", timeout: 90) {
            let red = thumbnail(self.wide), green = thumbnail(self.tall)
            return red.r > 150 && red.g < 110 && green.g > 120 && green.r < 110
        }
        let more = app.buttons["recording-more-" + tall]
        XCTAssertTrue(more.exists && more.isHittable, "each row has a quiet menu")
        let alert = app.alerts.firstMatch
        shot("list", wait: 0.5)
        func openQuestion(picture: Bool = false) {
            more.tap()
            let item = app.buttons["Delete recording"]
            wait("the menu offers Delete recording") { item.exists && item.isHittable }
            if picture { shot("list-menu", wait: 0.5) }
            item.tap()
            XCTAssertTrue(alert.waitForExistence(timeout: 15), "it asks first")
        }
        openQuestion(picture: true)
        let words = alert.staticTexts.allElementsBoundByIndex.map(\.label).joined(separator: " | ")
        XCTAssertTrue(words.contains("screen recording") && words.contains("cannot be undone"), words)
        shot("list-delete-confirm")
        alert.buttons["Cancel"].tap()
        wait("the question closed") { !alert.exists }
        XCTAssertTrue(row(tall).exists, "Cancel keeps the recording")
        openQuestion()
        alert.buttons["Delete recording"].tap()
        wait("the row is gone") { !self.row(self.tall).exists }
        XCTAssertTrue(row(wide).exists, "only that recording went")
        XCTAssertFalse(app.buttons["player-done"].exists, "nothing was opened")
    }

    func testABrokenRecordingSaysSoAndCanBeDeleted() {
        launch(["-SNAPEYE_SEED_RECORDING", "-SNAPEYE_SEED_BROKEN"])
        open(broken, playable: false)
        XCTAssertTrue(el("player-unplayable").waitForExistence(timeout: 30), "it says the recording cannot be played")
        XCTAssertTrue(el("player-unplayable").label.contains("cannot be played"), el("player-unplayable").label)
        // The panel keeps only what still works: no strip, play, steps or time, no Mark, Frame, Trim or Photos.
        for id in ["player-play", "player-frame-back", "player-frame-forward", "player-scrub", "player-time", "player-mark", "player-save-frame", "player-trim", "player-save-photos"] {
            XCTAssertFalse(el(id).exists, "\(id) is not offered for a recording that cannot be played")
        }
        XCTAssertTrue(el("player-share").exists && el("player-share").isHittable, "it can still be shared")
        XCTAssertTrue(el("player-delete").isEnabled, "it can still be deleted")
        shot("unplayable")
        turn(.landscapeLeft)
        XCTAssertTrue(el("player-delete").isHittable && el("player-share").isHittable && app.buttons["player-done"].isHittable, "and in reach on its side")
        shot("unplayable")
        turn(.portrait)
        press("player-delete")
        let confirm = app.buttons["player-delete-confirm"]
        XCTAssertTrue(confirm.waitForExistence(timeout: 10))
        confirm.tap()
        wait("the viewer closed and the row is gone", timeout: 30) { !self.app.buttons["player-done"].exists && !self.row(self.broken).exists }
        XCTAssertTrue(row(wide).exists)
    }

    /// Share opens the system's sheet for the recording (on a wide screen it is a popover and needs a place to point at;
    /// without one the app would stop here).
    func testSharingOpensTheSystemsSheet() {
        launch()
        open(wide)
        el("player-share").tap()
        let recording = app.buttons["Share recording"], frames = app.buttons["Share marked frames"]
        wait("Share is a menu of two items") { recording.exists && recording.isHittable && frames.exists }
        XCTAssertFalse(frames.isEnabled, "the marked frames wait until there is a mark")
        shot("share-menu", wait: 0.3)
        recording.tap()
        let sheet = [app.otherElements["ActivityListView"], app.navigationBars["UIActivityContentView"], app.collectionViews.cells["Copy"], app.buttons["Copy"],
                     app.otherElements["PopoverDismissRegion"], app.sheets.firstMatch]
        wait("the system's share sheet opened", timeout: 30) { sheet.contains { $0.exists } || !self.app.buttons["player-done"].isHittable }
        XCTAssertEqual(app.state, .runningForeground, "the app is still running")
        // Close it: its own close button, or a touch outside it.
        for attempt in 0..<6 where !(app.buttons["player-done"].exists && app.buttons["player-done"].isHittable) {
            let close = app.buttons.matching(NSPredicate(format: "label == 'Close' OR identifier == 'Close' OR identifier == 'close'")).firstMatch
            if close.exists, close.isHittable { close.tap() }
            else if attempt % 2 == 0 { app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.08)).tap() }
            else { app.swipeDown(velocity: .fast) }
            Thread.sleep(forTimeInterval: 1.5)
        }
        wait("the viewer is back in reach") { self.app.buttons["player-done"].exists && self.app.buttons["player-done"].isHittable }
        XCTAssertTrue(app.buttons["player-play"].isEnabled)
    }

    /// Saving to Photos, with a stand-in for the library (a test cannot answer the system's question): what each save says,
    /// what is said when access is off, and that the other actions wait while a save runs.
    func testSavingFramesAndTheRecordingToPhotos() {
        launch(extra: ["-SNAPEYE_PHOTOS", "allow"])
        open(wide)
        press("player-save-frame")
        noteContains("Saved 1 frame to Photos.")
        for f in [0.3, 0.6] { seek(f); press("player-mark") }
        XCTAssertTrue(app.buttons["player-mark-1"].waitForExistence(timeout: 10))
        app.buttons["player-save-marked"].tap()
        noteContains("Saved 2 frames to Photos.")
        press("player-save-photos")
        noteContains("Saved the recording to Photos.")
        XCTAssertFalse(app.buttons["player-note-settings"].exists)

        launch(extra: ["-SNAPEYE_PHOTOS", "deny"])
        open(wide)
        press("player-save-frame")
        noteContains("Photos access is off, so the frames couldn't be saved.")
        let settings = app.buttons["player-note-settings"]
        XCTAssertTrue(settings.exists && settings.isHittable, "the note offers Open Settings")
        XCTAssertEqual(settings.label, "Open Settings")
        press("player-save-photos")
        noteContains("Photos access is off, so the recording couldn't be saved.")
        XCTAssertTrue(settings.exists && settings.isHittable)

        launch(extra: ["-SNAPEYE_PHOTOS", "slow"])
        open(wide)
        press("player-save-photos")
        wait("the other actions wait while the save runs", timeout: 5) { !self.el("player-delete").isEnabled }
        XCTAssertFalse(el("player-trim").isEnabled)
        shot("saving", wait: 0)
        noteContains("Saved the recording to Photos.")
        XCTAssertTrue(el("player-delete").isEnabled && el("player-trim").isEnabled, "and are back when it is done")
    }

    /// At the first accessibility text size everything still fits, upright and on its side, with no scrolling.
    func testTheViewerFitsAtALargeTextSize() throws {
        launch(extra: ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityM"])
        open(tall)
        assertTheViewerFitsTheWindow("large text, upright")
        shot("large-text")
        turn(.landscapeLeft)
        assertTheViewerFitsTheWindow("large text, on its side")
        shot("large-text")
    }

    /// The words of two other languages are longer or shorter than English: everything still fits and nothing is cut, and the
    /// new words (the original is kept, the delete question) are said in them. Pictures for the gallery.
    func testTheViewerInGermanAndJapaneseFitsAndSpeaksThem() {
        for (language, locale) in [("de", "de_DE"), ("ja", "ja_JP")] {
            launch(extra: ["-AppleLanguages", "(\(language))", "-AppleLocale", locale])
            open(tall)
            assertTheViewerFitsTheWindow("\(language), upright")
            shot("tall-open-\(language)")
            press("player-trim")
            XCTAssertTrue(el("player-trim-original").waitForExistence(timeout: 10), "\(language): Trim mode says the original is kept")
            XCTAssertNotEqual(el("player-trim-original").label, "The original is kept.", "\(language): in its own words")
            shot("trim-\(language)")
            app.buttons["player-trim-cancel"].tap()
            XCTAssertTrue(el("player-toolbar").waitForExistence(timeout: 10))
            press("player-delete")
            let card = el("player-delete-question")
            XCTAssertTrue(card.waitForExistence(timeout: 10), "\(language): Delete asks first")
            XCTAssertNotEqual(app.buttons["player-delete-confirm"].label, "Delete recording", "\(language): in its own words")
            shot("delete-confirm-\(language)")
            app.buttons["player-delete-cancel"].tap()
            wait("the question closed") { !card.exists }
            turn(.landscapeLeft)
            assertTheViewerFitsTheWindow("\(language), on its side")
            shot("tall-open-\(language)")
            turn(.portrait)
        }
    }
}
