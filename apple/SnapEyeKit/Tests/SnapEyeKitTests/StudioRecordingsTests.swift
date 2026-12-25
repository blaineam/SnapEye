import XCTest
@testable import SnapEyeKit

/// Where Studio recordings are and what became of them (owner report 2026-12-24: "I can't find my recordings", and four of six
/// recordings that ended on their own).
final class StudioRecordingsTests: XCTestCase {
    private var root: URL!
    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("studio-recordings-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: root) }

    /// A folder the way the engine leaves one.
    @discardableResult
    private func folder(_ stamp: Int, length: Double?, program: Bool = true, problems: [String] = [], isoFiles: [String] = ["iso-cam-back.mp4"], manifest: Bool = true) throws -> URL {
        let dir = root.appendingPathComponent("SnapEye Studio \(stamp)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        if program { try Data(repeating: 1, count: 2_000).write(to: dir.appendingPathComponent("program.mp4")) }
        for f in isoFiles { try Data(repeating: 2, count: 500).write(to: dir.appendingPathComponent(f)) }
        if manifest, let length {
            let json: [String: Any] = ["version": 1, "length_us": Int(length * 1e6), "program": program ? "program.mp4" : NSNull(), "problems": problems]
            try JSONSerialization.data(withJSONObject: json).write(to: dir.appendingPathComponent("iso.json"))
        }
        return dir
    }

    func testListsEveryStudioRecordingNewestFirst() throws {
        try folder(1_798_146_664, length: 39.1)
        try folder(1_798_146_824, length: 16.1)
        let list = StudioRecordings.scan(root: root)
        XCTAssertEqual(list.map(\.id), ["SnapEye Studio 1798146824", "SnapEye Studio 1798146664"], "the folder's name carries the time it started")
        XCTAssertEqual(list[0].lengthSeconds ?? 0, 16.1, accuracy: 0.01)
        XCTAssertEqual(list[0].status, .complete)
        XCTAssertNil(list[0].reason)
        XCTAssertEqual(list[0].sourceFiles, 1)
        XCTAssertEqual(list[0].programURL?.lastPathComponent, "program.mp4")
        XCTAssertEqual(StudioRecordingEntry.clock(75), "1:15")
    }

    func testAnEmptyOrMissingFolderListsNothing() {
        XCTAssertEqual(StudioRecordings.scan(root: root), [])
        XCTAssertEqual(StudioRecordings.scan(root: root.appendingPathComponent("nope")), [])
    }

    func testARecordingThatStoppedOnItsOwnSaysSoWithTheReasonAndNoPaths() throws {
        let dir = try folder(1_798_146_759, length: 20.7, problems: [
            "recording stopped: the app could not write a picture to /var/mobile/Containers/Data/Application/X/Documents/SnapEye Studio/SnapEye Studio 1798146759/iso-picked-1.mp4 (-1): The video file is not keeping up.",
            "program: its own words",
        ])
        let e = try XCTUnwrap(StudioRecordings.entry(folder: dir))
        XCTAssertEqual(e.status, .stoppedEarly)
        XCTAssertTrue(e.stoppedReason?.contains("iso-picked-1.mp4 (-1): The video file is not keeping up.") == true, e.stoppedReason ?? "")
        XCTAssertFalse(e.reason?.contains("/var/mobile") == true, "the person needs file names, not the container's path")
        XCTAssertEqual(e.problems, ["program: its own words"], "the stop line is the reason, the rest are what else went wrong")
        XCTAssertTrue(e.reason?.contains("20:") == false)
    }

    /// The two recordings of 2026-12-25 12:06 and 12:11 (4K at 30): the card says the rate in words and how many were skipped.
    func testTheSavedCardSaysThePictureRateInWordsFromTheManifestAndFromTheEnginesOldSentence() throws {
        // A recording with the counts in its manifest.
        let dir = root.appendingPathComponent("SnapEye Studio 1798186264", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try Data(repeating: 1, count: 2_000).write(to: dir.appendingPathComponent("program.mp4"))
        let json: [String: Any] = ["version": 1, "length_us": 105_125_519, "program": "program.mp4", "program_pictures": 421, "program_expected": 3154,
                                   "problems": ["program: 2733 pictures were skipped to keep up (the program drew 421 of the 3154 its rate allows)"]]
        try JSONSerialization.data(withJSONObject: json).write(to: dir.appendingPathComponent("iso.json"))
        var e = try XCTUnwrap(StudioRecordings.entry(folder: dir))
        XCTAssertEqual(e.rateText, "4.0 pictures a second, 2733 skipped")
        // One from before the manifest carried the counts: the numbers come from the engine's sentence.
        let old = try folder(1_798_185_992, length: 111.273646, problems: ["program: 2397 pictures were skipped to keep up (the program drew 941 of the 3338 its rate allows)"])
        e = try XCTUnwrap(StudioRecordings.entry(folder: old))
        XCTAssertEqual(e.rateText, "8.5 pictures a second, 2397 skipped")
        // A recording that kept its rate says the rate only; one that does not say, says nothing.
        let ok = root.appendingPathComponent("SnapEye Studio 1798190000", isDirectory: true)
        try FileManager.default.createDirectory(at: ok, withIntermediateDirectories: true)
        try Data(repeating: 1, count: 2_000).write(to: ok.appendingPathComponent("program.mp4"))
        try JSONSerialization.data(withJSONObject: ["version": 1, "length_us": 60_000_000, "program": "program.mp4", "program_pictures": 1797, "program_expected": 1800, "problems": []] as [String: Any]).write(to: ok.appendingPathComponent("iso.json"))
        XCTAssertEqual(try XCTUnwrap(StudioRecordings.entry(folder: ok)).rateText, "30.0 pictures a second")
        XCTAssertNil(try XCTUnwrap(StudioRecordings.entry(folder: try folder(1_798_190_100, length: 20))).rateText)
    }

    func testProblemsWithoutAStopAreSavedWithProblems() throws {
        let dir = try folder(1_798_146_790, length: 10, problems: ["cam: its own file stopped at 4.0 s (the app could not write a picture (-1): The video file is not keeping up.); the program recording carried on"])
        let e = try XCTUnwrap(StudioRecordings.entry(folder: dir))
        XCTAssertEqual(e.status, .withProblems)
        XCTAssertTrue(e.reason?.contains("main recording was not affected") == true, e.reason ?? "")
        XCTAssertTrue(e.technicalDetails?.contains("the program recording carried on") == true, "the engine's words stay behind Details")
    }

    /// Owner recordings 2026-12-24 (1080p 30 and 4K 60, every source saved separately): three camera files died at 0.1 to 0.6 s.
    func testTheEncoderMemoryFailureReadsAsAPlainSentenceWithNoPathOrCode() {
        let raw = "cam-back: its own file stopped at 0.6 s (the app could not write a picture to /var/mobile/Containers/Data/Application/958E/Documents/SnapEye Studio/SnapEye Studio 1798157321/iso-cam-back.mp4 (-1): The video file has no picture memory. (5 pictures written, at 0.6 s of the recording, writer failed, The operation could not be completed [AVFoundationErrorDomain -11800; under it NSOSStatusErrorDomain -16364: The operation couldn’t be completed. (OSStatus error -16364.)], 0.7 s after it opened)); the program recording carried on. Nothing usable was kept of it"
        let p = StudioRecordingWords.plain(raw)
        XCTAssertEqual(p.sentence, "The back camera's own file stopped after 0.6 seconds because the phone ran out of video-encoding memory. The main recording was not affected.")
        for bad in ["/var", ".mp4", "-16364", "-11800", "AVFoundation", "OSStatus"] { XCTAssertFalse(p.sentence.contains(bad), bad) }
        XCTAssertEqual(p.details, raw)
        XCTAssertTrue(StudioRecordingWords.plain("tele: its own file stopped at 1.0 s (x (-1): The video file is not keeping up.)").sentence.contains("could not keep up"))
        XCTAssertEqual(StudioRecordingWords.plain("the picture stalled for 2.5 s at 10.0 s").sentence, "The picture froze for 2.5 seconds, 10.0 seconds in. The sound kept going.")
        XCTAssertEqual(StudioRecordingWords.plain("cam-front: 12 pictures were left out of its own file because the video encoder was behind (the first at 1.0 s); the file has gaps there").sentence,
                       "The front camera's own file is missing 12 pictures because the phone's video encoder was behind. The main recording was not affected.")
        XCTAssertEqual(StudioRecordingWords.plain("odd").sentence, "Something went wrong while this was recording.")
    }

    func testTheSavedCardShowsSentencesFirstAndKeepsTheEnginesTextForDetails() throws {
        let raw = "cam-back: its own file stopped at 0.1 s (the app could not write a picture to /var/mobile/x/iso-cam-back.mp4 (-1): The video file has no picture memory. [AVFoundationErrorDomain -11800; under it NSOSStatusErrorDomain -16364: x])"
        let dir = try folder(1_798_157_651, length: 27.3, problems: [raw])
        let e = try XCTUnwrap(StudioRecordings.entry(folder: dir))
        XCTAssertFalse(e.reason?.contains("-16364") == true || e.reason?.contains("iso-cam") == true, e.reason ?? "")
        XCTAssertTrue(e.technicalDetails?.contains("-16364") == true)
        XCTAssertFalse(e.technicalDetails?.contains("/var/mobile") == true, "paths are cut to file names even in the details")
    }

    func testAFolderThatWasNeverFinishedIsListedAsSuch() throws {
        // The app was closed while recording: files are there, the manifest is not.
        let dir = try folder(1_798_146_900, length: nil, manifest: false)
        let e = try XCTUnwrap(StudioRecordings.entry(folder: dir))
        XCTAssertEqual(e.status, .notFinished)
        XCTAssertNotNil(e.reason)
        XCTAssertFalse(e.finished)
    }

    func testAnEmptyProgramFileIsNoVideo() throws {
        let dir = try folder(1_798_146_950, length: 0.3, program: false, problems: ["program: no pictures were rendered"])
        try Data().write(to: dir.appendingPathComponent("program.mp4"))
        let e = try XCTUnwrap(StudioRecordings.entry(folder: dir))
        XCTAssertNil(e.programURL)
        XCTAssertEqual(e.status, .noVideo)
    }

    func testTheStateItemTheEngineSendsMakesTheSavedCard() throws {
        let dir = try folder(1_798_147_000, length: 12)
        let last = JSONValue.object(["seq": .number(1), "folder": .string(dir.path), "problems": .array([.string("x: a thing")]), "stopped": .string("the writer gave up")])
        let e = try XCTUnwrap(StudioRecordings.entry(fromLast: last))
        XCTAssertEqual(e.folder.lastPathComponent, "SnapEye Studio 1798147000")
        XCTAssertEqual(e.status, .stoppedEarly)
        XCTAssertEqual(e.stoppedReason, "the writer gave up")
        XCTAssertTrue(e.problems.contains("x: a thing"))
        XCTAssertNil(StudioRecordings.entry(fromLast: .object(["seq": .number(2)])), "no folder, no card")
    }

    func testTheWritersOwnWordsTravelAfterItsFileIsClosed() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("w-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let w = try MP4Writer(url: url, width: 64, height: 36, fps: 30, audio: false, tolerant: true)
        let handle = UnsafeMutableRawPointer(Unmanaged.passRetained(w).toOpaque())
        MP4WriterReasons.opened(w, handle: handle)
        XCTAssertEqual(MP4WriterReasons.reason(handle: handle), "", "a healthy writer has nothing to say")
        MP4WriterReasons.closed(handle: handle, words: "The video file could not be finished. [AVFoundationErrorDomain -11800]")
        XCTAssertTrue(MP4WriterReasons.reason(handle: handle).contains("-11800"), "kept for the call that asks after finish")
        XCTAssertEqual(MP4WriterReasons.reason(handle: handle), "", "and given once")
        Unmanaged<MP4Writer>.fromOpaque(handle).release()
        XCTAssertTrue(MP4WriterReasons.isTolerant(fileName: "iso-cam-back.mp4"))
        XCTAssertFalse(MP4WriterReasons.isTolerant(fileName: "program.mp4"), "the program file never skips a picture")
    }

    func testAWriterErrorIsDescribedWithDomainAndCode() {
        let inner = NSError(domain: NSOSStatusErrorDomain, code: -12_785)
        let e = NSError(domain: AVErrorDomainForTests, code: -11_800, userInfo: [NSLocalizedDescriptionKey: "The operation could not be completed", NSUnderlyingErrorKey: inner])
        let text = MP4Writer.describe(e) ?? ""
        XCTAssertTrue(text.contains("-11800") && text.contains("-12785") && text.contains("The operation could not be completed"), text)
        XCTAssertNil(MP4Writer.describe(nil))
    }
}

private let AVErrorDomainForTests = "AVFoundationErrorDomain"
