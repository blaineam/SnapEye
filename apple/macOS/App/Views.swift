import SwiftUI
import SnapEyeMacCore

struct MenuContent: View {
    @EnvironmentObject var m: AppModel
    @Environment(\.openWindow) private var openWindow
    var body: some View {
        Button("Capture Entire Screen  (\(m.settings.hotkeys.screen))") { m.captureScreen() }
        Button("Capture Selected Area  (\(m.settings.hotkeys.region))") { m.captureRegion() }
        Button("Capture Window  (\(m.settings.hotkeys.window))") { m.captureWindow() }
        Divider()
        Button(m.isRecording ? "Stop Recording" : "Record Screen  (\(m.settings.hotkeys.record))") { m.toggleRecording() }
        Divider()
        Text(m.status)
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
                        Text("macOS asks you once. SnapEye only captures when you choose to; nothing leaves your Mac.").foregroundStyle(.secondary)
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
            Spacer()
            Text(m.status).font(.callout).foregroundStyle(.secondary).accessibilityIdentifier("status")
        }
        .padding(20).frame(minWidth: 380, minHeight: 440)
        .background(.regularMaterial)
    }
    func action(_ t: String, _ icon: String, _ key: String, id: String, run: @escaping () -> Void) -> some View {
        Button(action: run) {
            HStack { Image(systemName: icon).frame(width: 24); Text(t); Spacer(); Text(key).font(.caption.monospaced()).foregroundStyle(.secondary) }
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
                Stepper("Countdown: \(m.settings.captureDelaySeconds) s", value: $m.settings.captureDelaySeconds, in: 0...30)
                Toggle("Show a preview after each capture", isOn: $m.settings.showThumbnail)
            }
            Section("Recording") {
                Picker("Frame rate", selection: $m.settings.video.fps) { Text("30").tag(30); Text("60").tag(60) }
                Toggle("Show cursor", isOn: $m.settings.video.showCursor)
                Toggle("System audio", isOn: $m.settings.video.audio.systemAudio)
                Toggle("Microphone", isOn: $m.settings.video.audio.microphone)
                Toggle("Webcam overlay", isOn: $m.settings.video.webcam.overlay)
                Toggle("Also save the webcam on its own, full resolution", isOn: $m.settings.video.webcam.saveSeparateFullRes)
            }
            Section("General") {
                Toggle("Open at login", isOn: $m.settings.startAtLogin)
                Toggle("Phone remote (your local network)", isOn: $m.settings.remote.enabled)
                if let u = m.pairingURL { Text(u).font(.caption.monospaced()).textSelection(.enabled) }
            }
        }
        .formStyle(.grouped).frame(width: 460, height: 520)
    }
}
