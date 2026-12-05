import SwiftUI
import AppKit
import SnapEyeMacCore

@main
struct SnapEyeApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @ObservedObject private var model = AppModel.shared

    var body: some Scene {
        MenuBarExtra {
            MenuContent().environmentObject(model)
        } label: {
            Image(nsImage: MenuBarIcon.image(recording: model.isRecording))
        }
        Window("SnapEye", id: "main") {
            ControlsView().environmentObject(model)
        }
        .defaultSize(width: 420, height: 560)
        Settings { SettingsView().environmentObject(model) }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var testWindow: NSWindow?

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Store pictures: demo data only, nothing captured, then quit.
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "--store-art"), i + 1 < args.count {
            let dir = URL(fileURLWithPath: args[i + 1])
            Task { @MainActor in await StoreArt.run(into: dir); NSApp.terminate(nil) }
            return
        }
        // UI tests need the controls window up at launch; a normal run is a menu bar app with no Dock icon.
        if ProcessInfo.processInfo.arguments.contains("--studio") { StudioWindowController.shared.show() }
        guard ProcessInfo.processInfo.arguments.contains("--fake-capture") else { return }
        NSApp.setActivationPolicy(.regular)
        let w = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 420, height: 560), styleMask: [.titled, .closable], backing: .buffered, defer: false)
        w.title = "SnapEye"
        w.contentView = NSHostingView(rootView: ControlsView().environmentObject(AppModel.shared))
        w.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        testWindow = w
    }
}
