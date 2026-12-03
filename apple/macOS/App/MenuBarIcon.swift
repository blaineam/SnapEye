import AppKit

/// The menu bar mark: the template image (macOS tints it for light, dark and a busy wallpaper); while
/// recording, the pupil-less template is tinted the same way and a red pupil is drawn into the hole.
enum MenuBarIcon {
    static func image(recording: Bool) -> NSImage {
        guard recording, let base = NSImage(named: "MenuBarIconRecording") else {
            let i = NSImage(named: "MenuBarIcon") ?? NSImage(systemSymbolName: "camera.viewfinder", accessibilityDescription: "SnapEye")!
            i.isTemplate = true; return i
        }
        let size = NSSize(width: 18, height: 18)
        let img = NSImage(size: size, flipped: false) { rect in
            // Tint the template with the menu bar's own label colour (works in light and dark).
            base.draw(in: rect)
            NSColor.labelColor.set(); rect.fill(using: .sourceIn)
            NSColor(srgbRed: 0.89, green: 0.16, blue: 0.25, alpha: 1).setFill()
            NSBezierPath(ovalIn: NSRect(x: 9 - 2.3, y: 9 - 2.3, width: 4.6, height: 4.6)).fill()
            return true
        }
        img.isTemplate = false
        return img
    }
}
