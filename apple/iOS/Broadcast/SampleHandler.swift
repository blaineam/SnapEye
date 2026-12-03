import ReplayKit
import AVFoundation
import SnapEyeKit

/// System-wide screen recording. Broadcast extensions are limited to about 50 MB, so this never holds
/// frames: each sample buffer goes straight to an AVAssetWriter (hardware H.264 / AAC) writing a file
/// in the shared app-group folder, and nothing else is allocated per frame. The app moves the finished
/// file into Photos when it opens next. Nothing leaves the device.
final class SampleHandler: RPBroadcastSampleHandler {
    private var writer: AVAssetWriter?
    private var video: AVAssetWriterInput?
    private var appAudio: AVAssetWriterInput?
    private var mic: AVAssetWriterInput?
    private var partURL: URL?
    private var started = false
    private let inbox = BroadcastInbox.shared()

    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        inbox?.sweepStale()
    }

    private func start(with first: CMSampleBuffer) -> Bool {
        guard let inbox, let url = try? inbox.newRecording(),
              let desc = CMSampleBufferGetFormatDescription(first) else { return false }
        let dims = CMVideoFormatDescriptionGetDimensions(desc)
        guard let w = try? AVAssetWriter(outputURL: url, fileType: .mov) else { return false }
        let v = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264,
            AVVideoWidthKey: Int(dims.width), AVVideoHeightKey: Int(dims.height),
            AVVideoCompressionPropertiesKey: [
                AVVideoAverageBitRateKey: Int(dims.width) * Int(dims.height) * 4,
                AVVideoExpectedSourceFrameRateKey: 60,
                AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
            ],
        ])
        v.expectsMediaDataInRealTime = true
        let audioSettings: [String: Any] = [AVFormatIDKey: kAudioFormatMPEG4AAC, AVNumberOfChannelsKey: 1,
                                            AVSampleRateKey: 44_100, AVEncoderBitRateKey: 96_000]
        let a = AVAssetWriterInput(mediaType: .audio, outputSettings: audioSettings)
        let m = AVAssetWriterInput(mediaType: .audio, outputSettings: audioSettings)
        a.expectsMediaDataInRealTime = true; m.expectsMediaDataInRealTime = true
        // Separate tracks: app sound and microphone stay editable apart.
        for i in [v, a, m] where w.canAdd(i) { w.add(i) }
        guard w.startWriting() else { return false }
        w.startSession(atSourceTime: CMSampleBufferGetPresentationTimeStamp(first))
        writer = w; video = v; appAudio = a; mic = m; partURL = url; started = true
        return true
    }

    override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
        guard CMSampleBufferDataIsReady(sampleBuffer) else { return }
        if !started {
            guard sampleBufferType == .video, start(with: sampleBuffer) else { return }
        }
        guard writer?.status == .writing else { return }
        switch sampleBufferType {
        case .video: if video?.isReadyForMoreMediaData == true { video?.append(sampleBuffer) }
        case .audioApp: if appAudio?.isReadyForMoreMediaData == true { appAudio?.append(sampleBuffer) }
        case .audioMic: if mic?.isReadyForMoreMediaData == true { mic?.append(sampleBuffer) }
        @unknown default: break
        }
    }

    override func broadcastFinished() {
        guard let writer, let partURL, started else { return }
        video?.markAsFinished(); appAudio?.markAsFinished(); mic?.markAsFinished()
        let done = DispatchSemaphore(value: 0)
        writer.finishWriting { done.signal() }
        _ = done.wait(timeout: .now() + 20)
        if writer.status == .completed { _ = try? inbox?.finish(partURL) }
        else { try? FileManager.default.removeItem(at: partURL) }
    }
}
