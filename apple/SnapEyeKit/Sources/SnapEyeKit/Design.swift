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

// MARK: - Studio design language (design/STUDIO-POLISH.md, section 1)

/// The one set of colours, radii, spacing, type and sizes every Studio surface uses. Studio is always dark, so these are plain
/// values, not light and dark pairs. `SE` stays for the screens outside Studio.
public enum StudioTheme {
    /// The colours as `0xRRGGBB`, by role: the table in the spec, and what the tests compare.
    public static let palette: [String: UInt32] = [
        "bg": 0x0e1018, "surface": 0x161925, "surface2": 0x1f2332, "line": 0x2a2f42, "text": 0xeceef7, "muted": 0x9aa0b8,
        "accent": 0x2dd4bf, "accent2": 0x5eead4, "onAccent": 0x04201d, "live": 0xd6303a, "liveText": 0xff5a64,
        "ok": 0x3ccf98, "info": 0x6db6ff, "picture": 0x05060a,
    ]
    static func color(_ role: String) -> Color {
        let v = palette[role] ?? 0
        return Color(.sRGB, red: Double((v >> 16) & 255) / 255, green: Double((v >> 8) & 255) / 255, blue: Double(v & 255) / 255, opacity: 1)
    }

    /// The window behind the picture.
    public static let bg = color("bg")
    /// Cards and panels.
    public static let surface = color("surface")
    /// Inputs, secondary buttons, nested groups.
    public static let surface2 = color("surface2")
    public static let line = color("line")
    public static let text = color("text")
    /// Helper text.
    public static let muted = color("muted")
    public static let accent = color("accent")
    /// The light end of Go Live.
    public static let accent2 = color("accent2")
    /// A label on the accent.
    public static let onAccent = color("onAccent")
    public static let accentSoftOpacity = 0.16
    /// The selected tint: the accent at 16% over the surface.
    public static let accentSoft = color("accent").opacity(accentSoftOpacity)
    /// The live and recording fill (white label).
    public static let live = color("live")
    /// Live text, dot and outline on dark.
    public static let liveText = color("liveText")
    public static let liveSoftOpacity = 0.14
    public static let liveSoft = color("liveText").opacity(liveSoftOpacity)
    /// OK, and the next scene.
    public static let ok = color("ok")
    public static let info = color("info")
    /// Behind a picture that has not arrived or does not fill its frame.
    public static let picture = color("picture")
    /// The 1 px edge of glass.
    public static let glassLine = Color.white.opacity(0.08)
    public static let shadow = Color.black.opacity(0.35)
    /// A dim layer behind a dialog drawn inside the window.
    public static let scrim = Color.black.opacity(0.55)

    /// Thumbnails and swatches; inputs, tiles, rail buttons and nested groups; cards and banners; panels, floating bars and dialogs.
    public static let rXs: CGFloat = 6, rSm: CGFloat = 10, rMd: CGFloat = 14, rLg: CGFloat = 20
    /// 4 / 8 / 12 / 16 / 24.
    public static let s0: CGFloat = 4, s1: CGFloat = 8, s15: CGFloat = 12, s2: CGFloat = 16, s3: CGFloat = 24

    #if os(iOS)
    public static let touch = true
    #else
    public static let touch = false
    #endif
    /// A button in a panel: 32 high, 44 where the pointer is a finger.
    public static let buttonHeight: CGFloat = touch ? 44 : 32
    /// Record, Cut and Take on the bottom glass.
    public static let barButtonHeight: CGFloat = 40
    public static let goLiveHeight: CGFloat = 48, goLiveMinWidth: CGFloat = 176
    public static let inputHeight: CGFloat = 36, panelHeaderHeight: CGFloat = 48
    public static let railButton = CGSize(width: 56, height: 52), railIcon: CGFloat = 18
    public static let iconButton: CGFloat = touch ? 44 : 32
    public static let disabledOpacity = 0.45

    public static let panelTitle = Font.system(size: 17, weight: .semibold)
    public static let cardTitle = Font.system(size: 15, weight: .semibold)
    public static let body = Font.system(size: 15)
    public static let bodyStrong = Font.system(size: 15, weight: .semibold)
    /// Helper text: one size.
    public static let helper = Font.system(size: 13)
    public static let helperStrong = Font.system(size: 13, weight: .semibold)
    public static let button = Font.system(size: 14, weight: .semibold)
    public static let goLive = Font.system(size: 17, weight: .bold)
    public static let pill = Font.system(size: 12, weight: .semibold)
    /// The small print on a tile or a rail button.
    public static let tiny = Font.system(size: 11)
}

/// The button tiers of Studio (design/STUDIO-POLISH.md 1.2). Secondary is the default for every action; a surface has at most one
/// primary; quiet is for Back, Cancel, Done and links; destructive is quiet with the live colour and always asks first.
public struct StudioButtonStyle: ButtonStyle {
    public enum Kind: Sendable { case primary, secondary, quiet, destructive }
    var kind: Kind
    var selected: Bool
    var onAir: Bool
    /// The live fill: only the confirmation's own button, Stop recording and End stream.
    var filled: Bool
    var height: CGFloat
    /// Full width (a row, or the one action of a phone sheet); otherwise the button hugs its label.
    var wide: Bool

    public init(_ kind: Kind = .secondary, selected: Bool = false, onAir: Bool = false, filled: Bool = false, height: CGFloat = StudioTheme.buttonHeight, wide: Bool = false) {
        self.kind = kind; self.selected = selected; self.onAir = onAir; self.filled = filled; self.height = height; self.wide = wide
    }

    public func makeBody(configuration: Configuration) -> some View { Drawn(style: self, configuration: configuration) }

    /// What a tier and its state are drawn with: label, fill and edge.
    static func look(_ kind: Kind, selected: Bool, onAir: Bool, filled: Bool) -> (label: Color, fill: Color, edge: Color) {
        if onAir { return (StudioTheme.liveText, StudioTheme.liveSoft, StudioTheme.liveText) }
        if selected { return (StudioTheme.accent, StudioTheme.accentSoft, StudioTheme.accent) }
        switch kind {
        case .primary: return (StudioTheme.onAccent, StudioTheme.accent, .clear)
        case .secondary: return (StudioTheme.text, StudioTheme.surface2, StudioTheme.line)
        case .quiet: return (StudioTheme.text, .clear, .clear)
        case .destructive: return filled ? (.white, StudioTheme.live, .clear) : (StudioTheme.liveText, .clear, .clear)
        }
    }

    private struct Drawn: View {
        let style: StudioButtonStyle
        let configuration: Configuration
        @Environment(\.isEnabled) private var enabled
        var body: some View {
            let look = StudioButtonStyle.look(style.kind, selected: style.selected, onAir: style.onAir, filled: style.filled)
            let quiet = look.fill == .clear
            configuration.label
                .font(StudioTheme.button).foregroundStyle(look.label).lineLimit(1)
                // A quiet button keeps its own padding when it is the selected one (a tab of the title editor): with the wider
                // padding of a filled button the selected tab had less room than its neighbours and cut its word short ("Timi…").
                .padding(.horizontal, quiet || style.kind == .quiet ? StudioTheme.s1 : StudioTheme.s2)
                .frame(maxWidth: style.wide ? .infinity : nil, minHeight: style.height)
                .background(configuration.isPressed && quiet ? StudioTheme.surface2 : look.fill, in: Capsule())
                .overlay(Capsule().strokeBorder(look.edge, lineWidth: 1))
                .contentShape(Capsule())
                .opacity(enabled ? (configuration.isPressed && !quiet ? 0.8 : 1) : StudioTheme.disabledOpacity)
        }
    }
}

/// An icon-only action: 32 x 32 (44 for a finger), no fill and no edge until it is selected.
public struct StudioIconButtonStyle: ButtonStyle {
    var destructive: Bool
    var selected: Bool
    public init(destructive: Bool = false, selected: Bool = false) { self.destructive = destructive; self.selected = selected }
    public func makeBody(configuration: Configuration) -> some View { Drawn(style: self, configuration: configuration) }

    private struct Drawn: View {
        let style: StudioIconButtonStyle
        let configuration: Configuration
        @Environment(\.isEnabled) private var enabled
        var body: some View {
            let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
            configuration.label
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(style.selected ? StudioTheme.accent : style.destructive ? StudioTheme.liveText : StudioTheme.muted)
                .frame(width: StudioTheme.iconButton, height: StudioTheme.iconButton)
                .background(style.selected ? StudioTheme.accentSoft : configuration.isPressed ? StudioTheme.surface2 : .clear, in: shape)
                .overlay(shape.strokeBorder(style.selected ? StudioTheme.accent : .clear, lineWidth: 1))
                .contentShape(shape)
                .opacity(enabled ? 1 : StudioTheme.disabledOpacity)
        }
    }
}

/// Go Live: the one loud button in the app. Teal at rest; solid live red with a white label and no glow while live.
public struct StudioGoLiveButtonStyle: ButtonStyle {
    var live: Bool
    /// 176, or 136 in a phone's landscape row (design/STUDIO-PHONE-PANELS.md 4).
    var minWidth: CGFloat
    public init(live: Bool, minWidth: CGFloat = StudioTheme.goLiveMinWidth) { self.live = live; self.minWidth = minWidth }
    public func makeBody(configuration: Configuration) -> some View { Drawn(live: live, minWidth: minWidth, configuration: configuration) }

    private struct Drawn: View {
        let live: Bool
        let minWidth: CGFloat
        let configuration: Configuration
        @Environment(\.isEnabled) private var enabled
        var body: some View {
            configuration.label
                .font(StudioTheme.goLive).foregroundStyle(live ? Color.white : StudioTheme.onAccent).lineLimit(1).minimumScaleFactor(minWidth == 0 ? 0.6 : 0.8)
                // minWidth 0: the upright phone's equal-width row beside Record, where the room is half the width.
                .padding(.horizontal, minWidth == 0 ? StudioTheme.s1 : StudioTheme.s3)
                .frame(minWidth: minWidth, minHeight: StudioTheme.goLiveHeight)
                .background(live ? AnyShapeStyle(StudioTheme.live) : AnyShapeStyle(LinearGradient(colors: [StudioTheme.accent2, StudioTheme.accent], startPoint: .top, endPoint: .bottom)), in: Capsule())
                .contentShape(Capsule())
                .shadow(color: live ? .clear : StudioTheme.accent.opacity(0.35), radius: 12, y: 8)
                .opacity(enabled ? (configuration.isPressed ? 0.85 : 1) : StudioTheme.disabledOpacity)
        }
    }
}

public extension View {
    /// The one glass recipe: the top bar, the rail, the strip, the bottom controls and the chips on the picture.
    func studioGlass(radius: CGFloat = StudioTheme.rLg) -> some View {
        background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: radius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(StudioTheme.glassLine, lineWidth: 1))
    }
    /// Glass in the shape of a pill, for a chip or a single control on the picture.
    func studioGlassCapsule() -> some View {
        background(.ultraThinMaterial, in: Capsule()).overlay(Capsule().strokeBorder(StudioTheme.glassLine, lineWidth: 1))
    }
    /// A card's title: 15 semibold, sentence case, text colour.
    func studioCardTitle() -> some View { font(StudioTheme.cardTitle).foregroundStyle(StudioTheme.text) }
    /// Helper text: 13, muted, one size everywhere.
    func studioHelper() -> some View { font(StudioTheme.helper).foregroundStyle(StudioTheme.muted) }
    /// A text input: 36 high on the nested-group surface.
    func studioField() -> some View {
        textFieldStyle(.plain).font(StudioTheme.body).foregroundStyle(StudioTheme.text)
            .padding(.horizontal, StudioTheme.s15).frame(minHeight: StudioTheme.inputHeight)
            .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
    }
    /// A nested group inside a card.
    func studioGroup() -> some View {
        padding(StudioTheme.s15).frame(maxWidth: .infinity, alignment: .leading)
            .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
    }
    /// Studio is always dark, whatever the system setting. Used once at the shell's root; a sheet is a root of its own and
    /// takes it through `studioSheet()`.
    func studioDark() -> some View { environment(\.colorScheme, .dark).tint(StudioTheme.accent) }
    /// The root of a Studio sheet or popover: dark, on the panel surface.
    func studioSheet() -> some View {
        studioDark().preferredColorScheme(.dark).foregroundStyle(StudioTheme.text)
            .background(StudioTheme.bg.ignoresSafeArea()).presentationBackground(StudioTheme.bg)
    }
}

/// A grouped card in a Studio panel, with an optional title and an optional control at the right of the title.
public struct StudioCard<Content: View>: View {
    let title: String?
    let trailing: AnyView?
    let content: Content
    public init(_ title: String? = nil, @ViewBuilder _ content: () -> Content) { self.title = title; trailing = nil; self.content = content() }
    public init<T: View>(_ title: String?, trailing: T, @ViewBuilder _ content: () -> Content) { self.title = title; self.trailing = AnyView(trailing); self.content = content() }
    public var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            if title != nil || trailing != nil {
                HStack(spacing: StudioTheme.s1) {
                    if let title { Text(title).studioCardTitle() }
                    Spacer(minLength: 0)
                    if let trailing { trailing }
                }
            }
            content
        }
        .font(StudioTheme.body).foregroundStyle(StudioTheme.text)
        .padding(StudioTheme.s2)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(StudioTheme.surface, in: RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
    }
}

/// A state, not a button: a dot and plain sentence-case text with no edge and no fill. Only an active live or recording state
/// keeps the live capsule.
public struct StudioStatePill: View {
    var text: String
    var live: Bool
    var tone: Color
    public init(_ text: String, live: Bool = false, tone: Color = StudioTheme.muted) { self.text = text; self.live = live; self.tone = tone }
    public var body: some View {
        HStack(spacing: StudioTheme.s0 + 2) {
            Circle().fill(live ? StudioTheme.liveText : tone).frame(width: 6, height: 6)
            Text(text).font(StudioTheme.pill).foregroundStyle(live ? StudioTheme.liveText : StudioTheme.muted).lineLimit(1)
        }
        .padding(.horizontal, live ? StudioTheme.s1 : 0).padding(.vertical, live ? StudioTheme.s0 : 0)
        .background(live ? StudioTheme.liveSoft : .clear, in: Capsule())
    }
}

/// One on/off setting: a fixed noun on the left and the switch on the right. The label never changes with the state.
public struct StudioSwitch: View {
    var title: String
    @Binding var isOn: Bool
    public init(_ title: String, isOn: Binding<Bool>) { self.title = title; _isOn = isOn }
    public var body: some View {
        Toggle(isOn: $isOn) { Text(title).font(StudioTheme.body).foregroundStyle(StudioTheme.text).fixedSize(horizontal: false, vertical: true) }
            .toggleStyle(.switch).tint(StudioTheme.accent)
    }
}

/// One thing a "…" menu offers. `title` is the English key; it is shown in the person's language.
public struct StudioMenuItem {
    public var title: String
    public var systemImage: String?
    public var destructive: Bool
    public var enabled: Bool
    public var action: @MainActor () -> Void
    public init(_ title: String, systemImage: String? = nil, destructive: Bool = false, enabled: Bool = true, action: @escaping @MainActor () -> Void) {
        self.title = title; self.systemImage = systemImage; self.destructive = destructive; self.enabled = enabled; self.action = action
    }
    /// Everything that decides how a menu of these looks (not what its items do): the menu is built again only when this changes.
    public static func look(_ items: [StudioMenuItem]) -> String {
        items.map { "\($0.title)\u{1f}\($0.systemImage ?? "")\u{1f}\($0.destructive ? "d" : "")\($0.enabled ? "" : "x")" }.joined(separator: "\u{1e}")
    }
}

/// The quiet "…" beside a row: what else can be done with it (Duplicate, Delete…, Remove…).
public struct StudioMoreMenu: View {
    var label: String
    var id: String
    var items: [StudioMenuItem]
    public init(label: String, id: String, items: [StudioMenuItem]) { self.label = label; self.id = id; self.items = items }
    public var body: some View {
        StudioStableMenu(label: label, id: id, items: items) {
            Image(systemName: "ellipsis").font(.system(size: 15, weight: .medium)).foregroundStyle(StudioTheme.muted)
                .frame(width: StudioTheme.iconButton, height: StudioTheme.iconButton).contentShape(Rectangle())
        }
        .equatable()
    }
}

/// A menu that holds still while it is open in a view that redraws often: the lists it sits in are redrawn several times a
/// second while a show runs (meters, clocks, thumbnails, the live picture).
///
/// On iPhone and iPad the menu belongs to a UIKit button laid over the mark, and is given to it again only when its items look
/// different (`StudioMenuItem.look`). A SwiftUI `Menu` was not enough there: open inside a phone's panel sheet it never came
/// to rest while the sheet under it was redrawn, so the app never went idle and its items had no place to be pressed for
/// assistive tools and UI tests, although the menu's own body was not run again. What an item does is always the newest
/// `action`. On the Mac the menu is the system's own and is rebuilt only when the name, the id or the look changes; there an
/// item should look up what it needs when it is pressed.
public struct StudioStableMenu<Mark: View>: View, Equatable {
    var label: String
    var id: String
    var items: [StudioMenuItem]
    var mark: Mark
    public init(label: String, id: String, items: [StudioMenuItem], @ViewBuilder mark: () -> Mark) {
        self.label = label; self.id = id; self.items = items; self.mark = mark()
    }
    #if os(iOS)
    // Never equal: the button takes the newest actions on every redraw (it keeps its menu unless the look changed).
    public static func == (a: Self, b: Self) -> Bool { false }
    public var body: some View {
        mark.accessibilityHidden(true)
            .overlay { StudioMenuButtonHost(label: label, id: id, items: items) }
            .fixedSize()
    }
    #else
    public static func == (a: Self, b: Self) -> Bool { a.label == b.label && a.id == b.id && StudioMenuItem.look(a.items) == StudioMenuItem.look(b.items) }
    public var body: some View {
        Menu {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                Button(role: item.destructive ? .destructive : nil) { item.action() } label: {
                    if let image = item.systemImage { Label(tr(item.title), systemImage: image) } else { Text(tr(item.title)) }
                }
                .disabled(!item.enabled)
            }
        } label: { mark }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden).fixedSize()
        .help(label).accessibilityLabel(label).accessibilityIdentifier(id)
    }
    #endif
}

#if os(iOS)
import UIKit

/// The button that owns a "…" menu on iPhone and iPad. It draws nothing itself (the mark is under it): it takes the touch,
/// opens the system menu and carries the name and the id for assistive tools.
public final class StudioMenuButton: UIButton {
    private var items: [StudioMenuItem] = []
    private var look: String?
    /// How many times the menu has been built (a redraw of the list around it must not build it again).
    public private(set) var builds = 0

    public override init(frame: CGRect) {
        super.init(frame: frame)
        showsMenuAsPrimaryAction = true
        isPointerInteractionEnabled = true
        // It has no title and no picture of its own, and a button without either is not offered to assistive tools unless it says so.
        isAccessibilityElement = true
        accessibilityTraits = .button
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// The newest items. Their actions are always taken; the menu itself is built again only when it would look different.
    public func set(label: String, id: String, items: [StudioMenuItem]) {
        self.items = items
        if accessibilityLabel != label { accessibilityLabel = label }
        if accessibilityIdentifier != id { accessibilityIdentifier = id }
        let now = StudioMenuItem.look(items)
        guard now != look else { return }
        look = now
        builds += 1
        menu = UIMenu(children: items.enumerated().map { index, item in
            var attributes: UIMenuElement.Attributes = []
            if item.destructive { attributes.insert(.destructive) }
            if !item.enabled { attributes.insert(.disabled) }
            return UIAction(title: tr(item.title), image: item.systemImage.flatMap { UIImage(systemName: $0) }, attributes: attributes) { [weak self] _ in
                guard let self, self.items.indices.contains(index) else { return }
                self.items[index].action()
            }
        })
    }
}

struct StudioMenuButtonHost: UIViewRepresentable {
    var label: String
    var id: String
    var items: [StudioMenuItem]
    func makeUIView(context: Context) -> StudioMenuButton {
        let button = StudioMenuButton(frame: .zero)
        button.set(label: label, id: id, items: items)
        return button
    }
    func updateUIView(_ button: StudioMenuButton, context: Context) { button.set(label: label, id: id, items: items) }
    /// As large as the mark it lies over.
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: StudioMenuButton, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions(by: CGSize(width: StudioTheme.iconButton, height: StudioTheme.iconButton))
    }
}
#endif

/// Equal columns, as many as fit at `minimum` wide, with every item laid out at once. It replaces a grid that built its items as
/// they scrolled into view: inside a panel's own scrolling list that one left items out and, on a phone, could stop the app
/// after a scroll. What it holds here is a few dozen small chips, so there is nothing to gain from building them late.
public struct StudioAdaptiveGrid: Layout {
    var minimum: CGFloat
    var spacing: CGFloat
    public init(minimum: CGFloat, spacing: CGFloat = StudioTheme.s1) { self.minimum = minimum; self.spacing = spacing }

    /// How many columns a width has room for (at least one).
    public static func columns(width: CGFloat, minimum: CGFloat, spacing: CGFloat) -> Int {
        guard width.isFinite, minimum + spacing > 0 else { return 1 }
        return max(1, Int(((width + spacing) / (minimum + spacing)).rounded(.down)))
    }
    /// Where `heights(columnWidth)` items go in `width`: rows of equal columns, each row as tall as its tallest item, items at the top of their row.
    public static func frames(width: CGFloat, minimum: CGFloat, spacing: CGFloat, count: Int, height: (Int, CGFloat) -> CGFloat) -> (frames: [CGRect], height: CGFloat) {
        let n = columns(width: width, minimum: minimum, spacing: spacing)
        let column = max(0, (width - CGFloat(n - 1) * spacing) / CGFloat(n))
        var out: [CGRect] = []
        var y: CGFloat = 0
        var first = 0
        while first < count {
            let row = first..<min(first + n, count)
            let heights = row.map { height($0, column) }
            for (i, h) in heights.enumerated() { out.append(CGRect(x: CGFloat(i) * (column + spacing), y: y, width: column, height: h)) }
            y += (heights.max() ?? 0) + spacing
            first += n
        }
        return (out, max(0, y - spacing))
    }

    private func width(_ proposal: ProposedViewSize) -> CGFloat {
        if let w = proposal.width, w.isFinite, w > 0 { return w }
        return minimum * 2 + spacing
    }
    public func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let w = width(proposal)
        let f = Self.frames(width: w, minimum: minimum, spacing: spacing, count: subviews.count) { i, column in subviews[i].sizeThatFits(ProposedViewSize(width: column, height: nil)).height }
        return CGSize(width: w, height: f.height)
    }
    public func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let f = Self.frames(width: bounds.width, minimum: minimum, spacing: spacing, count: subviews.count) { i, column in subviews[i].sizeThatFits(ProposedViewSize(width: column, height: nil)).height }
        for (i, r) in f.frames.enumerated() {
            subviews[i].place(at: CGPoint(x: bounds.minX + r.minX, y: bounds.minY + r.minY), anchor: .topLeading, proposal: ProposedViewSize(width: r.width, height: r.height))
        }
    }
}
