import XCTest
@testable import SnapEyeMacCore

final class CaptionsTests: XCTestCase {
    /// The sample cues and golden files of `crates/studio-captions` (same bytes expected from Swift).
    static let sample = [
        Cue(id: 2, startUs: 3_725_500_000, endUs: 3_728_000_000, text: "Second hour\nstarts here"),
        Cue(id: 1, startUs: 1_000_000, endUs: 2_400_000, text: "Good morning & welcome"),
        Cue(id: 3, startUs: 5_000_000, endUs: 6_000_000, text: "never shown", provisional: true),
        Cue(id: 4, startUs: 7_000_000, endUs: 8_000_000, text: "a <b> tag\n\n"),
    ]
    func golden(_ name: String) throws -> String {
        let repo = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        return try String(contentsOf: repo.appendingPathComponent("crates/studio-captions/tests/golden/\(name)"), encoding: .utf8)
    }
    func testVTTAndSRTMatchTheRustGoldenFiles() throws {
        XCTAssertEqual(Captions.vtt(Self.sample), try golden("sample.vtt"))
        XCTAssertEqual(Captions.srt(Self.sample), try golden("sample.srt"))
        XCTAssertEqual(Captions.vtt([]), "WEBVTT\n\n"); XCTAssertEqual(Captions.srt([]), "")
    }

    func words(_ s: String, from start: Int, step: Int = 300_000) -> [SpokenWord] {
        s.split(separator: " ").enumerated().map { SpokenWord(String($1), start + $0 * step, start + $0 * step + step - 50_000) }
    }
    func testAPauseStartsANewCue() {
        let w = words("hello there everyone", from: 0) + words("and welcome back", from: 5_000_000)
        let c = Captions.cues(from: w)
        XCTAssertEqual(c.map(\.text), ["hello there everyone", "and welcome back"])
        XCTAssertGreaterThanOrEqual(c[0].endUs - c[0].startUs, 1_000_000, "stays up at least a second")
    }
    func testLongSpeechBreaksIntoTwoBalancedLinesAndNewCues() {
        let long = "the quick brown fox jumps over the lazy dog while the five boxing wizards jump quickly and then some more words follow here"
        let c = Captions.cues(from: words(long, from: 0, step: 200_000))
        XCTAssertGreaterThan(c.count, 1)
        for cue in c {
            let lines = cue.text.split(separator: "\n")
            XCTAssertLessThanOrEqual(lines.count, 2)
            XCTAssertTrue(lines.allSatisfy { $0.count <= 42 }, cue.text)
            XCTAssertLessThanOrEqual(cue.endUs - cue.startUs, 7_000_000)
        }
        for i in 0..<(c.count - 1) { XCTAssertLessThanOrEqual(c[i].endUs, c[i + 1].startUs, "no overlap") }
    }
    func testSidecarsLandBesideTheRecording() throws {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("cap-\(UUID().uuidString)"); try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: d) }
        let (v, s) = try Captions.writeSidecars(beside: d.appendingPathComponent("Screen Recording.mp4"), cues: Self.sample)
        XCTAssertEqual(v.lastPathComponent, "Screen Recording.vtt"); XCTAssertEqual(s.lastPathComponent, "Screen Recording.srt")
        XCTAssertTrue(try String(contentsOf: s, encoding: .utf8).hasPrefix("1\n00:00:01,000 --> 00:00:02,400\n"))
    }
}
