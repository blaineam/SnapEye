import SwiftUI

// The reader of the Studio guide (design/STUDIO-HELP.md). The content and the search are in StudioHelp.swift.
//
// A manual nobody has to read from top to bottom: a contents page (Start here, the topics with one line each, the worked
// examples, the words Studio uses, what to do when something is wrong), a search over every title and line, and pages cut
// into the same few parts (why it is useful, how to use it, good to know, try this, related topics).
//
// On a narrow screen (iPhone, a slim iPad window) it is a stack: contents, then a page, with Back. Where there is room
// (iPad, Mac) the contents stay on the left and the page is on the right.

/// One line of the live key list: the keys, and what they do, as the engine has them now.
public struct StudioGuideKey: Equatable, Sendable {
    public var chord: String
    public var action: String
    public init(chord: String, action: String) { self.chord = chord; self.action = action }
}

/// The guide while the app runs: the guide as read, the pages open one after another, and the search. It lives outside the
/// sheet, so a sheet drawn again (a panel's sheet redraws several times a second while a show runs) never loses its place
/// or starts reading again, and the reading starts when a help button is pressed, not when the sheet appears.
@MainActor public final class StudioGuideSession: ObservableObject {
    public static let shared = StudioGuideSession()

    @Published public private(set) var loaded: StudioGuideLibrary.Loaded?
    @Published public private(set) var failed = false
    /// The pages opened one after another; the last is the one on screen. Empty: the contents.
    @Published public var trail: [StudioGuidePlace] = [] {
        didSet { if loaded != nil { defaults?.set((trail.last ?? .home).stored, forKey: Self.placeKey) } }
    }
    @Published public var query = ""

    /// Where the person was when the guide was last closed, kept between launches.
    static let placeKey = "studio.guide.place"
    /// Where the place is kept; nil remembers nothing.
    private let defaults: UserDefaults?
    private var asked: StudioGuideRequest = .resume
    private var reading = false

    init(defaults: UserDefaults? = .standard) { self.defaults = defaults }

    /// A guide that is already read, open at `opening`, remembering nothing (tests and pictures).
    public init(preloaded: StudioGuideLibrary.Loaded, opening: StudioGuideRequest) {
        defaults = nil
        loaded = preloaded
        go(to: opening, in: preloaded.guide)
    }

    /// Opens the guide at what a help button asks for: now if it is read, as soon as it is otherwise.
    public func open(_ request: StudioGuideRequest) {
        asked = request
        if let loaded { go(to: request, in: loaded.guide) } else { read() }
    }

    private func go(to request: StudioGuideRequest, in guide: StudioGuide) {
        let remembered = defaults?.string(forKey: Self.placeKey) ?? ""
        let place = request.place(in: guide, remembered: remembered)
        // A help button that names a page shows that page, not an old search over it.
        if request != .resume { query = "" }
        trail = place.kind == .home ? [] : [place]
    }

    /// Starts reading the guide unless it is read or being read; where it opens stays what was last asked.
    public func readIfNeeded() { read() }

    private func read() {
        guard !reading, loaded == nil else { return }
        reading = true; failed = false
        let language = StudioGuideLibrary.appLanguage
        Task { @MainActor in
            let read = await StudioGuideLibrary.loaded(language: language, device: .current)
            reading = false
            guard let read else { failed = true; return }
            loaded = read
            go(to: asked, in: read.guide)
        }
    }
}

/// The text sizes of the guide. On iPhone and iPad they are the system's text styles, so they follow the person's text size.
enum StudioGuideType {
    static var title: Font { StudioTheme.touch ? .title.weight(.bold) : .system(size: 26, weight: .bold) }
    static var heading: Font { StudioTheme.touch ? .title3.weight(.semibold) : .system(size: 18, weight: .semibold) }
    static var strong: Font { StudioTheme.touch ? .headline : .system(size: 15, weight: .semibold) }
    static var body: Font { StudioTheme.touch ? .body : .system(size: 15) }
    static var small: Font { StudioTheme.touch ? .footnote : .system(size: 13) }
    static var mark: Font { StudioTheme.touch ? .caption.weight(.semibold) : .system(size: 11, weight: .semibold) }

    /// A line of the guide with its control names drawn as names: a quiet chip, the name a little stronger than the words
    /// around it. Read aloud, it is the plain sentence.
    static func rich(_ text: String, font: Font = body, color: Color = StudioTheme.text) -> Text {
        var out = AttributedString()
        for piece in StudioGuideText.pieces(text) {
            if piece.name {
                // Narrow spaces that do not break: the chip's own margin, which stays with the name when a line wraps.
                var name = AttributedString("\u{202F}" + piece.text + "\u{202F}")
                name.font = font.weight(.semibold)
                name.foregroundColor = StudioTheme.text
                name.backgroundColor = Color.white.opacity(0.1)
                out += name
            } else {
                out += AttributedString(piece.text)
            }
        }
        return Text(out).font(font).foregroundColor(color)
    }
}

/// The pictures beside the entries of the contents.
enum StudioGuideIcons {
    static func topic(_ id: String) -> String {
        switch id {
        case "start": return "play.circle.fill"
        case "stage": return "rectangle.on.rectangle"
        case "sources": return "video"
        case "phone-camera": return "iphone"
        case "scenes": return StudioPanel.scenes.symbol
        case "titles": return StudioPanel.titles.symbol
        case "slides": return StudioPanel.slides.symbol
        case "audio": return StudioPanel.audio.symbol
        case "effects": return StudioPanel.effects.symbol
        case "media": return StudioPanel.media.symbol
        case "rundown": return StudioPanel.rundown.symbol
        case "recording": return "record.circle"
        case "live": return StudioPanel.destinations.symbol
        case "outputs": return "rectangle.portrait.and.arrow.right"
        case "remote": return "iphone.radiowaves.left.and.right"
        case "projects": return "folder"
        case "keys": return "keyboard"
        case "plans": return "lock.open"
        case "privacy": return "hand.raised"
        default: return "doc.text"
        }
    }
    static func example(_ id: String) -> String {
        switch id {
        case "interview": return "person.2"
        case "product-demo": return "desktopcomputer"
        case "lecture": return "graduationcap"
        case "podcast": return "mic"
        case "conference-talk": return "person.wave.2"
        case "game-stream": return "gamecontroller"
        case "sideline": return "figure.run"
        case "music": return "music.note"
        case "town-hall": return "building.columns"
        case "solo-rundown": return "list.number"
        case "solo-phone": return "iphone"
        default: return "lightbulb"
        }
    }
    static let glossary = "character.book.closed"
    static let troubleshooting = "wrench.and.screwdriver"
}

/// The guide, as the sheet a help button opens.
public struct StudioGuideView: View, Equatable {
    let keys: [StudioGuideKey]
    let preloaded: StudioGuideLibrary.Loaded?
    let opening: StudioGuideRequest?
    let columns: Bool?
    let close: () -> Void

    @ObservedObject private var session: StudioGuideSession
    /// The search field has the keyboard. Opening a page gives it back, so the page is not read behind a keyboard.
    @FocusState private var searching: Bool

    /// `keys` is the engine's key list as it is now. `preloaded`, `opening` and `columns` are for tests and pictures: a guide
    /// that is already read, the page to open, and the layout whatever the width.
    public init(keys: [StudioGuideKey] = [], preloaded: StudioGuideLibrary.Loaded? = nil, opening: StudioGuideRequest? = nil, columns: Bool? = nil, close: @escaping () -> Void) {
        self.keys = keys; self.preloaded = preloaded; self.opening = opening; self.columns = columns; self.close = close
        if let preloaded { session = StudioGuideSession(preloaded: preloaded, opening: opening ?? .place(.home)) } else { session = .shared }
    }

    private var loaded: StudioGuideLibrary.Loaded? { session.loaded }
    private var trail: [StudioGuidePlace] {
        get { session.trail }
        nonmutating set { session.trail = newValue }
    }

    /// The Studio around the sheet redraws several times a second while a show runs. Nothing here depends on that: only a
    /// changed key list is a reason to draw the guide again.
    nonisolated public static func == (a: StudioGuideView, b: StudioGuideView) -> Bool { a.keys == b.keys }

    public var body: some View {
        GeometryReader { geo in
            let wide = columns ?? (geo.size.width >= 640)
            Group {
                if let loaded {
                    if wide { twoColumns(loaded, width: geo.size.width) } else { stack(loaded) }
                } else {
                    // Reading (a moment) or, if the files cannot be read, a sentence: Done closes the sheet either way.
                    VStack(spacing: StudioTheme.s2) {
                        if session.failed {
                            Text(tr("The guide could not be opened.")).font(StudioGuideType.body).foregroundStyle(StudioTheme.muted)
                        } else {
                            ProgressView()
                        }
                        doneButton
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .background(StudioTheme.bg)
        .background(Color.clear.accessibilityElement().accessibilityIdentifier("studio-how"))
        // Shown without a help button having started the reading (a reading that failed is tried again).
        .onAppear { session.readIfNeeded() }
        .studioGuideSheetSize()
    }

    private var doneButton: some View {
        Button(tr("Done"), action: close).buttonStyle(StudioButtonStyle(.secondary)).keyboardShortcut(.cancelAction)
            .accessibilityIdentifier("studio-how-done")
    }

    // MARK: narrow: contents, then a page

    private func stack(_ loaded: StudioGuideLibrary.Loaded) -> some View {
        NavigationStack(path: $session.trail) {
            ScrollView {
                contents(loaded, selected: nil, titled: true) { searching = false; trail.append($0) }
            }
            .scrollDismissesKeyboard(.immediately)
            .background(StudioTheme.bg)
            .navigationTitle(tr("Help"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(tr("Done"), action: close).accessibilityIdentifier("studio-how-done") } }
            .navigationDestination(for: StudioGuidePlace.self) { place in
                StudioGuidePage(loaded: loaded, place: place, keys: keys) { trail.append($0) }
                    #if os(iOS)
                    .navigationBarTitleDisplayMode(.inline)
                    #endif
                    .toolbar { ToolbarItem(placement: .confirmationAction) { Button(tr("Done"), action: close).accessibilityIdentifier("studio-how-done") } }
            }
        }
    }

    // MARK: wide: contents on the left, the page on the right

    private func twoColumns(_ loaded: StudioGuideLibrary.Loaded, width: CGFloat) -> some View {
        let current = trail.last ?? .start
        return VStack(spacing: 0) {
            HStack(spacing: StudioTheme.s1) {
                Image(systemName: "questionmark.circle").foregroundStyle(StudioTheme.muted).accessibilityHidden(true)
                Text(loaded.guide.title).font(StudioTheme.panelTitle).foregroundStyle(StudioTheme.text).lineLimit(1).minimumScaleFactor(0.8)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: StudioTheme.s1)
                doneButton
            }
            .padding(.horizontal, StudioTheme.s2).frame(height: 56)
            Divider().overlay(StudioTheme.line)
            HStack(spacing: 0) {
                ScrollViewReader { proxy in
                    ScrollView {
                        contents(loaded, selected: current.page, titled: false) { searching = false; trail = [$0] }
                    }
                    .scrollDismissesKeyboard(.immediately)
                    // The entry of the page on screen is in view: when the guide opens at a panel's topic, and after a link.
                    .onAppear { DispatchQueue.main.async { proxy.scrollTo(current.page, anchor: .center) } }
                    .onChange(of: current.page) { _, now in proxy.scrollTo(now, anchor: .center) }
                }
                .frame(width: min(340, max(260, width * 0.34)))
                .background(StudioTheme.surface)
                Divider().overlay(StudioTheme.line)
                VStack(alignment: .leading, spacing: 0) {
                    if trail.count > 1 {
                        Button { trail.removeLast() } label: { Label(tr("Back"), systemImage: "chevron.left") }
                            .buttonStyle(StudioButtonStyle(.quiet)).padding(.horizontal, StudioTheme.s2).padding(.top, StudioTheme.s1)
                            .accessibilityIdentifier("studio-guide-back")
                    }
                    StudioGuidePage(loaded: loaded, place: current, keys: keys) { trail.append($0) }
                        .id(current)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }
    }

    // MARK: the contents and the search

    private func contents(_ loaded: StudioGuideLibrary.Loaded, selected: StudioGuidePlace?, titled: Bool, go: @escaping (StudioGuidePlace) -> Void) -> some View {
        let guide = loaded.guide
        let asked = session.query.trimmingCharacters(in: .whitespacesAndNewlines)
        return VStack(alignment: .leading, spacing: StudioTheme.s2) {
            if titled {
                Text(guide.title).font(StudioGuideType.title).foregroundStyle(StudioTheme.text).fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
            }
            searchField(guide)
            if asked.isEmpty {
                VStack(alignment: .leading, spacing: StudioTheme.s0) {
                    StudioGuideRow(icon: StudioGuideIcons.topic("start"), title: guide.start.title, summary: guide.start.summary, paid: nil,
                                   selected: selected == StudioGuidePlace.start, chevron: selected == nil, id: "studio-guide-row-start") { go(.start) }
                        .id(StudioGuidePlace.start)
                        .background(StudioTheme.surface2.opacity(selected == nil ? 1 : 0), in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
                    group(guide.label("topics"))
                    ForEach(guide.topics) { t in
                        let place = StudioGuidePlace(.topic, t.id)
                        StudioGuideRow(icon: StudioGuideIcons.topic(t.id), title: t.title, summary: t.summary, paid: t.paid == true ? guide.label("paid") : nil,
                                       selected: selected == place, chevron: selected == nil, id: "studio-guide-row-topic-" + t.id) { go(place) }
                            .id(place)
                    }
                    group(guide.label("examples"))
                    ForEach(guide.examples) { e in
                        let place = StudioGuidePlace(.example, e.id)
                        StudioGuideRow(icon: StudioGuideIcons.example(e.id), title: e.title, summary: nil, paid: e.paid == true ? guide.label("paid") : nil,
                                       selected: selected == place, chevron: selected == nil, id: "studio-guide-row-example-" + e.id) { go(place) }
                            .id(place)
                    }
                    Divider().overlay(StudioTheme.line).padding(.vertical, StudioTheme.s1)
                    StudioGuideRow(icon: StudioGuideIcons.glossary, title: guide.label("glossary"), summary: nil, paid: nil,
                                   selected: selected?.kind == .glossary, chevron: selected == nil, id: "studio-guide-row-glossary") { go(StudioGuidePlace(.glossary)) }
                        .id(StudioGuidePlace(.glossary))
                    StudioGuideRow(icon: StudioGuideIcons.troubleshooting, title: guide.label("troubleshooting"), summary: nil, paid: nil,
                                   selected: selected?.kind == .troubleshooting, chevron: selected == nil, id: "studio-guide-row-troubleshooting") { go(StudioGuidePlace(.troubleshooting)) }
                        .id(StudioGuidePlace(.troubleshooting))
                }
            } else {
                let hits = loaded.index.search(asked)
                if hits.isEmpty {
                    Text(tr("Nothing found. Try another word.")).font(StudioGuideType.body).foregroundStyle(StudioTheme.muted)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, StudioTheme.s2)
                        .accessibilityIdentifier("studio-guide-no-results")
                } else {
                    VStack(alignment: .leading, spacing: StudioTheme.s0) {
                        ForEach(hits) { hit in
                            Button { go(hit.place) } label: {
                                VStack(alignment: .leading, spacing: 2) {
                                    if !hit.context.isEmpty { Text(hit.context).font(StudioGuideType.mark).foregroundStyle(StudioTheme.accent) }
                                    Text(hit.title).font(StudioGuideType.strong).foregroundStyle(StudioTheme.text).multilineTextAlignment(.leading)
                                    if !hit.snippet.isEmpty {
                                        Text(hit.snippet).font(StudioGuideType.small).foregroundStyle(StudioTheme.muted).multilineTextAlignment(.leading).lineLimit(3)
                                    }
                                }
                                .padding(.vertical, StudioTheme.s1).padding(.horizontal, StudioTheme.s15)
                                .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                            }
                            .buttonStyle(.plain).accessibilityIdentifier("studio-guide-hit-" + String(hit.id))
                        }
                    }
                }
            }
        }
        .padding(StudioTheme.s2)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func group(_ title: String) -> some View {
        Text(title).font(StudioGuideType.mark).foregroundStyle(StudioTheme.muted)
            .padding(.horizontal, StudioTheme.s15).padding(.top, StudioTheme.s2).padding(.bottom, StudioTheme.s0)
            .accessibilityAddTraits(.isHeader)
    }

    private func searchField(_ guide: StudioGuide) -> some View {
        HStack(spacing: StudioTheme.s1) {
            Image(systemName: "magnifyingglass").foregroundStyle(StudioTheme.muted).accessibilityHidden(true)
            TextField(guide.label("search"), text: $session.query)
                .textFieldStyle(.plain).font(StudioGuideType.body).foregroundStyle(StudioTheme.text).autocorrectionDisabled()
                #if os(iOS)
                .textInputAutocapitalization(.never).submitLabel(.search)
                #endif
                .focused($searching)
                .accessibilityIdentifier("studio-guide-search")
            if !session.query.isEmpty {
                Button { session.query = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(StudioTheme.muted) }
                    .buttonStyle(.plain).accessibilityLabel(tr("Clear search")).accessibilityIdentifier("studio-guide-search-clear")
            }
        }
        .padding(.horizontal, StudioTheme.s15).frame(minHeight: StudioTheme.touch ? 44 : StudioTheme.inputHeight)
        .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
    }
}

private extension View {
    /// The guide wants room: a page-sized sheet on iPad, a window-sized one on the Mac. (An iPhone sheet is the screen.)
    @ViewBuilder func studioGuideSheetSize() -> some View {
        #if os(macOS)
        frame(minWidth: 880, idealWidth: 940, minHeight: 600, idealHeight: 680)
        #else
        if #available(iOS 18.0, *) { presentationSizing(.page) } else { self }
        #endif
    }
}

/// One entry of the contents: a picture, a title, and one line that says what it is about.
struct StudioGuideRow: View {
    var icon: String
    var title: String
    var summary: String?
    /// The words of the "needs a Studio plan" mark when the entry is a paid one.
    var paid: String?
    var selected: Bool
    var chevron: Bool
    var id: String
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(alignment: .top, spacing: StudioTheme.s15) {
                Image(systemName: icon).font(.system(size: 17, weight: .medium)).foregroundStyle(StudioTheme.accent)
                    .frame(width: 28, height: 24).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(StudioGuideType.strong).foregroundStyle(selected ? StudioTheme.accent : StudioTheme.text)
                        .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                    if let summary {
                        Text(summary).font(StudioGuideType.small).foregroundStyle(StudioTheme.muted)
                            .multilineTextAlignment(.leading).lineLimit(3).fixedSize(horizontal: false, vertical: true)
                    }
                    if let paid { StudioGuidePaidMark(text: paid, small: true) }
                }
                Spacer(minLength: 0)
                if chevron {
                    Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(StudioTheme.muted)
                        .frame(height: 24).accessibilityHidden(true)
                }
            }
            .padding(.vertical, StudioTheme.s1).padding(.horizontal, StudioTheme.s15)
            .frame(maxWidth: .infinity, minHeight: StudioTheme.touch ? 44 : 32, alignment: .leading)
            .background(selected ? StudioTheme.accentSoft : .clear, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier(id)
    }
}

/// "Needs a Studio plan": the mark on everything that is paid, right where it is described.
struct StudioGuidePaidMark: View {
    var text: String
    var small = false
    var body: some View {
        HStack(spacing: StudioTheme.s0) {
            Image(systemName: "lock.fill").imageScale(.small).accessibilityHidden(true)
            Text(text).fixedSize(horizontal: false, vertical: true)
        }
        .font(StudioGuideType.mark).foregroundStyle(StudioTheme.accent)
        .padding(.horizontal, small ? 0 : StudioTheme.s1).padding(.vertical, small ? 0 : 3)
        .background(small ? Color.clear : StudioTheme.accentSoft, in: Capsule())
        .accessibilityElement(children: .combine).accessibilityIdentifier("studio-guide-paid")
    }
}

/// One page of the guide: Start here, a topic, a worked example, the words, or what to do when something is wrong.
struct StudioGuidePage: View {
    let loaded: StudioGuideLibrary.Loaded
    let place: StudioGuidePlace
    let keys: [StudioGuideKey]
    /// Follows a link to another page.
    let open: (StudioGuidePlace) -> Void

    /// The questions of "When something is wrong" that are open.
    @State private var opened: Set<String> = []
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var guide: StudioGuide { loaded.guide }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: StudioTheme.s3) {
                    page
                    if guide.showsPaid(place) && !guide.hasSupportNote(place) { supportNote }
                }
                .frame(maxWidth: 720, alignment: .leading)
                .padding(.horizontal, StudioTheme.s2).padding(.top, StudioTheme.s2).padding(.bottom, StudioTheme.s3)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollDismissesKeyboard(.immediately)
            .onAppear {
                guard let anchor = place.anchor else { return }
                if place.kind == .troubleshooting { opened.insert(anchor) }
                // After the page has been laid out once, so the part has a place to scroll to. The page opens there: no
                // movement to watch.
                DispatchQueue.main.async { proxy.scrollTo(anchor, anchor: .top) }
            }
        }
        .background(StudioTheme.bg)
    }

    @ViewBuilder private var page: some View {
        switch place.kind {
        case .start, .home: startPage
        case .topic: if let t = guide.topic(place.id) { topicPage(t) }
        case .example: if let e = guide.example(place.id) { examplePage(e) }
        case .glossary: glossaryPage
        case .troubleshooting: troublePage
        }
    }

    // MARK: pages

    private var startPage: some View {
        let s = guide.start
        return Group {
            header(kind: nil, title: s.title, summary: s.summary, paid: false, id: "studio-guide-page-start")
            ForEach(Array(s.sections.enumerated()), id: \.offset) { _, section in
                part(section.title) {
                    if let body = section.body { paragraphs(body) }
                    if let steps = section.steps { self.steps(steps) }
                }
            }
            related(s.related)
        }
    }

    private func topicPage(_ t: StudioGuideTopic) -> some View {
        Group {
            header(kind: guide.label("topics"), title: t.title, summary: t.summary, paid: t.paid == true, id: "studio-guide-page-topic-" + t.id)
            if !t.why.isEmpty { part(guide.label("why")) { paragraphs(t.why) } }
            if !t.how.isEmpty {
                part(guide.label("how")) {
                    ForEach(Array(t.how.enumerated()), id: \.offset) { n, task in
                        card {
                            HStack(alignment: .firstTextBaseline, spacing: StudioTheme.s1) {
                                Text(task.title).font(StudioGuideType.strong).foregroundStyle(StudioTheme.text).fixedSize(horizontal: false, vertical: true)
                                    .accessibilityAddTraits(.isHeader)
                                Spacer(minLength: 0)
                            }
                            if task.paid == true { StudioGuidePaidMark(text: guide.label("paid")) }
                            else if task.paid == false && t.paid == true { freeMark }
                            steps(task.steps)
                            if task.insert == "keys" { keyList }
                        }
                        .id("task-" + String(n))
                    }
                }
            }
            if !t.goodToKnow.isEmpty { part(guide.label("goodToKnow")) { bullets(t.goodToKnow) } }
            if !t.tryThis.isEmpty {
                part(guide.label("tryThis")) {
                    card(accent: true) { if t.tryThis.count > 1 { steps(t.tryThis) } else { paragraphs(t.tryThis) } }
                }
            }
            related(t.related)
        }
    }

    private func examplePage(_ e: StudioGuideExample) -> some View {
        Group {
            header(kind: guide.label("examples"), title: e.title, summary: nil, paid: e.paid == true, id: "studio-guide-page-example-" + e.id)
            StudioGuideType.rich(e.situation).fixedSize(horizontal: false, vertical: true)
            if !e.setup.isEmpty { part(guide.label("setup")) { card { steps(e.setup) } } }
            if !e.show.isEmpty { part(guide.label("show")) { card { steps(e.show) } } }
            if !e.why.isEmpty {
                part(guide.label("whyEach")) {
                    ForEach(Array(e.why.enumerated()), id: \.offset) { _, reason in
                        VStack(alignment: .leading, spacing: StudioTheme.s0) {
                            StudioGuideType.rich(reason.feature, font: StudioGuideType.strong).fixedSize(horizontal: false, vertical: true)
                            StudioGuideType.rich(reason.text, color: StudioTheme.muted).fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            related(e.uses)
        }
    }

    private var glossaryPage: some View {
        Group {
            header(kind: nil, title: guide.label("glossary"), summary: nil, paid: false, id: "studio-guide-page-glossary")
            VStack(alignment: .leading, spacing: StudioTheme.s2) {
                ForEach(Array(guide.glossary.enumerated()), id: \.offset) { n, term in
                    VStack(alignment: .leading, spacing: StudioTheme.s0) {
                        Text(StudioGuideText.plain(term.term)).font(StudioGuideType.strong).foregroundStyle(StudioTheme.text)
                            .fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
                        StudioGuideType.rich(term.text, color: StudioTheme.muted).fixedSize(horizontal: false, vertical: true)
                        if term.insert == "supportNote" { supportNote }
                        if let id = term.topic, let title = guide.title(ofTopic: id) {
                            Button { open(place(forTopic: id)) } label: {
                                HStack(spacing: StudioTheme.s0) {
                                    Text(title).multilineTextAlignment(.leading)
                                    Image(systemName: "chevron.right").imageScale(.small).accessibilityHidden(true)
                                }
                                .font(StudioGuideType.small.weight(.semibold)).foregroundStyle(StudioTheme.accent)
                                .frame(minHeight: StudioTheme.touch ? 36 : 24).contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .id("term-" + String(n))
                }
            }
        }
    }

    private var troublePage: some View {
        Group {
            header(kind: nil, title: guide.label("troubleshooting"), summary: nil, paid: false, id: "studio-guide-page-troubleshooting")
            VStack(alignment: .leading, spacing: StudioTheme.s1) {
                ForEach(guide.troubleshooting) { entry in
                    let isOpen = opened.contains(entry.id)
                    card {
                        Button {
                            if reduceMotion { toggle(entry.id) } else { withAnimation(.easeOut(duration: 0.2)) { toggle(entry.id) } }
                        } label: {
                            HStack(alignment: .top, spacing: StudioTheme.s1) {
                                StudioGuideType.rich(entry.question, font: StudioGuideType.strong)
                                    .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                                Spacer(minLength: StudioTheme.s1)
                                Image(systemName: "chevron.down").font(.system(size: 13, weight: .semibold)).foregroundStyle(StudioTheme.muted)
                                    .rotationEffect(.degrees(isOpen ? 180 : 0)).frame(height: 22).accessibilityHidden(true)
                            }
                            .frame(maxWidth: .infinity, minHeight: StudioTheme.touch ? 28 : 22, alignment: .leading).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(isOpen ? [.isHeader, .isSelected] : .isHeader)
                        .accessibilityIdentifier("studio-guide-trouble-" + entry.id)
                        if isOpen {
                            Text(guide.label("cause")).font(StudioGuideType.mark).foregroundStyle(StudioTheme.accent)
                            StudioGuideType.rich(entry.cause).fixedSize(horizontal: false, vertical: true)
                            Text(guide.label("fix")).font(StudioGuideType.mark).foregroundStyle(StudioTheme.accent)
                            steps(entry.fix)
                            if let id = entry.topic, let title = guide.title(ofTopic: id) { link(id, title: title) }
                        }
                    }
                    .id(entry.id)
                }
            }
        }
    }

    private func toggle(_ id: String) { if opened.contains(id) { opened.remove(id) } else { opened.insert(id) } }

    // MARK: parts

    private func header(kind: String?, title: String, summary: String?, paid: Bool, id: String) -> some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            if let kind { Text(kind).font(StudioGuideType.mark).foregroundStyle(StudioTheme.accent) }
            Text(title).font(StudioGuideType.title).foregroundStyle(StudioTheme.text).fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader).accessibilityIdentifier(id)
            if let summary { Text(summary).font(StudioGuideType.body).foregroundStyle(StudioTheme.muted).fixedSize(horizontal: false, vertical: true) }
            if paid { StudioGuidePaidMark(text: guide.label("paid")) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// A part of a page under its heading.
    private func part<Content: View>(_ title: String, @ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            Text(title).font(StudioGuideType.heading).foregroundStyle(StudioTheme.text).fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func card<Content: View>(accent: Bool = false, @ViewBuilder _ content: () -> Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous)
        return VStack(alignment: .leading, spacing: StudioTheme.s15) { content() }
            .padding(StudioTheme.s2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(StudioTheme.surface, in: shape)
            .overlay(shape.strokeBorder(accent ? StudioTheme.accent.opacity(0.55) : StudioTheme.line, lineWidth: 1))
    }

    private func paragraphs(_ items: [StudioGuideItem]) -> some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in line(item) }
        }
    }

    private struct Numbered { var item: StudioGuideItem; var number: Int? }
    private struct Linked: Identifiable { var id: String; var title: String }

    /// Steps, numbered as this device shows them (a step for another device is not in the list, so it takes no number).
    private func steps(_ items: [StudioGuideItem]) -> some View {
        var numbered: [Numbered] = []
        var count = 0
        for item in items {
            if item.text != nil { count += 1 }
            numbered.append(Numbered(item: item, number: item.text == nil ? nil : count))
        }
        return VStack(alignment: .leading, spacing: StudioTheme.s15) {
            ForEach(Array(numbered.enumerated()), id: \.offset) { _, step in
                if let number = step.number {
                    HStack(alignment: .firstTextBaseline, spacing: StudioTheme.s15) {
                        Text(String(number)).font(StudioGuideType.small.weight(.bold).monospacedDigit()).foregroundStyle(StudioTheme.accent)
                            .frame(minWidth: 22, alignment: .trailing)
                        line(step.item)
                    }
                    .accessibilityElement(children: .combine)
                } else {
                    line(step.item)
                }
            }
        }
    }

    private func bullets(_ items: [StudioGuideItem]) -> some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                if item.text != nil {
                    HStack(alignment: .firstTextBaseline, spacing: StudioTheme.s15) {
                        Text(verbatim: "•").font(StudioGuideType.body.weight(.bold)).foregroundStyle(StudioTheme.accent)
                            .frame(minWidth: 14, alignment: .center).accessibilityHidden(true)
                        line(item)
                    }
                } else {
                    line(item)
                }
            }
        }
    }

    /// One line: its words, the paid mark if it is a paid thing, or what the app puts in.
    @ViewBuilder private func line(_ item: StudioGuideItem) -> some View {
        if let text = item.text {
            VStack(alignment: .leading, spacing: StudioTheme.s0) {
                StudioGuideType.rich(text).fixedSize(horizontal: false, vertical: true)
                if item.paid == true { StudioGuidePaidMark(text: guide.label("paid")) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        } else if item.insert == "supportNote" {
            supportNote
        } else if item.insert == "keys" {
            keyList
        }
    }

    /// The app's own optional-support sentence, wherever a plan is talked about. Never a copy written for the guide.
    private var supportNote: some View {
        Text(StudioSupportNote.text + " " + StudioSupportNote.free).font(StudioGuideType.small).foregroundStyle(StudioTheme.muted)
            .fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityIdentifier("studio-guide-support-note")
    }

    private var freeMark: some View {
        Text(tr("Free")).font(StudioGuideType.mark).foregroundStyle(StudioTheme.muted)
            .padding(.horizontal, StudioTheme.s1).padding(.vertical, 3)
            .background(StudioTheme.surface2, in: Capsule())
    }

    /// The keys as the engine has them now: read from Studio, never written into the guide.
    @ViewBuilder private var keyList: some View {
        if !keys.isEmpty {
            VStack(alignment: .leading, spacing: StudioTheme.s1) {
                ForEach(Array(keys.enumerated()), id: \.offset) { _, key in
                    HStack(alignment: .firstTextBaseline, spacing: StudioTheme.s15) {
                        Text(key.chord).font(StudioGuideType.small.monospaced()).foregroundStyle(StudioTheme.text)
                            .padding(.horizontal, StudioTheme.s1).padding(.vertical, 2)
                            .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous))
                            .frame(minWidth: 104, alignment: .leading)
                        Text(key.action).font(StudioGuideType.body).foregroundStyle(StudioTheme.muted)
                        Spacer(minLength: 0)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            .padding(.top, StudioTheme.s0)
            .accessibilityElement(children: .contain).accessibilityIdentifier("studio-how-keys")
        }
    }

    private func place(forTopic id: String) -> StudioGuidePlace { id == guide.start.id ? .start : StudioGuidePlace(.topic, id) }

    /// The pages that go with this one.
    @ViewBuilder private func related(_ ids: [String]) -> some View {
        let links = ids.compactMap { id in guide.title(ofTopic: id).map { Linked(id: id, title: $0) } }
        if !links.isEmpty {
            part(guide.label("related")) {
                VStack(alignment: .leading, spacing: StudioTheme.s1) {
                    ForEach(links) { l in link(l.id, title: l.title) }
                }
            }
        }
    }

    private func link(_ id: String, title: String) -> some View {
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
        return Button { open(place(forTopic: id)) } label: {
            HStack(spacing: StudioTheme.s15) {
                Image(systemName: StudioGuideIcons.topic(id)).font(.system(size: 15, weight: .medium)).foregroundStyle(StudioTheme.accent)
                    .frame(width: 24).accessibilityHidden(true)
                Text(title).font(StudioGuideType.strong).foregroundStyle(StudioTheme.text).multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(StudioTheme.muted).accessibilityHidden(true)
            }
            .padding(.horizontal, StudioTheme.s15).padding(.vertical, StudioTheme.s1)
            .frame(maxWidth: .infinity, minHeight: StudioTheme.touch ? 44 : 36, alignment: .leading)
            .background(StudioTheme.surface2, in: shape)
            .overlay(shape.strokeBorder(StudioTheme.line, lineWidth: 1))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("studio-guide-link-" + id)
    }
}

// MARK: - where the guide opens from

extension StudioView {
    /// Opens the guide at what a help button asks for.
    func openGuide(_ request: StudioGuideRequest) {
        StudioGuideSession.shared.open(request)
        showHow = true
    }

    /// The guide as the help sheet, with the keys as the engine has them now (the `keys` state item).
    var guideSheet: some View {
        let bindings = StudioTheme.touch ? [] : (s.items("keys").first?.raw["bindings"]?.array ?? [])
        let keys = bindings.map { StudioGuideKey(chord: $0["chord"]?.string ?? "", action: keyLabel($0["press"]?.string ?? "")) }
        return StudioGuideView(keys: keys) { showHow = false }.equatable()
    }

    /// The one quiet "?" in a panel's header: the guide, open at that panel's topic.
    func panelHelpButton(_ p: StudioPanel) -> some View {
        Button { openGuide(.panel(p.guidePanel)) } label: { Image(systemName: "questionmark.circle") }
            .buttonStyle(StudioIconButtonStyle())
            .help("Help for this panel").accessibilityLabel("Help for this panel")
            .accessibilityIdentifier("studio-panel-help")
    }
}
