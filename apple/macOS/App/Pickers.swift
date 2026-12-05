import AppKit
import ScreenCaptureKit
import SnapEyeMacCore

/// Drag-to-select overlay over every screen. Esc cancels.
@MainActor
enum RegionPicker {
    private static var windows: [NSWindow] = []

    static func pick(_ done: @escaping @MainActor (UInt32, PixelRect?) -> Void) {
        func finish(_ d: UInt32, _ r: PixelRect?) { windows.forEach { $0.orderOut(nil) }; windows = []; done(d, r) }
        windows = NSScreen.screens.map { screen in
            let w = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
            w.level = .screenSaver; w.isOpaque = false; w.backgroundColor = NSColor.black.withAlphaComponent(0.01)
            let id = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? CGMainDisplayID()
            let v = DragView(frame: NSRect(origin: .zero, size: screen.frame.size))
            v.scale = screen.backingScaleFactor
            v.onDone = { r in finish(id, r) }
            w.contentView = v; w.makeKeyAndOrderFront(nil); w.makeFirstResponder(v)
            return w
        }
        NSApp.activate(ignoringOtherApps: true)
        NSCursor.crosshair.push()
    }

    final class DragView: NSView {
        var start: NSPoint?, current: NSPoint?, scale: CGFloat = 2
        var onDone: ((PixelRect?) -> Void)?
        override var acceptsFirstResponder: Bool { true }
        override func mouseDown(with e: NSEvent) { start = e.locationInWindow; current = start; needsDisplay = true }
        override func mouseDragged(with e: NSEvent) { current = e.locationInWindow; needsDisplay = true }
        override func keyDown(with e: NSEvent) { if e.keyCode == 53 { NSCursor.pop(); onDone?(nil) } }
        override func mouseUp(with e: NSEvent) {
            NSCursor.pop()
            guard let s = start else { return onDone?(nil) ?? () }
            let c = e.locationInWindow
            // Window coordinates have a bottom-left origin; capture wants top-left, in pixels.
            let r = PixelRect(corner: (Int(s.x * scale), Int((bounds.height - s.y) * scale)), (Int(c.x * scale), Int((bounds.height - c.y) * scale)))
            onDone?(r.width < 4 || r.height < 4 ? nil : r)
        }
        override func draw(_ dirtyRect: NSRect) {
            // The window itself is almost clear (so it still takes the mouse); the dimming is drawn here, with the chosen area left bright.
            guard let s = start, let c = current else { NSColor.black.withAlphaComponent(0.18).setFill(); bounds.fill(); return }
            let r = NSRect(x: min(s.x, c.x), y: min(s.y, c.y), width: abs(s.x - c.x), height: abs(s.y - c.y))
            let veil = NSBezierPath(rect: bounds); veil.append(NSBezierPath(rect: r)); veil.windingRule = .evenOdd
            NSColor.black.withAlphaComponent(0.38).setFill(); veil.fill()
            let edge = NSBezierPath(rect: r.insetBy(dx: -0.5, dy: -0.5))
            NSColor.black.withAlphaComponent(0.45).setStroke(); edge.lineWidth = 3; edge.stroke()
            NSColor.white.setStroke(); edge.lineWidth = 1.5; edge.stroke()
            drawReadout(for: r)
        }
        /// The selection size in pixels, in a small pill under the lower-right corner (above it when there is no room).
        func drawReadout(for r: NSRect) {
            let text = "\(Int((r.width * scale).rounded())) × \(Int((r.height * scale).rounded()))" as NSString
            let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.monospacedDigitSystemFont(ofSize: 13, weight: .semibold), .foregroundColor: NSColor.white]
            let t = text.size(withAttributes: attrs)
            let pill = NSSize(width: t.width + 20, height: t.height + 8)
            var o = NSPoint(x: r.maxX - pill.width, y: r.minY - pill.height - 8)
            if o.y < 4 { o.y = r.maxY + 8 }
            o.x = max(4, min(o.x, bounds.width - pill.width - 4))
            let box = NSRect(origin: o, size: pill)
            NSColor.black.withAlphaComponent(0.72).setFill()
            NSBezierPath(roundedRect: box, xRadius: pill.height / 2, yRadius: pill.height / 2).fill()
            text.draw(at: NSPoint(x: box.minX + 10, y: box.minY + 4), withAttributes: attrs)
        }
    }
}

/// The system content picker, so macOS shows its own window chooser and the app needs no window list.
@MainActor
final class WindowPicker: NSObject, SCContentSharingPickerObserver {
    static let shared = WindowPicker()
    private var completion: ((SCContentFilter?) -> Void)?

    func pick(_ done: @escaping (SCContentFilter?) -> Void) {
        completion = done
        let p = SCContentSharingPicker.shared
        var cfg = SCContentSharingPickerConfiguration()
        cfg.allowedPickerModes = [.singleWindow, .singleDisplay]
        p.defaultConfiguration = cfg
        p.add(self); p.isActive = true; p.present()
    }
    nonisolated func contentSharingPicker(_ picker: SCContentSharingPicker, didUpdateWith filter: SCContentFilter, for stream: SCStream?) {
        Task { @MainActor in finish(filter) }
    }
    nonisolated func contentSharingPickerStartDidFailWithError(_ error: Error) { Task { @MainActor in finish(nil) } }
    nonisolated func contentSharingPicker(_ picker: SCContentSharingPicker, didCancelFor stream: SCStream?) { Task { @MainActor in finish(nil) } }
    private func finish(_ f: SCContentFilter?) {
        SCContentSharingPicker.shared.isActive = false; SCContentSharingPicker.shared.remove(self)
        completion?(f); completion = nil
    }
}

/// The small preview after each capture (like Apple's floating thumbnail).
@MainActor
enum Thumbnail {
    private static var panel: NSPanel?
    static func show(file: URL?) {
        guard let file, let img = NSImage(contentsOf: file), let screen = NSScreen.main else { return }
        panel?.orderOut(nil)
        let w: CGFloat = 220, h = max(80, min(160, w * img.size.height / max(img.size.width, 1)))
        let p = NSPanel(contentRect: NSRect(x: screen.visibleFrame.maxX - w - 20, y: screen.visibleFrame.minY + 20, width: w, height: h),
                        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        p.level = .floating; p.isOpaque = false; p.backgroundColor = .clear; p.hasShadow = true
        let iv = NSImageView(frame: NSRect(x: 0, y: 0, width: w, height: h)); iv.image = img; iv.imageScaling = .scaleProportionallyUpOrDown
        iv.wantsLayer = true; iv.layer?.cornerRadius = 10; iv.layer?.masksToBounds = true
        p.contentView = iv; p.orderFrontRegardless(); panel = p
        DispatchQueue.main.asyncAfter(deadline: .now() + 5) { if panel === p { p.orderOut(nil); panel = nil } }
    }
}

/// The floating live caption while recording (click-through, bottom centre).
@MainActor
enum CaptionPanel {
    private static var panel: NSPanel?
    private static var label: NSTextField?
    static func show(_ text: String) {
        guard let screen = NSScreen.main else { return }
        if panel == nil {
            let p = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 760, height: 76), styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
            p.level = .floating; p.isOpaque = false; p.backgroundColor = .clear; p.ignoresMouseEvents = true; p.hasShadow = false
            let box = NSVisualEffectView(frame: p.contentRect(forFrameRect: p.frame)); box.material = .hudWindow; box.state = .active
            box.wantsLayer = true; box.layer?.cornerRadius = 14
            let l = NSTextField(wrappingLabelWithString: ""); l.font = .systemFont(ofSize: 24, weight: .semibold); l.alignment = .center
            l.frame = box.bounds.insetBy(dx: 16, dy: 8); l.autoresizingMask = [.width, .height]; box.addSubview(l)
            p.contentView = box; panel = p; label = l
        }
        label?.stringValue = text
        panel?.setFrameOrigin(NSPoint(x: screen.visibleFrame.midX - 380, y: screen.visibleFrame.minY + 60))
        panel?.orderFrontRegardless()
    }
    static func hide() { panel?.orderOut(nil) }
}
