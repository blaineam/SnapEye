import Foundation
import AVFoundation
import StudioHostC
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

    /// The mixer channel, its sound (mono, 48 kHz), and how many microseconds before now the first sample was captured (`nil` when
    /// the system gave no usable time: the engine then stamps it on arrival).
    private let feed: (String, [Float], UInt64?) -> Void
    private let defaults: UserDefaults
    private let engine = AVAudioEngine()
    private var capturing = false
    nonisolated(unsafe) private var routing: [AudioChannelBinding] = []
    private var observers: [NSObjectProtocol] = []
    private static let key = "studio.audioInput.device"

    init(defaults: UserDefaults = .standard, feed: @escaping (String, [Float], UInt64?) -> Void) {
        self.defaults = defaults; self.feed = feed
        super.init()
        selectedDeviceID = defaults.string(forKey: Self.key)
        snapeye_studio_set_mic_delay_ms(Int32(MicDelay.load(defaults)))
        refreshDevices()
        observers.append(NotificationCenter.default.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            let reason = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? NSNumber)?.uintValue
            ReaderTrace.note("audio route change, reason \(reason.map(String.init) ?? "none")")
            // The input's latency depends on the route (a Bluetooth microphone is hundreds of milliseconds): read it again for
            // every change, on the capture queue (the session answers over XPC), whether or not the capture restarts.
            Task { @MainActor in self?.refreshLatency() }
            Task { @MainActor in self?.refreshDevices(); if AudioRouteChange.needsRestart(reasonRaw: reason) { self?.restartIfWanted() } }
        })
    }
    deinit { observers.forEach(NotificationCenter.default.removeObserver) }

    /// "Mic delay" (`MicDelay`): kept in this app's defaults and given to the engine, which applies it to every microphone.
    var offersMicDelay: Bool { true }
    var micDelayMs: Int { MicDelay.load(defaults) }
    func setMicDelay(ms: Int) {
        MicDelay.save(ms, defaults)
        snapeye_studio_set_mic_delay_ms(Int32(MicDelay.clamp(ms)))
    }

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

    /// The capture is (re)started off the main thread: the audio session answers over XPC and each of its calls took seconds on a
    /// phone with a Studio session that binds a microphone, which froze the whole app. A restart for what is already captured
    /// (the same device, the engine running) does nothing: the tap reads `routing` as it goes, so a new routing needs no restart.
    private func restartIfWanted() {
        if Self.uiTest { stopCapture(); return }
        guard !routing.isEmpty, let id = selectedDeviceID else { stopCapture(); return }
        if capturing, capturedID == id { return }
        stopCapture()
        switch AVAudioApplication.shared.recordPermission {
        case .denied: state = .denied; onChange?(); return
        case .undetermined:
            AVAudioApplication.requestRecordPermission { [weak self] ok in Task { @MainActor in if ok { self?.restartIfWanted() } else { self?.state = .denied; self?.onChange?() } } }
            return
        default: break
        }
        capturing = true; capturedID = id
        let token = captureToken, box = EngineBox(engine)
        let latency = InputLatency()
        self.latency = latency
        let tap: (AVAudioPCMBuffer, AVAudioTime, Double, Int) -> Void = { [weak self] buffer, when, rate, channels in
            guard let self, let data = buffer.floatChannelData else { return }
            // When the buffer's first sample was captured (the hardware time of the buffer), and how long the input takes to deliver
            // what it hears: the sound is that much older than the buffer says. Read once per buffer, cheaply, on this thread.
            let captured = when.isHostTimeValid ? AVAudioTime.seconds(forHostTime: when.hostTime) : nil
            let frames = Int(buffer.frameLength)
            // The buffer is here whole, so its first sample is at least its own length old (a 4800-frame buffer is 100 ms), whatever
            // the stamp says; the engine applies the same floor.
            let age = CaptureAge.micros(capturedSeconds: captured, nowSeconds: AVAudioTime.seconds(forHostTime: mach_absolute_time()), extraSeconds: latency.seconds,
                                        atLeastSeconds: rate > 0 ? Double(frames) / rate : 0)
            var inter = [Float](repeating: 0, count: frames * channels)
            for c in 0..<channels { let p = data[c]; for f in 0..<frames { inter[f * channels + c] = p[f] } }
            let mixed = AudioChannelMapper.mix(interleaved: inter, channels: channels, bindings: self.routing)
            for (id, mono) in mixed { self.feed(id, AudioChannelMapper.resampleTo48k(mono, from: rate), age) }
        }
        Self.captureQueue.async { [weak self] in
            let outcome = StartStep.run("audio capture start") { Self.startEngine(box.engine, id: id, token: token, latency: latency, tap: tap) }
            Task { @MainActor in
                guard let self, !token.cancelled else { return }
                switch outcome {
                case .running: self.state = .ok
                case .missing: self.capturing = false; self.capturedID = nil; self.state = .missing
                case .cancelled: break
                }
                self.onChange?()
            }
        }
    }

    private enum StartOutcome { case running, missing, cancelled }
    /// The input's own latency in seconds (`AVAudioSession.inputLatency`), read once the session is active and kept for the tap.
    private final class InputLatency: @unchecked Sendable {
        private let lock = NSLock(); private var value = 0.0
        var seconds: Double { lock.lock(); defer { lock.unlock() }; return value }
        func set(_ v: Double) { lock.lock(); value = v.isFinite ? max(0, min(v, 0.5)) : 0; lock.unlock() }
    }
    private final class EngineBox: @unchecked Sendable { let engine: AVAudioEngine; init(_ e: AVAudioEngine) { engine = e } }
    /// Ends the work a start has queued (the capture was stopped or restarted for another device before it began).
    private final class CaptureToken: @unchecked Sendable {
        private let lock = NSLock(); private var flag = false
        var cancelled: Bool { lock.lock(); defer { lock.unlock() }; return flag }
        func cancel() { lock.lock(); flag = true; lock.unlock() }
    }
    private var captureToken = CaptureToken()
    private var capturedID: String?
    nonisolated private static let captureQueue = DispatchQueue(label: "snapeye.audio-capture", qos: .userInitiated)

    /// Runs on `captureQueue`, never on the main thread.
    nonisolated private static func startEngine(_ engine: AVAudioEngine, id: String, token: CaptureToken, latency: InputLatency,
                                                tap: @escaping (AVAudioPCMBuffer, AVAudioTime, Double, Int) -> Void) -> StartOutcome {
        if token.cancelled { return .cancelled }
        let session = AVAudioSession.sharedInstance()
        guard let port = session.availableInputs?.first(where: { $0.uid == id }) else { return .missing }
        do {
            try session.setCategory(.playAndRecord, mode: .default, options: [.mixWithOthers, .allowBluetoothHFP, .defaultToSpeaker])
            try session.setPreferredInput(port)
            try session.setPreferredSampleRate(48_000)
            try session.setActive(true)
        } catch { return .missing }
        if token.cancelled { return .cancelled }
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.channelCount > 0, format.sampleRate > 0 else { return .missing }
        let rate = format.sampleRate, channels = Int(format.channelCount)
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, when in tap(buffer, when, rate, channels) }
        do { try engine.start() } catch { input.removeTap(onBus: 0); return .missing }
        latency.set(session.inputLatency)
        ReaderTrace.note("audio input latency \(Int(session.inputLatency * 1000)) ms, io buffer \(Int(session.ioBufferDuration * 1000)) ms, rate \(Int(rate)) Hz, route \(session.currentRoute.inputs.first?.portType.rawValue ?? "none")")
        // A Bluetooth route often reports its latency only once sound flows: read it again a moment later.
        for after in [1.0, 4.0] {
            captureQueue.asyncAfter(deadline: .now() + after) { [weak latency] in
                guard !token.cancelled, let latency else { return }
                latency.set(AVAudioSession.sharedInstance().inputLatency)
            }
        }
        return .running
    }

    /// The latency of the route now: on every route change (a device that came or went, a category or configuration change).
    private func refreshLatency() {
        guard let latency, capturing else { return }
        Self.captureQueue.async {
            let v = AVAudioSession.sharedInstance().inputLatency
            latency.set(v)
            ReaderTrace.note("audio input latency now \(Int(v * 1000)) ms")
        }
    }
    private var latency: InputLatency?

    private func stopCapture() {
        guard capturing else { return }
        capturing = false; capturedID = nil
        captureToken.cancel(); captureToken = CaptureToken()
        let box = EngineBox(engine)
        Self.captureQueue.async { box.engine.inputNode.removeTap(onBus: 0); box.engine.stop() }
    }
}
