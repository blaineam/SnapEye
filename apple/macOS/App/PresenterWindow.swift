import AppKit
import SwiftUI
import Combine
import SnapEyeKit

/// The presenter's window: the deck's thumbnails before presenting, then the current and next slide, notes, time and controls.
/// What the model says (slide, blank, presenting) is what the audience and stage screens draw.
@MainActor
final class PresenterController: NSObject, NSWindowDelegate {
    static let shared = PresenterController()
    let model = PresentationModel()
    private var window: NSWindow?
    private var output: DeckFrameSource?
    private var bag = Set<AnyCancellable>()

    func open(deck: SlideDeck, output: DeckFrameSource) {
        attach(deck: deck, output: output)
        showWindow()
    }

    /// Connect the model to the deck and to what the audience sees (no window; the tests use this).
    func attach(deck: SlideDeck, output: DeckFrameSource) {
        self.output = output
        model.use(SlideDeckSource(deck: deck))
        model.stop()
        bag.removeAll()
        // The audience sees black until the presenter presses Present, and again while blanked.
        let apply: () -> Void = { [weak self] in
            guard let self, let out = self.output else { return }
            out.current = self.model.index
            out.blanked = self.model.blanked || !self.model.presenting
        }
        model.$index.sink { _ in DispatchQueue.main.async(execute: apply) }.store(in: &bag)
        model.$blanked.sink { _ in DispatchQueue.main.async(execute: apply) }.store(in: &bag)
        model.$presenting.sink { _ in DispatchQueue.main.async(execute: apply) }.store(in: &bag)
        apply()
    }

    private func showWindow() {
        if window == nil {
            let w = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 980, height: 640), styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
            w.title = tr("Presenter"); w.isReleasedWhenClosed = false; w.delegate = self
            w.contentView = NSHostingView(rootView: PresenterView(model: model))
            w.setFrameAutosaveName("SnapEyePresenter")
            window = w
        }
        NSApp.setActivationPolicy(.regular)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func windowWillClose(_ notification: Notification) { model.stop(); window = nil }
}
