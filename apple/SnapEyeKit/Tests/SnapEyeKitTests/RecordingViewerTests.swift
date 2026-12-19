import XCTest
import CoreGraphics
@testable import SnapEyeKit

/// The recording viewer's arithmetic (design/RECORDING-VIEWER.md, sections 9 and 13.2).
final class RecordingViewerTests: XCTestCase {
    typealias V = RecordingViewer

    // 1. Tiles
    func testTileCountFillsTheStripAndStaysBetweenFourAndForty() {
        XCTAssertEqual(V.tileCount(width: 300, height: 48, aspect: 9.0 / 19.5), 14, "a tall recording needs many narrow tiles")
        XCTAssertEqual(V.tileCount(width: 4000, height: 48, aspect: 0.46), 40, "never more than forty")
        XCTAssertEqual(V.tileCount(width: 236, height: 48, aspect: 16.0 / 9), 4, "a wide recording floors at four")
        XCTAssertEqual(V.tileCount(width: 0, height: 48, aspect: 1), 4)
        XCTAssertEqual(V.tileCount(width: 300, height: 0, aspect: 1), 4)
        XCTAssertEqual(V.tileCount(width: 300, height: 48, aspect: -1), 4)
        XCTAssertEqual(V.tileCount(width: .nan, height: 48, aspect: 1), 4)
    }

    func testTileTimesAreCentredInTheirSlotsAndRise() {
        let t = V.tileTimes(duration: 6, count: 4)
        XCTAssertEqual(t, [0.75, 2.25, 3.75, 5.25])
        XCTAssertTrue(zip(t, t.dropFirst()).allSatisfy { $0 < $1 })
        XCTAssertEqual(V.tileTimes(duration: 0, count: 4), [])
        // Over an hour: forty tiles, their times only.
        XCTAssertEqual(V.tileTimes(duration: 4000, count: 40).count, 40)
        // Under a second: four tiles of nearly the same frame is fine.
        XCTAssertEqual(V.tileTimes(duration: 0.4, count: 4).count, 4)
    }

    // 2. The timeline, inset 16 pt at each end
    func testTimeZeroIsAtTheStartHandlesInnerEdgeAndTheEndAtTheEndHandles() {
        XCTAssertEqual(V.x(for: 0, duration: 6, width: 300), 16)
        XCTAssertEqual(V.x(for: 6, duration: 6, width: 300), 284)
        XCTAssertEqual(V.x(for: 3, duration: 6, width: 300), 150)
        XCTAssertEqual(V.time(forX: 16, duration: 6, width: 300), 0)
        XCTAssertEqual(V.time(forX: 284, duration: 6, width: 300), 6)
        XCTAssertEqual(V.time(forX: 150, duration: 6, width: 300), 3, accuracy: 1e-9)
    }

    func testPositionAndTimeRoundTripAndClamp() {
        for width in [236.0, 276, 300, 688] {
            for t in stride(from: 0.0, through: 6.0, by: 0.37) {
                let x = V.x(for: t, duration: 6, width: width)
                XCTAssertEqual(V.time(forX: x, duration: 6, width: width), t, accuracy: 1e-9)
                XCTAssertEqual(V.x(for: V.time(forX: x + 0.4, duration: 6, width: width), duration: 6, width: width), x + 0.4, accuracy: 0.5)
            }
        }
        XCTAssertEqual(V.time(forX: -50, duration: 6, width: 300), 0, "a touch in the leading inset is the start")
        XCTAssertEqual(V.time(forX: 5, duration: 6, width: 300), 0)
        XCTAssertEqual(V.time(forX: 999, duration: 6, width: 300), 6, "past the end is the end")
        XCTAssertEqual(V.x(for: -3, duration: 6, width: 300), 16)
        XCTAssertEqual(V.x(for: 60, duration: 6, width: 300), 284)
        XCTAssertEqual(V.time(forX: 100, duration: 0, width: 300), 0, "zero length gives 0")
        XCTAssertEqual(V.x(for: 1, duration: 0, width: 300), 16)
        XCTAssertEqual(V.time(forX: 10, duration: 6, width: 20), 0, "a strip with no room between the insets")
    }

    func testATapNearATickSnapsToTheNearestMark() {
        let marks = [1.0, 3.0, 5.0]
        let x3 = V.x(for: 3, duration: 6, width: 300)
        XCTAssertEqual(V.snap(x: x3, marks: marks, duration: 6, width: 300), 1)
        XCTAssertEqual(V.snap(x: x3 + 14, marks: marks, duration: 6, width: 300), 1, "within 14 pt")
        XCTAssertNil(V.snap(x: x3 + 15, marks: marks, duration: 6, width: 300), "a tap elsewhere seeks where it lands")
        XCTAssertNil(V.snap(x: 150, marks: [], duration: 6, width: 300))
        // Two marks 5 pt apart: the nearer one wins on either side of the midpoint.
        let a = 2.0, b = V.time(forX: V.x(for: 2, duration: 6, width: 300) + 5, duration: 6, width: 300)
        let xa = V.x(for: a, duration: 6, width: 300)
        XCTAssertEqual(V.snap(x: xa + 2, marks: [a, b], duration: 6, width: 300), 0)
        XCTAssertEqual(V.snap(x: xa + 3, marks: [a, b], duration: 6, width: 300), 1)
        XCTAssertEqual(V.snap(x: xa - 10, marks: [a, b], duration: 6, width: 300), 0)
        XCTAssertEqual(V.snap(x: xa + 5 + 10, marks: [a, b], duration: 6, width: 300), 1)
    }

    // 3. Frames
    func testFrameDurationAndSteppingClamp() {
        XCTAssertEqual(V.frameDuration(nominalFrameRate: 30), 1.0 / 30, accuracy: 1e-12)
        XCTAssertEqual(V.frameDuration(nominalFrameRate: 60), 1.0 / 60, accuracy: 1e-12)
        XCTAssertEqual(V.frameDuration(nominalFrameRate: 0), 1.0 / 30, accuracy: 1e-12)
        XCTAssertEqual(V.frameDuration(nominalFrameRate: .nan), 1.0 / 30, accuracy: 1e-12)
        XCTAssertEqual(V.frameDuration(nominalFrameRate: 1000), 1.0 / 120, accuracy: 1e-12)
        XCTAssertEqual(V.frameDuration(nominalFrameRate: 2), 1.0 / 10, accuracy: 1e-12)
        XCTAssertEqual(V.step(from: 1, frames: 1, frameDuration: 1.0 / 30, duration: 6), 1 + 1.0 / 30, accuracy: 1e-12)
        XCTAssertEqual(V.step(from: 0.01, frames: -1, frameDuration: 1.0 / 30, duration: 6), 0)
        XCTAssertEqual(V.step(from: 5.99, frames: 3, frameDuration: 1.0 / 30, duration: 6), 6)
    }

    // 4. Trim
    func testAHandleStopsHalfASecondFromTheOtherWhichNeverMoves() {
        let whole = V.Trim(duration: 6)
        XCTAssertFalse(whole.isCut); XCTAssertEqual(whole.length, 6)
        let a = whole.movingStart(to: 9)
        XCTAssertEqual(a.start, 5.5); XCTAssertEqual(a.end, 6, "the end handle did not move")
        let b = whole.movingStart(to: 2).movingEnd(to: 0)
        XCTAssertEqual(b.start, 2, "the start handle did not move"); XCTAssertEqual(b.end, 2.5)
        XCTAssertTrue(b.isCut)
        XCTAssertEqual(whole.movingStart(to: -4).start, 0)
        XCTAssertEqual(whole.movingEnd(to: 40).end, 6)
        XCTAssertTrue(whole.movingEnd(to: 5.9).isCut)
        XCTAssertEqual(b.clamp(0), 2); XCTAssertEqual(b.clamp(4), 2.5); XCTAssertEqual(b.clamp(2.2), 2.2)
    }

    func testAVeryShortRecordingKeepsItselfWholeAndCannotBeTrimmed() {
        let tiny = V.Trim(duration: 0.3)
        XCTAssertEqual(tiny.movingStart(to: 0.2).start, 0); XCTAssertEqual(tiny.movingEnd(to: 0.1).end, 0.3)
        XCTAssertFalse(tiny.movingStart(to: 0.2).isCut)
        XCTAssertFalse(V.canTrim(duration: 0.99)); XCTAssertTrue(V.canTrim(duration: 1)); XCTAssertFalse(V.canTrim(duration: .nan))
    }

    func testOnAnHourLongRecordingOnePointIsOverTenSecondsAndANudgeIsOneFrame() {
        let duration = 3600.0, width = 340.0, frame = V.frameDuration(nominalFrameRate: 60)
        let perPoint = V.time(forX: 101, duration: duration, width: width) - V.time(forX: 100, duration: duration, width: width)
        XCTAssertGreaterThan(perPoint, 10, "a drag cannot pick a moment")
        var trim = V.Trim(duration: duration).movingStart(to: 1200).movingEnd(to: 2400)
        trim = trim.nudging(.start, frames: 1, frameDuration: frame)
        XCTAssertEqual(trim.start, 1200 + frame, accuracy: 1e-9); XCTAssertEqual(trim.end, 2400)
        trim = trim.nudging(.end, frames: -3, frameDuration: frame)
        XCTAssertEqual(trim.end, 2400 - 3 * frame, accuracy: 1e-9); XCTAssertEqual(trim.start, 1200 + frame, accuracy: 1e-9)
        // The half-second minimum is far below one point here: the two handles are drawn in the same place.
        let closed = V.Trim(duration: duration).movingStart(to: 1800).movingEnd(to: 0)
        XCTAssertEqual(closed.length, 0.5, accuracy: 1e-9)
        XCTAssertLessThan(V.x(for: closed.end, duration: duration, width: width) - V.x(for: closed.start, duration: duration, width: width), 1)
    }

    func testWhichHandleATouchTakes() {
        XCTAssertEqual(V.grab(x: 20, startX: 16, endX: 284), .start)
        XCTAssertEqual(V.grab(x: 300, startX: 16, endX: 284), .end, "the handle is drawn outside its inner edge and answers there")
        XCTAssertEqual(V.grab(x: 150, startX: 16, endX: 284), .scrub)
        XCTAssertEqual(V.grab(x: 39, startX: 16, endX: 284), .scrub, "past the 22 pt reach")
        // Overlapping targets: the midpoint between the inner edges divides them.
        XCTAssertEqual(V.grab(x: 109, startX: 100, endX: 120), .start)
        XCTAssertEqual(V.grab(x: 111, startX: 100, endX: 120), .end)
        // Coinciding: the drag's direction decides.
        XCTAssertEqual(V.grab(x: 100, startX: 100, endX: 100.4), .either)
        XCTAssertEqual(V.resolve(.either, dx: -3), .start); XCTAssertEqual(V.resolve(.either, dx: 3), .end); XCTAssertNil(V.resolve(.either, dx: 0))
        XCTAssertEqual(V.resolve(.start, dx: 9), .start); XCTAssertNil(V.resolve(.scrub, dx: 9))
    }

    // 5. Marks
    func testMarksStayInOrderAndNoTwoShareAFrame() {
        let f = 1.0 / 30
        var marks = V.addMark(3, to: [], frameDuration: f)
        marks = V.addMark(1, to: marks, frameDuration: f)
        marks = V.addMark(5, to: marks, frameDuration: f)
        XCTAssertEqual(marks, [1, 3, 5])
        XCTAssertEqual(V.addMark(3 + f / 2, to: marks, frameDuration: f), marks, "within a frame of an existing mark")
        XCTAssertEqual(V.addMark(3 + 2 * f, to: marks, frameDuration: f).count, 4)
        XCTAssertEqual(V.markIndex(at: 3, marks: marks, within: f), 1)
        XCTAssertEqual(V.markIndex(at: 3 + f * 0.9, marks: marks, within: f), 1)
        XCTAssertNil(V.markIndex(at: 3 + f * 1.5, marks: marks, within: f), "a frame and a half away is not on the mark")
        XCTAssertEqual(V.removeMark(at: 1, from: marks), [1, 5])
        XCTAssertEqual(V.removeMark(at: 7, from: marks), marks)
    }

    // 6. Clock text
    func testClockText() {
        XCTAssertEqual(V.clock(0), "0:00.0")
        XCTAssertEqual(V.clock(3.44), "0:03.4")
        XCTAssertEqual(V.clock(0.3), "0:00.3")
        XCTAssertEqual(V.clock(65), "1:05.0")
        XCTAssertEqual(V.clock(3723), "1:02:03")
        XCTAssertEqual(V.clock(42.9, tenths: false), "0:42")
        XCTAssertEqual(V.clock(-1), "0:00.0"); XCTAssertEqual(V.clock(.nan), "0:00.0")
    }

    // 7. Titles
    func testTitlesNeverShowSnapEyesOwnLongFileNames() {
        XCTAssertEqual(V.title(forName: "SnapEye Recording 2026-12-05 at 3.14.07 PM"), .screenRecording)
        XCTAssertEqual(V.title(forName: "SnapEye Recording sample (trimmed)"), .trimmedCopy)
        XCTAssertEqual(V.title(forName: "SnapEye Recording sample (trimmed 3)"), .trimmedCopy)
        XCTAssertEqual(V.title(forName: "SnapEye Recording sample (trimmed) (trimmed 2)"), .trimmedCopy)
        XCTAssertEqual(V.title(forName: "Holiday clip"), .other("Holiday clip"))
        XCTAssertEqual(V.title(forName: "Holiday (trimmed)"), .other("Holiday (trimmed)"))
    }

    // 8. Trimmed names
    func testATrimmedCopyNeverTakesAnExistingName() {
        XCTAssertEqual(V.trimmedName(for: "A", existing: ["A"]), "A (trimmed)")
        XCTAssertEqual(V.trimmedName(for: "A", existing: ["A", "A (trimmed)"]), "A (trimmed 2)")
        XCTAssertEqual(V.trimmedName(for: "A", existing: ["A", "A (trimmed)", "A (trimmed 2)"]), "A (trimmed 3)")
        XCTAssertEqual(V.trimmedName(for: "A", existing: ["a (TRIMMED)"]), "A (trimmed 2)", "the disk does not tell cases apart")
        XCTAssertEqual(V.trimmedName(for: "A", existing: ["A (trimmed 2)"]), "A (trimmed)")
        // A copy of a copy does not stack the word (the same as Android).
        XCTAssertEqual(V.trimmedName(for: "A (trimmed)", existing: ["A", "A (trimmed)"]), "A (trimmed 2)")
        XCTAssertEqual(V.trimmedName(for: "A (trimmed 2)", existing: ["A (trimmed)", "A (trimmed 2)"]), "A (trimmed 3)")
        XCTAssertEqual(V.trimmedName(for: "A (trimmed) notes", existing: []), "A (trimmed) notes (trimmed)", "only a suffix is the word")
    }

    func testTheDiaryNamesAnErrorByDomainAndCodeNeverByItsWords() {
        let error = NSError(domain: NSCocoaErrorDomain, code: 513, userInfo: [NSLocalizedDescriptionKey: "The file \u{201C}SnapEye Recording 2026-12-19.mp4\u{201D} couldn\u{2019}t be removed"])
        XCTAssertEqual(V.diaryText(for: error), "NSCocoaErrorDomain 513")
        XCTAssertFalse(V.diaryText(for: error).contains("SnapEye"))
    }

    // 9. Poster moment
    func testThePosterIsTheFirstMomentThatIsNotDark() {
        XCTAssertEqual(V.posterTime(duration: 6) { _ in false }, 0, "bright at the start")
        XCTAssertEqual(V.posterTime(duration: 6) { $0 < 2 }, 2, "dark until two seconds")
        XCTAssertEqual(V.posterTime(duration: 6) { _ in true }, 0, "dark throughout: honestly dark")
        XCTAssertEqual(V.posterTime(duration: 6) { $0 < 2.5 }, 3)
        XCTAssertEqual(V.posterTimes(duration: 0.8), [0, 0.5])
        XCTAssertEqual(V.posterTimes(duration: 60), [0, 0.5, 1, 1.5, 2, 3])
        XCTAssertEqual(V.posterTimes(duration: 0), [0])
        XCTAssertTrue(V.isDark(luma: 0.099)); XCTAssertFalse(V.isDark(luma: 0.10)); XCTAssertTrue(V.isDark(luma: .nan))
    }

    // 10. What Delete removes
    private struct Sandbox {
        let root, library, caches, temporary: URL
        init() throws {
            root = FileManager.default.temporaryDirectory.appendingPathComponent("viewer-\(UUID().uuidString)", isDirectory: true)
            library = root.appendingPathComponent("library"); caches = root.appendingPathComponent("caches"); temporary = root.appendingPathComponent("stills")
            for d in [library, caches, temporary] { try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true) }
        }
        /// A recording with a thumbnail folder and a folder of shared stills.
        @discardableResult func add(_ fileName: String, bytes: Int = 100) throws -> URL {
            let file = library.appendingPathComponent(fileName)
            try Data(repeating: 7, count: bytes).write(to: file)
            let stamp = try XCTUnwrap(RecordingLibrary.Stamp.of(file))
            let cache = caches.appendingPathComponent(RecordingViewer.cacheKey(fileName: fileName, size: stamp.size, modified: stamp.modified))
            try FileManager.default.createDirectory(at: cache, withIntermediateDirectories: true)
            try Data([1]).write(to: cache.appendingPathComponent("poster.jpg"))
            let stills = RecordingViewer.stillsFolder(forFileName: fileName, temporary: temporary)
            try FileManager.default.createDirectory(at: stills, withIntermediateDirectories: true)
            try Data([1]).write(to: stills.appendingPathComponent("still 1.png"))
            return file
        }
        func everything() -> Set<String> {
            var out = Set<String>()
            for (label, dir) in [("library", library), ("caches", caches), ("stills", temporary)] {
                for name in (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? [] { out.insert(label + "/" + name.replacingOccurrences(of: #"-\d+-\d+$"#, with: "", options: .regularExpression)) }
            }
            return out
        }
        func remove() { try? FileManager.default.removeItem(at: root) }
    }

    func testDeleteRemovesTheRecordingItsThumbnailsAndItsSharedStillsAndNothingElse() throws {
        let box = try Sandbox(); defer { box.remove() }
        let file = try box.add("X.mp4")
        try box.add("X (trimmed).mp4")       // its trimmed copy: a recording of its own
        try box.add("Y.mp4")                 // another recording
        try box.add("X.mov")                 // the same name with another ending
        try box.add("X still 2.mp4")         // a file a person named so that it begins like one of X's stills
        try box.add("X.mp4-1-2.mp4")         // a file named like one of X's thumbnail folders
        // An older state of X.mp4 left a thumbnail folder behind: it is X's too.
        try FileManager.default.createDirectory(at: box.caches.appendingPathComponent("X.mp4-55-66"), withIntermediateDirectories: true)

        let plan = RecordingViewer.deletionPlan(forFile: file, caches: box.caches, temporary: box.temporary)
        XCTAssertEqual(plan.first, file, "the file itself comes first")
        XCTAssertEqual(plan.count, 4, "the file, two thumbnail folders, one folder of stills: \(plan.map(\.lastPathComponent))")
        XCTAssertEqual(Set(plan.dropFirst().map { $0.deletingLastPathComponent().lastPathComponent }), ["caches", "stills"])
        XCTAssertTrue(plan.dropFirst().allSatisfy { $0.lastPathComponent == "X.mp4" || $0.lastPathComponent.hasPrefix("X.mp4-") })

        let before = box.everything()
        XCTAssertEqual(RecordingLibrary.delete(file: file, expecting: RecordingLibrary.Stamp.of(file), caches: box.caches, temporary: box.temporary), .deleted)
        let after = box.everything()
        XCTAssertEqual(before.subtracting(after), ["library/X.mp4", "caches/X.mp4", "stills/X.mp4"], "exactly the recording and what belongs to it")
        for kept in ["X (trimmed).mp4", "Y.mp4", "X.mov", "X still 2.mp4", "X.mp4-1-2.mp4"] {
            XCTAssertTrue(after.contains("library/" + kept), kept); XCTAssertTrue(after.contains("caches/" + kept), kept); XCTAssertTrue(after.contains("stills/" + kept), kept)
        }
        // Again, on the file that is now missing: that counts as done, and nothing else goes.
        XCTAssertEqual(RecordingLibrary.delete(file: file, expecting: nil, caches: box.caches, temporary: box.temporary), .alreadyGone)
        XCTAssertEqual(box.everything(), after)
        XCTAssertTrue(RecordingLibrary.DeleteOutcome.alreadyGone.succeeded); XCTAssertTrue(RecordingLibrary.DeleteOutcome.deleted.succeeded)
    }

    func testAFileThatWasReplacedWhileTheQuestionWasOpenIsNotDeleted() throws {
        let box = try Sandbox(); defer { box.remove() }
        let file = try box.add("X.mp4")
        let asked = try XCTUnwrap(RecordingLibrary.Stamp.of(file))
        // Someone puts a different file of the same name there through the system's file browser.
        try Data(repeating: 9, count: 250).write(to: file)
        let outcome = RecordingLibrary.delete(file: file, expecting: asked, caches: box.caches, temporary: box.temporary)
        XCTAssertEqual(outcome, .changed); XCTAssertFalse(outcome.succeeded)
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path), "the replacement is kept")
        XCTAssertTrue(box.everything().contains("caches/X.mp4"), "and nothing of it was cleared")
    }

    func testAFileAlreadyGoneStillHasItsLeftoversCleared() throws {
        let box = try Sandbox(); defer { box.remove() }
        let file = try box.add("X.mp4"); try box.add("Y.mp4")
        try FileManager.default.removeItem(at: file)
        XCTAssertEqual(RecordingLibrary.delete(file: file, expecting: nil, caches: box.caches, temporary: box.temporary), .alreadyGone)
        XCTAssertEqual(box.everything(), ["library/Y.mp4", "caches/Y.mp4", "stills/Y.mp4"])
    }

    func testTheSweepRemovesOnlyWhatBelongsToRecordingsThatAreGone() throws {
        let box = try Sandbox(); defer { box.remove() }
        try box.add("X.mp4"); let gone = try box.add("Z-1.mp4")
        try FileManager.default.createDirectory(at: box.caches.appendingPathComponent("not ours"), withIntermediateDirectories: true)
        try FileManager.default.removeItem(at: gone)
        RecordingLibrary.sweep(caches: box.caches, temporary: box.temporary, keeping: ["X.mp4"])
        XCTAssertEqual(box.everything(), ["library/X.mp4", "caches/X.mp4", "stills/X.mp4", "caches/not ours"])
        XCTAssertEqual(V.fileName(ofCacheFolder: "Z-1.mp4-100-1765000000000"), "Z-1.mp4")
        XCTAssertNil(V.fileName(ofCacheFolder: "not ours"))
    }

    func testUnfinishedFilesAreNeverListed() throws {
        XCTAssertTrue(RecordingLibrary.isListed(URL(fileURLWithPath: "/x/SnapEye Recording a.mov")))
        XCTAssertTrue(RecordingLibrary.isListed(URL(fileURLWithPath: "/x/clip.MP4")))
        XCTAssertFalse(RecordingLibrary.isListed(URL(fileURLWithPath: "/x/SnapEye Recording a.mov.part")), "a broadcast still being written")
        XCTAssertFalse(RecordingLibrary.isListed(URL(fileURLWithPath: "/x/notes.txt")))
        // The hand-over folder: a file still being written is not handed over.
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("inbox-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let inbox = BroadcastInbox(directory: dir)
        let part = try inbox.newRecording()
        try Data([1, 2, 3]).write(to: part)
        XCTAssertEqual(inbox.pending(), [], "unfinished")
        let done = try inbox.finish(part)
        XCTAssertEqual(inbox.pending().map(\.lastPathComponent), [done.lastPathComponent])
    }

    // Layout (4.5)
    /// The six words at 11 pt in English, measured once: Share, Mark, Save frame, Trim, Save video, Delete.
    private let english = [30.0, 27, 58, 24, 58, 35]

    func testLayoutAtEverySupportedWindow() {
        // The smallest phone with the zoomed display setting, upright.
        var l = V.layout(window: CGSize(width: 320, height: 568), labelWidths: english)
        XCTAssertFalse(l.compact); XCTAssertEqual(l.topBarHeight, 52); XCTAssertEqual(l.timeRowHeight, 44); XCTAssertEqual(l.stripHeight, 48); XCTAssertEqual(l.toolbarHeight, 52)
        XCTAssertEqual(l.panelWidth, 304); XCTAssertEqual(l.toolbarWidth, 288); XCTAssertEqual(l.panelHeight, 176); XCTAssertEqual(l.stripWidth, 236)
        XCTAssertFalse(l.labels, "288 pt cannot hold the six words: icons only")
        XCTAssertEqual(l.titleLines, 2)
        XCTAssertEqual(l.buttonWidths.reduce(0, +), 288, accuracy: 1e-9)
        XCTAssertTrue(l.buttonWidths.dropLast().allSatisfy { $0 >= 44 }, "every target is at least 44 pt")
        XCTAssertGreaterThanOrEqual(l.buttonWidths.last! - V.deleteGap, 44)

        // The same phone on its side.
        l = V.layout(window: CGSize(width: 568, height: 320), labelWidths: english)
        XCTAssertTrue(l.compact); XCTAssertEqual(l.topBarHeight, 44); XCTAssertEqual(l.timeRowHeight, 0); XCTAssertEqual(l.stripHeight, 44); XCTAssertEqual(l.toolbarHeight, 44)
        XCTAssertEqual(l.panelHeight, 112, "8 + 44 + 8 + 44 + 8"); XCTAssertEqual(l.stripWidth, 276, "after play, two frame buttons and the time")
        XCTAssertTrue(l.labels, "beside their icons the six English words fit 536 pt")
        XCTAssertEqual(l.titleLines, 1)
        // Top bar and panel leave the middle of the picture clear: 8 + 44 above, 112 + 8 below, of 320.
        XCTAssertGreaterThan(320 - (8 + l.topBarHeight) - (l.panelHeight + 8), 140)

        l = V.layout(window: CGSize(width: 375, height: 667), labelWidths: english)
        XCTAssertFalse(l.compact); XCTAssertEqual(l.toolbarWidth, 343); XCTAssertTrue(l.labels, "English fits 343 pt")
        XCTAssertEqual(l.buttonWidths.reduce(0, +), 343, accuracy: 1e-9)
        XCTAssertFalse(V.layout(window: CGSize(width: 375, height: 667), labelWidths: english.map { $0 * 1.5 }).labels, "longer words in another language: icons only, never cut")

        l = V.layout(window: CGSize(width: 667, height: 375), labelWidths: english)
        XCTAssertTrue(l.compact); XCTAssertTrue(l.labels); XCTAssertEqual(l.stripWidth, 667 - 16 - 16 - 132 - 96 - 32)

        // A phone with a sensor housing on its side: the panel stays inside the safe area.
        l = V.layout(window: CGSize(width: 852, height: 393), safeArea: V.Insets(top: 0, leading: 59, bottom: 21, trailing: 59), labelWidths: english)
        XCTAssertEqual(l.panelWidth, 718)

        // A large tablet upright: three rows, 720 wide at most.
        l = V.layout(window: CGSize(width: 1024, height: 1366), labelWidths: english)
        XCTAssertFalse(l.compact); XCTAssertEqual(l.panelWidth, 720); XCTAssertTrue(l.labels); XCTAssertEqual(l.stripWidth, 704 - 52)

        // A 320 pt slide-over window on a tablet uses the phone rules by its own size.
        l = V.layout(window: CGSize(width: 320, height: 1000), labelWidths: english)
        XCTAssertFalse(l.compact); XCTAssertEqual(l.panelWidth, 304); XCTAssertFalse(l.labels)

        // No measurements: icons only.
        XCTAssertFalse(V.layout(window: CGSize(width: 1024, height: 768)).labels)
    }

    func testWithWordsEachButtonIsAtLeastAsWideAsItsWord() {
        let l = V.layout(window: CGSize(width: 375, height: 667), labelWidths: english)
        for (i, w) in english.enumerated() {
            let own = i == 5 ? l.buttonWidths[i] - V.deleteGap : l.buttonWidths[i]
            XCTAssertGreaterThanOrEqual(own, max(44, w + 12))
        }
        XCTAssertEqual(V.buttonWidth(labelWidth: 10, sideBySide: false), 44)
        XCTAssertEqual(V.buttonWidth(labelWidth: 60, sideBySide: false), 72)
        XCTAssertEqual(V.buttonWidth(labelWidth: 60, sideBySide: true), 100)
    }
}
