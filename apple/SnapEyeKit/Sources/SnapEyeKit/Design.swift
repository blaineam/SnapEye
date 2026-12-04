import SwiftUI

/// Design tokens mirroring `docs/assets/site.css` and `docs/app/app.css` (indigo + teal, no yellow).
public enum SE {
    public static let bg = dyn(0xf7f8fb, 0x0b0d14)
    public static let surface = dyn(0xffffff, 0x141824)
    public static let surface2 = dyn(0xeef0f6, 0x1b2030)
    public static let text = dyn(0x11131c, 0xeef0f7)
    public static let muted = dyn(0x566074, 0x9aa3b8)
    public static let line = dyn(0xdde1ec, 0x262c3f)
    public static let accent = dyn(0x4f46e5, 0x8b93ff)
    public static let accent2 = dyn(0x0d9488, 0x2dd4bf)
    public static let rec = Color(red: 0xe5 / 255, green: 0x48 / 255, blue: 0x4d / 255)
    public static let ok = Color(red: 0x1f / 255, green: 0x9d / 255, blue: 0x6b / 255)

    public static let rSm: CGFloat = 10, rMd: CGFloat = 14, rLg: CGFloat = 22

    /// The one scale: 8-pt grid and these three radii (rSm 10, rMd 14, rLg 22); text is headline / callout / caption.
    public static let s1: CGFloat = 8, s2: CGFloat = 16, s3: CGFloat = 24
    /// Go Live: brand teal, quiet. Red is for the live and end states only.
    public static var goLiveGradient: LinearGradient {
        LinearGradient(colors: [accent2, Color(red: 0x0f / 255, green: 0x76 / 255, blue: 0x6e / 255)], startPoint: .top, endPoint: .bottom)
    }

    public static var accentGradient: LinearGradient {
        LinearGradient(colors: [accent, accent2], startPoint: .topLeading, endPoint: .bottomTrailing)
    }

    static func dyn(_ light: UInt32, _ dark: UInt32) -> Color {
        #if canImport(UIKit)
        return Color(UIColor { $0.userInterfaceStyle == .dark ? UIColor(hex: dark) : UIColor(hex: light) })
        #else
        return Color(NSColor(name: nil) { a in
            a.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? NSColor(hex: dark) : NSColor(hex: light)
        })
        #endif
    }
}

#if canImport(UIKit)
import UIKit
extension UIColor {
    convenience init(hex: UInt32) {
        self.init(red: CGFloat((hex >> 16) & 255) / 255, green: CGFloat((hex >> 8) & 255) / 255,
                  blue: CGFloat(hex & 255) / 255, alpha: 1)
    }
}
#else
import AppKit
extension NSColor {
    convenience init(hex: UInt32) {
        self.init(srgbRed: CGFloat((hex >> 16) & 255) / 255, green: CGFloat((hex >> 8) & 255) / 255,
                  blue: CGFloat(hex & 255) / 255, alpha: 1)
    }
}
#endif

/// A grouped card, like `.stage` / settings groups in the browser client.
public struct SECard<Content: View>: View {
    let content: Content
    public init(@ViewBuilder _ content: () -> Content) { self.content = content() }
    public var body: some View {
        VStack(alignment: .leading, spacing: 12) { content }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SE.surface, in: RoundedRectangle(cornerRadius: SE.rMd, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: SE.rMd, style: .continuous).stroke(SE.line))
    }
}

public struct SEPrimaryButtonStyle: ButtonStyle {
    var tint: AnyShapeStyle
    public init(recording: Bool = false) {
        tint = recording ? AnyShapeStyle(SE.rec) : AnyShapeStyle(SE.accentGradient)
    }
    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.headline).foregroundStyle(.white)
            .padding(.vertical, 13).padding(.horizontal, 18)
            .frame(maxWidth: .infinity)
            .background(tint, in: RoundedRectangle(cornerRadius: SE.rMd, style: .continuous))
            .opacity(configuration.isPressed ? 0.85 : 1)
    }
}

public struct SESecondaryButtonStyle: ButtonStyle {
    public init() {}
    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.headline).foregroundStyle(SE.text)
            .padding(.vertical, 12).padding(.horizontal, 16)
            .frame(maxWidth: .infinity)
            .background(SE.surface2, in: RoundedRectangle(cornerRadius: SE.rMd, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: SE.rMd, style: .continuous).stroke(SE.line))
            .opacity(configuration.isPressed ? 0.8 : 1)
    }
}
