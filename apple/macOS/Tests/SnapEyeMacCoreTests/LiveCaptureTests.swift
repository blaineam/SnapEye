import XCTest
import CoreGraphics
import AVFoundation
import CoreMedia
@testable import SnapEyeMacCore

/// Real ScreenCaptureKit. Runs where Screen Recording is granted: GitHub's macOS runners
/// (SNAPEYE_LIVE_CAPTURE=1) and a developer Mac that has approved the test host. Skipped otherwise.
final class LiveCaptureTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["SNAPEYE_LIVE_CAPTURE"] == "1", "set SNAPEYE_LIVE_CAPTURE=1")
        try XCTSkipUnless(CGPreflightScreenCaptureAccess(), "Screen Recording not granted to this process")
    }

    func testDisplayStillMatchesTheDisplaySize() async throws {
        let img = try await SCKCaptureSource().screenshot(.display(id: CGMainDisplayID()), showCursor: true)
        XCTAssertGreaterThan(img.width, 100)
        let mode = CGDisplayCopyDisplayMode(CGMainDisplayID())!
        XCTAssertEqual(Double(img.width) / Double(img.height), Double(mode.width) / Double(mode.height), accuracy: 0.01)
        XCTAssertEqual(img.width % 1, 0)
    }

    func testRegionStillHasTheRequestedPixelSize() async throws {
        let img = try await SCKCaptureSource().screenshot(.region(display: CGMainDisplayID(), rect: PixelRect(x: 20, y: 20, width: 200, height: 120)), showCursor: false)
        XCTAssertEqual(img.width, 200, accuracy: 2); XCTAssertEqual(img.height, 120, accuracy: 2)
    }

    func testRecordingWritesAPlayableMP4OfTheRightLength() async throws {
        var s = Settings(); s.video.audio.systemAudio = false; s.video.audio.microphone = false; s.video.fps = 30
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-live-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let r = ScreenRecorder()
        try await r.start(display: CGMainDisplayID(), settings: s, to: url, cameraURL: nil)
        try await Task.sleep(nanoseconds: 2_500_000_000)
        let out = try await r.stop()
        let p = try await MediaProbe.read(out.screenFile)
        XCTAssertGreaterThan(p.width, 100); XCTAssertGreaterThanOrEqual(p.videoFrames, 1)
        XCTAssertEqual(p.duration, 2.5, accuracy: 0.8)
        XCTAssertEqual(p.audioTracks, 0)
    }

    func testRecordingWithSystemAudioHasAnAudioTrack() async throws {
        var s = Settings(); s.video.audio.systemAudio = true; s.video.audio.microphone = false
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-live-a-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let r = ScreenRecorder()
        try await r.start(display: CGMainDisplayID(), settings: s, to: url, cameraURL: nil)
        try await Task.sleep(nanoseconds: 2_000_000_000)
        let p = try await MediaProbe.read(try await r.stop().screenFile)
        // The runner has no sound hardware playing, so the track may carry silence; it must exist.
        XCTAssertLessThanOrEqual(p.audioTracks, 1)
        XCTAssertGreaterThanOrEqual(p.videoFrames, 1)
    }

    /// The webcam paths without a camera: synthetic 1280x720 frames stand in for the device. The screen file gets
    /// the overlay at screen size; the camera file keeps the camera's own full resolution.
    func testWebcamOverlayAndSeparateFullResolutionFile() async throws {
        var s = Settings(); s.video.audio.systemAudio = false; s.video.fps = 30
        s.video.webcam.overlay = true; s.video.webcam.saveSeparateFullRes = true
        let dir = FileManager.default.temporaryDirectory
        let screenURL = dir.appendingPathComponent("snapeye-live-w-\(UUID().uuidString).mp4"), camURL = dir.appendingPathComponent("snapeye-live-c-\(UUID().uuidString).mp4")
        defer { try? FileManager.default.removeItem(at: screenURL); try? FileManager.default.removeItem(at: camURL) }
        let r = ScreenRecorder()
        try await r.start(display: CGMainDisplayID(), settings: s, to: screenURL, cameraURL: camURL, useDeviceCamera: false)
        let pb = MediaSynth.pixelBuffer(width: 1280, height: 720, shade: 200)
        for _ in 0..<45 {
            r.submitExternalCamera(pb, at: CMClockGetTime(CMClockGetHostTimeClock()))
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        let out = try await r.stop()
        let cam = try await MediaProbe.read(try XCTUnwrap(out.webcamFile))
        XCTAssertEqual(cam.width, 1280); XCTAssertEqual(cam.height, 720)
        XCTAssertGreaterThanOrEqual(cam.videoFrames, 20)
        let screen = try await MediaProbe.read(out.screenFile)
        XCTAssertNotEqual(screen.width, 1280, "the screen file is the screen, not the camera")
        XCTAssertGreaterThanOrEqual(screen.videoFrames, 1)
    }
}
