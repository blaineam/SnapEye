import SwiftUI

/// The slides in the Studio: what is on screen and what is next, Back and Next, and Black, without leaving the broadcast.
struct SlidesPanel: View {
    /// `card`: the iPad and the Mac (a card in the panel). `compact`: an upright phone, where the panel rests under the program
    /// picture and must be short (thumbnails side by side, then one row of controls). `landscape`: a phone on its side, in the
    /// narrow panel beside the picture (design/STUDIO-PHONE-PANELS.md 3).
    enum Form { case card, compact, landscape }
    @ObservedObject var model: PresentationModel
    /// Opens a deck (the Mac's file chooser); nil where a host has no way to open one.
    var openDeck: (() -> Void)? = nil
    var form: Form = .card
    /// What the host adds under the controls (the iPhone's AirPlay choice, the deck's name, full screen and the presenter view).
    var accessory: AnyView? = nil
    @StateObject private var images = SlideImages()
    /// The panel's content width, for the thumbnails' size on a phone.
    @State private var width: CGFloat = 0
    /// A slide has been chosen here. With no second screen nothing covers this one (the broadcast stays in view); the deck only starts
    /// presenting when there is a screen for the audience.
    @State private var chosen = false
    private var onScreen: Bool { model.presenting || chosen }
    private func step(_ move: () -> Void) {
        if !onScreen { chosen = true; if !model.externalScreens.isEmpty { model.start() } }
        move()
    }

    var body: some View {
        switch form {
        case .card: card
        case .compact, .landscape: phone
        }
    }

    // MARK: the phone's forms

    private var noDeckText: String { tr("No slides yet. Open a deck, then control it here.") }
    /// The current slide's speaker notes, while a slide is on screen.
    @ViewBuilder private var notes: some View {
        if onScreen, !model.stage.notes.isEmpty {
            Text(model.stage.notes).font(StudioTheme.helper).foregroundStyle(StudioTheme.muted).lineLimit(3)
                .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("studio-slides-notes")
        }
    }
    private var position: some View {
        Text(onScreen ? trf("%lld / %lld", model.index + 1, model.count) : tr("Nothing on screen yet"))
            .font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted).lineLimit(3)
            .accessibilityIdentifier("studio-slides-position")
    }
    private var backButton: some View {
        Button("Back") { let first = !onScreen; step { if first { model.go(to: max(model.count - 1, 0)) } else { model.previous() } } }
            .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-slides-back")
    }
    /// The one primary of this panel, and the widest of its buttons.
    private var nextButton: some View {
        Button("Next") { let first = !onScreen; step { if first { model.go(to: 0) } else { model.next() } } }
            .buttonStyle(StudioButtonStyle(.primary, wide: true)).frame(minWidth: 88).accessibilityIdentifier("studio-slides-next")
    }
    private var blackSwitch: some View {
        Toggle("Black", isOn: Binding(get: { model.blanked }, set: { _ in model.toggleBlank() })).fixedSize()
            .disabled(!model.presenting).accessibilityIdentifier("studio-slides-black")
    }
    /// Black as a button that stays pressed while the screen is black: a switch with its word is too wide for the upright phone's
    /// one row of Stop, Black, Back and Next.
    private var blackButton: some View {
        Toggle("Black", isOn: Binding(get: { model.blanked }, set: { _ in model.toggleBlank() }))
            .toggleStyle(StudioPressedToggleStyle()).fixedSize()
            .disabled(!model.presenting).accessibilityIdentifier("studio-slides-black")
    }
    private var stopButton: some View {
        Button("Stop") { chosen = false; model.stop() }.buttonStyle(StudioButtonStyle(.quiet)).disabled(!onScreen).accessibilityIdentifier("studio-slides-stop")
    }
    /// A slide picture with its chip in the corner, like the stage's pictures.
    private func thumb(_ index: Int, chip: String, tone: Color, width w: CGFloat, dim: Bool) -> some View {
        Group {
            if index < model.count {
                SlidePicture(image: images.image(index, from: model.source), title: model.source?.stage(at: index).title ?? "")
                    .opacity(dim ? StudioTheme.disabledOpacity : 1)
            } else {
                RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1).aspectRatio(16.0 / 9.0, contentMode: .fit)
            }
        }
        .frame(width: w, height: (w * 9 / 16).rounded())
        .overlay(alignment: .topLeading) {
            HStack(spacing: 3) {
                Circle().fill(tone).frame(width: 5, height: 5)
                Text(chip).font(.system(size: 10, weight: .semibold)).foregroundStyle(StudioTheme.text).lineLimit(1)
            }
            .padding(.horizontal, 6).padding(.vertical, 2).studioGlassCapsule().padding(3).accessibilityHidden(true)
        }
        .accessibilityElement(children: .ignore).accessibilityLabel(chip)
    }

    private var phone: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            if !model.hasSlides {
                Text(noDeckText).studioHelper().fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("studio-slides-none")
                if let openDeck { Button("Open slides…") { openDeck() }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-slides-open") }
            } else if form == .landscape {
                // Narrow: thumbnails, then Back and Next, then Stop, Black and the position.
                let w = min(116, max(60, (width - StudioTheme.s1) / 2))
                HStack(alignment: .top, spacing: StudioTheme.s1) {
                    thumb(model.index, chip: tr("On screen"), tone: StudioTheme.liveText, width: w, dim: !onScreen || model.blanked)
                    thumb(model.index + 1, chip: tr("Next"), tone: StudioTheme.ok, width: w, dim: false)
                }
                HStack(spacing: StudioTheme.s1) { backButton; nextButton }
                HStack(spacing: StudioTheme.s1) { stopButton; blackSwitch; Spacer(minLength: 0); position }
            } else {
                // Thumbnails 56 high on phones narrower than 400 pt, 72 otherwise, the position beside them; then Stop, Black,
                // Back and Next on one row (the smallest phone too: the panel rests in about 220 pt there), or Back and Next
                // above Stop and Black where a language does not fit one.
                let h: CGFloat = width > 0 && width < 350 ? 56 : 72
                HStack(alignment: .top, spacing: StudioTheme.s1) {
                    thumb(model.index, chip: tr("On screen"), tone: StudioTheme.liveText, width: (h * 16 / 9).rounded(), dim: !onScreen || model.blanked)
                    thumb(model.index + 1, chip: tr("Next"), tone: StudioTheme.ok, width: (h * 16 / 9).rounded(), dim: false)
                    position.frame(maxWidth: .infinity, alignment: .leading)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: StudioTheme.s0) { stopButton; blackButton; Spacer(minLength: 0); backButton; nextButton }
                    VStack(spacing: StudioTheme.s1) {
                        HStack(spacing: StudioTheme.s1) { backButton; nextButton }
                        HStack(spacing: StudioTheme.s1) { stopButton; blackButton; Spacer(minLength: 0) }
                    }
                }
            }
            if model.hasSlides { notes }
            if model.hasSlides, let openDeck { Button("Open slides…") { openDeck() }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-slides-open") }
            if let accessory { accessory }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-slides")
    }

    // MARK: the card (iPad, Mac)

    private var card: some View {
        // The panel's header already says "Slides": the card carries no second title.
        StudioCard {
            if !model.hasSlides {
                Text(noDeckText).studioHelper().accessibilityIdentifier("studio-slides-none")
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
                notes
                Toggle("Black", isOn: Binding(get: { model.blanked }, set: { _ in model.toggleBlank() })).disabled(!model.presenting).accessibilityIdentifier("studio-slides-black")
                HStack(spacing: StudioTheme.s1) {
                    Button("Stop") { chosen = false; model.stop() }.buttonStyle(StudioButtonStyle(.quiet)).disabled(!onScreen).accessibilityIdentifier("studio-slides-stop")
                    Spacer(minLength: 0)
                    if let openDeck { Button("Open slides…") { openDeck() }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-slides-open") }
                }
            }
            if let accessory { accessory }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-slides")
    }
}

/// A switch drawn as a Studio button that stays selected while it is on (Black on the upright phone). VoiceOver hears a toggle,
/// selected while on.
struct StudioPressedToggleStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: { configuration.label }
            .buttonStyle(StudioButtonStyle(.secondary, selected: configuration.isOn))
            .accessibilityAddTraits(configuration.isOn ? [.isToggle, .isSelected] : .isToggle)
    }
}
