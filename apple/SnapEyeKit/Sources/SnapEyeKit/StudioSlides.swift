import SwiftUI

/// The slides in the Studio: what is on screen and what is next, Back and Next, and Black, without leaving the broadcast.
struct SlidesPanel: View {
    @ObservedObject var model: PresentationModel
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
        SECard {
            Text("Slides").font(.headline)
            if !model.hasSlides {
                Text("No slides yet. Open a deck on the Slides page, then control it here.").font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("studio-slides-none")
            } else {
                Text(onScreen ? trf("%lld / %lld", model.index + 1, model.count) : tr("Nothing on screen yet"))
                    .font(.subheadline.monospacedDigit()).foregroundStyle(SE.muted).accessibilityIdentifier("studio-slides-position")
                HStack(alignment: .top, spacing: SE.s1) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("On screen").font(.caption.weight(.semibold)).foregroundStyle(SE.muted)
                        SlidePicture(image: images.image(model.index, from: model.source), title: model.source?.stage(at: model.index).title ?? "")
                            .opacity(onScreen && !model.blanked ? 1 : 0.45)
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Next").font(.caption.weight(.semibold)).foregroundStyle(SE.muted)
                        if model.index + 1 < model.count {
                            SlidePicture(image: images.image(model.index + 1, from: model.source), title: model.source?.stage(at: model.index + 1).title ?? "")
                        } else {
                            Color.clear.aspectRatio(16.0 / 9.0, contentMode: .fit)
                        }
                    }
                }
                HStack {
                    Button("Back") { let first = !onScreen; step { if first { model.go(to: max(model.count - 1, 0)) } else { model.previous() } } }
                        .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-slides-back")
                    Button("Next") { let first = !onScreen; step { if first { model.go(to: 0) } else { model.next() } } }
                        .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("studio-slides-next")
                }
                HStack {
                    Toggle("Black", isOn: Binding(get: { model.blanked }, set: { _ in model.toggleBlank() })).disabled(!model.presenting).accessibilityIdentifier("studio-slides-black")
                    Button("Stop") { chosen = false; model.stop() }.buttonStyle(SESecondaryButtonStyle()).fixedSize().disabled(!onScreen).accessibilityIdentifier("studio-slides-stop")
                }
            }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-slides")
    }
}
