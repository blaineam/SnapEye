import AppKit
import WebKit

/// The Studio window: the same page the Windows and Linux app shows (`crates/snapeye-app/ui/studio`, bundled as the
/// "studio" folder), talking to the native engine host. The page looks for Tauri's `invoke`; a small script gives it
/// one that posts to this app instead, so the page runs unchanged.
@MainActor
final class StudioWindowController: NSObject, WKScriptMessageHandlerWithReply, WKNavigationDelegate {
    static let shared = StudioWindowController()
    private var window: NSWindow?
    private var web: WKWebView?
    private var host: StudioHost?
    private var pump: Timer?
    private let mic = AutopilotMicrophone()
    private var micOn = false
    /// Pictures from the engine for the presentation windows.
    let frames = EngineFrameSource()

    /// The shim: `invoke(command, args)` returns a promise answered by the app.
    static let shim = """
    window.__TAURI__ = { core: { invoke: (cmd, args) => window.webkit.messageHandlers.studio.postMessage({ cmd, args: args || {} }) } };
    """

    var isOpen: Bool { window?.isVisible ?? false }

    func show() {
        if window == nil { build() }
        NSApp.setActivationPolicy(.regular)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func close() {
        pump?.invalidate(); pump = nil
        if micOn { mic.stop(); micOn = false }
        window?.close(); window = nil; web = nil; host = nil
    }

    /// 30 times a second: the engine's program picture goes to the presentation windows, and the microphone is open
    /// only while the autopilot is armed.
    private func startPump() {
        mic.onSamples = { [weak self] ints in
            let floats = ints.map { Float($0) / 32768 }
            self?.host?.pilotFeed(floats, rate: 16_000)
        }
        pump = Timer.scheduledTimer(withTimeInterval: 1.0 / 30, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.pumpOnce() }
        }
    }

    /// Present a deck: the presentation windows draw its slides instead of the engine's picture.
    func present(deck: SlideDeck) {
        let source = DeckFrameSource(deck: deck)
        deckSource = source
        AppModel.shared.presentation.source = source
    }
    var deckSource: DeckFrameSource?

    func pumpOnce() {
        if deckSource != nil { return }   // a loaded deck owns the presentation windows
        guard let host else { return }
        if let f = host.frame() { frames.push(.main, width: f.width, height: f.height, rgba: f.rgba) }
        let listening = host.pilotListening
        if listening && !micOn { micOn = (try? mic.start()) != nil }
        else if !listening && micOn { mic.stop(); micOn = false }
    }

    private func build() {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye", isDirectory: true)
        if let support { try? FileManager.default.createDirectory(at: support, withIntermediateDirectories: true) }
        let movies = FileManager.default.urls(for: .moviesDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye Studio", isDirectory: true)
        host = StudioHost(recordingsDirectory: movies, keysFile: support?.appendingPathComponent("studio-keys.json"))

        let cfg = WKWebViewConfiguration()
        cfg.userContentController.addUserScript(WKUserScript(source: Self.shim, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        cfg.userContentController.addScriptMessageHandler(self, contentWorld: .page, name: "studio")
        let w = WKWebView(frame: .zero, configuration: cfg)
        w.navigationDelegate = self
        w.setValue(false, forKey: "drawsBackground")
        w.setAccessibilityIdentifier("studio-web")
        if let dir = Bundle.main.url(forResource: "studio", withExtension: nil)?.appendingPathComponent("index.html") {
            w.loadFileURL(dir, allowingReadAccessTo: dir.deletingLastPathComponent())
        }
        let win = NSWindow(contentRect: NSRect(x: 160, y: 160, width: 1180, height: 780),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        win.title = "SnapEye Studio"; win.contentView = w; win.isReleasedWhenClosed = false
        win.setFrameAutosaveName("SnapEyeStudio")
        window = win; web = w
        AppModel.shared.presentation.source = frames
        startPump()
    }

    // MARK: JS bridge
    func userContentController(_ ucc: WKUserContentController, didReceive message: WKScriptMessage) async -> (Any?, String?) {
        guard let body = message.body as? [String: Any], let cmd = body["cmd"] as? String else { return (nil, "bad message") }
        let args = body["args"] as? [String: Any] ?? [:]
        switch cmd {
        case "studio_dispatch":
            guard let req = args["request"] as? [String: Any], let host else { return (nil, "Studio is not running") }
            // Off the main thread: the engine takes a lock and may render a frame.
            let reply = await Task.detached { host.dispatch(req) }.value
            return (reply ?? ["ok": false, "error": "That request was not understood"], nil)
        case "studio_login_get": return (NSNull(), nil)          // opening Studio at login: not offered on the Mac app
        case "studio_login_set": return (nil, "Not available in this app")
        default: return (nil, "Unknown command \(cmd)")
        }
    }
}
