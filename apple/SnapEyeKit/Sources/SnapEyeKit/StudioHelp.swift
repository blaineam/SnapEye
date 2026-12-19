import Foundation
#if canImport(UIKit)
import UIKit
#endif

// The Studio guide: the manual inside the app (design/STUDIO-HELP.md). This file is what the guide IS: the content as it is
// read from the app's own files, what one device shows of it, where a panel's help button lands, and the search. How it is
// drawn is in StudioHelpView.swift.
//
// The content is not written here. It comes from design/help/studio-guide.<lang>.json through scripts/help_build.py, which
// writes Resources/StudioGuide/<lang>.json: Apple's lines only, with every control name already the string catalogue's own
// translation. Nothing is fetched: the files are part of the app.

/// The device the guide is shown on. A line of the guide can be for some of these only (`only`).
public enum StudioGuideDevice: String, CaseIterable, Sendable {
    case iphone, ipad, mac

    @MainActor public static var current: StudioGuideDevice {
        #if os(macOS)
        return .mac
        #else
        return UIDevice.current.userInterfaceIdiom == .pad ? .ipad : .iphone
        #endif
    }
}

/// One line: a paragraph, a step or a bullet. Either text, or a thing the app puts in (`insert`).
public struct StudioGuideItem: Decodable, Equatable, Sendable {
    public var text: String?
    public var only: [String]?
    public var paid: Bool?
    /// `keys` (the live key list) or `supportNote` (the app's optional-support sentence).
    public var insert: String?

    public init(text: String? = nil, only: [String]? = nil, paid: Bool? = nil, insert: String? = nil) {
        self.text = text; self.only = only; self.paid = paid; self.insert = insert
    }
    private enum Keys: String, CodingKey { case text, only, paid, insert }
    public init(from decoder: Decoder) throws {
        if let plain = try? decoder.singleValueContainer().decode(String.self) { text = plain; return }
        let c = try decoder.container(keyedBy: Keys.self)
        text = try c.decodeIfPresent(String.self, forKey: .text)
        only = try c.decodeIfPresent([String].self, forKey: .only)
        paid = try c.decodeIfPresent(Bool.self, forKey: .paid)
        insert = try c.decodeIfPresent(String.self, forKey: .insert)
    }
}

/// One thing to do, as a titled list of steps.
public struct StudioGuideTask: Decodable, Equatable, Sendable {
    public var title: String
    public var steps: [StudioGuideItem]
    public var only: [String]?
    /// `true`: needs a Studio plan. `false` inside a paid topic: this task is free.
    public var paid: Bool?
    public var insert: String?
}

public struct StudioGuideSection: Decodable, Equatable, Sendable {
    public var title: String
    public var body: [StudioGuideItem]?
    public var steps: [StudioGuideItem]?
}

public struct StudioGuideStart: Decodable, Equatable, Sendable {
    public var id: String
    public var title: String
    public var summary: String
    public var panels: [String]
    public var sections: [StudioGuideSection]
    public var related: [String]
}

public struct StudioGuideTopic: Decodable, Equatable, Sendable, Identifiable {
    public var id: String
    public var title: String
    public var summary: String
    public var panels: [String]
    public var paid: Bool?
    public var only: [String]?
    public var why: [StudioGuideItem]
    public var how: [StudioGuideTask]
    public var goodToKnow: [StudioGuideItem]
    public var tryThis: [StudioGuideItem]
    public var related: [String]
}

/// Why one feature earns its place in a worked example.
public struct StudioGuideReason: Decodable, Equatable, Sendable {
    public var feature: String
    public var topic: String?
    public var text: String
    public var only: [String]?
}

public struct StudioGuideExample: Decodable, Equatable, Sendable, Identifiable {
    public var id: String
    public var title: String
    public var situation: String
    public var uses: [String]
    public var paid: Bool?
    public var only: [String]?
    public var setup: [StudioGuideItem]
    public var show: [StudioGuideItem]
    public var why: [StudioGuideReason]
}

public struct StudioGuideTerm: Decodable, Equatable, Sendable {
    public var term: String
    public var text: String
    public var topic: String?
    /// `supportNote` where the entry talks about the plan: the app's own optional-support sentence goes under it.
    public var insert: String?
}

public struct StudioGuideTrouble: Decodable, Equatable, Sendable, Identifiable {
    public var id: String
    public var question: String
    public var cause: String
    public var fix: [StudioGuideItem]
    public var topic: String?
    public var only: [String]?
}

/// The whole guide in one language.
public struct StudioGuide: Decodable, Equatable, Sendable {
    public var language: String
    public var title: String
    /// The headings the reader draws ("Why it is useful", "Needs a Studio plan", …), in this guide's language.
    public var labels: [String: String]
    public var start: StudioGuideStart
    public var topics: [StudioGuideTopic]
    public var examples: [StudioGuideExample]
    public var glossary: [StudioGuideTerm]
    public var troubleshooting: [StudioGuideTrouble]

    public func label(_ key: String) -> String { labels[key] ?? key }
    public func topic(_ id: String) -> StudioGuideTopic? { topics.first { $0.id == id } }
    public func example(_ id: String) -> StudioGuideExample? { examples.first { $0.id == id } }

    /// The title of the page a link goes to ("Start here" is a page too), or nil when this guide has no such page.
    public func title(ofTopic id: String) -> String? { id == start.id ? start.title : topic(id)?.title }

    /// What one device shows: every line that is for other devices is gone, and so is every link to a page that went with
    /// them (the keyboard topic on an iPhone, for one). The bundle is Apple's already; this picks the one device.
    public func shown(on device: StudioGuideDevice) -> StudioGuide {
        func keep(_ only: [String]?) -> Bool { only.map { $0.contains(device.rawValue) } ?? true }
        func items(_ list: [StudioGuideItem]) -> [StudioGuideItem] { list.filter { keep($0.only) } }
        var g = self
        g.topics = topics.filter { keep($0.only) }.map { t in
            var t = t
            t.why = items(t.why); t.goodToKnow = items(t.goodToKnow); t.tryThis = items(t.tryThis)
            t.how = t.how.filter { keep($0.only) }.map { task in var task = task; task.steps = items(task.steps); return task }
                .filter { !$0.steps.isEmpty || $0.insert != nil }
            return t
        }
        let pages = Set(g.topics.map(\.id)).union([start.id])
        g.topics = g.topics.map { t in var t = t; let own = t.id; t.related = t.related.filter { pages.contains($0) && $0 != own }; return t }
        g.start.sections = start.sections.map { s in var s = s; s.body = s.body.map(items); s.steps = s.steps.map(items); return s }
            .filter { !($0.body ?? []).isEmpty || !($0.steps ?? []).isEmpty }
        g.start.related = start.related.filter { pages.contains($0) }
        g.examples = examples.filter { keep($0.only) }.map { e in
            var e = e
            e.setup = items(e.setup); e.show = items(e.show)
            e.uses = e.uses.filter { pages.contains($0) }
            e.why = e.why.filter { keep($0.only) }.map { r in var r = r; if let t = r.topic, !pages.contains(t) { r.topic = nil }; return r }
            return e
        }
        g.glossary = glossary.map { t in var t = t; if let id = t.topic, !pages.contains(id) { t.topic = nil }; return t }
        g.troubleshooting = troubleshooting.filter { keep($0.only) }.map { t in
            var t = t
            t.fix = items(t.fix)
            if let id = t.topic, !pages.contains(id) { t.topic = nil }
            return t
        }
        return g
    }

    /// Where a panel's help button lands: the topic named after the panel, else "Start here" if it answers for the panel,
    /// else the first topic that lists it (the table in design/STUDIO-HELP.md).
    public func topicID(forPanel panel: String) -> String? {
        if topics.contains(where: { $0.id == panel }) { return panel }
        if start.panels.contains(panel) { return start.id }
        return topics.first { $0.panels.contains(panel) }?.id
    }

    /// Whether a page shows something that needs a Studio plan: the app's optional-support sentence then stands at its foot.
    public func showsPaid(_ place: StudioGuidePlace) -> Bool {
        func paid(_ list: [StudioGuideItem]) -> Bool { list.contains { $0.paid == true } }
        switch place.kind {
        case .start: return start.sections.contains { paid($0.body ?? []) || paid($0.steps ?? []) }
        case .topic:
            guard let t = topic(place.id) else { return false }
            return t.paid == true || paid(t.why) || paid(t.goodToKnow) || paid(t.tryThis) || t.how.contains { $0.paid == true || paid($0.steps) }
        case .example:
            guard let e = example(place.id) else { return false }
            return e.paid == true || paid(e.setup) || paid(e.show)
        case .troubleshooting: return troubleshooting.contains { paid($0.fix) }
        case .home, .glossary: return false
        }
    }

    /// Whether the page already carries the optional-support sentence where the guide's own text asks for it.
    public func hasSupportNote(_ place: StudioGuidePlace) -> Bool {
        func note(_ list: [StudioGuideItem]) -> Bool { list.contains { $0.insert == "supportNote" } }
        switch place.kind {
        case .start: return start.sections.contains { note($0.body ?? []) || note($0.steps ?? []) }
        case .topic:
            guard let t = topic(place.id) else { return false }
            return note(t.why) || note(t.goodToKnow) || note(t.tryThis) || t.how.contains { note($0.steps) }
        case .example:
            guard let e = example(place.id) else { return false }
            return note(e.setup) || note(e.show)
        case .troubleshooting: return troubleshooting.contains { note($0.fix) }
        case .home, .glossary: return false
        }
    }
}

/// A page of the guide, and optionally a part of it to bring into view.
public struct StudioGuidePlace: Hashable, Sendable {
    public enum Kind: String, Sendable { case home, start, topic, example, glossary, troubleshooting }
    public var kind: Kind
    /// The topic's or the example's id; empty for the other pages.
    public var id: String
    /// A part of the page: `task-<n>` in a topic, `term-<n>` in the glossary, an entry's id in troubleshooting.
    public var anchor: String?

    public init(_ kind: Kind, _ id: String = "", anchor: String? = nil) { self.kind = kind; self.id = id; self.anchor = anchor }
    public static let home = StudioGuidePlace(.home)
    public static let start = StudioGuidePlace(.start)

    /// The same page without the part.
    public var page: StudioGuidePlace { StudioGuidePlace(kind, id) }

    /// How a place is remembered between openings: `topic:audio`, `glossary`, `topic:titles#task-2`.
    public var stored: String {
        var s = kind.rawValue
        if !id.isEmpty { s += ":" + id }
        if let anchor { s += "#" + anchor }
        return s
    }
    public init?(stored: String) {
        let halves = stored.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false)
        let head = (halves.first ?? "").split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
        guard let first = head.first, let kind = Kind(rawValue: String(first)) else { return nil }
        self.kind = kind
        id = head.count > 1 ? String(head[1]) : ""
        anchor = halves.count > 1 && !halves[1].isEmpty ? String(halves[1]) : nil
    }

    /// The place itself if this guide has that page, else nil (a remembered topic this device does not show).
    public func valid(in guide: StudioGuide) -> StudioGuidePlace? {
        switch kind {
        case .topic: return guide.topic(id) != nil ? self : nil
        case .example: return guide.example(id) != nil ? self : nil
        default: return self
        }
    }
}

/// Control names are written `[[Take]]` in the guide's text, so the reader can draw them as names.
public enum StudioGuideText {
    /// The text in pieces: plain words and control names, in order.
    public static func pieces(_ text: String) -> [(text: String, name: Bool)] {
        var out: [(String, Bool)] = []
        var rest = Substring(text)
        while let open = rest.range(of: "[[") {
            guard let close = rest[open.upperBound...].range(of: "]]") else { break }
            if open.lowerBound > rest.startIndex { out.append((String(rest[..<open.lowerBound]), false)) }
            out.append((String(rest[open.upperBound..<close.lowerBound]), true))
            rest = rest[close.upperBound...]
        }
        if !rest.isEmpty { out.append((String(rest), false)) }
        return out
    }
    /// The text as it is read aloud and searched: the names without their brackets.
    public static func plain(_ text: String) -> String { pieces(text).map(\.text).joined() }
}

/// One thing the search found.
public struct StudioGuideHit: Equatable, Sendable, Identifiable {
    public var id: Int
    public var place: StudioGuidePlace
    public var title: String
    /// Where it is: the topic a task belongs to, or the kind of page ("Worked examples").
    public var context: String
    /// The words around the match.
    public var snippet: String
}

/// The search: every title and every line of the guide, so a person can ask for a word instead of knowing the topic.
public struct StudioGuideIndex: Sendable {
    struct Entry: Sendable {
        var place: StudioGuidePlace
        var title: String
        var context: String
        var body: String
    }
    let entries: [Entry]

    static let match: String.CompareOptions = [.caseInsensitive, .diacriticInsensitive, .widthInsensitive]

    public init(_ guide: StudioGuide) {
        func lines(_ items: [StudioGuideItem]) -> [String] { items.compactMap { $0.text.map(StudioGuideText.plain) } }
        func join(_ parts: [String]) -> String { parts.map(StudioGuideText.plain).filter { !$0.isEmpty }.joined(separator: " ") }
        var out: [Entry] = []
        let s = guide.start
        out.append(Entry(place: .start, title: s.title, context: "",
                         body: join([s.summary] + s.sections.flatMap { [$0.title] + lines($0.body ?? []) + lines($0.steps ?? []) })))
        for t in guide.topics {
            let place = StudioGuidePlace(.topic, t.id)
            out.append(Entry(place: place, title: t.title, context: guide.label("topics"),
                             body: join([t.summary] + lines(t.why) + lines(t.goodToKnow) + lines(t.tryThis))))
            for (n, task) in t.how.enumerated() {
                out.append(Entry(place: StudioGuidePlace(.topic, t.id, anchor: "task-\(n)"), title: task.title, context: t.title, body: join(lines(task.steps))))
            }
        }
        for e in guide.examples {
            out.append(Entry(place: StudioGuidePlace(.example, e.id), title: e.title, context: guide.label("examples"),
                             body: join([e.situation] + lines(e.setup) + lines(e.show) + e.why.flatMap { [StudioGuideText.plain($0.feature), StudioGuideText.plain($0.text)] })))
        }
        for (n, term) in guide.glossary.enumerated() {
            out.append(Entry(place: StudioGuidePlace(.glossary, anchor: "term-\(n)"), title: StudioGuideText.plain(term.term), context: guide.label("glossary"),
                             body: StudioGuideText.plain(term.text)))
        }
        for t in guide.troubleshooting {
            out.append(Entry(place: StudioGuidePlace(.troubleshooting, anchor: t.id), title: StudioGuideText.plain(t.question), context: guide.label("troubleshooting"),
                             body: join([t.cause] + lines(t.fix))))
        }
        entries = out
    }

    /// The pages and parts that hold every word of `query`: those with the words in the title first, then those that hold
    /// the words together as they were typed, then the rest.
    public func search(_ query: String, limit: Int = 40) -> [StudioGuideHit] {
        let words = query.split(whereSeparator: { $0.isWhitespace }).map(String.init)
        guard !words.isEmpty else { return [] }
        let phrase = words.joined(separator: " ")
        var inTitle: [StudioGuideHit] = [], together: [StudioGuideHit] = [], apart: [StudioGuideHit] = []
        for e in entries {
            let title = words.allSatisfy { e.title.range(of: $0, options: Self.match) != nil }
            guard title || words.allSatisfy({ e.title.range(of: $0, options: Self.match) != nil || e.body.range(of: $0, options: Self.match) != nil }) else { continue }
            let whole = e.body.range(of: phrase, options: Self.match)?.lowerBound
            let first = whole ?? words.compactMap { e.body.range(of: $0, options: Self.match)?.lowerBound }.min()
            let hit = StudioGuideHit(id: 0, place: e.place, title: e.title, context: e.context, snippet: Self.snippet(e.body, around: title ? nil : first))
            if title { inTitle.append(hit) } else if whole != nil { together.append(hit) } else { apart.append(hit) }
        }
        return (inTitle + together + apart).prefix(limit).enumerated().map { n, hit in var hit = hit; hit.id = n; return hit }
    }

    /// A short piece of `body`: its beginning, or the words around `found`.
    static func snippet(_ body: String, around found: String.Index?, length: Int = 120) -> String {
        guard !body.isEmpty else { return "" }
        var from = body.startIndex
        if let found {
            from = body.index(found, offsetBy: -30, limitedBy: body.startIndex) ?? body.startIndex
            // Start at a word, not in the middle of one (where the language has spaces).
            if from > body.startIndex, let space = body[from...].firstIndex(where: { $0.isWhitespace }), body.distance(from: from, to: space) < 20 {
                from = body.index(after: space)
            }
        }
        let to = body.index(from, offsetBy: length, limitedBy: body.endIndex) ?? body.endIndex
        var piece = String(body[from..<to]).trimmingCharacters(in: .whitespacesAndNewlines)
        if from > body.startIndex { piece = "…" + piece }
        if to < body.endIndex { piece += "…" }
        return piece
    }
}

/// Reads the guide from the app's own files. Off the main thread, once per language and device.
public enum StudioGuideLibrary {
    /// The nine languages the guide is written in, as the files are named.
    public static let languages = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"]

    /// The guide's language for a person's languages in order of preference: the first one the guide has, English otherwise.
    public static func language(for preferred: [String]) -> String {
        for want in preferred {
            if let exact = languages.first(where: { $0.caseInsensitiveCompare(want) == .orderedSame }) { return exact }
            let base = want.split(separator: "-").first.map(String.init)?.lowercased() ?? ""
            // Chinese is written two ways: the guide has the simplified one only, and says nothing in the other.
            if base == "zh" { if !want.lowercased().contains("hant") && !["zh-tw", "zh-hk", "zh-mo"].contains(want.lowercased()) { return "zh-Hans" }; continue }
            if let same = languages.first(where: { $0.split(separator: "-").first.map { $0.lowercased() } == base }) { return same }
        }
        return "en"
    }

    /// The language the app itself is shown in (what the string tables resolved to), as one of the guide's nine.
    public static var appLanguage: String { language(for: Bundle.main.preferredLocalizations) }

    public static func url(language: String) -> URL? {
        Bundle.module.url(forResource: language, withExtension: "json", subdirectory: "StudioGuide")
    }

    /// The file for a language, as it was generated: every Apple device's lines.
    public static func read(language: String) throws -> StudioGuide {
        guard let url = url(language: language) else { throw CocoaError(.fileNoSuchFile) }
        return try JSONDecoder().decode(StudioGuide.self, from: Data(contentsOf: url))
    }

    public struct Loaded: Sendable {
        public var guide: StudioGuide
        public var index: StudioGuideIndex
    }

    private static let lock = NSLock()
    private static var cache: [String: Loaded] = [:]

    /// The guide one device shows in a language, with its search. English when the language has no file or its file cannot
    /// be read; nil only if English cannot be read either. Safe to call from any thread; it reads on the caller's.
    public static func load(language: String, device: StudioGuideDevice) -> Loaded? {
        let key = language + "|" + device.rawValue
        lock.lock(); let have = cache[key]; lock.unlock()
        if let have { return have }
        guard let all = (try? read(language: language)) ?? (language == "en" ? nil : try? read(language: "en")) else { return nil }
        let guide = all.shown(on: device)
        let loaded = Loaded(guide: guide, index: StudioGuideIndex(guide))
        lock.lock(); cache[key] = loaded; lock.unlock()
        return loaded
    }

    /// `load`, off the main thread.
    public static func loaded(language: String, device: StudioGuideDevice) async -> Loaded? {
        await OffMain.shared.run { load(language: language, device: device) }
    }
}

/// What a help button asks the guide to open.
public enum StudioGuideRequest: Equatable, Sendable {
    /// The page that was open last time (the contents the first time).
    case resume
    /// A page.
    case place(StudioGuidePlace)
    /// The topic that answers for a panel or screen (`scenes`, `outputs`, `settings`, `stage`, `welcome`, …).
    case panel(String)

    /// The page this asks for in `guide`; `remembered` is where the person was last time.
    public func place(in guide: StudioGuide, remembered: String) -> StudioGuidePlace {
        switch self {
        case .resume: return StudioGuidePlace(stored: remembered)?.valid(in: guide) ?? .home
        case .place(let p): return p.valid(in: guide) ?? .home
        case .panel(let id):
            guard let topic = guide.topicID(forPanel: id) else { return .home }
            return topic == guide.start.id ? .start : StudioGuidePlace(.topic, topic)
        }
    }
}

extension StudioPanel {
    /// The panel's name in the guide (design/STUDIO-HELP.md: the Outputs panel is `outputs` there).
    public var guidePanel: String { self == .destinations ? "outputs" : rawValue }
}
