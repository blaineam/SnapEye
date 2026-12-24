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

    func testProblemsWithoutAStopAreSavedWithProblems() throws {
        let dir = try folder(1_798_146_790, length: 10, problems: ["cam: its own file stopped at 4.0 s (the app could not write a picture (-1): The video file is not keeping up.); the program recording carried on"])
        let e = try XCTUnwrap(StudioRecordings.entry(folder: dir))
        XCTAssertEqual(e.status, .withProblems)
        XCTAssertTrue(e.reason?.contains("the program recording carried on") == true)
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
