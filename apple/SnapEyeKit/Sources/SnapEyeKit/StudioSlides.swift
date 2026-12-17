import SwiftUI

/// The slides in the Studio: what is on screen and what is next, Back and Next, and Black, without leaving the broadcast.
struct SlidesPanel: View {
    @ObservedObject var model: PresentationModel
    /// Opens a deck (the Mac's file chooser); nil where decks are opened on the app's Slides page.
    var openDeck: (() -> Void)? = nil
    @StateObject private var images = SlideImages()
    /// A slide has been chosen here. With no second screen nothing covers this one (the broadcast stays in view); the deck only starts
    /// presenting when there is a screen for the audience.
    @State private var chosen = false
    private var onScreen: Bool { model.presenting || chosen }
    private func step(_ move: () -> Void) {
        if !onScreen { chosen = true; if !model.externalScreens.isEmpty { model.start() } }
        move()
    }

    var body: some View {
        // The panel's header already says "Slides": the card carries no second title.
        StudioCard {
            if !model.hasSlides {
                Text(tr(openDeck == nil ? "No slides yet. Open a deck on the Slides page, then control it here." : "No slides yet. Open a deck, then control it here.")).studioHelper().accessibilityIdentifier("studio-slides-none")
                if let openDeck { Button("Open slides…") { openDeck() }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-slides-open") }
            } else {
                Text(onScreen ? trf("%lld / %lld", model.index + 1, model.count) : tr("Nothing on screen yet"))
                    .font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted).accessibilityIdentifier("studio-slides-position")
                HStack(alignment: .top, spacing: StudioTheme.s1) {
                    VStack(alignment: .leading, spacing: StudioTheme.s0) {
                        Text("On screen").studioHelper()
                        SlidePicture(image: images.image(model.index, from: model.source), title: model.source?.stage(at: model.index).title ?? "")
                            .opacity(onScreen && !model.blanked ? 1 : StudioTheme.disabledOpacity)
                    }
                    VStack(alignment: .leading, spacing: StudioTheme.s0) {
                        Text("Next").studioHelper()
                        if model.index + 1 < model.count {
                            SlidePicture(image: images.image(model.index + 1, from: model.source), title: model.source?.stage(at: model.index + 1).title ?? "")
                        } else {
                            Color.clear.aspectRatio(16.0 / 9.0, contentMode: .fit)
                        }
                    }
                }
                HStack(spacing: StudioTheme.s1) {
                    Button("Back") { let first = !onScreen; step { if first { model.go(to: max(model.count - 1, 0)) } else { model.previous() } } }
                        .buttonStyle(StudioButtonStyle(.secondary, wide: true)).accessibilityIdentifier("studio-slides-back")
                    // The one primary of this panel.
                    Button("Next") { let first = !onScreen; step { if first { model.go(to: 0) } else { model.next() } } }
                        .buttonStyle(StudioButtonStyle(.primary, wide: true)).accessibilityIdentifier("studio-slides-next")
                }
                Toggle("Black", isOn: Binding(get: { model.blanked }, set: { _ in model.toggleBlank() })).disabled(!model.presenting).accessibilityIdentifier("studio-slides-black")
                HStack(spacing: StudioTheme.s1) {
                    Button("Stop") { chosen = false; model.stop() }.buttonStyle(StudioButtonStyle(.quiet)).disabled(!onScreen).accessibilityIdentifier("studio-slides-stop")
                    Spacer(minLength: 0)
                    if let openDeck { Button("Open slides…") { openDeck() }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-slides-open") }
                }
            }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-slides")
    }
}
