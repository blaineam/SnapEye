import XCTest
@testable import SnapEyeKit

/// A video the person picked is never shown under a made-up name.
final class ClipNamesTests: XCTestCase {
    func testMadeUpNamesAreRecognisedAndRealOnesAreNot() {
        for machine in ["picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA", "9a42acfb-76bd-425e-8c98-fc58a9df02da", "picked-9a42acfb-76bd-425e-8c98-fc58a9df02da-2",
                        "picked-9A42ACFB-...", "picked-9A42ACFB", "", "  "] {
            XCTAssertTrue(ClipNames.isMachineName(machine), machine)
        }
        for real in ["IMG_1234", "Product demo", "picked a good one", "Interview 2", "clip", "9A42", "2026-12-24 intro"] {
            XCTAssertFalse(ClipNames.isMachineName(real), real)
        }
    }

    func testTheFilesOwnNameIsKeptAndAMadeUpOneBecomesVideoAndTheDate() {
        let date = Date(timeIntervalSince1970: 1_798_185_600)
        XCTAssertEqual(ClipNames.readable("IMG_1234", date: date), "IMG_1234")
        let made = ClipNames.readable("picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA", date: date)
        XCTAssertTrue(made.hasPrefix("Video "), made)
        XCTAssertFalse(made.contains("picked"), made)
        XCTAssertEqual(ClipNames.readable("9a42acfb-76bd-425e-8c98-fc58a9df02da", date: nil), "Video")
    }

    func testClipsAnOlderBuildNamedPickedAreShownAsVideoWithTheirDateAndKeepTheirIDs() throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA-\(UUID().uuidString).mov")
        try Data([0]).write(to: file); defer { try? FileManager.default.removeItem(at: file) }
        let json = """
        {"title":"t","status":"","live":false,"controls":[],"options":[],"preview":null,"items":[
          {"kind":"scene","id":"picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA","name":"picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA"},
          {"kind":"clip","id":"picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA","name":"picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA","path":"\(file.path)"},
          {"kind":"scene","id":"cam-back","name":"Back camera"},
          {"kind":"clip","id":"talk","name":"Product talk"}]}
        """
        let state = try JSONDecoder().decode(StudioState.self, from: Data(json.utf8)).readableNames()
        let names = Dictionary(uniqueKeysWithValues: state.items.map { ($0.kind + ":" + $0.itemID, $0.name) })
        XCTAssertTrue(try XCTUnwrap(names["scene:picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA"]).hasPrefix("Video "), "the scene strip's name")
        XCTAssertTrue(try XCTUnwrap(names["clip:picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA"]).hasPrefix("Video "))
        XCTAssertEqual(names["scene:cam-back"], "Back camera"); XCTAssertEqual(names["clip:talk"], "Product talk")
        XCTAssertEqual(state.items.first?.itemID, "picked-9A42ACFB-76BD-425E-8C98-FC58A9DF02DA", "ids are the engine's and stay")
    }

    func testAProbedFileWithAMadeUpNameIsNamedVideoAndItsDate() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("picked-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        try TestClip.make(seconds: 1, at: url, tone: false)
        let info = try await MediaProbe.probe(url: url)
        XCTAssertTrue(info.name.hasPrefix("Video"), info.name)
        let kept = FileManager.default.temporaryDirectory.appendingPathComponent("Holiday \(Int.random(in: 100...999)).mp4")
        defer { try? FileManager.default.removeItem(at: kept) }
        try TestClip.make(seconds: 1, at: kept, tone: false)
        let k = try await MediaProbe.probe(url: kept)
        XCTAssertEqual(k.name, kept.deletingPathExtension().lastPathComponent)
    }
}
