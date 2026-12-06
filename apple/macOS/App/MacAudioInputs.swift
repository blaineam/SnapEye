import Foundation
import AVFoundation
import SnapEyeKit

/// The Mac's sound inputs for the mixer: lists microphones, interfaces and virtual cables, captures the chosen one and feeds
/// each mixer channel the device channels it is bound to (SnapEyeKit.AudioChannelMapper does the routing). The device and the
/// bindings are kept in this app's own defaults. A device that goes away shows as "missing" and the capture restarts when it is back.
@MainActor
final class MacAudioInputs: NSObject, StudioAudioInputHost, AVCaptureAudioDataOutputSampleBufferDelegate {
    private(set) var devices: [AudioInputDevice] = []
    private(set) var selectedDeviceID: String?
    private(set) var state: AudioInputState = .ok
    var onChange: (() -> Void)?

    private let feed: (String, [Float]) -> Void
    /// Tells the engine which inputs exist (its `input_devices` press) whenever the list changes.
    var reportDevices: (([AudioInputDevice]) -> Void)?
    private let defaults: UserDefaults
    private var session: AVCaptureSession?
    private let queue = DispatchQueue(label: "snapeye.audio-inputs")
    nonisolated(unsafe) private var routing: [AudioChannelBinding] = []
    private var observers: [NSObjectProtocol] = []

    init(defaults: UserDefaults = .standard, feed: @escaping (String, [Float]) -> Void) {
        self.defaults = defaults; self.feed = feed
        super.init()
        selectedDeviceID = defaults.string(forKey: "studio.audioInput.device")
        refreshDevices()
        let nc = NotificationCenter.default
        for name in [AVCaptureDevice.wasConnectedNotification, AVCaptureDevice.wasDisconnectedNotification] {
            observers.append(nc.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in Task { @MainActor in self?.refreshDevices(); self?.restart() } })
        }
        restart()
    }

    deinit { observers.forEach(NotificationCenter.default.removeObserver) }

    func select(deviceID: String?) {
        selectedDeviceID = deviceID; defaults.set(deviceID, forKey: "studio.audioInput.device")
        restart(); onChange?()
    }

    /// Follow the engine: each channel bound to the device being captured gets its device channels (1-based in the engine).
    func apply(channels: [StudioItem]) {
        guard let device = selectedDeviceID else { routing = []; return }
        routing = channels.compactMap { ch in
            guard let input = ch.raw["input"], input.object != nil, input["device"]?.string == device,
                  let list = input["channels"]?.array?.compactMap({ $0.double.map { Int($0) - 1 } }), !list.isEmpty else { return nil }
            return AudioChannelBinding(mixerID: ch.itemID, deviceChannels: list)
        }
    }

    func refreshDevices() {
        let found = AVCaptureDevice.DiscoverySession(deviceTypes: [.microphone, .external], mediaType: .audio, position: .unspecified).devices
        var list = found.map { AudioInputDevice(id: $0.uniqueID, name: $0.localizedName, channels: Self.channelCount($0)) }
        if let id = selectedDeviceID, !list.contains(where: { $0.id == id }) { list.append(AudioInputDevice(id: id, name: tr("Saved input"), channels: 0, available: false)) }
        devices = list
        reportDevices?(list.filter(\.available))
    }

    static func channelCount(_ d: AVCaptureDevice) -> Int {
        guard let desc = d.activeFormat.formatDescription as CMFormatDescription?, let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(desc) else { return 1 }
        return max(1, Int(asbd.pointee.mChannelsPerFrame))
    }

    private func restart() {
        session?.stopRunning(); session = nil
        guard let id = selectedDeviceID else { state = .ok; return }
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .denied, .restricted: state = .denied; onChange?(); return
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .audio) { [weak self] ok in Task { @MainActor in if ok { self?.restart() } else { self?.state = .denied; self?.onChange?() } } }
            return
        default: break
        }
        guard let device = AVCaptureDevice(uniqueID: id), let input = try? AVCaptureDeviceInput(device: device) else { state = .missing; onChange?(); return }
        let s = AVCaptureSession(), out = AVCaptureAudioDataOutput()
        out.audioSettings = [AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true,
                             AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsNonInterleaved: false, AVSampleRateKey: 48_000,
                             AVNumberOfChannelsKey: Self.channelCount(device)]
        out.setSampleBufferDelegate(self, queue: queue)
        guard s.canAddInput(input), s.canAddOutput(out) else { state = .missing; onChange?(); return }
        s.addInput(input); s.addOutput(out)
        session = s; state = .ok
        DispatchQueue.global(qos: .userInitiated).async { s.startRunning() }
        onChange?()
    }

    nonisolated func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        guard let desc = CMSampleBufferGetFormatDescription(sampleBuffer), let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(desc)?.pointee,
              asbd.mFormatID == kAudioFormatLinearPCM, asbd.mBitsPerChannel == 32, asbd.mFormatFlags & kAudioFormatFlagIsFloat != 0 else { return }
        let channels = Int(asbd.mChannelsPerFrame), frames = CMSampleBufferGetNumSamples(sampleBuffer)
        var block: CMBlockBuffer?
        var abl = AudioBufferList()
        var size = 0
        CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(sampleBuffer, bufferListSizeNeededOut: &size, bufferListOut: &abl, bufferListSize: MemoryLayout<AudioBufferList>.size, blockBufferAllocator: nil, blockBufferMemoryAllocator: nil, flags: 0, blockBufferOut: &block)
        guard abl.mNumberBuffers == 1, let p = abl.mBuffers.mData?.assumingMemoryBound(to: Float.self), channels > 0, frames > 0 else { return }
        let samples = Array(UnsafeBufferPointer(start: p, count: frames * channels))
        let routes = AudioChannelMapper.mix(interleaved: samples, channels: channels, bindings: routing)
        let rate = asbd.mSampleRate
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            for (id, mono) in routes { self.feed(id, AudioChannelMapper.resampleTo48k(mono, from: rate)) }
        }
    }
}
