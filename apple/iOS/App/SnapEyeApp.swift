import SwiftUI
import SnapEyeKit

@main
struct SnapEyeApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @StateObject private var env = AppEnvironment()
    var body: some Scene {
        WindowGroup {
            RootView()
                .onAppear { AppDelegate.presentation = env.presentation }
                .environmentObject(env)
                .tint(SE.accent)
        }
        .commands {
            CommandGroup(replacing: .newItem) {}
            CommandMenu("SnapEye") {
                Button("Phone Camera") { env.tab = .camera }.keyboardShortcut("1", modifiers: .command)
                Button("Remote") { env.tab = .remote }.keyboardShortcut("2", modifiers: .command)
                Button("Capture") { env.tab = .capture }.keyboardShortcut("3", modifiers: .command)
                Button("Present") { env.tab = .present }.keyboardShortcut("4", modifiers: .command)
                Divider()
                Button("Screenshot of SnapEye") { env.requestScreenshot() }.keyboardShortcut("s", modifiers: [.command, .shift])
            }
        }
    }
}

enum AppTab: String, Hashable { case camera, remote, capture, present }

/// App-wide state. In UI-test mode (`-SNAPEYE_UITEST`) the network and the WebRTC stack are fakes.
@MainActor
final class AppEnvironment: ObservableObject {
    @Published var tab: AppTab = .camera
    @Published var screenshotTick = 0
    /// Slides come from the shared Rust engine; if it cannot open the sample, the plain three-slide deck stands in.
    let presentation = PresentationModel(source: (try? StudioDeck(titles: ["Welcome", "How SnapEye presents", "Thank you"])) ?? SampleDeck())
    let uiTest = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST")

    func makeCameraLink() -> CameraLink {
        uiTest ? FakeCameraLink() : WebRTCCameraLink()
    }
    var urlSession: URLSession {
        if uiTest {
            let c = URLSessionConfiguration.ephemeral
            c.protocolClasses = [UITestRemote.self]
            return URLSession(configuration: c)
        }
        return .shared
    }
    func requestScreenshot() { tab = .capture; screenshotTick += 1 }
}
