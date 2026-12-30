import SwiftUI
import Combine
import StudioHostC
import AVFoundation
import PhotosUI
import UniformTypeIdentifiers
import SnapEyeKit
import VideoToolbox

extension StudioHost: StudioTransport {
    func send(_ request: String) -> String? { dispatch(json: request) }
}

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

/// A video chosen in Photos, copied out of the picker's temporary place by `FileRepresentation`.
struct PickedVideo: Transferable {
    let url: URL
    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(contentType: .movie) { v in SentTransferredFile(v.url) } importing: { received in
            // The file keeps the name the picker gave it (the original's, when Photos knows it): it becomes the clip's name. A name no
            // person chose (a bare UUID) is replaced by "Video" and the date when the clip is probed (`ClipNames`).
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("picked-\(UUID().uuidString)", isDirectory: true)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let name = received.file.lastPathComponent.isEmpty ? "video" : received.file.lastPathComponent
            let copy = folder.appendingPathComponent(received.file.pathExtension.isEmpty ? name + ".mov" : name)
            try FileManager.default.copyItem(at: received.file, to: copy)
            return PickedVideo(url: copy)
        }
    }
}

/// Owns the engine host, its model, the picture pump and the autopilot's microphone for the Studio tab.
@MainActor
final class StudioController: ObservableObject {
    let host: StudioHost
    /// The paid Studio plan: StoreKit's answer goes to the engine at launch and on every change.
    let plan = StudioPlanStore()
    let model: StudioModel
    @Published var pictures = StudioPictures()
    @Published var cameras: [StudioCamera] = []
    private var cameraChoices: [String: CameraChoice] = [:]
    /// The cameras the person switched on (each has a source and a scene in the engine), and what each is doing.
    private var cameraOn = Set<String>()
    private var cameraStates: [String: CameraState] = [:]
    /// Why a camera could not be switched on (no permission), shown under its switch until it is tried again.
    private var cameraNotes: [String: CameraHold] = [:]
    /// UI tests with `-SNAPEYE_TEST_CAMERA_SETS`: three generated cameras that behave as device cameras; the first may run with
    /// the second or with the third, but the second and third never together.
    nonisolated static let testCameraSets = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_TEST_CAMERA_SETS")
    /// Every Studio camera goes through one rig (one capture session on iPhone and iPad), and the director decides which
    /// run together. Made on first use; neither asks the system anything here (that happens on the director's own queue).
    private lazy var rig = StudioCameraRig(testSets: Self.testCameraSets ? [["cam-test", "cam-test-2"], ["cam-test", "cam-test-3"]] : nil) { [host] id, frame in
        _ = host.pushFrame(source: id, frame: frame)
    }
    private lazy var cameraDirector: CameraDirector = {
        let d = CameraDirector(hardware: rig, log: { ReaderTrace.note($0) })
        d.setQuality(qualityModel.quality)      // the person's own choice (already checked against this device), before any camera starts
        d.onChange = { [weak self] states in Task { @MainActor in self?.cameraStates = states; self?.publishCameras(); self?.reconcileDead(states) } }
        return d
    }()
    private var pump: Task<Void, Never>?
    private let mic = AutopilotMicrophone()
    /// The system's recogniser. Whether it can work here is asked off the main thread (see `OnDeviceSpeech`).
    private let speech = OnDeviceSpeech(probe: { made in StartStep.run("speech availability") { OnDeviceSpeech.systemProbe(made) } })
    /// The questions the Studio asks the system at start (which outputs, which cameras): asked on this lane, never on the main thread.
    private let systemLane = OffMain("ios.devices")
    /// When this Studio was built, and whether its first picture turn has been noted in the diary (UI tests read that line).
    private let built = Date()
    private var firstTurnNoted = false
    private var externalSpeech = false { didSet { flag.set(externalSpeech) } }
    private let flag = Flag()
    /// Sound inputs for the mixer (device, which channels feed which mixer channel, the missing-device state).
    private var stateWatch: AnyCancellable?
    /// The monitor bus's sound, played on the headphones (or other private output) the phone is using.
    let monitorPlayer = MonitorPlayer()
    /// Tell the engine which output the monitor can use (it offers it as the monitor's output): the current headphone-type route, or none.
    /// The route is read from the audio session off the main thread, and the engine is told from there.
    func reportOutputs() {
        systemLane.read({ [host] () -> Bool in
            let list = StartStep.run("sound outputs") { MonitorOutputs.list() }
            _ = host.dispatch(["op": "press", "id": "output_devices", "arg": ["devices": list.map { ["id": $0.id, "name": $0.name, "default": $0.isDefault] }]])
            return true
        }) { _ in }
    }
    lazy var audioInputs: IOSAudioInputs = {
        let inputs = IOSAudioInputs { [host] id, samples, age in
            if let age { _ = host.feedAudio(input: id, mono48k: samples, ageMicros: age) } else { _ = host.feedAudio(input: id, mono48k: samples) }
        }
        inputs.reportDevices = { [host] list in
            _ = host.dispatch(["op": "press", "id": "input_devices", "arg": ["devices": list.map { ["id": $0.id, "name": $0.name, "channels": $0.channels] }]])
        }
        inputs.refreshDevices()
        stateWatch = model.$state.sink { [weak inputs] st in inputs?.apply(channels: st.channels) }
        return inputs
    }()

    /// The sample production (design/demo-studio), loaded on a new start-up and cleared in one action.
    lazy var demo: DemoStudioLoader = {
        // A test or capture that asks for the samples gets them, whatever an earlier run on this simulator cleared or removed.
        if ProcessInfo.processInfo.arguments.contains("-SNAPEYE_DEMO_STUDIO") {
            for key in [DemoStudioLoader.clearedKey, DemoStudioLoader.removedKey, DemoStudioLoader.addedKey] { UserDefaults.standard.removeObject(forKey: key) }
        }
        return DemoStudioLoader(host: host)
    }()
    private var demoLoaded = false
    private var rundownEmptied = false
    func clearSamples() { demo.clear(); demoLoaded = false; Task { await model.refresh() } }
    /// The size of the program and preview pictures the engine hands the screen: what this device can show of a 16:9 picture (its
    /// long edge in pixels), at most 1920x1080, and 1280x720 on a device with under 4 GB of memory (battery and copies, not looks).
    static func viewSize(longEdge: Int, memory: UInt64, detail: PictureDetail = .automatic) -> (width: Int, height: Int) {
        detail.viewSize(longEdge: longEdge, memory: memory)
    }

    /// The quality setting (Settings panel): camera size and rate, the detail of the pictures on screen, the recording and streaming size.
    let qualityModel: CameraQualityModel

    /// Whether the system's video encoder takes 4K here, asked of the system (a hardware fact, not a list of models).
    nonisolated static func encoderTakes4K() -> Bool {
        var props: CFDictionary?
        return VTCopySupportedPropertyDictionaryForEncoder(width: 3840, height: 2160, codecType: kCMVideoCodecType_H264, encoderSpecification: nil,
                                                           encoderIDOut: nil, supportedPropertiesOut: &props) == noErr
    }

    /// What this screen shows of a 16:9 picture, at the detail the person chose; told to the engine at once (it applies to the next picture).
    private func applyViewSize(detail: PictureDetail? = nil) {
        let px = UIScreen.main.nativeBounds.size
        let size = Self.viewSize(longEdge: Int(max(px.width, px.height)), memory: ProcessInfo.processInfo.physicalMemory, detail: detail ?? qualityModel.detail)
        snapeye_studio_set_view_size(UInt32(size.width), UInt32(size.height))
    }

    init() {
        // A UI test starts from Automatic (what an earlier test chose is not kept), unless it relaunches to see the choice kept.
        if Self.uiTest, !ProcessInfo.processInfo.arguments.contains("-SNAPEYE_KEEP_QUALITY") {
            for key in [CameraQuality.key, PictureDetail.key, OutputSize.key, CameraQualityModel.eachSourceKey, CameraQualityModel.previewFullKey] { UserDefaults.standard.removeObject(forKey: key) }
        }
        qualityModel = CameraQualityModel(quality: CameraQuality.load(), detail: PictureDetail.load(), output: OutputSize.load())
        if !Self.uiTest || ProcessInfo.processInfo.arguments.contains("-SNAPEYE_CRISP") {   // UI tests keep the small copy; store captures do not
            let px = UIScreen.main.nativeBounds.size
            let size = Self.viewSize(longEdge: Int(max(px.width, px.height)), memory: ProcessInfo.processInfo.physicalMemory, detail: PictureDetail.load())
            snapeye_studio_set_view_size(UInt32(size.width), UInt32(size.height))
        }
        // The size of the program, and so of what is recorded and streamed: the person's choice, read before the engine starts.
        // A saved size this device cannot make now (less memory, no encoder) is not used; the setting falls back to Automatic.
        var chosen = OutputSize.load()
        let can4K = Self.encoderTakes4K()
        if chosen.unavailable(memory: ProcessInfo.processInfo.physicalMemory, encoder4K: can4K) != nil { chosen = .automatic; OutputSize.automatic.save() }
        if let d = chosen.dimensions { snapeye_studio_set_output_size(UInt32(d.width), UInt32(d.height)) }
        qualityModel.encoder4K = can4K
        qualityModel.output = chosen
        // A saved quality this device cannot carry (60 pictures a second with too little memory, say) is Automatic for that part.
        let memory = ProcessInfo.processInfo.physicalMemory
        let safe = QualityGuard.safe(qualityModel.quality, output: chosen, memory: memory)
        if safe != qualityModel.quality { qualityModel.quality = safe; safe.save() }
        // 60 pictures a second only when the person chose it: the program, its recording and the streams follow at the next start.
        snapeye_studio_set_program_fps(safe.fps == 60 ? 60 : 0)
        qualityModel.markRunning(output: chosen, fps: safe.fps == 60 ? 60 : 30)
        // Each source's own file beside the program: on unless the person turned it off (a lighter recording, one encoder).
        snapeye_studio_set_light_recording(qualityModel.recordEachSource ? 0 : 1)
        qualityModel.onRecordEachSource = { on in snapeye_studio_set_light_recording(on ? 0 : 1) }
        snapeye_studio_set_full_preview(qualityModel.previewFull ? 1 : 0)
        qualityModel.onPreviewFull = { on in snapeye_studio_set_full_preview(on ? 1 : 0) }
        let fm = FileManager.default
        let docs = fm.urls(for: .documentDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye Studio", isDirectory: true)
        let support = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        if let docs { try? fm.createDirectory(at: docs, withIntermediateDirectories: true) }
        if let support { try? fm.createDirectory(at: support, withIntermediateDirectories: true) }
        // The engine keeps the last session beside the key file and opens it again at launch. A UI test or capture starts from nothing
        // each time, so its key file lives in a folder of its own.
        var keys = support?.appendingPathComponent("studio-keys.json")
        if Self.uiTest { keys = fm.temporaryDirectory.appendingPathComponent("snapeye-test-" + UUID().uuidString, isDirectory: true).appendingPathComponent("studio-keys.json") }
        if let dir = keys?.deletingLastPathComponent() { try? fm.createDirectory(at: dir, withIntermediateDirectories: true) }
        // A person's Studio starts blank: one empty scene, no channels, nothing made up. Only a UI test that drives the engine's
        // own test scenes and microphones by their ids asks for that rig (not one of the first run, or of the samples).
        let args = ProcessInfo.processInfo.arguments
        snapeye_studio_set_test_rig(Self.uiTest && !args.contains("-SNAPEYE_FIRST_RUN") && !args.contains("-SNAPEYE_DEMO_STUDIO") ? 1 : 0)
        host = StudioHost(recordingsDirectory: docs, keysFile: keys, monitor: monitorPlayer)
        model = StudioModel(transport: host)
        model.ownedMediaFolder = try? Self.mediaFolderURL()
        qualityModel.onQuality = { [weak self] q in
            q.save(); snapeye_studio_set_program_fps(q.fps == 60 ? 60 : 0)      // the program follows at once (after a running recording ends)
            self?.cameraDirector.setQuality(q)
        }
        // The system warns about memory. At a heavy choice (4K, 60 pictures a second, full screen detail) the cameras are stopped
        // and say why instead of waiting to be closed, and the on-screen pictures go back to the usual size.
        NotificationCenter.default.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                let q = self.qualityModel.quality
                if self.qualityModel.detail == .full { self.applyViewSize(detail: .automatic) }
                self.cameraDirector.memoryWarning(heavy: q.height == 2160 || q.fps == 60 || self.qualityModel.output == .p2160)
            }
        }
        qualityModel.onDetail = { [weak self] d in d.save(); self?.applyViewSize() }
        // The output size and the program's rate apply while Studio runs: the engine takes them on its next turn, or when a running
        // recording ends. A fall-back by the engine's first-picture watchdog keeps these choices; Try again sends them once more.
        let sendOutput: (OutputSize, CameraQuality) -> Void = { o, q in
            if let d = o.dimensions { snapeye_studio_set_output_size(UInt32(d.width), UInt32(d.height)) } else { snapeye_studio_set_output_size(0, 0) }
            snapeye_studio_set_program_fps(q.fps == 60 ? 60 : 0)
        }
        qualityModel.onOutput = { [weak self] o in o.save(); if let q = self?.qualityModel.quality { sendOutput(o, q) } }
        qualityModel.onRetry = { [weak self] in if let m = self?.qualityModel { sendOutput(m.output, m.quality) } }
        if ProcessInfo.processInfo.arguments.contains("-SNAPEYE_TEST_QUALITY_FORMATS") { qualityModel.cameraFormats = Self.testFormats; qualityModel.multiCamDevice = true }
        plan.start { [host] grant in host.setEntitlement(grant) }
        reportOutputs()
        MonitorOutputs.watch { [weak self] in self?.monitorPlayer.routeChanged(); self?.reportOutputs() }
        speech.clockStart = Date()
        // Apple's stores forbid downloading code, so the speech engine is the system's on-device recogniser; the engine
        // gets words, not sound. If the system cannot do it, the PCM path stays (it only works with an installed engine).
        let flag = flag, host = host
        mic.onSamples = { samples in if !flag.value { host.pilotFeed(samples, rate: 16_000) } }
        let model = model
        speech.onWords = { words in Task { await model.hear(words) } }
        mic.onBuffer = { [weak self] b in Task { @MainActor in self?.speech.append(b) } }
        stateSink = model.$state.sink { [weak self] st in Task { @MainActor in self?.reconcileCameras(st) } }
    }

    /// The cameras this device has, as switchable Studio sources (a test pattern where there is none).
    /// Copies a video into the app's own folder (security-scoped access to the original ends right after), probes it and
    /// adds it to the engine as a clip. The engine opens files by path, so the copy has to stay.
    /// True from the moment a video is picked until it is in the studio, so the panel can show that something is happening
    /// (a Photos pick spends seconds in the system's own copy before the app sees a file).
    @Published var importing = false
    func importVideo(_ url: URL, scoped: Bool = true) async {
        importing = true; importMessage = nil
        defer { importing = false }
        let access = scoped && url.startAccessingSecurityScopedResource()
        defer { if access { url.stopAccessingSecurityScopedResource() } }
        do {
            let dir = try mediaFolder().appendingPathComponent(UUID().uuidString.lowercased(), isDirectory: true)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let copy = dir.appendingPathComponent(url.lastPathComponent)
            try FileManager.default.copyItem(at: url, to: copy)
            let info = try await MediaProbe.probe(url: copy)
            await model.addClip(info)
            importMessage = model.message
        } catch {
            importMessage = trf("Couldn't add %@: %@", url.lastPathComponent, error.localizedDescription)
        }
    }
    @Published var importMessage: String?
    /// The brand-mark card asks for a logo file; the picker's answer comes back through this.
    var logoContinuation: CheckedContinuation<URL?, Never>?
    @Published var pickingLogo = false

    func chooseLogo() async -> URL? {
        await withCheckedContinuation { c in logoContinuation = c; pickingLogo = true }
    }
    /// Copies the chosen logo into the app's folder (the engine reads it by path) and answers the card.
    func logoChosen(_ result: Result<URL, Error>) {
        defer { pickingLogo = false }
        guard case .success(let url) = result else { logoContinuation?.resume(returning: nil); logoContinuation = nil; return }
        let access = url.startAccessingSecurityScopedResource(); defer { if access { url.stopAccessingSecurityScopedResource() } }
        do {
            let dir = try mediaFolder().appendingPathComponent("logos", isDirectory: true)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let copy = dir.appendingPathComponent(UUID().uuidString.lowercased() + "-" + url.lastPathComponent)
            try FileManager.default.copyItem(at: url, to: copy)
            logoContinuation?.resume(returning: copy)
        } catch { importMessage = trf("Couldn't use that logo: %@", error.localizedDescription); logoContinuation?.resume(returning: nil) }
        logoContinuation = nil
    }

    private func mediaFolder() throws -> URL { try Self.mediaFolderURL() }

    /// Where the app keeps its own copies of the videos people add. Removing a video deletes its copy here and nothing outside it.
    nonisolated static func mediaFolderURL() throws -> URL {
        let base = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        let dir = base.appendingPathComponent("SnapEye Studio Media", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    /// UI tests cannot drive the system pickers: with `-SNAPEYE_TEST_CLIP` a generated clip is imported the same way.
    func importTestClipIfAsked() {
        guard ProcessInfo.processInfo.arguments.contains("-SNAPEYE_TEST_CLIP") else { return }
        Task { @MainActor in
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("Test clip.mp4")
            // Three minutes, so a slow test runner still finds it playing after taking its scene and reopening the panel
            // (a 20 s clip had ended by then); 5 pictures a second keeps it quick to make.
            guard (try? TestClip.make(seconds: 180, at: url, fps: 5)) != nil else { return }
            await importVideo(url, scoped: false)
        }
    }

    /// The system is asked off the main thread, so the Studio is drawn first and the cameras appear when they are found.
    /// A test pattern asked for (UI tests) needs no asking and is there at once.
    func loadCameras(testPattern: Bool) {
        if testPattern && cameras.isEmpty { setCameras([], testPattern: true) }
        systemLane.read({ StartStep.run("camera discovery") { CameraCatalog.available() } }) { [weak self] found in
            self?.setCameras(found, testPattern: testPattern)
        }
    }

    func setCameras(_ found: [CameraChoice], testPattern: Bool) {
        var list = found
        if testPattern || list.isEmpty {
            list.append(CameraChoice(id: "cam-test", name: tr("Test pattern camera"), position: .unspecified, deviceType: nil))
        }
        if Self.testCameraSets {
            list.append(CameraChoice(id: "cam-test-2", name: "Test pattern camera 2", position: .unspecified, deviceType: nil))
            list.append(CameraChoice(id: "cam-test-3", name: "Test pattern camera 3", position: .unspecified, deviceType: nil))
        }
        cameraChoices = Dictionary(list.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        cameraOrder = list.map(\.id)
        rig.setChoices(list)
        if !ProcessInfo.processInfo.arguments.contains("-SNAPEYE_TEST_QUALITY_FORMATS") {
            // What each camera really offers, asked of the system off the main thread (the menus show only that).
            let listed = list, multi = AVCaptureMultiCamSession.isMultiCamSupported && !ProcessInfo.processInfo.isiOSAppOnMac
            Task.detached { [weak self] in
                let formats: [[CameraFormatInfo]] = listed.compactMap { c in
                    guard c.deviceType != nil else { return nil }
                    let device: AVCaptureDevice? = c.deviceID.flatMap { AVCaptureDevice(uniqueID: $0) } ?? c.deviceType.flatMap { AVCaptureDevice.default($0, for: .video, position: c.position) }
                    return device.map { StudioCameraRig.infos($0) }
                }
                await MainActor.run { self?.qualityModel.cameraFormats = formats; self?.qualityModel.multiCamDevice = multi }
            }
        }
        if !cameraOn.isEmpty { cameraDirector.camerasChanged() }
        publishCameras()
        // A camera that is on and has left the list (unplugged) has no switch to turn it off: it is released here.
        for id in cameraOn where cameraChoices[id] == nil { Task { @MainActor in await switchOff(id, note: nil) } }
    }
    private var cameraOrder: [String] = []
    /// UI tests with `-SNAPEYE_TEST_QUALITY_FORMATS`: a back camera that does 4K only alone and 1080p/720p beside others, and a front
    /// camera with no 4K, so the quality menus can be driven without a real camera.
    nonisolated static let testFormats: [[CameraFormatInfo]] = [
        [CameraFormatInfo(width: 3840, height: 2160, minFPS: 1, maxFPS: 30, binned: false, multiCam: false),
         CameraFormatInfo(width: 1920, height: 1080, minFPS: 1, maxFPS: 60, binned: false, multiCam: true),
         CameraFormatInfo(width: 1280, height: 720, minFPS: 1, maxFPS: 30, binned: true, multiCam: true)],
        [CameraFormatInfo(width: 1920, height: 1080, minFPS: 1, maxFPS: 30, binned: false, multiCam: true),
         CameraFormatInfo(width: 1280, height: 720, minFPS: 1, maxFPS: 30, binned: false, multiCam: true)]]

    /// The camera list as the Studio shows it: on or off, and in words why one gives no picture.
    private func publishCameras() {
        cameras = cameraOrder.compactMap { cameraChoices[$0] }.map { c in
            let on = cameraOn.contains(c.id)
            return StudioCamera(id: c.id, name: c.name, on: on, hold: on ? cameraStates[c.id]?.hold : cameraNotes[c.id])
        }
    }

    /// On: the engine gets a source (and a scene) for it, and the rig is asked to run it beside the cameras already on. It may
    /// have to wait (the device cannot run it with them) or be paused; it then says so, and starts by itself when it can.
    /// Off: only this camera leaves the rig; the others keep running. A camera that is on can always be switched off: it stops
    /// first, whatever the engine answers, and what the engine keeps is told in words (see `CameraSwitch`).
    func toggleCamera(_ cam: StudioCamera) {
        ReaderTrace.note("toggleCamera \(cam.id) tapped, on=\(cameraOn.contains(cam.id))")
        Task { @MainActor in await toggleCameraNow(cam.id) }
    }

    /// One change per camera at a time: a tap while this camera is still being switched on or off is ignored (the switch shows
    /// the state it will have), so a pending removal can never delete the source of a camera that was just switched on again.
    func toggleCameraNow(_ id: String) async {
        guard let choice = cameraChoices[id], busy.insert(id).inserted else { return }
        defer { busy.remove(id) }
        if cameraOn.contains(id) { await turnOff(id, note: nil, takeOut: true); return }
        cameraNotes[id] = nil
        if choice.deviceType != nil, !(await AVCaptureDevice.requestAccess(for: .video)) { cameraNotes[id] = .noAccess; publishCameras(); return }
        await model.refresh()
        // A source that stayed when the camera was last switched off is used again; adding it would be refused as a duplicate.
        if CameraSwitch.needsSource(id, in: model.state) {
            await model.press("source_add", arg: ["id": id, "name": choice.name, "kind": "external"])
            ReaderTrace.note("source_add answered, message=\(model.message ?? "none")")
            guard model.message == nil else { publishCameras(); return }
        }
        cameraOn.insert(id)
        cameraDirector.want(id)
        publishCameras()
    }
    private var busy = Set<String>()

    /// `-SNAPEYE_DIAG -SNAPEYE_DIAG_CAMS n` (profiling on a real device, nothing taps for us): n cameras are switched on one by one,
    /// three seconds apart, the way a person would do it in the camera list.
    func diagAutoRun() {
        let a = ProcessInfo.processInfo.arguments
        guard ReaderTrace.diag, let i = a.firstIndex(of: "-SNAPEYE_DIAG_CAMS"), i + 1 < a.count, let n = Int(a[i + 1]), n > 0, !diagRan else { return }
        diagRan = true
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(4))
            for k in 0..<n {
                guard let self, k < self.cameraOrder.count else { break }
                let id = self.cameraOrder[k]
                ReaderTrace.note("DIAG switching on \(id)")
                await self.toggleCameraNow(id)
                try? await Task.sleep(for: .seconds(3))
            }
            ReaderTrace.note("DIAG cameras requested")
        }
    }
    private var diagRan = false

    /// A camera goes off: switched off by the person, its source gone from the engine, the camera dead, or no longer in the list.
    /// It needs no entry in the list (a camera that left it is still stopped), and a change already under way for it is not doubled.
    private func switchOff(_ id: String, note: CameraHold?, takeOut: Bool = true) async {
        guard cameraOn.contains(id), busy.insert(id).inserted else { return }
        defer { busy.remove(id) }
        await turnOff(id, note: note, takeOut: takeOut)
    }

    /// The capture stops and the switch reads off first, whatever the engine then says about the source. `takeOut: false` keeps
    /// the source and its scene (a camera that failed is tried again with its switch, and its scene is still there).
    private func turnOff(_ id: String, note: CameraHold?, takeOut: Bool) async {
        guard cameraOn.contains(id) else { return }
        cameraDirector.release(id); cameraOn.remove(id); cameraStates[id] = nil; cameraNotes[id] = note
        publishCameras()
        if takeOut { _ = await CameraSwitch.takeOut(sourceID: id, name: cameraChoices[id]?.name ?? id, model: model) }
    }

    /// The switches follow what is real: a camera whose source the engine no longer has (its scene was deleted) is stopped, and
    /// one the rig gave up on (it could not be started, or stopped and did not come back) reads off with its reason.
    func reconcileCameras(_ state: StudioState) {
        guard model.connected, !cameraOn.isEmpty, readding == 0 else { sourceWatch = CameraSwitch.SourceWatch(); return }
        let gone = sourceWatch.check(running: Dictionary(uniqueKeysWithValues: cameraOn.map { ($0, $0) }), sources: CameraSwitch.sourceIDs(in: state))
        for id in gone { Task { @MainActor in await switchOff(id, note: nil) } }
    }
    private var sourceWatch = CameraSwitch.SourceWatch()
    private var readding = 0
    private var stateSink: AnyCancellable?

    private func reconcileDead(_ states: [String: CameraState]) {
        Task { @MainActor in await switchDeadOff(states) }
    }

    /// A camera the rig gave up on reads off with its reason. Its source and scene stay, so a failure to attach does not delete
    /// the person's scene, and its switch tries again.
    func switchDeadOff(_ states: [String: CameraState]) async {
        for (id, state) in states where state == .held(.unavailable) && cameraOn.contains(id) { await switchOff(id, note: .unavailable, takeOut: false) }
    }

    /// The first-run choice "Load the sample project", and what a UI test or capture asking for the samples does at start.
    func loadSamples() {
        for key in [DemoStudioLoader.clearedKey, DemoStudioLoader.removedKey, DemoStudioLoader.addedKey] { UserDefaults.standard.removeObject(forKey: key) }
        // always through load(): it writes the choice down and adds what is missing, even where some samples are already in
        if demo.load() { demoLoaded = true } else if demoLoaded { demo.startFeeding() }
        Task { await model.refresh() }
    }

    /// A project was opened or a blank one begun: the engine started over, so the cameras that are running are added again.
    func projectChanged() {
        // Set at once, before the engine's restart shows in the polled state: until the cameras are added again, no camera is
        // judged by what the engine has.
        readding += 1; sourceWatch = CameraSwitch.SourceWatch()
        Task { @MainActor in
            defer { sourceWatch = CameraSwitch.SourceWatch(); readding -= 1 }
            for id in cameraOn.sorted() {
                guard cameraOn.contains(id), let cam = cameras.first(where: { $0.id == id }) else { continue }
                await model.press("source_add", arg: ["id": cam.id, "name": cam.name, "kind": "external"])
            }
            await model.refresh()
        }
    }

    func start() {
        let a = ProcessInfo.processInfo.arguments
        let firstRunDone: () -> Void = { [host] in _ = host.dispatch(["op": "press", "id": "project_first_run", "arg": ["done": true]]) }
        // Back in the Studio: a camera that failed or stopped giving pictures is started again (one the system paused comes
        // back by itself, when whoever has it now lets go).
        if !cameraOn.isEmpty { cameraDirector.nudge() }
        // The starter project has a three-step rundown. A UI test of the empty Rundown panel asks for none (one undoable edit).
        if Self.uiTest && a.contains("-SNAPEYE_EMPTY_RUNDOWN") && !rundownEmptied {
            rundownEmptied = true      // once: the Studio can start again when its tab comes back
            _ = host.dispatch(["op": "press", "id": "rundown_new", "arg": [String: Any]()])
        }
        if demoLoaded { demo.startFeeding() }
        else if a.contains("-SNAPEYE_DEMO_STUDIO") { firstRunDone(); loadSamples() }       // in step with the first request, as a capture or test expects
        // UI tests start from the engine's test rig, without the welcome, unless they ask for it
        else if Self.uiTest && !a.contains("-SNAPEYE_FIRST_RUN") { firstRunDone() }
        else {
            // a session the engine reopened that holds the samples gets its pictures back
            Task { @MainActor in await model.refresh(); if demo.resumeIfRestored() { demoLoaded = true } }
        }
        model.startPolling()
        StudioPerf.shared.start()
        // The cameras are lowered when the device warms up (the rig does that); the person is told once, in a few words.
        thermalWatch = NotificationCenter.default.addObserver(forName: ProcessInfo.thermalStateDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                let note = self.cameraOn.isEmpty ? nil : CameraThermal.note(step: StudioCameraRig.thermalStep, quality: self.qualityModel.quality)
                self.qualityModel.heatNote = note
                if let note { Task { await self.model.showMessage(note, kind: .hint) } }
            }
        }
        // Offer the system recogniser without asking for permission yet: the prompt comes only when the operator arms the
        // autopilot and the recogniser actually starts listening.
        Task { @MainActor in
            if await speech.availability() == .ready { externalSpeech = await model.useExternalSpeech(true) }
        }
        if Self.uiTest {   // the clip's state once a second in the app diary (what the engine says while a clip sits in Preparing)
            Task { @MainActor [weak self] in
                while let self, !Task.isCancelled {
                    for c in self.model.state.items("clip") {
                        let raw = c.raw.object?.filter { !["thumb", "path", "name", "id", "kind"].contains($0.key) }.map { "\($0.key)=\($0.value)" }.sorted().joined(separator: " ") ?? ""
                        ReaderTrace.note("clip state: " + raw)
                    }
                    try? await Task.sleep(for: .seconds(1))
                }
            }
        }
        pump?.cancel()
        let host = host
        pump = Task { [weak self] in
            var turn = 0
            var thumbs: [String: CGImage] = [:]
            while !Task.isCancelled {
                // The strip's pictures are asked for again every few seconds (the request lapses by itself) and read about twice a second.
                let ids = self?.model.state.scenes.map(\.itemID) ?? []
                // Off the main thread: this task runs on it, and a request waits for the host's lock behind any other request.
                if turn % (Self.uiTest ? 10 : 30) == 0, !ids.isEmpty {
                    await Task.detached { _ = host.dispatch(["op": "press", "id": "thumbnails_watch", "arg": ["client": "ios-strip", "scenes": ids, "max_w": 320, "fps": 3]]) }.value
                }
                let wantThumbs = turn % (Self.uiTest ? 4 : 5) == 1 ? ids : []
                turn += 1
                let turnStarted = Date()
                let frames = await Task.detached { (host.frame(preview: false), host.frame(preview: true), host.pilotListening, wantThumbs.compactMap { id in host.thumbnail(id).map { (id, $0) } }) }.value
                guard let self else { return }
                for (id, t) in frames.3 { thumbs[id] = Self.image(t) }
                let drawStarted = Date()
                self.pictures = StudioPictures(program: frames.0.flatMap(Self.image), preview: frames.1.flatMap(Self.image), thumbs: thumbs)
                StudioPerf.shared.turn(read: drawStarted.timeIntervalSince(turnStarted) * 1000, mainWork: Date().timeIntervalSince(drawStarted) * 1000)
                if Self.uiTest, !self.firstTurnNoted {   // the main thread has taken the Studio's first picture turn: it is drawing and answering
                    self.firstTurnNoted = true
                    ReaderTrace.note("studio start: answering, first picture turn \(Int(Date().timeIntervalSince(self.built) * 1000)) ms after the Studio was built")
                }
                // With external speech the engine reports `listening` too (armed): open the microphone for the system recogniser.
                let wantsMic = frames.2 || (self.externalSpeech && self.model.state.follow?.raw["state"]?.string == "armed")
                if wantsMic && !self.mic.running {
                    if self.externalSpeech {
                        if await self.speech.requestAccess() { try? self.mic.start(); self.speech.start() }
                    } else { try? self.mic.start() }
                }
                else if !wantsMic && self.mic.running { self.mic.stop(); self.speech.stop() }
                let rest = PicturePace.rest(afterMs: Date().timeIntervalSince(turnStarted) * 1000, hot: ProcessInfo.processInfo.thermalState.rawValue >= ProcessInfo.ThermalState.serious.rawValue)
                try? await Task.sleep(for: .milliseconds(Self.uiTest ? 300 : rest))   // under UI tests the accessibility queries share the main thread: fewer pictures to draw
            }
        }
    }
    nonisolated static let uiTest = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST")

    private var thermalWatch: NSObjectProtocol?
    func stop() { if let thermalWatch { NotificationCenter.default.removeObserver(thermalWatch); self.thermalWatch = nil }; demo.stop(); model.stopPolling(); StudioPerf.shared.stop(); pump?.cancel(); pump = nil; mic.stop(); speech.stop() }

    nonisolated static func image(_ f: (width: Int, height: Int, rgba: Data)) -> CGImage? {
        guard let provider = CGDataProvider(data: f.rgba as CFData) else { return nil }
        return CGImage(width: f.width, height: f.height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: f.width * 4,
                       space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}

struct StudioScreen: View {
    @ObservedObject var controller: StudioController
    @EnvironmentObject private var env: AppEnvironment
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var pickingFile = false
    @State private var pickingDeck = false
    @State private var showAbout = false
    @State private var photo: PhotosPickerItem?
    /// The landscape rail's "Go to" menu: the one way to the other tabs while the tab bar is hidden (design/STUDIO-PHONE-PANELS.md 4).
    /// Slides are the rail's own panel and About is in the Settings panel, so neither is repeated here.
    private var goTo: [StudioMenuItem] {
        var items = [StudioMenuItem("Camera", systemImage: "iphone.rear.camera") { env.tab = .camera },
                     StudioMenuItem("Remote", systemImage: "dot.radiowaves.left.and.right") { env.tab = .remote }]
        if !ProcessInfo.processInfo.isiOSAppOnMac { items.append(StudioMenuItem("Capture", systemImage: "record.circle") { env.tab = .capture }) }
        return items
    }
    var body: some View {
        // No NavigationStack: the Studio has no title bar and pushes nothing (its sheets bring their own).
        StudioView(model: controller.model, pictures: controller.pictures, cameras: controller.cameras, onToggleCamera: { controller.toggleCamera($0) },
                   mediaImport: AnyView(importButtons), chooseLogo: { await controller.chooseLogo() }, audioInputs: controller.audioInputs, clearSamples: { controller.clearSamples() },
                   loadSamples: { controller.loadSamples() }, projectChanged: { controller.projectChanged() }, slides: env.presentation, openSlides: { pickingDeck = true }, hostMenu: goTo,
                   slidesAccessory: AnyView(SlidesHostControls(model: env.presentation)),
                   settingsExtra: AnyView(Button { showAbout = true } label: { Label("About and support", systemImage: "info.circle") }
                       .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-about")),
                   panelRequest: $env.studioPanelRequest, qualityCard: AnyView(CameraQualityCard(model: controller.qualityModel)), qualityModel: controller.qualityModel)
            // A phone on its side: the tab bar never floats over the Studio. It is back upright, on every other tab.
            .toolbarVisibility(verticalSizeClass == .compact ? .hidden : .automatic, for: .tabBar)
            .environment(\.studioPlan, controller.plan)
        .sheet(isPresented: $showAbout) { SettingsView() }
        .fileImporter(isPresented: $pickingDeck, allowedContentTypes: PresentationModel.deckTypes) { result in
            switch result {
            case .success(let url): env.openDeck(url: url)
            case .failure(let e): env.deckError = e.localizedDescription
            }
        }
        .fileImporter(isPresented: $pickingFile, allowedContentTypes: [.movie, .mpeg4Movie, .quickTimeMovie]) { result in
            if case .success(let url) = result { controller.importing = true; Task { await controller.importVideo(url) } }
            else if case .failure(let e) = result { controller.importMessage = e.localizedDescription }
        }
        .fileImporter(isPresented: Binding(get: { controller.pickingLogo }, set: { if !$0, controller.pickingLogo { controller.logoChosen(.failure(CocoaError(.userCancelled))) } }),
                      allowedContentTypes: [.png, .svg, .webP, .image]) { controller.logoChosen($0) }
        .onChange(of: photo) { _, item in
            guard let item else { return }
            controller.importing = true; controller.importMessage = nil
            Task {
                if let v = try? await item.loadTransferable(type: PickedVideo.self) { await controller.importVideo(v.url, scoped: false) }
                else { controller.importing = false; controller.importMessage = tr("That video could not be loaded from Photos.") }
                photo = nil
            }
        }
        .onAppear { if ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST") { MainThreadWatchdog.start() }; controller.importTestClipIfAsked(); controller.loadCameras(testPattern: ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST")); controller.start(); controller.diagAutoRun() }
        .onDisappear { controller.stop() }
        .overlay(alignment: .topLeading) { if ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST") { BridgeTraceProbe() } }
    }
}

/// UI-test mode only: what the file bridge did lately (writer open / finish timings, reader calls), as an invisible element the
/// UI tests read when something hangs, since an app's own log is not part of a CI test log.
struct BridgeTraceProbe: View {
    var body: some View {
        TimelineView(.periodic(from: .now, by: 5)) { _ in
            Text(ReaderTrace.dump().suffix(200).joined(separator: "\n")).font(.system(size: 1)).opacity(0.01)
                .frame(width: 1, height: 1).clipped().allowsHitTesting(false)
                .accessibilityIdentifier("bridge-trace")
        }
    }
}

extension StudioScreen {
    var importButtons: some View {
        let files = Button { pickingFile = true } label: { Label("From Files", systemImage: "folder") }
            .buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-media-files")
        let photos = PhotosPicker(selection: $photo, matching: .videos) { Label("From Photos", systemImage: "photo.on.rectangle") }
            .buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-media-photos")
        return VStack(alignment: .leading, spacing: StudioTheme.s1) {
            // Side by side where they fit; stacked in the 248 to 340 pt panel of a phone on its side, where two fixed-size buttons
            // made the panel's content 363 pt wide and spill over the picture.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: StudioTheme.s1) { files; photos; Spacer(minLength: 0) }
                VStack(alignment: .leading, spacing: StudioTheme.s1) { files; photos }
            }
            if controller.importing {
                HStack(spacing: StudioTheme.s1) { ProgressView().controlSize(.small); Text("Adding your video…").font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
                    .accessibilityElement(children: .combine).accessibilityIdentifier("studio-media-importing")
            } else if let m = controller.importMessage { Text(m).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText).accessibilityIdentifier("studio-media-message") }
        }
    }
}
