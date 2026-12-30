import AppKit
import SwiftUI
import SnapEyeKit
import Combine

extension StudioHost: StudioTransport { func send(_ request: String) -> String? { dispatch(json: request) } }

/// Owns the Studio engine host for the window: the shared SwiftUI Studio (`SnapEyeKit.StudioView`), the picture pump
/// (program and preview into the view, program into the presentation windows), the autopilot's microphone, and the
/// Mac-only outputs (virtual camera, virtual microphone).
@MainActor
final class StudioController: ObservableObject {
    static let shared = StudioController()
    let host: StudioHost
    /// The paid Studio plan: StoreKit in the App Store build, the licensing service's signed licence in the download build.
    let plan: any StudioPlanProviding = sellsThroughTheAppStore ? StudioPlanStore() : DirectStudioPlan()
    /// UI tests run the unsandboxed Debug build; `--fake-capture -SNAPEYE_APP_STORE_PLAN` gives them the App Store build's paywall.
    static var sellsThroughTheAppStore: Bool {
        let arguments = ProcessInfo.processInfo.arguments
        return BuildFlavour.current == .macAppStore || (arguments.contains("--fake-capture") && arguments.contains("-SNAPEYE_APP_STORE_PLAN"))
    }
    /// Sound inputs for the mixer (device, channel mapping, missing-device state).
    lazy var demo = DemoStudioLoader(host: host)
    private var stateWatch: AnyCancellable?
    private var demoLoaded = false
    /// The first-run choice "Load the sample project".
    func loadSamples() {
        for key in [DemoStudioLoader.clearedKey, DemoStudioLoader.removedKey, DemoStudioLoader.addedKey] { UserDefaults.standard.removeObject(forKey: key) }
        // always through load(): it writes the choice down and adds what is missing, even where some samples are already in
        if demo.load() { demoLoaded = true } else if demoLoaded { demo.startFeeding() }
        Task { await model.refresh() }
    }
    /// A project was opened or a blank one begun: the engine started over, so the cameras that are running are added again.
    func projectChanged() {
        cameras.readdRunning()
        Task { await model.refresh() }
    }
    func clearSamples() { demo.clear(); demoLoaded = false; Task { await model.refresh() } }
    lazy var audioInputs: MacAudioInputs = {
        let inputs = MacAudioInputs { [host] id, samples in host.feedAudio(input: id, mono48k: samples) }
        inputs.reportDevices = { [host] list in
            host.dispatch(["op": "press", "id": "input_devices", "arg": ["devices": list.map { ["id": $0.id, "name": $0.name, "channels": $0.channels] }]])
        }
        inputs.refreshDevices()
        reportOutputs()
        MonitorOutputs.watch { [weak self] in self?.reportOutputs() }
        stateWatch = model.$state.sink { [weak inputs, weak self] st in
            inputs?.apply(channels: st.channels)
            self?.monitorPlayer.setOutput(st.option("monitor_output")?.text ?? "")     // the output the person picked for listening
        }
        return inputs
    }()
    let model: StudioModel
    /// Tell the engine which sound outputs exist (it offers them as the monitor's output) whenever they change. The audio system
    /// is asked off the main thread (it is a service and can be slow to answer), and the engine is told from there.
    func reportOutputs() {
        systemLane.read({ [host] () -> Bool in
            let list = MonitorOutputs.list()
            host.dispatch(["op": "press", "id": "output_devices", "arg": ["devices": list.map { ["id": $0.id, "name": $0.name, "default": $0.isDefault] }]])
            return true
        }) { _ in }
    }
    /// The questions the Studio asks the system at start (which sound outputs exist): asked on this lane, never on the main thread.
    private let systemLane = OffMain("mac.devices")
    /// The monitor bus's sound, played on the output the person picks.
    let monitorPlayer = MonitorPlayer()
    /// Pictures from the engine for the presentation windows.
    let frames = EngineFrameSource()
    /// Every video input of this Mac as a Studio source.
    lazy var cameras: MacCameras = {
        let list = MacCameras(host: host)
        list.onNotice = { [weak self] words in Task { @MainActor in await self?.model.showMessage(words, kind: .hint) } }
        cameraWatch = model.$state.sink { [weak list] st in Task { @MainActor in list?.reconcile(with: st) } }   // a deleted scene stops its camera
        return list
    }()
    private var cameraWatch: AnyCancellable?
    /// A window showing what is going out, on any display.
    lazy var programMonitor = ProgramMonitorController(source: frames)
    @Published var pictures = StudioPictures()
    @Published var vcamOn = false
    @Published var micDevices: [String] = []
    @Published var micDevice = ""
    @Published var micOn = false
    /// The virtual microphone could not start on the chosen device: the device list stays in reach so another can be picked.
    @Published var micFailed = false
    @Published var outputMessage: String?
    private(set) var deckSource: DeckFrameSource?
    private var pump: Task<Void, Never>?
    private let mic = AutopilotMicrophone()
    private var micRunning = false
    private let speech = OnDeviceSpeech()
    /// True when Apple's on-device recogniser does the listening for the autopilot (no speech engine to install).
    private var externalSpeech = false

    init() {
        NDIPlatform.hostAllows = BuildFlavour.current.capabilities.ndi     // the Mac App Store build shows no NDI
        snapeye_studio_set_ndi_allowed(BuildFlavour.current.capabilities.ndi ? 1 : 0)   // and the engine agrees (before the host starts)
        snapeye_studio_set_view_size(1920, 1080)      // the canvas's own pixels: a Retina window upscales a small copy into mush
        let fm = FileManager.default
        // Store pictures use their own temporary folders: nothing of the owner's is read or written.
        let capturing = ProcessInfo.processInfo.arguments.contains("--store-art")
        let scratch = fm.temporaryDirectory.appendingPathComponent("snapeye-store-art", isDirectory: true)
        let movies = capturing ? scratch.appendingPathComponent("movies") : fm.urls(for: .moviesDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye Studio", isDirectory: true)
        // A UI test starts from nothing every time: the engine keeps the last session beside its key file and opens it at launch,
        // so a test's key file lives in a folder of its own.
        let testing = ProcessInfo.processInfo.arguments.contains("--fake-capture")
        let support = testing ? fm.temporaryDirectory.appendingPathComponent("snapeye-test-" + UUID().uuidString, isDirectory: true)
            : capturing ? scratch.appendingPathComponent("support")
            : fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye", isDirectory: true)
        if let support { try? fm.createDirectory(at: support, withIntermediateDirectories: true) }
        host = StudioHost(recordingsDirectory: movies, keysFile: support?.appendingPathComponent("studio-keys.json"), monitor: monitorPlayer)
        model = StudioModel(transport: host)
        plan.start { [host] grant in host.setEntitlement(grant) }   // the gate is on from here, in both builds, even for no plan
        // The Mac's own outputs ask the same gate before they start (the displays' gate is installed by AppModel, so the capture
        // window's list asks it too).
        programMonitor.gate = { [weak self] in self?.allowStart("monitor_on", true) ?? false }
        mic.onSamples = { [host] ints in host.pilotFeed(ints.map { Float($0) / 32768 }, rate: 16_000) }
        mic.onBuffer = { [speech] buffer in speech.append(buffer) }
        speech.onWords = { [model] words in Task { await model.hear(words) } }
        // The output devices for the virtual microphone: asked off the main thread (the audio system can take seconds to answer,
        // and the window must not wait for it); the list and the first choice are filled in when the answer is there.
        systemLane.read({ StudioHost.micDevices() }) { [weak self] found in
            guard let self else { return }
            self.micDevices = found
            if self.micDevice.isEmpty || !found.contains(self.micDevice) { self.micDevice = Self.firstMicChoice(found) }
        }
    }

    /// The output offered first for the virtual microphone: a virtual cable if one is installed, otherwise the first device.
    nonisolated static func firstMicChoice(_ devices: [String]) -> String {
        devices.first(where: { $0.localizedCaseInsensitiveContains("blackhole") || $0.localizedCaseInsensitiveContains("loopback") }) ?? devices.first ?? ""
    }

    func start() {
        guard pump == nil else { return }
        model.startPolling()
        let a = ProcessInfo.processInfo.arguments
        let firstRunDone: () -> Void = { [host] in _ = host.dispatch(["op": "press", "id": "project_first_run", "arg": ["done": true]]) }
        if a.contains("--no-samples") { firstRunDone() }
        // UI tests and store pictures start from the samples with no welcome (unless a test asks for it); a person's own launch starts
        // as their saved launch choice says: the welcome the first time, then the project they chose or the last one.
        else if (a.contains("--fake-capture") || a.contains("--store-art")) && !a.contains("-SNAPEYE_FIRST_RUN") { firstRunDone(); loadSamples() }
        else { Task { @MainActor in await model.refresh(); if demo.resumeIfRestored() { demoLoaded = true } } }
        speech.clockStart = Date()
        if !ProcessInfo.processInfo.arguments.contains("--store-art") && !ProcessInfo.processInfo.arguments.contains("--fake-capture") {     // no permission prompts while taking pictures or in UI tests (a prompt covers the window)
            Task { @MainActor in
                if await speech.requestAccess(), await speech.availability() == .ready { externalSpeech = await model.useExternalSpeech(true) }
            }
        }
        AppModel.shared.presentation.source = deckSource ?? frames
        let host = host
        pump = Task { [weak self] in
            var tick = 0
            var thumbs: [String: CGImage] = [:]
            while !Task.isCancelled {
                if let me = self, tick % 150 == 10 || (tick < 150 && tick % 30 == 10) { me.watchThumbnails() }
                if let me = self, tick % 6 == 0 {
                    for sc in me.model.state.scenes { if let t = host.thumbnail(sc.itemID), let img = Self.image((t.width, t.height, t.rgba)) { thumbs[sc.itemID] = img } }
                }
                let pics = await Task.detached { (host.frame(preview: false), host.frame(preview: tick % 3 == 0), host.pilotListening) }.value
                guard let self else { return }
                if tick % 30 == 29 { self.demo.noteRemovals(presentIDs: self.demo.presentIDs()) }
                if let p = pics.0 { self.frames.push(.main, width: p.width, height: p.height, rgba: p.rgba) }
                if tick % 3 == 0 {
                    self.pictures = StudioPictures(program: pics.0.flatMap(Self.image), preview: pics.1.flatMap(Self.image), thumbs: thumbs)
                }
                // The engine reports `listening` when it wants sound; with Apple's recogniser it only says armed.
                let wantsMic = pics.2 || (self.externalSpeech && self.model.state.follow?.raw["state"]?.string == "armed")
                if wantsMic && !self.micRunning {
                    self.micRunning = (try? self.mic.start()) != nil
                    if self.micRunning && self.externalSpeech { self.speech.start() }
                } else if !wantsMic && self.micRunning { self.mic.stop(); self.speech.stop(); self.micRunning = false }
                tick += 1
                try? await Task.sleep(for: .milliseconds(33))
            }
        }
    }

    /// Ask the engine for the strip's small pictures of every scene (renewed every few seconds while the window is open).
    func watchThumbnails() {
        let ids = model.state.scenes.map(\.itemID)
        guard !ids.isEmpty else { return }
        host.dispatch(["op": "press", "id": "thumbnails_watch", "arg": ["client": "mac-strip", "scenes": ids, "max_w": 320, "fps": 5]])
    }

    func stop() {
        model.stopPolling(); pump?.cancel(); pump = nil
        if micRunning { mic.stop(); speech.stop(); micRunning = false }
        cameras.stopAll(); host.vcamStop(); host.micStop(); vcamOn = false; micOn = false
    }

    /// Present a deck: the presentation windows draw its slides instead of the engine's picture.
    func present(deck: SlideDeck) {
        let source = DeckFrameSource(deck: deck)
        deckSource = source
        AppModel.shared.presentation.source = source
        PresenterController.shared.open(deck: deck, output: source)
    }

    /// Pick video files and put them in the media pool. The engine opens them by path, so the file stays where it is.
    func chooseVideos() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.movie, .mpeg4Movie, .quickTimeMovie]
        panel.allowsMultipleSelection = true
        guard panel.runModal() == .OK else { return }
        let urls = panel.urls, model = model
        Task {
            for u in urls {
                do { await model.addClip(try await MediaProbe.probe(url: u, id: Self.clipID(for: u))) }
                catch { await model.showMessage(error.localizedDescription, kind: .error) }
            }
        }
    }

    /// Pick the picture for the brand mark: PNG, SVG or WebP with a transparent background (the engine reads files up to 300 KB).
    func chooseLogo() async -> URL? {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.png, .svg, .webP]
        panel.allowsMultipleSelection = false
        panel.message = tr("Choose a logo: PNG, SVG or WebP with a transparent background (up to 300 KB)")
        return panel.runModal() == .OK ? panel.url : nil
    }

    /// Whether the engine's key map binds this chord (the state's `keys` item lists the bindings).
    func isBound(_ chord: String) -> Bool {
        model.state.items("keys").first?.raw["bindings"]?.array?.contains { $0["chord"]?.string == chord } ?? false
    }

    /// A safe clip id from a file name: letters, digits and dashes.
    nonisolated static func clipID(for url: URL) -> String {
        let base = url.deletingPathExtension().lastPathComponent.map { $0.isLetter || $0.isNumber ? String($0) : "-" }.joined()
        return base.isEmpty ? "clip-" + UUID().uuidString.prefix(6).lowercased() : base
    }

    /// Whether the Studio plan lets an output this Mac runs itself start (`id`/`arg`: the press that would start it). The engine's
    /// gate answers, the same one Record and Go Live pass; when it refuses, the paywall opens (in the Studio window, which is
    /// brought up when the press came from elsewhere, such as the capture window's display list) and the output stays off.
    @discardableResult
    func allowStart(_ id: String, _ arg: Any) -> Bool {
        if Self.allowStart(id, arg, host: host, model: model) { return true }
        showStudioForPaywall()
        return false
    }

    /// The decision itself, apart from the window: asks `host`'s gate and, when refused, puts the paywall request on `model` (the
    /// Studio's StudioPlanPresenter shows it). Unit tests call this with a host of their own.
    static func allowStart(_ id: String, _ arg: Any, host: StudioHost, model: StudioModel) -> Bool {
        guard let refused = host.refusal(id, arg) else { return true }
        model.paywall = refused
        return false
    }

    private func showPaywall(_ request: StudioPaywallRequest) {
        model.paywall = request
        showStudioForPaywall()
    }
    /// The paywall is a sheet of the Studio window: bring the window up when the refusal came from elsewhere (the capture window).
    private func showStudioForPaywall() {
        if !StudioWindowController.shared.isOpen, NSClassFromString("XCTestCase") == nil { StudioWindowController.shared.show() }
    }

    func setVirtualCamera(_ on: Bool) {
        if on {
            guard allowStart("vcam_on", true) else { vcamOn = false; return }
            let ring = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?
                .appendingPathComponent("SnapEye/vcam.ring")
            let started: StudioHost.OutputStart = ring.map { host.vcamStart(ringFile: $0) } ?? .failed
            if started == .refused { vcamOn = false; showPaywall(StudioPaywallRequest(feature: "live", plan: model.state.entitlement?.plan ?? "free")); return }
            guard started == .started else { outputMessage = tr("The virtual camera could not start."); vcamOn = false; return }
            outputMessage = nil; vcamOn = true
        } else { host.vcamStop(); vcamOn = false }
    }

    /// Move the virtual microphone's sound to `device` (the device picker). While it is on this is a move, not a start: the old
    /// device keeps playing until the new one is open, and if it cannot be opened the old one stays and the message says so.
    func chooseMicDevice(_ device: String) {
        guard device != micDevice else { return }
        let old = micDevice
        micDevice = device
        guard micOn else { setVirtualMic(true); return }     // it could not start before: picking another device is a new start
        if host.micStart(device: device) == .started { outputMessage = nil; micFailed = false; return }
        micDevice = old; outputMessage = trf("Could not open %@.", device)
    }

    /// Turning it on asks the Studio plan; turning it off never does.
    func setVirtualMic(_ on: Bool) {
        if on {
            guard allowStart("vmic_on", true) else { micOn = false; return }
            let started: StudioHost.OutputStart = micDevice.isEmpty ? .failed : host.micStart(device: micDevice)
            if started == .refused { micOn = false; showPaywall(StudioPaywallRequest(feature: "live", plan: model.state.entitlement?.plan ?? "free")); return }
            guard started == .started else {
                outputMessage = micDevices.isEmpty ? tr("No audio output device found. Install a virtual audio cable first.") : trf("Could not open %@.", micDevice)
                micOn = false; micFailed = true; return
            }
            outputMessage = nil; micOn = true; micFailed = false
        } else { host.micStop(); micOn = false }
    }

    nonisolated static func image(_ f: (width: Int, height: Int, rgba: Data)) -> CGImage? {
        guard let provider = CGDataProvider(data: f.rgba as CFData) else { return nil }
        return CGImage(width: f.width, height: f.height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: f.width * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}

struct StudioWindowContent: View {
    @ObservedObject var controller: StudioController
    @ObservedObject var cameras: MacCameras
    init(controller: StudioController) { self.controller = controller; self.cameras = controller.cameras }
    var body: some View {
        StudioView(model: controller.model, pictures: controller.pictures,
                   cameras: cameras.cameras, onToggleCamera: { controller.cameras.toggle($0) },
                   mediaImport: AnyView(Button { controller.chooseVideos() } label: { Label("Add video…", systemImage: "plus") }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-media-add")),
                   chooseLogo: { await controller.chooseLogo() },
                   outputsExtra: AnyView(MacOutputsCard(controller: controller)), audioInputs: controller.audioInputs,
                   clearSamples: controller.demo.available ? { controller.clearSamples() } : nil,
                   loadSamples: controller.demo.available ? { controller.loadSamples() } : nil, projectChanged: { controller.projectChanged() },
                   slides: PresenterController.shared.model, openSlides: { StudioWindowController.shared.chooseDeck() })
            .environment(\.studioPlan, controller.plan)
            .onAppear { controller.start() }
    }
}

/// What only the Mac has: the virtual camera and microphone, the monitor window and the displays ("Other outputs"). Each is part
/// of the Studio plan: without it the controls are all there, with the same lock as Go Live, and turning one on opens the paywall.
struct MacOutputsCard: View {
    @ObservedObject var controller: StudioController
    @ObservedObject var model: StudioModel
    init(controller: StudioController) { self.controller = controller; self.model = controller.model }
    private var locked: Bool { model.state.entitlement?.isLocked("live") == true }
    var body: some View {
        StudioCard(tr("Other outputs")) {
            Text(StudioPaidLabel.note).studioHelper().accessibilityIdentifier("studio-outputs-paid-note")
            Toggle(isOn: Binding(get: { controller.vcamOn }, set: controller.setVirtualCamera)) { StudioPaidLabel("Virtual camera", locked: locked && !controller.vcamOn) }
                .accessibilityIdentifier("studio-vcam-toggle")
            Toggle(isOn: Binding(get: { controller.micOn }, set: controller.setVirtualMic)) { StudioPaidLabel("Virtual microphone", locked: locked && !controller.micOn) }
                .accessibilityIdentifier("studio-mic-toggle")
            // Where the virtual microphone's sound goes matters only while it is on, or when it could not start there (so another
            // device can be chosen).
            if controller.micOn || (controller.micFailed && !controller.micDevices.isEmpty) {
                Text("Send its sound to").studioHelper()
                // Choosing another device moves the sound there at once.
                Picker("Send its sound to", selection: Binding(get: { controller.micDevice }, set: controller.chooseMicDevice)) {
                    ForEach(controller.micDevices, id: \.self) { Text($0).tag($0) }
                }.labelsHidden().accessibilityLabel("Send its sound to").accessibilityIdentifier("studio-mic-device")
                Text("Other apps then pick it as their microphone.").studioHelper()
            }
            Divider().overlay(StudioTheme.line)
            ProgramMonitorSection(monitor: controller.programMonitor, locked: locked)
            Divider().overlay(StudioTheme.line)
            // Slides and the picture to any connected display, several at once (the same list as in the main window).
            Text("Displays").font(StudioTheme.bodyStrong)
            PresentationSection(controller: AppModel.shared.presentation, model: AppModel.shared.presentation.model, locked: locked)
            if let m = controller.outputMessage { Text(m).studioHelper() }
            if let n = BuildFlavour.current.limitationsNote { Text(n).studioHelper().accessibilityIdentifier("studio-flavour-note") }
        }
    }
}

/// The Studio window: a native SwiftUI window (never a web view) over the shared Studio views.
@MainActor
final class StudioWindowController: NSObject, NSWindowDelegate {
    static let shared = StudioWindowController()
    private var window: NSWindow?
    private var keyMonitor: Any?

    var isOpen: Bool { window?.isVisible ?? false }

    /// Pick a deck (PDF, JSON or PowerPoint) and present it: the Slides panel in the Studio rail and the displays follow.
    func chooseDeck() {
        let panel = NSOpenPanel(); panel.allowedContentTypes = [.pdf, .json, .init(filenameExtension: "pptx") ?? .data]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do { present(deck: try SlideDeck(url: url)) } catch { NSAlert(error: error).runModal() }
    }

    func show() {
        if window == nil {
            let win = NSWindow(contentRect: NSRect(x: 160, y: 160, width: 1180, height: 780),
                               styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
            win.title = "SnapEye Studio"; win.isReleasedWhenClosed = false
            // Studio is always dark, whatever the system setting: the title bar and every sheet of this window follow it.
            win.appearance = NSAppearance(named: .darkAqua)
            win.contentView = NSHostingView(rootView: StudioWindowContent(controller: StudioController.shared))
            win.setFrameAutosaveName("SnapEyeStudio")
            win.delegate = self
            window = win
        }
        if keyMonitor == nil {
            // Keys typed in the Studio window run what the engine's key map binds them to (Space take, Ctrl+P play or pause a
            // clip, ...). Only chords the map binds are taken, and never while a text field is being edited.
            keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, let win = self.window, event.window === win, !(win.firstResponder is NSText),
                      let chord = KeyChord(event).chord, StudioController.shared.isBound(chord) else { return event }
                // Esc closes an open title editor before it does anything the key map binds it to.
                if event.keyCode == 53, StudioController.shared.model.editPreview != nil { return event }
                let model = StudioController.shared.model
                Task { await model.press("key", arg: ["chord": chord]) }
                return nil
            }
        }
        NSApp.setActivationPolicy(.regular)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func present(deck: SlideDeck) { StudioController.shared.present(deck: deck) }
    func close() { window?.close() }
    func windowWillClose(_ notification: Notification) {
        if let m = keyMonitor { NSEvent.removeMonitor(m); keyMonitor = nil }
        StudioController.shared.stop(); window = nil
    }
}
