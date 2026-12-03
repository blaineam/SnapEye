import XCTest
@testable import SnapEyeKit

final class CaptureTests: XCTestCase {
    func testAppleStyleName() {
        var cal = Calendar(identifier: .gregorian); cal.timeZone = TimeZone(identifier: "UTC")!
        let d = DateComponents(calendar: cal, timeZone: cal.timeZone, year: 2026, month: 12, day: 2, hour: 16, minute: 21, second: 33).date!
        XCTAssertEqual(CaptureNaming.name(kind: "Recording", ext: "mov", date: d, calendar: cal),
                       "SnapEye Recording 2026-12-02 at 4.21.33 PM.mov")
    }

    func testInboxHidesPartialFilesUntilFinished() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        let inbox = BroadcastInbox(directory: dir)
        let part = try inbox.newRecording()
        XCTAssertTrue(part.lastPathComponent.hasSuffix(".mov.part"))
        try Data("x".utf8).write(to: part)
        XCTAssertTrue(inbox.pending().isEmpty)
        let done = try inbox.finish(part)
        XCTAssertEqual(inbox.pending().map { $0.resolvingSymlinksInPath() }, [done.resolvingSymlinksInPath()])
        XCTAssertEqual(done.pathExtension, "mov")
    }

    func testSweepRemovesOnlyOldPartials() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        let inbox = BroadcastInbox(directory: dir)
        let part = try inbox.newRecording()
        try Data("x".utf8).write(to: part)
        inbox.sweepStale()
        XCTAssertTrue(FileManager.default.fileExists(atPath: part.path))
        inbox.sweepStale(now: Date().addingTimeInterval(2 * 86_400))
        XCTAssertFalse(FileManager.default.fileExists(atPath: part.path))
    }
}
