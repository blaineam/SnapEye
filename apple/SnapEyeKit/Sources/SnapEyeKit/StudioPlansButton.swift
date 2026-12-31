import SwiftUI

/// How the Plans button is drawn, decided by the same grant the paywall reads: an accent pill while no plan is held, and a small
/// quiet symbol in the same place once one is (it then leads to managing the plan).
enum StudioPlansLook: Equatable {
    case offer, held

    init(grant: StudioGrant) { self = grant.isPaid ? .held : .offer }

    /// Only an app that sells through the App Store has the button. The download Mac build keeps its "Free preview" mark, and a view
    /// of another computer's Studio has neither.
    @MainActor static func isShown(for store: (any StudioPlanProviding)?) -> Bool { store?.showcase != nil }

    /// The word "Plans" beside the symbol: never once a plan is held, and not where the bar has no room for it.
    func showsTitle(iconOnly: Bool) -> Bool { self == .offer && !iconOnly }

    /// One soft pulse per launch, only while there is something to offer, and none with Reduce Motion.
    func pulses(reduceMotion: Bool, alreadyPulsed: Bool) -> Bool { self == .offer && !reduceMotion && !alreadyPulsed }

    var hint: String { self == .held ? tr("Shows your plan and lets you manage it.") : tr("Shows what the optional paid plans include.") }
}

/// Whether the pulse of this launch has been spent, wherever the button was on screen first.
@MainActor private enum StudioPlansPulse { static var done = false }

/// The way to the plans from the Studio's top bar (on a phone on its side, from the corner of the picture): one press opens the
/// plan sheet with nothing singled out. It draws again when the store's grant changes, so it goes quiet the moment a plan is bought.
struct StudioPlansButton<Store: StudioPlanProviding>: View {
    @ObservedObject var store: Store
    let iconOnly: Bool
    /// The height that takes a press; the pill itself is always 32.
    let height: CGFloat
    let open: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var raised = false

    private var look: StudioPlansLook { StudioPlansLook(grant: store.grant) }

    var body: some View {
        let look = self.look
        let titled = look.showsTitle(iconOnly: iconOnly)
        Button(action: open) {
            HStack(spacing: StudioTheme.s0) {
                Image(systemName: "sparkles")
                if titled { Text(tr("Plans")) }
            }
        }
        .buttonStyle(StudioPlansButtonStyle(look: look, titled: titled, height: height))
        .scaleEffect(raised ? 1.1 : 1)
        .help(look.hint).accessibilityLabel(tr("Plans")).accessibilityHint(look.hint)
        .accessibilityIdentifier("StudioPlansButton")
        .task { await pulseOnce() }
    }

    /// Waits a moment first, so a plan the App Store is about to prove is never greeted with it.
    private func pulseOnce() async {
        guard look.pulses(reduceMotion: reduceMotion, alreadyPulsed: StudioPlansPulse.done) else { return }
        do { try await Task.sleep(for: .seconds(1)) } catch { return }
        guard look.pulses(reduceMotion: reduceMotion, alreadyPulsed: StudioPlansPulse.done) else { return }
        StudioPlansPulse.done = true
        withAnimation(.easeInOut(duration: 0.25)) { raised = true }
        try? await Task.sleep(for: .milliseconds(250))
        withAnimation(.easeInOut(duration: 0.3)) { raised = false }
    }
}

/// `StudioPlansButton` for whichever plan source the app injected.
@MainActor func studioPlansButton<P: StudioPlanProviding>(_ store: P, iconOnly: Bool, height: CGFloat, open: @escaping () -> Void) -> AnyView {
    AnyView(StudioPlansButton(store: store, iconOnly: iconOnly, height: height, open: open))
}

/// The paywall's own indigo to teal with a white label while there is something to offer (Go Live stays the one bright teal button);
/// the muted symbol of an icon button, with no fill, once a plan is held.
struct StudioPlansButtonStyle: ButtonStyle {
    let look: StudioPlansLook
    let titled: Bool
    let height: CGFloat

    /// The brand's indigo (5548D9) and teal (0B7F8C), as on the paywall (PaywallContent.swift).
    static let fill = [Color(.sRGB, red: 85 / 255, green: 72 / 255, blue: 217 / 255, opacity: 1),
                       Color(.sRGB, red: 11 / 255, green: 127 / 255, blue: 140 / 255, opacity: 1)]
    private static let pill: CGFloat = 32

    func makeBody(configuration: Configuration) -> some View {
        let offer = look == .offer
        return configuration.label
            .font(StudioTheme.button).lineLimit(1).fixedSize()
            .foregroundStyle(offer ? Color.white : StudioTheme.muted)
            .padding(.horizontal, titled ? StudioTheme.s15 : 0)
            .frame(minWidth: Self.pill, minHeight: Self.pill)
            .background {
                if offer {
                    Capsule().fill(LinearGradient(colors: Self.fill, startPoint: .topLeading, endPoint: .bottomTrailing))
                } else if configuration.isPressed {
                    Capsule().fill(StudioTheme.surface2)
                }
            }
            .opacity(offer && configuration.isPressed ? 0.8 : 1)
            .frame(minWidth: height, minHeight: height)
            .contentShape(Rectangle())
    }
}
