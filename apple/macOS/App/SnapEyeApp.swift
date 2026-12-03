import SwiftUI
import SnapEyeMacCore

@main
struct SnapEyeApp: App {
    @StateObject private var model = AppModel()

    var body: some Scene {
        MenuBarExtra("SnapEye", systemImage: model.isRecording ? "record.circle.fill" : "camera.viewfinder") {
            MenuContent().environmentObject(model)
        }
        // A real window too: it is what the UI tests drive, and where first-run permission help lives.
        Window("SnapEye", id: "main") {
            ControlsView().environmentObject(model)
        }
        .defaultSize(width: 420, height: 560)
        Settings { SettingsView().environmentObject(model) }
    }
}
