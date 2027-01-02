// Small helpers of the paywall's pictures (the shared package names no apps, so these stay in the app).

import SwiftUI
import MillerSuite

/// One picture for a phone-width frame and one for a wide one, so nothing important is cropped on iPad or Mac.
struct PaywallPicture: View {
    let narrow: String, wide: String
    var focus: Alignment = .center
    var from: CGFloat = 520
    var body: some View {
        GeometryReader { g in SuiteFill(Image(g.size.width >= from ? wide : narrow), focus: focus).frame(width: g.size.width, height: g.size.height) }
    }
}

/// The hero for a screen with the thank-you card, where the frame is too short for the whole picture: the drawing (stage and
/// scenes) is made smaller where it has to be and set just above the headline, so none of it is cut off or written over.
struct PaywallFittedHero: View {
    /// The narrow hero picture, and the rows of it the drawing takes.
    private static let size = CGSize(width: 1118, height: 1352)
    private static let top: CGFloat = 256, stage: CGFloat = 760, bottom: CGFloat = 893
    /// How far the headline reaches up into the hero's frame (the shared paywall's overlap), and the room kept above the drawing.
    private static let headline: CGFloat = 88, handle: CGFloat = 20

    var body: some View {
        GeometryReader { g in
            // A wide sheet (iPad) is short: the scene thumbnails go under the headline there, as on everyone's page, so the
            // stage itself is not tiny.
            let short = g.size.width >= 520 && g.size.height < 300
            let bottom = short ? Self.stage : Self.bottom, headline = short ? 64 : Self.headline
            let scale = min(g.size.width / Self.size.width, max(0, g.size.height - headline - Self.handle) / (bottom - Self.top))
            let width = Self.size.width * scale, height = Self.size.height * scale
            let side = (g.size.width - width) / 2
            ZStack(alignment: .topLeading) {
                // The same picture, blurred away, carries its colours to the edges where the sharp one no longer reaches.
                if side > 1 { Image("Paywall-hero").resizable().scaledToFill().frame(width: g.size.width, height: g.size.height).blur(radius: 60, opaque: true) }
                Image("Paywall-hero").resizable()
                    .frame(width: width, height: height)
                    // Its edges go into the blurred copy softly.
                    .mask { LinearGradient(stops: [.init(color: side > 1 ? .clear : .black, location: 0), .init(color: .black, location: 0.08),
                                               .init(color: .black, location: 0.92), .init(color: side > 1 ? .clear : .black, location: 1)],
                                       startPoint: .leading, endPoint: .trailing) }
                    .offset(x: side, y: g.size.height - headline - bottom * scale)
            }
            .frame(width: g.size.width, height: g.size.height, alignment: .topLeading)
            .clipped()
        }
    }
}

/// The icons in a bundle's picture, read from the registry the build puts into the app (apple/scripts/embed-suite-registry.sh), so a
/// picture can only show apps the plan covers. A build without the registry shows SnapEye's own icon alone.
/// `SuiteIconWall` never draws an icon twice, this app's own included (owner rule, Dec 30, 2026).
@MainActor enum PaywallBundles {
    private static let registry: SuiteCatalog.Registry? = Bundle.main.url(forResource: "miller-suite-registry", withExtension: "json")
        .flatMap { try? Data(contentsOf: $0) }.flatMap { try? JSONDecoder().decode(SuiteCatalog.Registry.self, from: $0) }

    static func ids(_ tier: SuiteTier) -> [String] {
        let games = registry?.games ?? [], utilities = registry?.utilities ?? []
        switch tier {
        case .playerWon: return games
        case .suite: return utilities
        case .ultimate:
            // One of each in turn, so both kinds show near the middle.
            return (0..<max(games.count, utilities.count)).flatMap { i in [utilities, games].compactMap { i < $0.count ? $0[i] : nil } }
        }
    }

    static func wall(_ tier: SuiteTier, own: String, colors: [Color]) -> SuiteIconWall {
        // Leaves out an app without a picture instead of showing an empty place.
        func icon(_ id: String) -> SuiteAppIcon? {
            #if canImport(UIKit)
            guard let picture = UIImage(named: "SuiteIcon-\(id)") else { return nil }
            return SuiteAppIcon(id: id, image: Image(uiImage: picture))
            #else
            guard let picture = NSImage(named: "SuiteIcon-\(id)") else { return nil }
            return SuiteAppIcon(id: id, image: Image(nsImage: picture))
            #endif
        }
        return SuiteIconWall(own: icon(own), others: ids(tier).compactMap(icon), colors: colors)
    }
}
