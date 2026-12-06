import SwiftUI
import ImageIO

/// What a key does in the presenter (a clicker sends these same keys).
public enum PresenterAction: Equatable { case next, previous, first, last, blank, stop }

public enum PresenterKeys {
    /// The action for a key press, or nil when the key means nothing here.
    public static func action(for key: KeyEquivalent) -> PresenterAction? {
        switch key {
        case .rightArrow, .downArrow, .space, .return, .pageDown: return .next
        case .leftArrow, .upArrow, .pageUp, .delete, .deleteForward: return .previous
        case .home: return .first
        case .end: return .last
        case .escape: return .stop
        default:
            switch key.character {
            case "b", "B", ".": return .blank
            case "n", "N", "j", "J": return .next
            case "p", "P", "k", "K": return .previous
            default: return nil
            }
        }
    }
}

/// "mm:ss" (or "h:mm:ss" past an hour).
public func presenterClock(_ seconds: Int) -> String {
    let s = max(seconds, 0)
    return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, (s % 3600) / 60, s % 60) : String(format: "%02d:%02d", s / 60, s % 60)
}

/// Decoded slide pictures, kept so moving between slides does not decode again.
@MainActor
final class SlideImages: ObservableObject {
    private var cache: [Int: CGImage] = [:]
    private var sourceID: ObjectIdentifier?

    func image(_ index: Int, from source: SlideSource?) -> CGImage? {
        guard let source else { return nil }
        if sourceID != ObjectIdentifier(source) { cache.removeAll(); sourceID = ObjectIdentifier(source) }
        if let hit = cache[index] { return hit }
        guard let data = source.frame(at: index)?.image, !data.isEmpty,
              let src = CGImageSourceCreateWithData(data as CFData, nil), let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else { return nil }
        if cache.count > 80 { cache.removeAll() }
        cache[index] = img
        return img
    }
}

/// A slide as a picture; a slide with no picture (a sample deck) shows its title.
struct SlidePicture: View {
    var image: CGImage?
    var title: String
    var body: some View {
        ZStack {
            Color.black
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFit() }
            else { Text(title).font(.title3.weight(.semibold)).foregroundStyle(.white.opacity(0.85)).padding() }
        }
        .aspectRatio(16.0 / 9.0, contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }
}

/// Every slide as a thumbnail: tap to go to it. A scrolling strip (while presenting, or on a slides page) or a grid (before presenting).
public struct DeckThumbnails: View {
    public enum Style { case strip, grid }
    @ObservedObject var model: PresentationModel
    var style: Style
    @StateObject private var images = SlideImages()

    public init(model: PresentationModel, style: Style = .strip) { self.model = model; self.style = style }

    public var body: some View {
        switch style {
        case .strip:
            ScrollViewReader { proxy in
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(spacing: 8) { ForEach(0..<model.count, id: \.self) { i in thumb(i, caption: false).frame(width: 110).id(i) } }.padding(.vertical, 4)
                }
                .onChange(of: model.index) { _, i in withAnimation { proxy.scrollTo(i, anchor: .center) } }
                .frame(height: 78)
            }.accessibilityIdentifier("presenter-thumbs")
        case .grid:
            ScrollView {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 10)], spacing: 10) { ForEach(0..<model.count, id: \.self) { i in thumb(i, caption: true) } }
            }.accessibilityIdentifier("presenter-grid")
        }
    }

    private func thumb(_ i: Int, caption: Bool) -> some View {
        Button { model.go(to: i) } label: {
            VStack(spacing: 4) {
                SlidePicture(image: images.image(i, from: model.source), title: model.source?.stage(at: i).title ?? "")
                    .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(model.index == i ? SE.accent : SE.line, lineWidth: model.index == i ? 3 : 1))
                if caption { Text("\(i + 1)").font(.caption).foregroundStyle(SE.muted) }
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(trf("Slide %lld", i + 1)).accessibilityAddTraits(model.index == i ? .isSelected : [])
        .accessibilityIdentifier("presenter-thumb-\(i)")
    }
}

/// The presenter's screen: this slide big, the next one, the notes, the time, thumbnails to jump with, and the controls.
/// Keys work as in any slide program (arrows, space, Page Up/Down, Home/End, B to blank, Esc to stop), so a clicker works.
/// Before presenting it shows every slide as a thumbnail with a Present button.
public struct PresenterView: View {
    @ObservedObject var model: PresentationModel
    @StateObject private var images = SlideImages()
    @FocusState private var focused: Bool
    @State private var startedAt: Date?

    public init(model: PresentationModel) { self.model = model }

    public var body: some View {
        VStack(spacing: 12) {
            if model.presenting { live } else { overview }
        }
        .padding(16)
        .focusable().focused($focused).focusEffectDisabled()
        .onAppear { focused = true; if model.presenting && startedAt == nil { startedAt = Date() } }
        .onChange(of: model.presenting) { _, on in startedAt = on ? Date() : nil; focused = true }
        .onKeyPress(phases: .down) { press in handle(press.key) }
    }

    private func handle(_ key: KeyEquivalent) -> KeyPress.Result {
        guard let action = PresenterKeys.action(for: key) else { return .ignored }
        switch action {
        case .next: model.next()
        case .previous: model.previous()
        case .first: model.go(to: 0)
        case .last: model.go(to: max(model.count - 1, 0))
        case .blank: if model.presenting { model.toggleBlank() }
        case .stop: if model.presenting { model.stop() }
        }
        return .handled
    }

    private func picture(_ i: Int) -> some View {
        SlidePicture(image: images.image(i, from: model.source), title: model.source?.stage(at: i).title ?? "")
    }

    // MARK: before presenting

    private var overview: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(model.hasSlides ? trf("%lld slides", model.count) : tr("No slides")).font(.headline)
                Spacer()
                Button("Present") { model.go(to: model.index); model.start() }
                    .buttonStyle(SEPrimaryButtonStyle()).fixedSize().disabled(!model.hasSlides).accessibilityIdentifier("presenter-start")
            }
            DeckThumbnails(model: model, style: .grid)
        }
    }

    // MARK: presenting

    private var live: some View {
        VStack(spacing: 12) {
            // Side by side whenever there is room (a window or an iPad); one under another on a phone.
            GeometryReader { geo in
                if geo.size.width >= 640 {
                    HStack(alignment: .top, spacing: 14) { current.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top); side.frame(width: min(max(geo.size.width * 0.27, 240), 380)) }
                } else {
                    VStack(spacing: 12) { current; side }
                }
            }
            controls
            DeckThumbnails(model: model, style: .strip)
        }
    }

    private var current: some View {
        ZStack {
            picture(model.index)
            if model.blanked { Color.black.overlay(Text("Blank").foregroundStyle(.white.opacity(0.7))) }
        }
        .overlay(alignment: .topLeading) {
            Text(model.stage.progress).font(.caption.weight(.semibold)).padding(.horizontal, 8).padding(.vertical, 3)
                .background(.black.opacity(0.6), in: Capsule()).foregroundStyle(.white).padding(8)
                .accessibilityIdentifier("presenter-progress")
        }
        .accessibilityElement(children: .combine).accessibilityLabel(model.stage.title).accessibilityIdentifier("presenter-current")
    }

    private var side: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Next").font(.caption).foregroundStyle(SE.muted)
            if model.index + 1 < model.count { picture(model.index + 1).accessibilityIdentifier("presenter-next") }
            else { Text("Last slide").font(.footnote).foregroundStyle(SE.muted).frame(maxWidth: .infinity, minHeight: 60).accessibilityIdentifier("presenter-next") }
            Text("Notes").font(.caption).foregroundStyle(SE.muted)
            ScrollView {
                Text(model.stage.notes.isEmpty ? tr("No notes for this slide.") : model.stage.notes).font(.callout)
                    .foregroundStyle(model.stage.notes.isEmpty ? SE.muted : .primary).frame(maxWidth: .infinity, alignment: .leading)
            }.frame(minHeight: 70, maxHeight: 180).accessibilityIdentifier("presenter-notes")
        }
    }

    private var controls: some View {
        HStack(spacing: 10) {
            Button { model.previous() } label: { Label("Previous", systemImage: "chevron.left") }
                .buttonStyle(SESecondaryButtonStyle()).fixedSize().disabled(model.index == 0).accessibilityIdentifier("presenter-prev")
            Button { model.next() } label: { Label("Next", systemImage: "chevron.right") }
                .buttonStyle(SESecondaryButtonStyle()).fixedSize().disabled(model.index + 1 >= model.count).accessibilityIdentifier("presenter-forward")
            Button(model.blanked ? tr("Show") : tr("Blank")) { model.toggleBlank() }
                .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("presenter-blank")
            Spacer()
            TimelineView(.periodic(from: .now, by: 1)) { ctx in
                Text(presenterClock(Int(ctx.date.timeIntervalSince(startedAt ?? ctx.date)))).font(.title3.monospacedDigit())
                    .accessibilityLabel(tr("Time presenting")).accessibilityIdentifier("presenter-elapsed")
            }
            Button("Stop") { model.stop() }.buttonStyle(SEPrimaryButtonStyle()).fixedSize().accessibilityIdentifier("presenter-stop")
        }
    }
}
