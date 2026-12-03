import Foundation
import AVFoundation
import ScreenCaptureKit
import CoreMedia

public struct RecordingResult { public var screenFile: URL; public var webcamFile: URL? }

/// Screen video at up to 60 fps with system audio and microphone, optional webcam overlay and a
/// separate full-resolution webcam file. Frames go straight to `VideoFileWriter`.
/// With both audio sources on, they are written as two tracks (system, microphone).
public final class ScreenRecorder: NSObject, SCStreamOutput, SCStreamDelegate, AVCaptureAudioDataOutputSampleBufferDelegate, AVCaptureVideoDataOutputSampleBufferDelegate, @unchecked Sendable {
    private var stream: SCStream?
    private var writer: VideoFileWriter?
    private var camWriter: VideoFileWriter?
    private var capture: AVCaptureSession?
    private let compositor = Compositor()
    private let lock = NSLock()
    private var latestCamera: CVPixelBuffer?
    private var settings = Settings()
    private var micTrack = 0
    private var cameraURL: URL?
    private let queue = DispatchQueue(label: "snapeye.record", qos: .userInitiated)
    public private(set) var url: URL?
    public var onError: ((Error) -> Void)?

    public func start(display: UInt32, settings: Settings, to url: URL, cameraURL: URL?) async throws {
        guard CGPreflightScreenCaptureAccess() else { throw CaptureError.permissionDenied }
        self.settings = settings; self.url = url; self.cameraURL = cameraURL
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let d = content.displays.first(where: { $0.displayID == display }) ?? content.displays.first else { throw CaptureError.noSuchTarget }
        let filter = SCContentFilter(display: d, excludingApplications: [], exceptingWindows: [])
        let info = SCShareableContent.info(for: filter)
        let scale = CGFloat(info.pointPixelScale)
        let w = Int(info.contentRect.width * scale) & ~1, h = Int(info.contentRect.height * scale) & ~1
        let v = settings.video
        let cfg = SCStreamConfiguration()
        cfg.width = w; cfg.height = h
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(1, min(v.fps, 60))))
        cfg.pixelFormat = kCVPixelFormatType_32BGRA
        cfg.showsCursor = v.showCursor
        cfg.queueDepth = 6
        cfg.capturesAudio = v.audio.systemAudio
        cfg.excludesCurrentProcessAudio = true
        cfg.sampleRate = 48_000; cfg.channelCount = 2

        let tracks = (v.audio.systemAudio ? 1 : 0) + (v.audio.microphone ? 1 : 0)
        micTrack = v.audio.systemAudio ? 1 : 0
        writer = try VideoFileWriter(url: url, options: .init(width: w, height: h, fps: v.fps, hevc: v.hardwareEncode, audioTracks: tracks))
        if v.webcam.overlay || v.webcam.saveSeparateFullRes || v.audio.microphone { try await startCapture() }

        let s = SCStream(filter: filter, configuration: cfg, delegate: self)
        try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        if v.audio.systemAudio { try s.addStreamOutput(self, type: .audio, sampleHandlerQueue: queue) }
        stream = s
        try await s.startCapture()
    }

    private func startCapture() async throws {
        let session = AVCaptureSession()
        if settings.video.webcam.overlay || settings.video.webcam.saveSeparateFullRes {
            let ok = AVCaptureDevice.authorizationStatus(for: .video) == .authorized
            let granted = ok ? true : await AVCaptureDevice.requestAccess(for: .video)
            guard granted, let cam = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: cam), session.canAddInput(input) else { throw CaptureError.failed("camera unavailable") }
            session.addInput(input)
            let out = AVCaptureVideoDataOutput()
            out.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
            out.setSampleBufferDelegate(self, queue: queue)
            if session.canAddOutput(out) { session.addOutput(out) }
        }
        if settings.video.audio.microphone {
            let ok = AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
            let granted = ok ? true : await AVCaptureDevice.requestAccess(for: .audio)
            guard granted, let mic = AVCaptureDevice.default(for: .audio), let input = try? AVCaptureDeviceInput(device: mic), session.canAddInput(input) else { throw CaptureError.failed("microphone unavailable") }
            session.addInput(input)
            let out = AVCaptureAudioDataOutput()
            out.setSampleBufferDelegate(self, queue: queue)
            if session.canAddOutput(out) { session.addOutput(out) }
        }
        capture = session
        session.startRunning()
    }

    public func stop() async throws -> RecordingResult {
        try? await stream?.stopCapture(); stream = nil
        capture?.stopRunning(); capture = nil
        let w = writer, cw = camWriter; writer = nil; camWriter = nil
        let end = CMClockGetTime(CMClockGetHostTimeClock())
        try await w?.finish(endingAt: end); try await cw?.finish()
        return RecordingResult(screenFile: url!, webcamFile: cw == nil ? nil : cameraURL)
    }

    // MARK: SCStreamOutput
    public func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        guard sb.isValid else { return }
        switch type {
        case .screen:
            guard let atts = (CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
                  let raw = atts[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete,
                  let pb = CMSampleBufferGetImageBuffer(sb) else { return }
            lock.lock(); let cam = latestCamera; lock.unlock()
            if settings.video.webcam.overlay, let cam {
                compositor.composite(screen: pb, camera: cam, corner: settings.video.webcam.corner, fraction: settings.video.webcam.sizeFraction)
            }
            writer?.appendVideo(pb, at: CMSampleBufferGetPresentationTimeStamp(sb))
        case .audio: writer?.appendAudio(track: 0, sb)
        default: break
        }
    }

    public func stream(_ stream: SCStream, didStopWithError error: Error) { onError?(error) }

    // MARK: AVCapture (camera frames, microphone)
    public func captureOutput(_ output: AVCaptureOutput, didOutput sb: CMSampleBuffer, from connection: AVCaptureConnection) {
        if output is AVCaptureAudioDataOutput { writer?.appendAudio(track: micTrack, sb); return }
        guard let pb = CMSampleBufferGetImageBuffer(sb) else { return }
        lock.lock(); latestCamera = pb; lock.unlock()
        if settings.video.webcam.saveSeparateFullRes, let u = cameraURL {
            if camWriter == nil {
                camWriter = try? VideoFileWriter(url: u, options: .init(width: CVPixelBufferGetWidth(pb), height: CVPixelBufferGetHeight(pb), fps: 30, hevc: settings.video.hardwareEncode, audioTracks: 0))
            }
            camWriter?.appendVideo(pb, at: CMSampleBufferGetPresentationTimeStamp(sb))
        }
    }
}
