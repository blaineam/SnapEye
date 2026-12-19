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
                Button("Present") { env.tab = .studio; env.studioPane = .slides }.keyboardShortcut("4", modifiers: .command)
                Button("Studio") { env.tab = .studio; env.studioPane = .live }.keyboardShortcut("5", modifiers: .command)
                Divider()
                Button("Screenshot of SnapEye") { env.requestScreenshot() }.keyboardShortcut("s", modifiers: [.command, .shift])
            }
        }
    }
}

enum AppTab: String, Hashable { case camera, remote, capture, studio }

/// Studio and Present share one tab (a switch at the top), so four tabs fit at any width and nothing hides behind "More".
enum StudioPane: String, Hashable { case live, slides }

/// App-wide state. In UI-test mode (`-SNAPEYE_UITEST`) the network and the WebRTC stack are fakes.
@MainActor
final class AppEnvironment: ObservableObject {
    @Published var tab: AppTab = .camera
    @Published var studioPane: StudioPane = .live
    @Published var screenshotTick = 0
    /// Slides come from the shared Rust engine; if it cannot open the sample, the plain three-slide deck stands in.
    private(set) lazy var studio = StudioController()
    /// `-SNAPEYE_NO_DECK` (UI tests): no deck at all, for the Slides panel's empty state.
    let presentation = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_NO_DECK") ? PresentationModel(source: nil)
        : PresentationModel(source: (try? StudioDeck(titles: ["Welcome", "How SnapEye presents", "Thank you"])) ?? SampleDeck())
    /// The paywall for Present refused on a second screen (shown over the Studio tab, whichever pane started it).
    @Published var presentPaywall: StudioPaywallRequest?
    @Published var deckName = tr("Sample slides")
    @Published var deckError: String?
    let uiTest = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST")
    /// `-SNAPEYE_DEMO` (with `-SNAPEYE_UITEST`): the phone camera shows a drawn demo picture, for store captures on a simulator
    /// that has no camera. It carries no user data.
    let demo = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_DEMO")
    /// The camera screen, kept here so a stream outlives the screen. Under UI tests the pretend computer never connects by
    /// itself, so the code to send back stays on screen, unless `-SNAPEYE_CAMERA_CONNECT_AFTER <seconds>` says when it does.
    let camera: CameraModel

    init() {
        let args = ProcessInfo.processInfo.arguments
        var after: Duration?
        if let i = args.firstIndex(of: "-SNAPEYE_CAMERA_CONNECT_AFTER"), i + 1 < args.count, let s = Double(args[i + 1]) { after = .milliseconds(Int(s * 1000)) }
        camera = CameraModel(uiTest: args.contains("-SNAPEYE_UITEST"), connectAfter: after)
        // UI tests cannot drive the system document picker, so they name a file to open through the same code path.
        let a = ProcessInfo.processInfo.arguments
        if let i = a.firstIndex(of: "-SNAPEYE_TAB"), i + 1 < a.count, let t = AppTab(rawValue: a[i + 1]) { tab = t }   // screenshots and tests start on a tab
        if let i = a.firstIndex(of: "-SNAPEYE_OPEN_DECK"), i + 1 < a.count { openDeck(url: URL(fileURLWithPath: a[i + 1])) }
        // The slide on a second screen is part of the Studio plan: the engine's gate answers, as for every other output.
        presentation.secondScreenGate = { [weak self] pressed in
            guard let self, let refused = self.studio.host.refusal("pres_output", ["on": true]) else { return true }
            if pressed { self.presentPaywall = refused }
            return false
        }
    }

    /// Opens a .pptx, PDF or saved deck chosen in the document picker (security-scoped) or named by a test.
    func openDeck(url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let data = try Data(contentsOf: url)
            let deck = try StudioDeck(data: data)
            presentation.stop(); presentation.use(deck)
            deckName = url.deletingPathExtension().lastPathComponent
            deckError = nil
        } catch {
            deckError = trf("Couldn't open %@: %@", url.lastPathComponent, error.localizedDescription)
        }
    }

    /// The phone remote makes its own pinned sessions; UI tests stand a fake computer in them.
    var remoteProtocols: [AnyClass]? { uiTest ? [UITestRemote.self] : nil }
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
