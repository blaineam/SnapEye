import ReplayKit
import AVFoundation
import SnapEyeKit

/// System-wide screen recording. Broadcast extensions are limited to about 50 MB, so this never holds
/// frames: each sample buffer goes straight to `RecordingWriter` (hardware H.264 and AAC, app sound and
/// microphone as separate tracks) which writes a file in the shared app-group folder. The app moves the
/// finished file into Photos when it opens next. Nothing leaves the device.
final class SampleHandler: RPBroadcastSampleHandler {
    private var writer: RecordingWriter?
    private var partURL: URL?
    private let inbox = BroadcastInbox.shared()

    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        inbox?.sweepStale()
        if let inbox, let url = try? inbox.newRecording() {
            partURL = url
            writer = RecordingWriter(url: url)
        }
    }

    override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
        switch sampleBufferType {
        case .video: writer?.append(sampleBuffer, as: .video)
        case .audioApp: writer?.append(sampleBuffer, as: .appAudio)
        case .audioMic: writer?.append(sampleBuffer, as: .microphone)
        @unknown default: break
        }
    }

    override func broadcastFinished() {
        guard let writer, let partURL else { return }
        if writer.finish() { _ = try? inbox?.finish(partURL) }
        else { try? FileManager.default.removeItem(at: partURL) }
    }
}
