import AppKit

/// The menu bar mark: the template image (macOS tints it for light, dark and a busy wallpaper). While
/// recording, a small red dot badge sits in the top-right corner; the mark itself stays as it is.
enum MenuBarIcon {
    static func image(recording: Bool) -> NSImage {
        let base = NSImage(named: "MenuBarIcon") ?? NSImage(systemSymbolName: "camera.viewfinder", accessibilityDescription: "SnapEye")!
        guard recording else { base.isTemplate = true; return base }
        let size = NSSize(width: 18, height: 18)
        let img = NSImage(size: size, flipped: false) { rect in
            // Tint the template with the menu bar's own label colour, then add the badge.
            let tinted = NSImage(size: rect.size, flipped: false) { r in
                base.draw(in: r); NSColor.labelColor.set(); r.fill(using: .sourceIn); return true
            }
            tinted.draw(in: rect)
            NSColor(srgbRed: 0.89, green: 0.16, blue: 0.25, alpha: 1).setFill()
            NSBezierPath(ovalIn: NSRect(x: 11.5, y: 11.5, width: 6, height: 6)).fill()
            return true
        }
        img.isTemplate = false
        return img
    }
}
