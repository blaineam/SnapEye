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
        let studio = ProcessInfo.processInfo.arguments.contains("--studio")
        guard ProcessInfo.processInfo.arguments.contains("--fake-capture") else {
            if studio { StudioWindowController.shared.show() }
            return
        }
        NSApp.setActivationPolicy(.regular)
        let w = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 420, height: 560), styleMask: [.titled, .closable], backing: .buffered, defer: false)
        w.title = "SnapEye"
        w.contentView = NSHostingView(rootView: ControlsView().environmentObject(AppModel.shared))
        w.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        // With both asked for, Studio is the window being used: it is shown last, so it is in front of the controls window from
        // the start. (The two overlap. Shown first, Studio came to the front only with the first click in it, and in CI a
        // control of Studio inside the overlap was at times not found at its own place a few seconds after launch.)
        if studio { StudioWindowController.shared.show() }
        testWindow = w
    }
}
