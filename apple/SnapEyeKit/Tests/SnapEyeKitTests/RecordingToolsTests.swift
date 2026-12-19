import XCTest
import CoreGraphics
import AVFoundation
@testable import SnapEyeKit

final class RecordingToolsTests: XCTestCase {
    private func clip() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("tools-\(UUID().uuidString).mp4")
        try TestClip.make(seconds: 4, at: url, width: 320, height: 180, fps: 30, tone: true)
        return url
    }
    private func centre(_ image: CGImage) -> (r: Int, g: Int, b: Int) {
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: -image.width / 2, y: -image.height / 2, width: image.width, height: image.height))
        return (Int(px[0]), Int(px[1]), Int(px[2]))
    }

    func testAStillAtAChosenTimeIsFullSizeAndTheRightPicture() async throws {
        let url = try clip(); defer { try? FileManager.default.removeItem(at: url) }
        let img = try await RecordingTools.still(from: url, at: 1.5)   // the second second of the clip is green
        XCTAssertEqual(img.width, 320); XCTAssertEqual(img.height, 180)
        let c = centre(img)
        XCTAssertGreaterThan(c.g, 150); XCTAssertLessThan(c.r, 100)
        XCTAssertNotNil(RecordingTools.png(img))
    }

    func testThreeMarksMakeThreeStillsInOrderAtTheRightTimes() async throws {
        let url = try clip(); defer { try? FileManager.default.removeItem(at: url) }
        let imgs = try await RecordingTools.stills(from: url, at: [0.5, 1.5, 2.5])   // red, green, blue
        XCTAssertEqual(imgs.count, 3)
        let c = imgs.map(centre)
        XCTAssertGreaterThan(c[0].r, 150); XCTAssertGreaterThan(c[1].g, 150); XCTAssertGreaterThan(c[2].b, 150)
        XCTAssertEqual(RecordingTools.stillNames(base: "Recording", count: 3), ["Recording still 1.png", "Recording still 2.png", "Recording still 3.png"])
    }

    func testATrimOfAKnownRangeHasTheRightLengthAndLeavesTheOriginal() async throws {
        let url = try clip(); defer { try? FileManager.default.removeItem(at: url) }
        let before = try Data(contentsOf: url)
        let out = FileManager.default.temporaryDirectory.appendingPathComponent("trim-\(UUID().uuidString).mp4"); defer { try? FileManager.default.removeItem(at: out) }
        try await RecordingTools.trim(url, from: 1.0, to: 3.0, output: out)
        let d = await RecordingTools.duration(of: out)
        XCTAssertEqual(d, 2.0, accuracy: 0.2)
        XCTAssertEqual(try Data(contentsOf: url), before, "the original is kept")
        do { try await RecordingTools.trim(url, from: 3, to: 2, output: out); XCTFail("end before start is refused") } catch {}
    }

    // The recording viewer (design/RECORDING-VIEWER.md 13.2, cases 11 and 13).

    private func folders() throws -> (library: URL, temporary: URL, remove: () -> Void) {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("trimlib-\(UUID().uuidString)", isDirectory: true)
        let library = root.appendingPathComponent("library"), temporary = root.appendingPathComponent("work")
        try FileManager.default.createDirectory(at: library, withIntermediateDirectories: true)
        return (library, temporary, { try? FileManager.default.removeItem(at: root) })
    }

    func testTrimmingTwiceMakesTwoCopiesAndNeverTouchesTheFirstOrTheOriginal() async throws {
        let f = try folders(); defer { f.remove() }
        let original = f.library.appendingPathComponent("SnapEye Recording sample.mp4")
        try TestClip.make(seconds: 4, at: original)
        let bytes = try Data(contentsOf: original), date = try XCTUnwrap(RecordingLibrary.Stamp.of(original)).modified
        let first = try await RecordingTools.trimmedCopy(of: original, from: 1, to: 3, library: f.library, temporary: f.temporary)
        XCTAssertEqual(first.lastPathComponent, "SnapEye Recording sample (trimmed).mp4")
        let firstBytes = try Data(contentsOf: first)
        let second = try await RecordingTools.trimmedCopy(of: original, from: 0, to: 1.5, library: f.library, temporary: f.temporary)
        XCTAssertEqual(second.lastPathComponent, "SnapEye Recording sample (trimmed 2).mp4", "the earlier copy is not replaced")
        XCTAssertEqual(try Data(contentsOf: first), firstBytes, "the first copy is untouched")
        XCTAssertEqual(try Data(contentsOf: original), bytes, "the original's bytes are unchanged")
        XCTAssertEqual(try XCTUnwrap(RecordingLibrary.Stamp.of(original)).modified, date, "and so is its date")
        let firstLength = await RecordingTools.duration(of: first), secondLength = await RecordingTools.duration(of: second)
        XCTAssertEqual(firstLength, 2.0, accuracy: 0.2); XCTAssertEqual(secondLength, 1.5, accuracy: 0.2)
        XCTAssertEqual(Set(try FileManager.default.contentsOfDirectory(atPath: f.library.path)).count, 3)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: f.temporary.path), [], "no working file is left behind")
    }

    func testAFailedTrimLeavesNoFileInTheLibrary() async throws {
        let f = try folders(); defer { f.remove() }
        let original = f.library.appendingPathComponent("SnapEye Recording sample.mp4")
        try TestClip.make(seconds: 2, at: original)
        do { _ = try await RecordingTools.trimmedCopy(of: original, from: 1.5, to: 0.5, library: f.library, temporary: f.temporary); XCTFail("an end before the start is refused") } catch {}
        let broken = f.library.appendingPathComponent("broken.mp4")
        try Data(repeating: 0, count: 64).write(to: broken)
        do { _ = try await RecordingTools.trimmedCopy(of: broken, from: 0, to: 1, library: f.library, temporary: f.temporary); XCTFail("a file that is not a video is refused") } catch {}
        XCTAssertEqual(Set(try FileManager.default.contentsOfDirectory(atPath: f.library.path)), ["SnapEye Recording sample.mp4", "broken.mp4"])
        XCTAssertEqual((try? FileManager.default.contentsOfDirectory(atPath: f.temporary.path)) ?? [], [])
    }

    /// The copy is made without re-encoding. Its first picture must still be the one under the start handle, not an earlier
    /// key frame: the clip changes colour each second, so a start in the middle of a second tells them apart.
    func testATrimmedCopyBeginsOnThePictureThatWasChosen() async throws {
        let url = try clip(); defer { try? FileManager.default.removeItem(at: url) }
        for (start, want) in [(1.5, "green"), (2.5, "blue")] {
            let out = FileManager.default.temporaryDirectory.appendingPathComponent("first-\(UUID().uuidString).mp4"); defer { try? FileManager.default.removeItem(at: out) }
            try await RecordingTools.trim(url, from: start, to: start + 1.4, output: out)
            let c = centre(try await RecordingTools.still(from: out, at: 0))
            if want == "green" { XCTAssertGreaterThan(c.g, 150, "\(c)"); XCTAssertLessThan(c.r, 100, "\(c)"); XCTAssertLessThan(c.b, 120, "\(c)") }
            else { XCTAssertGreaterThan(c.b, 150, "\(c)"); XCTAssertLessThan(c.g, 130, "\(c)") }
            let length = await RecordingTools.duration(of: out)
            XCTAssertEqual(length, 1.4, accuracy: 0.2)
        }
    }

    /// The same, where the picture changes in the middle of a stretch between two key frames (the colour here changes twice a
    /// second, the encoder puts a key frame about once a second): a cut that began on the key frame before the start handle
    /// would show the earlier picture. The key frames are read back first, so the test bites.
    func testATrimmedCopyStartingBetweenKeyFramesBeginsOnTheChosenPicture() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("between-\(UUID().uuidString).mp4"); defer { try? FileManager.default.removeItem(at: url) }
        let writer = try MP4Writer(url: url, width: 320, height: 180, fps: 30)
        writer.maxWaitSteps = 6_000
        // Red rises by 15 every half second: 100, 115, 130 ... 235.
        for frame in 0..<150 {
            let red = UInt8(100 + 15 * (frame / 15))
            let px = [UInt8](repeating: 0, count: 320 * 180 * 4).enumerated().map { i, _ in i % 4 == 0 ? UInt8(100) : i % 4 == 1 ? UInt8(100) : i % 4 == 2 ? red : UInt8(255) }
            XCTAssertTrue(px.withUnsafeBufferPointer { writer.append(bgra: $0.baseAddress!, width: 320, height: 180, stride: 320 * 4, ptsMicros: Int64(Double(frame) / 30 * 1_000_000)) })
        }
        try writer.finish()

        let asset = AVURLAsset(url: url)
        let tracks = try await asset.loadTracks(withMediaType: .video)
        let track = try XCTUnwrap(tracks.first)
        let reader = try AVAssetReader(asset: asset)
        let output = AVAssetReaderTrackOutput(track: track, outputSettings: nil)
        reader.add(output); XCTAssertTrue(reader.startReading())
        var keyTimes: [Double] = []
        while let buffer = output.copyNextSampleBuffer() {
            let notSync = ((CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false) as? [[CFString: Any]])?.first?[kCMSampleAttachmentKey_NotSync] as? Bool) ?? false
            if !notSync { keyTimes.append(CMSampleBufferGetPresentationTimeStamp(buffer).seconds) }
        }
        let before = keyTimes.filter { $0 <= 2.76 }.max() ?? 0
        XCTAssertLessThan(before, 2.6, "the last key frame before 2.75 s is at \(before) s (key frames at \(keyTimes)): the test needs a start between two")

        for (start, red) in [(2.75, 175), (4.25, 205), (1.75, 145)] {
            let out = FileManager.default.temporaryDirectory.appendingPathComponent("between-first-\(UUID().uuidString).mp4"); defer { try? FileManager.default.removeItem(at: out) }
            try await RecordingTools.trim(url, from: start, to: start + 0.5, output: out)
            let c = centre(try await RecordingTools.still(from: out, at: 0))
            XCTAssertEqual(Double(c.r), Double(red), accuracy: 6, "a copy from \(start) s begins on the picture at \(start) s, not on the key frame before it: \(c)")
        }
    }

    func testThePosterOfARecordingWithADarkLeadIsTakenPastTheLead() async throws {
        let tall = FileManager.default.temporaryDirectory.appendingPathComponent("tall-\(UUID().uuidString).mp4"); defer { try? FileManager.default.removeItem(at: tall) }
        try TestClip.make(seconds: 6, at: tall, width: 180, height: 390, colours: TestClip.darkLead)
        let firstFrame = try await RecordingTools.still(from: tall, at: 0), later = try await RecordingTools.still(from: tall, at: 3.5)
        XCTAssertEqual(firstFrame.width, 180); XCTAssertEqual(firstFrame.height, 390)
        XCTAssertTrue(RecordingViewer.isDark(luma: RecordingTools.meanLuma(of: firstFrame)), "the first frame is the dark screen")
        XCTAssertFalse(RecordingViewer.isDark(luma: RecordingTools.meanLuma(of: later)))
        let poster = try await unwrap(RecordingTools.poster(of: tall))
        XCTAssertEqual(poster.time, 3, "the first tested moment that is not dark")
        XCTAssertLessThan(poster.firstLuma, 0.10); XCTAssertEqual(poster.duration, 6, accuracy: 0.2)
        XCTAssertFalse(RecordingViewer.isDark(luma: RecordingTools.meanLuma(of: poster.image)))
        XCTAssertLessThanOrEqual(max(poster.image.width, poster.image.height), 256); XCTAssertGreaterThan(poster.image.height, poster.image.width, "tall, like the recording")

        let wide = try clip(); defer { try? FileManager.default.removeItem(at: wide) }
        let bright = try await unwrap(RecordingTools.poster(of: wide))
        XCTAssertEqual(bright.time, 0, "a recording that starts on a picture opens on it")
        XCTAssertGreaterThan(centre(bright.image).r, 150)

        let dark = FileManager.default.temporaryDirectory.appendingPathComponent("dark-\(UUID().uuidString).mp4"); defer { try? FileManager.default.removeItem(at: dark) }
        try TestClip.make(seconds: 2, at: dark, colours: [(11, 13, 20)])
        let honest = try await unwrap(RecordingTools.poster(of: dark))
        XCTAssertEqual(honest.time, 0, "dark throughout: shown as it is")

        let broken = FileManager.default.temporaryDirectory.appendingPathComponent("broken-\(UUID().uuidString).mp4"); defer { try? FileManager.default.removeItem(at: broken) }
        try Data(repeating: 0, count: 64).write(to: broken)
        let none = await RecordingTools.poster(of: broken)
        XCTAssertNil(none)
    }

    private func unwrap<T>(_ value: T?, file: StaticString = #filePath, line: UInt = #line) throws -> T { try XCTUnwrap(value, file: file, line: line) }
}
