import Foundation
import AVFoundation
import SnapEyeKit

/// The Mac's sound inputs for the mixer: lists microphones, interfaces and virtual cables, captures the chosen one and feeds
/// each mixer channel the device channels it is bound to (SnapEyeKit.AudioChannelMapper does the routing). The device and the
/// bindings are kept in this app's own defaults. A device that goes away shows as "missing" and the capture restarts when it is back.
@MainActor
final class MacAudioInputs: NSObject, StudioAudioInputHost {
    private(set) var devices: [AudioInputDevice] = []
    private(set) var selectedDeviceID: String?
    private(set) var state: AudioInputState = .ok
    var onChange: (() -> Void)?

    private let feed: (String, [Float]) -> Void
    /// Tells the engine which inputs exist (its `input_devices` press) whenever the list changes.
    var reportDevices: (([AudioInputDevice]) -> Void)?
    private let defaults: UserDefaults
    /// One capture per device that is in use: the one picked in the sheet, and every device a mixer channel is bound to
    /// (a channel bound to another device than the sheet's gets its sound from that device).
    private var captures: [String: DeviceCapture] = [:]
    private var bindings: [String: [AudioChannelBinding]] = [:]   // device id -> the channels it feeds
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

    /// Follow the engine: each channel bound to a device gets that device's channels (1-based in the engine), whichever device it is.
    func apply(channels: [StudioItem]) {
        bindings = Self.bindings(from: channels)
        sync()
    }

    /// Device id -> the mixer channels it feeds, from the engine's channel items. Channels without a real input (samples, guests) have none.
    nonisolated static func bindings(from channels: [StudioItem]) -> [String: [AudioChannelBinding]] {
        var out: [String: [AudioChannelBinding]] = [:]
        for ch in channels {
            guard let input = ch.raw["input"], input.object != nil, let device = input["device"]?.string, !device.isEmpty,
                  let list = input["channels"]?.array?.compactMap({ $0.double.map { Int($0) - 1 } }), !list.isEmpty else { continue }
            out[device, default: []].append(AudioChannelBinding(mixerID: ch.itemID, deviceChannels: list))
        }
        return out
    }

    /// Reads the inputs again. The system is asked off the main thread (device discovery goes to a system service and can be
    /// slow to answer); the list and the engine's copy of it follow when the answer is there, and `onChange` says so. Of
    /// several reads in a row only the newest one counts.
    func refreshDevices() {
        reads += 1
        let mine = reads
        Self.lane.read({ MacAudioInputs.readSystem() }) { [weak self] found in
            guard let self, mine == self.reads else { return }
            var list = found
            for id in Set([self.selectedDeviceID].compactMap { $0 } + self.bindings.keys) where !list.contains(where: { $0.id == id }) {
                list.append(AudioInputDevice(id: id, name: tr("Saved input"), channels: 0, available: false))
            }
            self.devices = list
            self.reportDevices?(found)
            self.onChange?()
        }
    }
    private var reads = 0
    private static let lane = OffMain("mac.audio-inputs")

    /// The sound inputs the system has right now. Never called on the main thread.
    nonisolated static func readSystem() -> [AudioInputDevice] {
        AVCaptureDevice.DiscoverySession(deviceTypes: [.microphone, .external], mediaType: .audio, position: .unspecified).devices
            .map { AudioInputDevice(id: $0.uniqueID, name: $0.localizedName, channels: channelCount($0)) }
    }

    nonisolated static func channelCount(_ d: AVCaptureDevice) -> Int {
        guard let desc = d.activeFormat.formatDescription as CMFormatDescription?, let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(desc) else { return 1 }
        return max(1, Int(asbd.pointee.mChannelsPerFrame))
    }

    private func restart() {
        captures.values.forEach { $0.stop() }; captures = [:]
        sync()
    }

    /// Start a capture for every device that is wanted and stop the ones that are not.
    private func sync() {
        let wanted = Set(bindings.keys).union([selectedDeviceID].compactMap { $0 })
        for id in captures.keys where !wanted.contains(id) { captures[id]?.stop(); captures[id] = nil }
        if wanted.isEmpty { state = .ok; onChange?(); return }
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .denied, .restricted: state = .denied; onChange?(); return
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .audio) { [weak self] ok in Task { @MainActor in if ok { self?.sync() } else { self?.state = .denied; self?.onChange?() } } }
            return
        default: break
        }
        var selectedOK = true
        for id in wanted {
            if captures[id] == nil {
                let c = DeviceCapture(deviceID: id, feed: { [weak self] mixerID, samples in self?.feed(mixerID, samples) })
                if c.start() { captures[id] = c } else if id == selectedDeviceID { selectedOK = false }
            }
            captures[id]?.routing = bindings[id] ?? []
        }
        state = selectedOK ? .ok : .missing
        onChange?()
    }
}

/// One audio device through AVCaptureSession: its sound is split into the mixer channels bound to it.
final class DeviceCapture: NSObject, AVCaptureAudioDataOutputSampleBufferDelegate, @unchecked Sendable {
    private let deviceID: String
    private let feed: @MainActor @Sendable (String, [Float]) -> Void
    private var session: AVCaptureSession?
    private let queue = DispatchQueue(label: "snapeye.audio-device")
    private let lock = NSLock()
    private var _routing: [AudioChannelBinding] = []
    var routing: [AudioChannelBinding] { get { lock.lock(); defer { lock.unlock() }; return _routing } set { lock.lock(); _routing = newValue; lock.unlock() } }

    init(deviceID: String, feed: @escaping @MainActor @Sendable (String, [Float]) -> Void) { self.deviceID = deviceID; self.feed = feed }

    func start() -> Bool {
        guard let device = AVCaptureDevice(uniqueID: deviceID), let input = try? AVCaptureDeviceInput(device: device) else { return false }
        let s = AVCaptureSession(), out = AVCaptureAudioDataOutput()
        out.audioSettings = [AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true,
                             AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsNonInterleaved: false, AVSampleRateKey: 48_000,
                             AVNumberOfChannelsKey: MacAudioInputs.channelCount(device)]
        out.setSampleBufferDelegate(self, queue: queue)
        guard s.canAddInput(input), s.canAddOutput(out) else { return false }
        s.addInput(input); s.addOutput(out)
        session = s
        DispatchQueue.global(qos: .userInitiated).async { s.startRunning() }
        return true
    }

    func stop() { session?.stopRunning(); session = nil }

    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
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
        let feed = feed
        DispatchQueue.main.async {
            for (id, mono) in routes { feed(id, AudioChannelMapper.resampleTo48k(mono, from: rate)) }
        }
    }
}
