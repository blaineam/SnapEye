// Draws the DMG window background: brand gradient, the app icon, a drag arrow and one line of text.
// usage: swift generate-dmg-background.swift <icon.png> <out.png>   (660x400 points, written at 2x)
import AppKit

let args = CommandLine.arguments
guard args.count == 3, let icon = NSImage(contentsOfFile: args[1]) else { FileHandle.standardError.write(Data("usage: <icon.png> <out.png>\n".utf8)); exit(2) }
let w = 660, h = 400, scale = 2
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: w * scale, pixelsHigh: h * scale, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
rep.size = NSSize(width: w, height: h)   // 144 dpi so Finder shows it at 660x400 points
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
func c(_ hex: Int, _ a: CGFloat = 1) -> NSColor {
    NSColor(srgbRed: CGFloat((hex >> 16) & 255) / 255, green: CGFloat((hex >> 8) & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: a)
}
// Deep indigo to teal from the icon master (#6258f2 / #3f6fd0 / #0f9d8f), darkened so white text reads.
NSGradient(colors: [c(0x1d1a52), c(0x1c3a78), c(0x0b5f63)], atLocations: [0, 0.55, 1], colorSpace: .sRGB)!
    .draw(in: NSRect(x: 0, y: 0, width: w, height: h), angle: -35)
// Soft glass highlight
NSGradient(colors: [c(0xffffff, 0.10), c(0xffffff, 0)])!.draw(in: NSRect(x: 0, y: h / 2, width: w, height: h / 2), angle: -90)
// Faint large icon watermark
icon.draw(in: NSRect(x: 360, y: -90, width: 420, height: 420), from: .zero, operation: .sourceOver, fraction: 0.07)

let title = NSAttributedString(string: "SnapEye", attributes: [
    .font: NSFont.systemFont(ofSize: 30, weight: .semibold), .foregroundColor: NSColor.white])
title.draw(at: NSPoint(x: (CGFloat(w) - title.size().width) / 2, y: 332))
let hint = NSAttributedString(string: "Drag SnapEye to Applications", attributes: [
    .font: NSFont.systemFont(ofSize: 14, weight: .regular), .foregroundColor: c(0xffffff, 0.8)])
hint.draw(at: NSPoint(x: (CGFloat(w) - hint.size().width) / 2, y: 62))

// Arrow between the two icon slots (app at x=165, Applications at x=495; icons are 100pt; y measured from bottom: 215)
let arrow = NSBezierPath()
arrow.lineWidth = 5; arrow.lineCapStyle = .round; arrow.lineJoinStyle = .round
arrow.move(to: NSPoint(x: 260, y: 215)); arrow.line(to: NSPoint(x: 400, y: 215))
arrow.move(to: NSPoint(x: 378, y: 237)); arrow.line(to: NSPoint(x: 402, y: 215)); arrow.line(to: NSPoint(x: 378, y: 193))
c(0x7ef3e4, 0.95).setStroke(); arrow.stroke()
NSGraphicsContext.restoreGraphicsState()
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: args[2]))
