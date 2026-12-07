import SwiftUI
import SnapEyeMacCore
import SnapEyeKit

struct MenuContent: View {
    @EnvironmentObject var m: AppModel
    @Environment(\.openWindow) private var openWindow
    var body: some View {
        Button("Capture Entire Screen  (\(m.settings.hotkeys.screen.description))") { m.captureScreen() }
        Button("Capture Selected Area  (\(m.settings.hotkeys.region.description))") { m.captureRegion() }
        Button("Capture Window  (\(m.settings.hotkeys.window.description))") { m.captureWindow() }
        Divider()
        Button(m.isRecording ? tr("Stop Recording") : trf("Record Screen  (%@)", "\(m.settings.hotkeys.record)")) { m.toggleRecording() }
        Divider()
        Text(m.status)
        if let last = m.lastRecording {
            Button("Trim or Take Stills from Last Recording…") { ReviewWindowController.shared.open(last, stillsFolder: m.recordingsFolder) }
        }
        Button("Review a Recording…") {
            let studio = FileManager.default.urls(for: .moviesDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye Studio", isDirectory: true)
            ReviewWindowController.shared.chooseAndOpen(start: studio, stillsFolder: m.recordingsFolder)
        }
        Button("Present a Deck…") {
            let panel = NSOpenPanel(); panel.allowedContentTypes = [.pdf, .json, .init(filenameExtension: "pptx") ?? .data]
            guard panel.runModal() == .OK, let url = panel.url else { return }
            do { StudioWindowController.shared.present(deck: try SlideDeck(url: url)) }
            catch { let a = NSAlert(error: error); a.runModal() }
        }
        Button("Open Studio") { StudioWindowController.shared.show() }
        Button("Show SnapEye") { openWindow(id: "main"); NSApp.activate(ignoringOtherApps: true) }
        SettingsLink { Text("Settings…") }
        Divider()
        Button("Quit SnapEye") { NSApp.terminate(nil) }.keyboardShortcut("q")
    }
}

/// Premium, quiet: one accent, system materials, light and dark. No yellow, gold or amber.
struct ControlsView: View {
    @EnvironmentObject var m: AppModel
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 10) {
                Image(systemName: "camera.viewfinder").font(.system(size: 28, weight: .semibold)).foregroundStyle(.tint)
                VStack(alignment: .leading) { Text("SnapEye").font(.title2.bold()); Text("Screenshots and recordings").foregroundStyle(.secondary) }
            }
            if !m.permissionGranted && !m.fake {
                GroupBox {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Allow screen recording").font(.headline)
                        Text("macOS asks you once. SnapEye only captures when you choose to. Nothing is sent to us; picture and sound go only to devices you pair, guests you invite and streaming destinations you add.").foregroundStyle(.secondary)
                        HStack {
                            Button("Allow…") { m.requestPermission() }.buttonStyle(.borderedProminent)
                            Button("Open System Settings") { m.openPrivacySettings() }
                            Button("Check again") { m.refreshPermission() }
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            VStack(spacing: 8) {
                action("Capture Entire Screen", "rectangle.dashed", "\(m.settings.hotkeys.screen)", id: "capture-screen") { m.captureScreen() }
                action("Capture Selected Area", "viewfinder.rectangular", "\(m.settings.hotkeys.region)", id: "capture-area") { m.captureRegion() }
                action("Capture Window", "macwindow", "\(m.settings.hotkeys.window)", id: "capture-window") { m.captureWindow() }
                action(m.isRecording ? "Stop Recording" : "Record Screen", m.isRecording ? "stop.circle.fill" : "record.circle", "\(m.settings.hotkeys.record)", id: "record") { m.toggleRecording() }
            }
            HStack {
                if let last = m.lastRecording {
                    Button("Trim or take stills") { ReviewWindowController.shared.open(last, stillsFolder: m.recordingsFolder) }.accessibilityIdentifier("review-last")
                }
                Button("Review a recording…") {
                    let studio = FileManager.default.urls(for: .moviesDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye Studio", isDirectory: true)
                    ReviewWindowController.shared.chooseAndOpen(start: studio, stillsFolder: m.recordingsFolder)
                }.accessibilityIdentifier("review-choose")
            }
            PhoneCameraSection().environmentObject(m.phone)
            PresentationSection(controller: m.presentation, model: m.presentation.model)
            Spacer()
            Text(m.status).font(.callout).foregroundStyle(.secondary).accessibilityIdentifier("status")
        }
        .padding(20).frame(minWidth: 380, minHeight: 440)
        .background(.regularMaterial)
    }
    func action(_ t: String, _ icon: String, _ key: String, id: String, run: @escaping () -> Void) -> some View {
        Button(action: run) {
            HStack { Image(systemName: icon).frame(width: 24); Text(tr(t)); Spacer(); Text(key).font(.caption.monospaced()).foregroundStyle(.secondary) }
                .padding(.vertical, 6).contentShape(Rectangle())
        }
        .buttonStyle(.bordered).controlSize(.large).accessibilityIdentifier(id)
    }
}

struct SettingsView: View {
    @EnvironmentObject var m: AppModel
    var body: some View {
        Form {
            Section("Saving") {
                Picker("Save to", selection: $m.settings.destination) {
                    Text("Desktop").tag(Destination.desktop); Text("Folder").tag(Destination.folder); Text("Clipboard").tag(Destination.clipboard)
                }
                Picker("Format", selection: $m.settings.imageFormat) {
                    Text("PNG").tag(ImageFormat.png); Text("JPEG").tag(ImageFormat.jpeg)
                    if ImageWriter.supports(.webp) { Text("WebP").tag(ImageFormat.webp) }
                }
                HStack { Text(m.settings.folder.map { URL(fileURLWithPath: $0).lastPathComponent } ?? tr("No folder chosen")).foregroundStyle(.secondary); Spacer(); Button("Choose Folder…") { m.chooseFolder() } }
                Stepper("Countdown: \(m.settings.captureDelaySeconds) s", value: $m.settings.captureDelaySeconds, in: 0...30)
                Toggle("Show a preview after each capture", isOn: $m.settings.showThumbnail)
            }
            Section("Recording") {
                Picker("Frame rate", selection: $m.settings.video.fps) { Text("30").tag(30); Text("60").tag(60) }
                Toggle("Show cursor", isOn: $m.settings.video.showCursor)
                Toggle("System audio", isOn: $m.settings.video.audio.systemAudio)
                Toggle("Microphone", isOn: $m.settings.video.audio.microphone)
                if MicCleanup.isAvailable {
                    Toggle("Clean up microphone (hum, hiss, a gentle gate, steadier level)", isOn: $m.settings.video.audio.cleanMicrophone)
                }
                Toggle("Keep system audio and microphone on separate tracks", isOn: $m.settings.video.audio.separateTracks)
                Toggle("Live captions (uses the microphone; saves .srt and .vtt)", isOn: $m.settings.captions)
                Toggle("Webcam overlay", isOn: $m.settings.video.webcam.overlay)
                Toggle("Also save the webcam on its own, full resolution", isOn: $m.settings.video.webcam.saveSeparateFullRes)
            }
            Section("General") {
                Toggle("Open at login", isOn: $m.settings.startAtLogin)
                Toggle("Phone remote (your local network)", isOn: $m.settings.remote.enabled)
                if let u = m.pairingURL {
                    Text(u).font(.caption.monospaced()).textSelection(.enabled)
                    HStack {
                        // A new secret: the server restarts with it, so a phone paired before is refused.
                        Button("New code") { m.settings.remote.token = RemoteRouter.newToken() }.accessibilityIdentifier("remote-new-code")
                        Text("Phones paired before can no longer connect.").font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            SnapEyeAboutSections()
        }
        .formStyle(.grouped).frame(width: 460, height: 620)
    }
}

/// Use a phone as the webcam: show a code, paste the phone's answer.
struct PhoneCameraSection: View {
    @EnvironmentObject var phone: PhoneCameraReceiver
    @State private var answer = ""
    @State private var trying = false
    var body: some View {
        GroupBox("Phone camera") {
            VStack(alignment: .leading, spacing: 8) {
                switch phone.state {
                case .idle:
                    Text("Use your phone as the camera. Open SnapEye on the phone, then paste this Mac's code there.").foregroundStyle(.secondary).font(.callout)
                    HStack {
                        Button("Make a code") { Task { await phone.start() } }.accessibilityIdentifier("phone-start")
                        Button("Try without a phone") { trying = true }.accessibilityIdentifier("phone-try")
                    }
                    if trying {
                        if let img = StudioDemoTransport.testPicture(1, size: CGSize(width: 640, height: 360)) {
                            Image(decorative: img, scale: 1).resizable().scaledToFit().frame(maxWidth: 320)
                                .clipShape(RoundedRectangle(cornerRadius: 10))
                                .accessibilityElement().accessibilityLabel("SAMPLE").accessibilityIdentifier("phone-try-picture")   // a decorative image is invisible to tests and VoiceOver
                        }
                        Text("Sample picture: nothing is recorded or sent. A real phone camera appears here after pairing.").font(.footnote).foregroundStyle(.secondary)
                        Button("Close the sample") { trying = false }.accessibilityIdentifier("phone-try-close")
                    }
                case .waitingForPhone, .connecting:
                    Text("1. Paste this code into SnapEye on your phone.").font(.callout)
                    HStack {
                        Text(phone.offerCode.prefix(28) + "…").font(.caption.monospaced()).lineLimit(1)
                        Button("Copy") { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(phone.offerCode, forType: .string) }
                    }
                    Text("2. Paste the phone's answer here.").font(.callout)
                    HStack { TextField("Answer code", text: $answer); Button("Connect") { Task { await phone.accept(answerCode: answer) } } }
                    Button("Cancel") { phone.close() }
                case .connected:
                    Label("Phone connected", systemImage: "iphone.gen3.radiowaves.left.and.right").foregroundStyle(.green)
                    Button("Disconnect") { phone.close() }
                case .failed(let why):
                    Text(why).foregroundStyle(.red).font(.callout)
                    Button("Try again") { Task { await phone.start() } }
                }
            }.frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
