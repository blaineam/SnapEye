import SwiftUI

// How a camera that is switched on but gives no picture says so: under its switch, on its scene's tile, and over the big
// picture when its scene is on air or next. A picture that stopped never poses as live.

extension CameraHold {
    var symbol: String {
        switch self {
        case .notTogether, .tooMuch: return "hourglass"
        case .failed, .noPicture, .unavailable, .noAccess: return "exclamationmark.triangle.fill"
        default: return "pause.circle.fill"
        }
    }
    /// Stopped is the live red the Studio uses for failures; paused and waiting are the accent (they come back by themselves).
    var tone: Color {
        switch self {
        case .failed, .noPicture, .unavailable, .noAccess: return StudioTheme.liveText
        default: return StudioTheme.accent2
        }
    }
}

/// The sentence under a camera's switch.
struct CameraHoldNote: View {
    let hold: CameraHold
    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: StudioTheme.s1) {
            Image(systemName: hold.symbol).foregroundStyle(hold.tone).accessibilityHidden(true)
            Text(hold.words).font(StudioTheme.helper).foregroundStyle(StudioTheme.text).fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }
}

/// Over a scene tile's small picture: dimmed, with one word.
struct CameraHoldTileBadge: View {
    let hold: CameraHold
    var body: some View {
        ZStack {
            StudioTheme.scrim
            VStack(spacing: 2) {
                Image(systemName: hold.symbol).font(.system(size: 13, weight: .semibold)).foregroundStyle(hold.tone)
                Text(hold.badge).font(.system(size: 9, weight: .bold)).foregroundStyle(StudioTheme.text).lineLimit(1).minimumScaleFactor(0.7)
            }
        }
        .accessibilityHidden(true)      // the tile's own value carries the words
    }
}

/// Over the program or next picture while its scene is a camera that is not giving pictures.
struct CameraHoldBanner: View {
    let name: String
    let hold: CameraHold
    var body: some View {
        HStack(alignment: .top, spacing: StudioTheme.s1) {
            Image(systemName: hold.symbol).foregroundStyle(hold.tone).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(StudioTheme.button).foregroundStyle(StudioTheme.text)
                Text(hold.words).font(StudioTheme.helper).foregroundStyle(StudioTheme.text).fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, StudioTheme.s15).padding(.vertical, StudioTheme.s1)
        .background(StudioTheme.surface.opacity(0.92), in: RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
        .frame(maxWidth: 420).padding(StudioTheme.s2)
        .accessibilityElement(children: .combine)
    }
}

extension StudioView {
    /// The switched-on camera behind a scene that is not giving pictures right now.
    func heldCamera(scene id: String?) -> StudioCamera? {
        guard let id else { return nil }
        return cameras.first { $0.on && $0.hold != nil && $0.sourceID == id }
    }
}
