import SwiftUI

/// How the Plans button is drawn, decided by the same grant the paywall reads: a bright gem while no plan is held, and a small
/// quiet outline of it in the same place once one is (it then leads to managing the plan).
enum StudioPlansLook: Equatable {
    case offer, held

    init(grant: StudioGrant) { self = grant.isPaid ? .held : .offer }

    /// Only an app that sells through the App Store has the button. The download Mac build keeps its "Free preview" mark, and a view
    /// of another computer's Studio has neither.
    @MainActor static func isShown(for store: (any StudioPlanProviding)?) -> Bool { store?.showcase != nil }

    var hint: String { self == .held ? tr("Shows your plan and lets you manage it.") : tr("Shows what the optional paid plans include.") }
}

/// When the gem wiggles: now and then until something is bought, and never while a show is under way.
enum StudioPlansWiggle {
    static let first: Duration = .seconds(4)
    /// From one wiggle to the next.
    static let pause: Duration = .seconds(40)
    /// The turns of one wiggle in degrees, each taking `step`; it ends upright.
    static let turns: [Double] = [-14, 12, -9, 6, -3, 0]
    static let step: Duration = .milliseconds(110)

    /// `onAir`: live or recording, or about to be.
    static func runs(look: StudioPlansLook, reduceMotion: Bool, onAir: Bool) -> Bool { look == .offer && !reduceMotion && !onAir }

    /// How long to wait, given how long ago the last wiggle was (nil: none since the launch). Coming back to the Studio, or off air,
    /// never brings the next one sooner than the pause.
    static func wait(sinceLast: Duration?) -> Duration {
        guard let sinceLast else { return first }
        return max(first, pause - sinceLast)
    }

    /// The last wiggle of this launch, wherever the button was on screen.
    @MainActor static var last: ContinuousClock.Instant?
}

/// The way to the plans from the Studio's top bar (on a phone on its side, from the corner of the picture): one press opens the
/// plan sheet with nothing singled out. It is a gem with no word; VoiceOver reads "Plans". It draws again when the store's grant
/// changes, so it goes quiet the moment a plan is bought.
struct StudioPlansButton<Store: StudioPlanProviding>: View {
    @ObservedObject var store: Store
    let onAir: Bool
    let open: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var angle: Double = 0

    var body: some View {
        let look = StudioPlansLook(grant: store.grant)
        let wiggles = StudioPlansWiggle.runs(look: look, reduceMotion: reduceMotion, onAir: onAir)
        Button(action: open) { StudioGemMark(look: look, angle: angle) }
            .buttonStyle(StudioPlansButtonStyle(look: look))
            .help(look.hint).accessibilityLabel(tr("Plans")).accessibilityHint(look.hint)
            .accessibilityIdentifier("StudioPlansButton")
            // Ends when the button leaves the screen, and starts over when the answer changes.
            .task(id: wiggles) { if wiggles { await wiggleNowAndThen() } }
    }

    private func wiggleNowAndThen() async {
        while !Task.isCancelled {
            let wait = StudioPlansWiggle.wait(sinceLast: StudioPlansWiggle.last.map { ContinuousClock.now - $0 })
            do { try await Task.sleep(for: wait) } catch { return }
            StudioPlansWiggle.last = ContinuousClock.now
            for turn in StudioPlansWiggle.turns {
                withAnimation(.easeInOut(duration: 0.11)) { angle = turn }
                do { try await Task.sleep(for: StudioPlansWiggle.step) } catch { angle = 0; return }
            }
        }
    }
}

/// `StudioPlansButton` for whichever plan source the app injected.
@MainActor func studioPlansButton<P: StudioPlanProviding>(_ store: P, onAir: Bool, open: @escaping () -> Void) -> AnyView {
    AnyView(StudioPlansButton(store: store, onAir: onAir, open: open))
}

/// The gem's drawing on a grid of 48 by 48.
enum StudioGem {
    struct Facet: Sendable {
        let points: [CGPoint]
        /// How strong its white is: that alone gives the gem its cut.
        let opacity: Double
    }

    static let grid: CGFloat = 48
    static let outline: [CGPoint] = [p(14, 15), p(34, 15), p(42, 23), p(24, 41), p(6, 23)]
    static let facets: [Facet] = [
        Facet(points: [p(14, 15), p(6, 23), p(18, 23)], opacity: 0.8),
        Facet(points: [p(14, 15), p(24, 15), p(18, 23)], opacity: 0.6),
        Facet(points: [p(24, 15), p(30, 23), p(18, 23)], opacity: 1),
        Facet(points: [p(24, 15), p(34, 15), p(30, 23)], opacity: 0.7),
        Facet(points: [p(34, 15), p(42, 23), p(30, 23)], opacity: 0.5),
        Facet(points: [p(6, 23), p(18, 23), p(24, 41)], opacity: 0.65),
        Facet(points: [p(18, 23), p(30, 23), p(24, 41)], opacity: 0.92),
        Facet(points: [p(30, 23), p(42, 23), p(24, 41)], opacity: 0.45),
    ]
    /// The edges between the facets, for the outline drawing: across the middle, then the top, then down to the point.
    static let edges: [[CGPoint]] = [
        [p(6, 23), p(42, 23)],
        [p(14, 15), p(18, 23), p(24, 15), p(30, 23), p(34, 15)],
        [p(18, 23), p(24, 41), p(30, 23)],
    ]
    static let sparkleCenter: CGPoint = p(39, 11)
    /// From the middle of the sparkle to a tip.
    static let sparkleReach: CGFloat = 6

    private static func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }

    /// Lines through `points`, scaled from the grid to `rect`.
    static func path(_ points: [CGPoint], closed: Bool, in rect: CGRect) -> Path {
        var path = Path()
        path.addLines(points)
        if closed { path.closeSubpath() }
        return path.applying(toRect(rect))
    }
    /// Four points with hollow sides.
    static func sparkle(in rect: CGRect) -> Path {
        let c = sparkleCenter, r = sparkleReach
        var path = Path()
        path.move(to: p(c.x, c.y - r))
        path.addQuadCurve(to: p(c.x + r, c.y), control: c)
        path.addQuadCurve(to: p(c.x, c.y + r), control: c)
        path.addQuadCurve(to: p(c.x - r, c.y), control: c)
        path.addQuadCurve(to: p(c.x, c.y - r), control: c)
        path.closeSubpath()
        return path.applying(toRect(rect))
    }
    private static func toRect(_ rect: CGRect) -> CGAffineTransform {
        CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / grid, y: rect.height / grid)
    }
}

private struct StudioGemFacet: Shape {
    let points: [CGPoint]
    func path(in rect: CGRect) -> Path { StudioGem.path(points, closed: true, in: rect) }
}

private struct StudioGemSparkle: Shape {
    func path(in rect: CGRect) -> Path { StudioGem.sparkle(in: rect) }
}

/// The outline and the edges between the facets, to be stroked.
private struct StudioGemLines: Shape {
    func path(in rect: CGRect) -> Path {
        var path = StudioGem.path(StudioGem.outline, closed: true, in: rect)
        for edge in StudioGem.edges { path.addPath(StudioGem.path(edge, closed: false, in: rect)) }
        return path
    }
}

/// On offer: a white cut gem with a sparkle, on a tile made of what the bar's other controls are made of: the secondary button's
/// surface and edge with the Studio's soft accent over it (the edge stays the plain line, so it never looks like a selected button).
/// Held: the same gem as a small grey outline, with no tile, fill or sparkle. The Studio is dark in either system appearance, and so
/// are these colours.
struct StudioGemMark: View {
    let look: StudioPlansLook
    /// The gem's turn in degrees; the tile holds still.
    var angle: Double = 0

    static let tile: CGFloat = 32

    var body: some View {
        Group {
            if look == .offer {
                let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
                ZStack {
                    shape.fill(StudioTheme.surface2)
                    shape.fill(StudioTheme.accentSoft)
                    shape.strokeBorder(StudioTheme.line, lineWidth: 1)
                    ZStack {
                        ForEach(StudioGem.facets.indices, id: \.self) { i in
                            StudioGemFacet(points: StudioGem.facets[i].points).fill(Color.white.opacity(StudioGem.facets[i].opacity))
                        }
                        StudioGemSparkle().fill(Color.white)
                    }
                    .rotationEffect(.degrees(angle))
                }
                .frame(width: Self.tile, height: Self.tile)
            } else {
                StudioGemLines()
                    .stroke(StudioTheme.muted, style: StrokeStyle(lineWidth: 1, lineCap: .round, lineJoin: .round))
                    .frame(width: 26, height: 26)
            }
        }
        .accessibilityHidden(true)
    }
}

/// The room around the gem that takes a press: 44 for a finger, 32 for the pointer, like every icon button of the Studio.
struct StudioPlansButtonStyle: ButtonStyle {
    let look: StudioPlansLook

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(look == .offer && configuration.isPressed ? 0.8 : 1)
            .frame(width: StudioTheme.iconButton, height: StudioTheme.iconButton)
            .background(look == .held && configuration.isPressed ? StudioTheme.surface2 : Color.clear,
                        in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
            .contentShape(Rectangle())
    }
}
