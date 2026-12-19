import AppKit
import SwiftUI
import SnapEyeKit

/// A window that shows what is going out: the Studio's program picture, live, in a window of its own that can sit on any
/// display (drag it, or send it full screen to a chosen display). It is a monitor for the person running the show; it holds
/// no sound and sends nothing anywhere.
@MainActor
final class ProgramMonitorController: ObservableObject {
    @Published private(set) var isOpen = false
    /// The display the window was sent to full screen on (nil: an ordinary window).
    @Published private(set) var displayName: String?
    private let source: PresentationFrameSource
    private var window: NSWindow?
    private var view: NSImageView?
    private var timer: Timer?

    /// Asked before the window opens: the Studio plan's gate (`monitor_on`), which opens the paywall when it refuses. Moving an
    /// open window to another display and closing it are never asked (a plan that lapses never shuts a running monitor).
    var gate: @MainActor () -> Bool = { true }

    init(source: PresentationFrameSource) { self.source = source }

    func toggle() { isOpen ? close() : show() }

    func show() {
        // Opening it is a start; one already open is only brought to the front.
        guard isOpen || gate() else { objectWillChange.send(); return }
        if window == nil {
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 360), styleMask: [.titled, .closable, .resizable, .miniaturizable],
                             backing: .buffered, defer: false)
            w.title = tr("Program monitor")
            w.isReleasedWhenClosed = false
            w.contentAspectRatio = NSSize(width: 16, height: 9)
            w.backgroundColor = .black
            w.setAccessibilityIdentifier("program-monitor")
            let v = NSImageView(frame: w.contentView?.bounds ?? .zero)
            v.imageScaling = .scaleProportionallyUpOrDown; v.autoresizingMask = [.width, .height]
            w.contentView = v
            w.center()
            window = w; view = v
            NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: w, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.stopDrawing() }
            }
        }
        window?.makeKeyAndOrderFront(nil)
        isOpen = true
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30, repeats: true) { [weak self] _ in Task { @MainActor in self?.draw() } }
        draw()
    }

    func close() { window?.close(); stopDrawing() }

    private func stopDrawing() { timer?.invalidate(); timer = nil; isOpen = false; displayName = nil }

    /// Send the monitor full screen to a display, or back to an ordinary window (nil).
    func send(to screen: NSScreen?) {
        guard let window else { return }
        let full = window.styleMask.contains(.fullScreen)
        if let screen {
            if full { window.toggleFullScreen(nil) }
            window.setFrame(NSRect(x: screen.frame.minX + 40, y: screen.frame.minY + 40, width: 640, height: 360), display: true)
            window.toggleFullScreen(nil)
            displayName = screen.localizedName
        } else {
            if full { window.toggleFullScreen(nil) }
            displayName = nil
        }
    }

    func draw() {
        guard let window, let view else { return }
        let scale = window.backingScaleFactor
        let px = CGSize(width: view.bounds.width * scale, height: view.bounds.height * scale)
        if let img = source.frame(for: .main, pixelSize: px) { view.image = NSImage(cgImage: img, size: view.bounds.size) }
    }

    /// For tests: the picture the window shows now.
    var shownImage: NSImage? { view?.image }
}

/// Settings for the Mac's outputs in the Studio: where slides and the program go, and the monitor window.
struct ProgramMonitorSection: View {
    @ObservedObject var monitor: ProgramMonitorController
    /// The Studio plan is missing: the toggle carries the lock (turning it on opens the paywall).
    var locked = false
    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Toggle(isOn: Binding(get: { monitor.isOpen }, set: { _ in monitor.toggle() })) { StudioPaidLabel("Program monitor window", locked: locked && !monitor.isOpen) }
                .accessibilityIdentifier("program-monitor-toggle")
            if monitor.isOpen {
                Text("Show on").studioHelper()
                Picker("Show on", selection: Binding<String>(get: { monitor.displayName ?? "" }, set: { name in
                    monitor.send(to: NSScreen.screens.first { $0.localizedName == name })
                })) {
                    Text("This window").tag("")
                    ForEach(NSScreen.screens, id: \.localizedName) { Text($0.localizedName).tag($0.localizedName) }
                }
                .labelsHidden().accessibilityLabel("Show on").accessibilityIdentifier("program-monitor-display")
                Text("Shows what is going out. Choose a display to send it there full screen.").studioHelper()
            }
        }
    }
}
