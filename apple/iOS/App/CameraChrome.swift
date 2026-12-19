import SwiftUI
import SnapEyeKit

// The camera screen's controls (design/CAMERA-SCREEN.md 1.5, 3, 4): the round control, the captioned side controls, the word
// strip of the app's screens, the status pill, the floating panel and the hint chip. Dark, teal, StudioTheme tokens only.

extension AppTab {
    /// The screens as the app shows them: the tab bar on Remote, Capture and Studio, the word strip on Camera.
    /// A Mac has its own screen capture, so Capture is not offered there.
    static var visible: [AppTab] {
        ProcessInfo.processInfo.isiOSAppOnMac ? [.camera, .remote, .studio] : [.camera, .remote, .capture, .studio]
    }
    var title: LocalizedStringKey {
        switch self {
        case .camera: return "Camera"
        case .remote: return "Remote"
        case .capture: return "Capture"
        case .studio: return "Studio"
        }
    }
    var symbol: String {
        switch self {
        case .camera: return "iphone.rear.camera"
        case .remote: return "dot.radiowaves.left.and.right"
        case .capture: return "record.circle"
        case .studio: return "slider.horizontal.3"
        }
    }
}

/// The one round control at the centre of the control edge. Teal starts something, red stops it; its caption is its label.
struct RoundControl: View {
    enum Kind { case scan, cancel, back, stop }
    let kind: Kind
    let caption: LocalizedStringKey
    let id: String
    var busy = false
    let action: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    static let width: CGFloat = 96

    var body: some View {
        Button(action: action) {
            VStack(spacing: 3) {
                ZStack {
                    Circle().strokeBorder(Color.white, lineWidth: 4).frame(width: 72, height: 72)
                    inner
                    if busy { Arc(still: reduceMotion) }
                }
                .frame(width: 76, height: 76)
                Text(caption).font(.system(size: 12, weight: .semibold)).foregroundStyle(Color.white)
                    .lineLimit(1).minimumScaleFactor(0.7)
                    .shadow(color: .black.opacity(0.5), radius: 2)
            }
            .frame(width: Self.width)
            .contentShape(Rectangle())
        }
        .buttonStyle(Pressed())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(caption)
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(id)
        .accessibilitySortPriority(80)
    }

    @ViewBuilder var inner: some View {
        switch kind {
        case .scan:
            Circle().fill(StudioTheme.accent).frame(width: 58, height: 58)
                .overlay(Image(systemName: "qrcode.viewfinder").font(.system(size: 24, weight: .semibold)).foregroundStyle(StudioTheme.onAccent))
        case .cancel:
            Circle().fill(StudioTheme.surface2).frame(width: 58, height: 58)
                .overlay(Image(systemName: "xmark").font(.system(size: 22, weight: .semibold)).foregroundStyle(StudioTheme.text))
        case .back:
            Circle().fill(StudioTheme.surface2).frame(width: 58, height: 58)
                .overlay(Image(systemName: "arrow.uturn.backward").font(.system(size: 22, weight: .semibold)).foregroundStyle(StudioTheme.text))
        case .stop:
            RoundedRectangle(cornerRadius: 8, style: .continuous).fill(StudioTheme.live).frame(width: 30, height: 30)
        }
    }

    /// "Starting…": an accent arc turning round the ring (still with Reduce Motion).
    private struct Arc: View {
        let still: Bool
        @State private var turned = false
        var body: some View {
            Circle().trim(from: 0, to: 0.22).stroke(StudioTheme.accent, style: StrokeStyle(lineWidth: 4, lineCap: .round))
                .frame(width: 68, height: 68)
                .rotationEffect(.degrees(turned ? 360 : 0))
                .onAppear {
                    guard !still else { return }
                    withAnimation(.linear(duration: 1).repeatForever(autoreverses: false)) { turned = true }
                }
        }
    }
    private struct Pressed: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View { configuration.label.opacity(configuration.isPressed ? 0.75 : 1) }
    }
}

/// A side control: a 44 pt glass circle with a one-line caption under it. "On" is the accent tint.
struct SideControl: View {
    let glyph: String
    let caption: LocalizedStringKey
    let label: LocalizedStringKey
    let id: String
    var on = false
    let action: () -> Void

    static let width: CGFloat = 58

    var body: some View {
        Button(action: action) { SideFace(glyph: glyph, caption: caption, on: on) }
            .buttonStyle(.plain)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(label)
            .accessibilityAddTraits(.isButton)
            .accessibilityIdentifier(id)
            .accessibilitySortPriority(60)
    }
}

/// What a side control looks like (also the face of the microphone switch and the camera menu).
struct SideFace: View {
    let glyph: String
    let caption: LocalizedStringKey
    var on = false
    @Environment(\.accessibilityReduceTransparency) private var solid
    var body: some View {
        VStack(spacing: 2) {
            Image(systemName: glyph).font(.system(size: 18, weight: .medium))
                .foregroundStyle(on ? StudioTheme.accent : StudioTheme.text)
                .frame(width: 44, height: 44)
                .background {
                    if on { Circle().fill(StudioTheme.accentSoft) }
                    else if solid { Circle().fill(StudioTheme.surface) }
                    else { Circle().fill(.ultraThinMaterial) }
                }
                .overlay(Circle().strokeBorder(on ? StudioTheme.accent : StudioTheme.glassLine, lineWidth: 1))
            Text(caption).font(StudioTheme.tiny).foregroundStyle(StudioTheme.text)
                .lineLimit(1).minimumScaleFactor(0.7)
                .shadow(color: .black.opacity(0.5), radius: 2)
        }
        .frame(width: SideControl.width)
        .contentShape(Rectangle())
    }
}

/// The microphone: a switch to VoiceOver and to tests, drawn as a side control.
struct MicrophoneControl: View {
    @Binding var isOn: Bool
    var body: some View {
        Button { isOn.toggle() } label: {
            SideFace(glyph: isOn ? "mic.fill" : "mic.slash.fill", caption: "Microphone", on: isOn)
        }
        .buttonStyle(.plain)
        .accessibilityRepresentation { Toggle("Microphone", isOn: $isOn) }
        .accessibilityIdentifier("camera-mic")
        .accessibilitySortPriority(70)
    }
}

/// The word strip of the app's screens, as a camera shows its modes: tap a word, or drag along the strip (40 pt a word).
/// It replaces the tab bar on the camera screen only; the drag lives on the strip, never on the picture.
struct ModeStrip: View {
    @Binding var selection: AppTab
    var vertical: Bool

    var body: some View {
        ViewThatFits(in: vertical ? .vertical : .horizontal) {
            row(words: true)
            row(words: false)
        }
        .simultaneousGesture(DragGesture(minimumDistance: 24).onEnded { v in
            let d = vertical ? v.translation.height : v.translation.width
            let steps = -Int((d / 40).rounded(.towardZero))
            let tabs = AppTab.visible
            guard steps != 0, let i = tabs.firstIndex(of: selection) else { return }
            selection = tabs[max(0, min(tabs.count - 1, i + steps))]
        })
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Screens")
        .accessibilityIdentifier("mode-strip")
    }

    private func row(words: Bool) -> some View {
        let layout = vertical ? AnyLayout(VStackLayout(spacing: 4)) : AnyLayout(HStackLayout(spacing: 4))
        return layout {
            ForEach(AppTab.visible, id: \.self) { t in item(t, word: words || t == selection) }
        }
    }

    private func item(_ t: AppTab, word: Bool) -> some View {
        let selected = t == selection
        return Button { selection = t } label: {
            Group {
                if word { Text(t.title) } else { Image(systemName: t.symbol) }
            }
            .font(StudioTheme.helperStrong).lineLimit(1).fixedSize()
            .foregroundStyle(selected ? StudioTheme.accent : StudioTheme.text.opacity(0.85))
            .shadow(color: selected ? .clear : .black.opacity(0.4), radius: 0, x: 0, y: 1)
            .padding(.horizontal, 12).padding(.vertical, 6)
            .background(selected ? StudioTheme.accentSoft : .clear, in: Capsule())
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(t.title)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("mode-" + t.rawValue)
        .accessibilityShowsLargeContentViewer()
        .accessibilitySortPriority(20)
    }
}

/// The status pill floating at the top of the picture. Its id is given, so the Try badge and the session status never share one.
struct CameraPill: View {
    enum Tone { case accent, muted, info, live }
    let text: String
    let tone: Tone
    let id: String
    @Environment(\.accessibilityReduceTransparency) private var solid
    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(dot).frame(width: 8, height: 8)
            Text(text).font(StudioTheme.pill).monospacedDigit().lineLimit(1).minimumScaleFactor(0.8)
        }
        .foregroundStyle(tone == .live ? StudioTheme.liveText : StudioTheme.text)
        .padding(.horizontal, 12).frame(minHeight: 30)
        .background {
            ZStack {
                if solid { Capsule().fill(StudioTheme.surface) } else { Capsule().fill(.ultraThinMaterial) }
                if tone == .live { Capsule().fill(StudioTheme.liveSoft) }
            }
        }
        .overlay(Capsule().strokeBorder(tone == .live ? StudioTheme.liveText.opacity(0.5) : StudioTheme.glassLine, lineWidth: 1))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(text)
        .accessibilityAddTraits(.isStaticText)
        .accessibilityIdentifier(id)
        .accessibilitySortPriority(100)
    }
    var dot: Color {
        switch tone {
        case .accent: return StudioTheme.accent
        case .muted: return StudioTheme.muted
        case .info: return StudioTheme.info
        case .live: return StudioTheme.liveText
        }
    }
}

/// The floating panel in the free area: never scrolls, never covers a control.
struct CameraPanel<Content: View>: View {
    var maxWidth: CGFloat = 420
    @ViewBuilder let content: Content
    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) { content }
            .padding(StudioTheme.s2)
            .frame(maxWidth: maxWidth, alignment: .leading)
            .background(StudioTheme.surface.opacity(0.92), in: RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
            .shadow(color: StudioTheme.shadow, radius: 18, y: 8)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("camera-panel")
            .accessibilitySortPriority(90)
    }
}

/// A one- to three-line note on glass at the foot of the free area.
struct HintChip: View {
    let text: String
    var id = "camera-hint"
    @Environment(\.accessibilityReduceTransparency) private var solid
    var body: some View {
        Text(text).font(StudioTheme.helper).foregroundStyle(StudioTheme.text).multilineTextAlignment(.center)
            .lineLimit(3).fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 14).padding(.vertical, 8)
            .background {
                if solid { RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous).fill(StudioTheme.surface) }
                else { RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous).fill(.ultraThinMaterial) }
            }
            .overlay(RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous).strokeBorder(StudioTheme.glassLine, lineWidth: 1))
            .frame(maxWidth: 420)
            .accessibilityIdentifier(id)
    }
}

/// The dark layer over the whole window while the screen is dimmed during a stream. One tap wakes it.
struct CameraDimLayer: View {
    @ObservedObject var camera: CameraModel
    var body: some View {
        if camera.dim {
            Color.black
                .overlay(Text("Streaming. Tap to wake.").font(StudioTheme.body).foregroundStyle(.white.opacity(0.4)))
                .contentShape(Rectangle())
                .onTapGesture { camera.dim = false }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Wake the screen")
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { camera.dim = false }
                .accessibilityIdentifier("dim-overlay")
                .ignoresSafeArea()   // last, so the tap and its accessibility frame cover the whole window, not only the safe area
                .persistentSystemOverlays(.hidden)
                .statusBarHidden()
        }
    }
}
