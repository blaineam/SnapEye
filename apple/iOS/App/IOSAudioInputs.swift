import Foundation
import AVFoundation
import SnapEyeKit

/// The phone's sound inputs for the mixer: lists what AVAudioSession offers (built-in microphone, a wired or USB interface,
/// Bluetooth where the session allows), captures the chosen one with AVAudioEngine and feeds each mixer channel the device
/// channels the engine says it is bound to (`input` on the channel item, 1-based). Nothing is opened until a channel is bound to
/// the device, so no microphone prompt appears at launch. The chosen device is kept in this app's defaults. A device that is gone
/// shows as "missing"; the engine stops expecting sound from it and it comes back when the route lists it again.
@MainActor
final class IOSAudioInputs: NSObject, StudioAudioInputHost {
    private(set) var devices: [AudioInputDevice] = []
    private(set) var selectedDeviceID: String?
    private(set) var state: AudioInputState = .ok
    var onChange: (() -> Void)?
    /// Tells the engine which inputs exist (its `input_devices` press) whenever the list changes.
    var reportDevices: (([AudioInputDevice]) -> Void)?

    private let feed: (String, [Float]) -> Void
    private let defaults: UserDefaults
    private let engine = AVAudioEngine()
    private var capturing = false
    nonisolated(unsafe) private var routing: [AudioChannelBinding] = []
    private var observers: [NSObjectProtocol] = []
    private static let key = "studio.audioInput.device"

    init(defaults: UserDefaults = .standard, feed: @escaping (String, [Float]) -> Void) {
        self.defaults = defaults; self.feed = feed
        super.init()
        selectedDeviceID = defaults.string(forKey: Self.key)
        refreshDevices()
        observers.append(NotificationCenter.default.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.refreshDevices(); self?.restartIfWanted() }
        })
    }
    deinit { observers.forEach(NotificationCenter.default.removeObserver) }

    func select(deviceID: String?) {
        selectedDeviceID = deviceID; defaults.set(deviceID, forKey: Self.key)
        refreshDevices(); restartIfWanted(); onChange?()
    }

    /// Follow the engine: each channel bound to the device being captured gets its device channels (1-based in the engine).
    /// iOS opens one input at a time. The device to capture: the chosen one while it, or no channel, is in use; otherwise the first
    /// available device a channel is bound to (the mixer's own choice wins over a stale saved pick).
    nonisolated static func deviceToCapture(selected: String?, bound: [String], available: [String]) -> String? {
        if let selected, bound.isEmpty || bound.contains(selected) { return selected }
        return bound.first { available.contains($0) } ?? selected
    }

    func apply(channels: [StudioItem]) {
        let bound = channels.compactMap { ch -> String? in
            guard let input = ch.raw["input"], input.object != nil, let d = input["device"]?.string, !d.isEmpty else { return nil }
            return d
        }
        let wanted = Self.deviceToCapture(selected: selectedDeviceID, bound: bound, available: devices.filter(\.available).map(\.id))
        if wanted != selectedDeviceID { selectedDeviceID = wanted; defaults.set(wanted, forKey: Self.key); refreshDevices(); onChange?() }
        let before = routing
        guard let device = selectedDeviceID else { routing = []; stopCapture(); return }
        routing = channels.compactMap { ch in
            guard let input = ch.raw["input"], input.object != nil, input["device"]?.string == device,
                  let list = input["channels"]?.array?.compactMap({ $0.double.map { Int($0) - 1 } }), !list.isEmpty else { return nil }
            return AudioChannelBinding(mixerID: ch.itemID, deviceChannels: list)
        }
        if routing != before { restartIfWanted() }
    }

    /// Reads the inputs again. The audio session is asked off the main thread (it is a system service and can be slow to
    /// answer); the list, the engine's copy of it and the missing-device state follow when the answer is there, and `onChange`
    /// says so. Of several reads in a row only the newest one counts.
    func refreshDevices() {
        reads += 1
        let mine = reads
        Self.lane.read({ StartStep.run("sound inputs") { IOSAudioInputs.readSession() } }) { [weak self] available in
            guard let self, mine == self.reads else { return }
            self.show(available: available)
        }
    }
    private var reads = 0
    private static let lane = OffMain("ios.audio-inputs")

    /// A UI test must not depend on what is plugged into the machine it runs on, and must never raise the microphone question:
    /// under `-SNAPEYE_UITEST` the inputs are these two pretend ones and nothing is captured.
    nonisolated static let uiTest = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST")
    nonisolated static let testDevices = [AudioInputDevice(id: "test-mic", name: "Test Microphone", channels: 1),
                                          AudioInputDevice(id: "test-interface", name: "Test Interface", channels: 2)]

    /// What the audio session offers right now. Never called on the main thread.
    nonisolated static func readSession() -> [AudioInputDevice] {
        if uiTest { return testDevices }
        let session = AVAudioSession.sharedInstance()
        let present = session.availableInputs ?? []
        // A USB interface's channel count is what the session reports once that port is the preferred input; for the others the
        // port's own channel list (usually one) is the best guess before it is opened.
        var list = present.map { port in
            AudioInputDevice(id: port.uid, name: port.portName, channels: max(1, port.channels?.count ?? 1))
        }
        if let current = session.currentRoute.inputs.first, let i = list.firstIndex(where: { $0.id == current.uid }) {
            list[i].channels = max(list[i].channels, session.inputNumberOfChannels)
        }
        return list
    }

    private func show(available: [AudioInputDevice]) {
        var list = available
        if let id = selectedDeviceID, !list.contains(where: { $0.id == id }) {
            list.append(AudioInputDevice(id: id, name: tr("Saved input"), channels: 0, available: false))
        }
        devices = list
        reportDevices?(available)
        if let id = selectedDeviceID, !available.contains(where: { $0.id == id }), state != .denied { state = .missing } else if state == .missing { state = .ok }
        onChange?()
    }

    private func restartIfWanted() {
        stopCapture()
        if Self.uiTest { return }
        guard !routing.isEmpty, let id = selectedDeviceID else { return }
        switch AVAudioApplication.shared.recordPermission {
        case .denied: state = .denied; onChange?(); return
        case .undetermined:
            AVAudioApplication.requestRecordPermission { [weak self] ok in Task { @MainActor in if ok { self?.restartIfWanted() } else { self?.state = .denied; self?.onChange?() } } }
            return
        default: break
        }
        let session = AVAudioSession.sharedInstance()
        guard let port = session.availableInputs?.first(where: { $0.uid == id }) else { state = .missing; onChange?(); return }
        do {
            try session.setCategory(.playAndRecord, mode: .default, options: [.mixWithOthers, .allowBluetoothHFP, .defaultToSpeaker])
            try session.setPreferredInput(port)
            try session.setPreferredSampleRate(48_000)
            try session.setActive(true)
        } catch { state = .missing; onChange?(); return }
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.channelCount > 0, format.sampleRate > 0 else { state = .missing; onChange?(); return }
        let rate = format.sampleRate, channels = Int(format.channelCount)
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { [weak self] buffer, _ in
            guard let self, let data = buffer.floatChannelData else { return }
            let frames = Int(buffer.frameLength)
            var inter = [Float](repeating: 0, count: frames * channels)
            for c in 0..<channels { let p = data[c]; for f in 0..<frames { inter[f * channels + c] = p[f] } }
            let mixed = AudioChannelMapper.mix(interleaved: inter, channels: channels, bindings: self.routing)
            for (id, mono) in mixed { self.feed(id, AudioChannelMapper.resampleTo48k(mono, from: rate)) }
        }
        do { try engine.start(); capturing = true; state = .ok } catch { input.removeTap(onBus: 0); state = .missing }
        onChange?()
    }

    private func stopCapture() {
        guard capturing else { return }
        engine.inputNode.removeTap(onBus: 0); engine.stop(); capturing = false
    }
}
