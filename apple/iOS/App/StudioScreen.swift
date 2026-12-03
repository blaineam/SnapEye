import SwiftUI
import AVFoundation
import SnapEyeKit

extension StudioHost: StudioTransport { func send(_ request: String) -> String? { dispatch(json: request) } }

/// The microphone for the autopilot: opened only while the autopilot is armed and wants it, 16 kHz mono Float,
/// never recorded or sent anywhere (the engine listens on this device).
final class AutopilotMicrophone: @unchecked Sendable {
    private let engine = AVAudioEngine()
    private(set) var running = false
    var onSamples: (([Float]) -> Void)?
    /// The raw buffers, for the system recogniser.
    var onBuffer: ((AVAudioPCMBuffer) -> Void)?

    func start() throws {
        guard !running else { return }
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playAndRecord, mode: .measurement, options: [.mixWithOthers, .defaultToSpeaker])
        try session.setActive(true)
        let input = engine.inputNode
        let inFormat = input.outputFormat(forBus: 0)
        guard let out = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000, channels: 1, interleaved: false),
              let converter = AVAudioConverter(from: inFormat, to: out) else { throw NSError(domain: "snapeye", code: 1) }
        input.installTap(onBus: 0, bufferSize: 2048, format: inFormat) { [weak self] buffer, _ in
            self?.onBuffer?(buffer)
            let ratio = out.sampleRate / inFormat.sampleRate
            guard let dst = AVAudioPCMBuffer(pcmFormat: out, frameCapacity: AVAudioFrameCount(Double(buffer.frameLength) * ratio) + 16) else { return }
            var fed = false
            var err: NSError?
            converter.convert(to: dst, error: &err) { _, status in
                if fed { status.pointee = .noDataNow; return nil }
                fed = true; status.pointee = .haveData; return buffer
            }
            guard err == nil, let ch = dst.floatChannelData?[0] else { return }
            self?.onSamples?(Array(UnsafeBufferPointer(start: ch, count: Int(dst.frameLength))))
        }
        try engine.start()
        running = true
    }

    func stop() {
        guard running else { return }
        engine.inputNode.removeTap(onBus: 0); engine.stop(); running = false
    }
}

/// A boolean read from the audio thread.
final class Flag: @unchecked Sendable {
    private let lock = NSLock(); private var v = false
    var value: Bool { lock.lock(); defer { lock.unlock() }; return v }
    func set(_ x: Bool) { lock.lock(); v = x; lock.unlock() }
}

/// Owns the engine host, its model, the picture pump and the autopilot's microphone for the Studio tab.
@MainActor
final class StudioController: ObservableObject {
    let host: StudioHost
    let model: StudioModel
    @Published var pictures = StudioPictures()
    @Published var cameras: [StudioCamera] = []
    private var cameraChoices: [String: CameraChoice] = [:]
    private var running: [String: PictureSource] = [:]
    /// Makes the picture source for a camera; tests and the simulator (no camera) use a generated picture.
    var makeSource: (CameraChoice) -> PictureSource = { CaptureCameraSource($0) }
    private var pump: Task<Void, Never>?
    private let mic = AutopilotMicrophone()
    private let speech = OnDeviceSpeech()
    private var externalSpeech = false { didSet { flag.set(externalSpeech) } }
    private let flag = Flag()

    init() {
        let fm = FileManager.default
        let docs = fm.urls(for: .documentDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye Studio", isDirectory: true)
        let support = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        if let docs { try? fm.createDirectory(at: docs, withIntermediateDirectories: true) }
        if let support { try? fm.createDirectory(at: support, withIntermediateDirectories: true) }
        host = StudioHost(recordingsDirectory: docs, keysFile: support?.appendingPathComponent("studio-keys.json"))
        model = StudioModel(transport: host)
        speech.clockStart = Date()
        // Apple's stores forbid downloading code, so the speech engine is the system's on-device recogniser; the engine
        // gets words, not sound. If the system cannot do it, the PCM path stays (it only works with an installed engine).
        let flag = flag, host = host
        mic.onSamples = { samples in if !flag.value { host.pilotFeed(samples, rate: 16_000) } }
        let model = model
        speech.onWords = { words in Task { await model.hear(words) } }
        mic.onBuffer = { [weak self] b in Task { @MainActor in self?.speech.append(b) } }
    }

    /// The cameras this device has, as switchable Studio sources (a test pattern where there is none).
    func loadCameras(testPattern: Bool) {
        var list = CameraCatalog.available()
        if testPattern || list.isEmpty {
            list.append(CameraChoice(id: "cam-test", name: "Test pattern camera", position: .unspecified, deviceType: nil))
            makeSource = { c -> PictureSource in c.id == "cam-test" ? TestPatternSource() : CaptureCameraSource(c) }
        }
        cameraChoices = Dictionary(uniqueKeysWithValues: list.map { ($0.id, $0) })
        cameras = list.map { StudioCamera(id: $0.id, name: $0.name, on: running[$0.id] != nil) }
    }

    func toggleCamera(_ cam: StudioCamera) {
        guard let choice = cameraChoices[cam.id] else { return }
        Task { @MainActor in
            if let src = running[cam.id] {
                await model.press("source_remove", arg: ["id": cam.id])
                if model.message == nil { src.stop(); running[cam.id] = nil }   // refused while it is on air: keep feeding
            } else {
                if choice.deviceType != nil, !(await AVCaptureDevice.requestAccess(for: .video)) { return }
                await model.press("source_add", arg: ["id": cam.id, "name": cam.name, "kind": "external"])
                guard model.message == nil else { return }
                let src = makeSource(choice), host = host, id = cam.id
                do { try src.start { w, h, rgba in host.pushFrame(source: id, width: w, height: h, rgba: rgba) }; running[cam.id] = src }
                catch { await model.press("source_remove", arg: ["id": cam.id]) }
            }
            cameras = cameras.map { StudioCamera(id: $0.id, name: $0.name, on: running[$0.id] != nil) }
        }
    }

    func start() {
        model.startPolling()
        Task { @MainActor in
            if await speech.requestAccess(), speech.availability == .ready {
                externalSpeech = await model.useExternalSpeech(true)
            }
        }
        pump?.cancel()
        let host = host
        pump = Task { [weak self] in
            while !Task.isCancelled {
                let frames = await Task.detached { (host.frame(preview: false), host.frame(preview: true), host.pilotListening) }.value
                guard let self else { return }
                self.pictures = StudioPictures(program: frames.0.flatMap(Self.image), preview: frames.1.flatMap(Self.image))
                // With external speech the engine reports `listening` too (armed): open the microphone for the system recogniser.
                let wantsMic = frames.2 || (self.externalSpeech && self.model.state.follow?.raw["state"]?.string == "armed")
                if wantsMic && !self.mic.running { try? self.mic.start(); if self.externalSpeech { self.speech.start() } }
                else if !wantsMic && self.mic.running { self.mic.stop(); self.speech.stop() }
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }

    func stop() { model.stopPolling(); pump?.cancel(); pump = nil; mic.stop(); speech.stop() }

    nonisolated static func image(_ f: (width: Int, height: Int, rgba: Data)) -> CGImage? {
        guard let provider = CGDataProvider(data: f.rgba as CFData) else { return nil }
        return CGImage(width: f.width, height: f.height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: f.width * 4,
                       space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}

struct StudioScreen: View {
    @ObservedObject var controller: StudioController
    var body: some View {
        NavigationStack {
            StudioView(model: controller.model, pictures: controller.pictures, cameras: controller.cameras, onToggleCamera: { controller.toggleCamera($0) })
                .navigationTitle("Studio")
        }
        .onAppear { controller.loadCameras(testPattern: ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST")); controller.start() }
        .onDisappear { controller.stop() }
    }
}
