import AppKit
import AVKit
import SwiftUI
import SnapEyeKit

/// A test card standing in until the Studio engine bridge supplies real slide and stage pictures. It is also
/// what the owner sees when "identify" or a first test is run, so a wrong display is obvious.
final class TestCardFrameSource: PresentationFrameSource {
    func frame(for feed: PresentationFeed, pixelSize: CGSize) -> CGImage? {
        let w = max(Int(pixelSize.width), 16), h = max(Int(pixelSize.height), 16)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue) else { return nil }
        let colors = feed == .main ? [CGColor(srgbRed: 0.38, green: 0.35, blue: 0.95, alpha: 1), CGColor(srgbRed: 0.06, green: 0.62, blue: 0.56, alpha: 1)]
                                   : [CGColor(srgbRed: 0.10, green: 0.10, blue: 0.30, alpha: 1), CGColor(srgbRed: 0.05, green: 0.25, blue: 0.30, alpha: 1)]
        let g = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors as CFArray, locations: [0, 1])!
        ctx.drawLinearGradient(g, start: .zero, end: CGPoint(x: w, y: h), options: [])
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: false)
        let s = NSAttributedString(string: feed == .main ? tr("SnapEye: audience") : tr("SnapEye: presenter"), attributes: [
            .font: NSFont.systemFont(ofSize: CGFloat(h) / 12, weight: .semibold), .foregroundColor: NSColor.white])
        s.draw(at: NSPoint(x: (CGFloat(w) - s.size().width) / 2, y: CGFloat(h) / 2))
        NSGraphicsContext.restoreGraphicsState()
        return ctx.makeImage()
    }
}

extension PresentationDisplay {
    init(screen: NSScreen) {
        let id = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.stringValue ?? screen.localizedName
        let did = CGDirectDisplayID(id) ?? 0
        self.init(id: id, name: screen.localizedName, size: screen.frame.size,
                  isBuiltIn: CGDisplayIsBuiltin(did) != 0,
                  // AirPlay displays appear as ordinary screens; macOS names them after the receiver and reports no
                  // physical connector, which is the best signal there is (verify on a real Apple TV).
                  isAirPlay: did != 0 && CGDisplayIsBuiltin(did) == 0 && CGDisplayVendorNumber(did) == 0xFFFF_FFFF)
    }
}

/// Opens one borderless window per display that has a feed assigned and redraws it from the frame source.
@MainActor
final class PresentationController: NSObject, ObservableObject {
    let model = PresentationOutputModel()
    var source: PresentationFrameSource = TestCardFrameSource()
    private var windows: [String: (window: NSWindow, view: NSImageView)] = [:]
    private var timer: Timer?
    private var observers: [NSObjectProtocol] = []

    func start() {
        refresh()
        observers.append(NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        })
    }

    func refresh() {
        model.update(displays: NSScreen.screens.map(PresentationDisplay.init(screen:)))
        sync()
    }

    /// Asked before a display that shows nothing starts showing a picture: the Studio plan's gate (`pres_output` on), which opens
    /// the paywall when it refuses. Turning a display off, or switching one that is on between Audience and Presenter, is never
    /// asked (a plan that lapses never blanks a display that is showing).
    var gate: @MainActor () -> Bool = { true }

    /// Any number of displays can show the same picture at once (a projector and a monitor, two rooms): choosing it on one display
    /// does not take it off another.
    func assign(_ feed: PresentationFeed?, to id: String) {
        if feed != nil, model.feed(on: id) == nil, !gate() { model.objectWillChange.send(); return }   // the picker goes back to Off
        model.assign(feed, to: id, allowDuplicates: true); sync()
    }

    /// Open, move or close windows to match the model.
    func sync() {
        let screens = Dictionary(uniqueKeysWithValues: NSScreen.screens.map { (PresentationDisplay(screen: $0).id, $0) })
        for (id, entry) in windows where model.feed(on: id) == nil || screens[id] == nil {
            entry.window.orderOut(nil); windows[id] = nil
        }
        for d in model.displays {
            guard model.feed(on: d.id) != nil, let screen = screens[d.id] else { continue }
            if windows[d.id] == nil {
                let w = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false, screen: screen)
                w.level = .screenSaver; w.isReleasedWhenClosed = false; w.backgroundColor = .black
                w.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
                w.setAccessibilityIdentifier("presentation-output-\(d.id)")
                let v = NSImageView(frame: NSRect(origin: .zero, size: screen.frame.size))
                v.imageScaling = .scaleProportionallyUpOrDown; v.autoresizingMask = [.width, .height]
                w.contentView = v; w.orderFrontRegardless()
                windows[d.id] = (w, v)
            }
        }
        if windows.isEmpty { timer?.invalidate(); timer = nil }
        else if timer == nil {
            timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30, repeats: true) { [weak self] _ in Task { @MainActor in self?.draw() } }
        }
    }

    private func draw() {
        for (id, entry) in windows {
            guard let feed = model.feed(on: id), let scale = entry.window.screen?.backingScaleFactor else { continue }
            let px = CGSize(width: entry.window.frame.width * scale, height: entry.window.frame.height * scale)
            if let img = source.frame(for: feed, pixelSize: px) { entry.view.image = NSImage(cgImage: img, size: entry.window.frame.size) }
        }
    }
    var openWindowCount: Int { windows.count }
}

/// The system AirPlay route picker (audio and video routes). AirPlay displays that macOS adds as monitors show
/// in the list below it instead; the picker covers receivers that take audio or video only.
struct AirPlayRoutePicker: NSViewRepresentable {
    func makeNSView(context: Context) -> AVRoutePickerView {
        let v = AVRoutePickerView(); v.isRoutePickerButtonBordered = true
        v.setAccessibilityIdentifier("airplay-picker"); v.setAccessibilityLabel("AirPlay")
        return v
    }
    func updateNSView(_ v: AVRoutePickerView, context: Context) {}
}

struct PresentationSection: View {
    @ObservedObject var controller: PresentationController
    @ObservedObject var model: PresentationOutputModel
    /// The Studio plan is missing (known only inside Studio): each display that shows nothing carries the lock.
    var locked = false
    var body: some View {
        GroupBox("Presentation output") {
            VStack(alignment: .leading, spacing: 8) {
                HStack { Text(model.summary).font(.callout).foregroundStyle(.secondary).accessibilityIdentifier("presentation-summary"); Spacer()
                    AirPlayRoutePicker().frame(width: 28, height: 28) }
                ForEach(model.displays) { d in
                    HStack {
                        Text(d.isAirPlay ? trf("%@ (AirPlay)", d.name) : d.isBuiltIn ? trf("%@ (this screen)", d.name) : d.name).lineLimit(1)
                        if locked && model.feed(on: d.id) == nil { StudioLockMark() }
                        Spacer()
                        Picker("", selection: Binding(get: { model.feed(on: d.id) }, set: { controller.assign($0, to: d.id) })) {
                            Text("Off").tag(PresentationFeed?.none)
                            Text("Audience").tag(PresentationFeed?.some(.main))
                            Text("Presenter").tag(PresentationFeed?.some(.stage))
                        }.labelsHidden().frame(width: 120).accessibilityIdentifier("presentation-display-\(d.id)")
                    }
                }
                // Guideline 2.3.2: a picture on a display is part of the paid plan, said beside the control (paid or not).
                Text(StudioPaidLabel.note).font(.callout).foregroundStyle(.secondary).accessibilityIdentifier("presentation-paid-note")
            }
        }
    }
}
