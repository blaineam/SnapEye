import XCTest
import SwiftUI
@testable import SnapEyeKit

/// The Studio guide as the apps ship it (design/STUDIO-HELP.md): every language's file is there and whole, one device never
/// shows another device's lines, the search finds things in every language, and every panel's help button has a topic.
final class StudioHelpTests: XCTestCase {
    static let languages = StudioGuideLibrary.languages

    func guide(_ language: String) throws -> StudioGuide { try StudioGuideLibrary.read(language: language) }

    /// Every piece of text a guide shows, with the control names as they are read.
    func texts(_ g: StudioGuide) -> [String] {
        func items(_ list: [StudioGuideItem]) -> [String] { list.compactMap(\.text) }
        var out = [g.title] + g.labels.values
        out += [g.start.title, g.start.summary] + g.start.sections.flatMap { [$0.title] + items($0.body ?? []) + items($0.steps ?? []) }
        for t in g.topics {
            out += [t.title, t.summary] + items(t.why) + items(t.goodToKnow) + items(t.tryThis)
            out += t.how.flatMap { [$0.title] + items($0.steps) }
        }
        for e in g.examples { out += [e.title, e.situation] + items(e.setup) + items(e.show) + e.why.flatMap { [$0.feature, $0.text] } }
        out += g.glossary.flatMap { [$0.term, $0.text] }
        out += g.troubleshooting.flatMap { [$0.question, $0.cause] + items($0.fix) }
        return out.map(StudioGuideText.plain)
    }

    /// Every `only` a guide still carries, and every link it still makes.
    func onlys(_ g: StudioGuide) -> [[String]] {
        func items(_ list: [StudioGuideItem]) -> [[String]] { list.compactMap(\.only) }
        var out: [[String]] = g.start.sections.flatMap { items($0.body ?? []) + items($0.steps ?? []) }
        for t in g.topics { out += [t.only].compactMap { $0 } + items(t.why) + items(t.goodToKnow) + items(t.tryThis) + t.how.flatMap { [$0.only].compactMap { $0 } + items($0.steps) } }
        for e in g.examples { out += [e.only].compactMap { $0 } + items(e.setup) + items(e.show) + e.why.compactMap(\.only) }
        out += g.troubleshooting.flatMap { [$0.only].compactMap { $0 } + items($0.fix) }
        return out
    }
    func links(_ g: StudioGuide) -> [String] {
        g.start.related + g.topics.flatMap(\.related) + g.examples.flatMap { $0.uses + $0.why.compactMap(\.topic) }
            + g.glossary.compactMap(\.topic) + g.troubleshooting.compactMap(\.topic)
    }

    // MARK: the files

    func testEveryLanguageLoadsAndHasEveryTopicExampleAndEntry() throws {
        let en = try guide("en")
        XCTAssertEqual(en.language, "en")
        XCTAssertGreaterThanOrEqual(en.topics.count, 18)
        XCTAssertGreaterThanOrEqual(en.examples.count, 10)
        XCTAssertGreaterThanOrEqual(en.glossary.count, 39)
        XCTAssertGreaterThanOrEqual(en.troubleshooting.count, 15)
        for language in Self.languages {
            XCTAssertNotNil(StudioGuideLibrary.url(language: language), "\(language): the file is in the app")
            let g = try guide(language)
            XCTAssertEqual(g.language, language)
            XCTAssertEqual(g.topics.map(\.id), en.topics.map(\.id), "\(language): the same topics in the same order")
            XCTAssertEqual(g.examples.map(\.id), en.examples.map(\.id), "\(language): the same worked examples")
            XCTAssertEqual(g.troubleshooting.map(\.id), en.troubleshooting.map(\.id), "\(language): the same troubleshooting entries")
            XCTAssertEqual(g.glossary.count, en.glossary.count, "\(language): the same words")
            XCTAssertEqual(g.start.sections.count, en.start.sections.count, "\(language): Start here has the same parts")
            for (a, b) in zip(g.topics, en.topics) {
                XCTAssertEqual(a.how.map { $0.steps.count }, b.how.map { $0.steps.count }, "\(language) \(a.id): the same tasks and steps")
                XCTAssertEqual(a.paid, b.paid, "\(language) \(a.id): paid as in English")
                XCTAssertFalse(a.title.isEmpty || a.summary.isEmpty, "\(language) \(a.id): a title and a one-line summary")
            }
            for key in ["paid", "why", "how", "goodToKnow", "tryThis", "related", "setup", "show", "whyEach", "cause", "fix", "start", "topics", "examples", "glossary", "troubleshooting", "search"] {
                XCTAssertFalse((g.labels[key] ?? "").isEmpty, "\(language): the heading \(key)")
            }
            XCTAssertFalse(texts(g).contains { $0.trimmingCharacters(in: .whitespaces).isEmpty }, "\(language): no empty text")
        }
    }

    func testTheHeadingsAreTranslated() throws {
        let en = try guide("en")
        for language in Self.languages where language != "en" {
            let g = try guide(language)
            for key in ["paid", "related", "why", "how", "search"] {
                XCTAssertNotEqual(g.labels[key], en.labels[key], "\(language): the heading \(key) is not left in English")
            }
        }
    }

    func testALineIsPlainTextOrAnObject() throws {
        let data = Data(#"["plain", {"text": "paid one", "paid": true}, {"text": "mac", "only": ["mac"]}, {"insert": "keys"}]"#.utf8)
        let items = try JSONDecoder().decode([StudioGuideItem].self, from: data)
        XCTAssertEqual(items, [StudioGuideItem(text: "plain"), StudioGuideItem(text: "paid one", paid: true),
                               StudioGuideItem(text: "mac", only: ["mac"]), StudioGuideItem(insert: "keys")])
    }

    // MARK: one device

    func testADeviceShowsOnlyItsOwnLinesAndNoOtherPlatformIsNamed() throws {
        // What scripts/help_check.py forbids in a line an Apple device shows, and the same names as other scripts write them.
        let forbidden = ["Windows", "Linux", "Android", "リナックス", "アンドロイド", "리눅스", "안드로이드", "安卓"]
        for language in Self.languages {
            let all = try guide(language)
            for device in StudioGuideDevice.allCases {
                let g = all.shown(on: device)
                for only in onlys(g) { XCTAssertTrue(only.contains(device.rawValue), "\(language) \(device): a line for \(only) is still there") }
                let pages = Set(g.topics.map(\.id) + [g.start.id])
                for link in links(g) { XCTAssertTrue(pages.contains(link), "\(language) \(device): a link to \(link), which this device does not have") }
                for text in texts(g) {
                    for word in forbidden { XCTAssertFalse(text.contains(word), "\(language) \(device): \(word) in: \(text)") }
                }
                for t in g.topics {
                    XCTAssertFalse(t.how.isEmpty, "\(language) \(device) \(t.id): something to do")
                    XCTAssertFalse(t.how.contains { $0.steps.isEmpty && $0.insert == nil }, "\(language) \(device) \(t.id): no task without steps")
                    XCTAssertFalse(t.related.contains(t.id), "\(language) \(device) \(t.id): not related to itself")
                }
                XCTAssertGreaterThanOrEqual(g.examples.count, 8, "\(language) \(device): at least eight worked examples")
                for e in g.examples { XCTAssertGreaterThanOrEqual(e.why.count, 3, "\(language) \(device) \(e.id): why each part earns its place") }
            }
        }
    }

    func testTheOnePhoneExampleIsForPhonesAndTabletsAndTheGlossaryCarriesTheSupportNote() throws {
        for language in Self.languages {
            let all = try guide(language)
            XCTAssertNotNil(all.shown(on: .iphone).example("solo-phone"), "\(language): an iPhone has a show it can run alone")
            XCTAssertNotNil(all.shown(on: .ipad).example("solo-phone"), "\(language)")
            XCTAssertNil(all.shown(on: .mac).example("solo-phone"), "\(language): a Mac has its own examples")
            XCTAssertEqual(all.glossary.filter { $0.insert == "supportNote" }.count, 2, "\(language): where the plan is explained in the glossary, so is the optional support")
            XCTAssertTrue(all.hasSupportNote(.start), "\(language): Start here carries the support note beside the plan statement")
        }
    }

    func testAnIPhoneHasNoKeyboardTopicAndTheMacReadsItsKeysFromStudio() throws {
        let all = try guide("en")
        let phone = all.shown(on: .iphone), pad = all.shown(on: .ipad), mac = all.shown(on: .mac)
        XCTAssertNil(phone.topic("keys"))
        XCTAssertFalse(links(phone).contains("keys"))
        XCTAssertNotNil(pad.topic("keys"))
        XCTAssertFalse(pad.topic("keys")!.how.contains { $0.insert == "keys" }, "the iPad's keys are named in the text")
        XCTAssertTrue(mac.topic("keys")!.how.contains { $0.insert == "keys" }, "the Mac's list is the engine's own, put in by the app")
        XCTAssertNil(phone.example("game-stream"))
        XCTAssertNotNil(mac.example("game-stream"))
        // A step that is for the Mac only takes no number on an iPhone: the task has fewer steps there.
        let task = { (g: StudioGuide) in g.topic("stage")!.how.first { $0.steps.contains { $0.only != nil } }! }
        XCTAssertLessThan(task(phone).steps.count, task(all).steps.count)
    }

    // MARK: panels

    func testEveryPanelAndScreenHasATopic() throws {
        let want: [String: String] = ["scenes": "scenes", "titles": "titles", "audio": "audio", "effects": "effects", "media": "media", "slides": "slides",
                                      "rundown": "rundown", "outputs": "outputs", "settings": "projects", "stage": "stage", "welcome": "start",
                                      "plan": "plans", "camera": "phone-camera", "remote": "remote"]
        for language in Self.languages {
            let all = try guide(language)
            for device in StudioGuideDevice.allCases {
                let g = all.shown(on: device)
                for panel in StudioPanel.allCases {
                    let id = g.topicID(forPanel: panel.guidePanel)
                    XCTAssertEqual(id, want[panel.guidePanel], "\(language) \(device): the \(panel.rawValue) panel's help")
                    XCTAssertNotNil(id.flatMap { g.topic($0) }, "\(language) \(device): and that topic is shown on this device")
                }
                for (panel, topic) in want { XCTAssertEqual(g.topicID(forPanel: panel), topic, "\(language) \(device): \(panel)") }
                XCTAssertNil(g.topicID(forPanel: "no-such-panel"))
            }
        }
        XCTAssertEqual(Set(StudioPanel.allCases.map(\.guidePanel)).count, StudioPanel.allCases.count)
    }

    func testAHelpButtonLandsWhereItAsks() throws {
        let phone = try guide("en").shown(on: .iphone), mac = try guide("en").shown(on: .mac)
        XCTAssertEqual(StudioGuideRequest.panel("audio").place(in: phone, remembered: ""), StudioGuidePlace(.topic, "audio"))
        XCTAssertEqual(StudioGuideRequest.panel("outputs").place(in: phone, remembered: "topic:titles"), StudioGuidePlace(.topic, "outputs"))
        XCTAssertEqual(StudioGuideRequest.panel("welcome").place(in: phone, remembered: ""), .start)
        XCTAssertEqual(StudioGuideRequest.place(.start).place(in: phone, remembered: "glossary"), .start)
        // Help in the top bar goes back to where the person was; the first time, and after nonsense, to the contents.
        XCTAssertEqual(StudioGuideRequest.resume.place(in: phone, remembered: ""), .home)
        XCTAssertEqual(StudioGuideRequest.resume.place(in: phone, remembered: "what"), .home)
        XCTAssertEqual(StudioGuideRequest.resume.place(in: phone, remembered: "topic:titles"), StudioGuidePlace(.topic, "titles"))
        XCTAssertEqual(StudioGuideRequest.resume.place(in: phone, remembered: "example:podcast"), StudioGuidePlace(.example, "podcast"))
        XCTAssertEqual(StudioGuideRequest.resume.place(in: phone, remembered: "troubleshooting#no-sound"), StudioGuidePlace(.troubleshooting, anchor: "no-sound"))
        // A page this device does not have is not gone back to.
        XCTAssertEqual(StudioGuideRequest.resume.place(in: phone, remembered: "topic:keys"), .home)
        XCTAssertEqual(StudioGuideRequest.resume.place(in: mac, remembered: "topic:keys"), StudioGuidePlace(.topic, "keys"))
    }

    /// A panel's "?" pressed before the guide is read lands on that panel's topic once it is; the place lives outside the
    /// sheet, so a sheet drawn again keeps it, and the next Help in the top bar goes back to it, also after a relaunch.
    @MainActor func testTheSessionOpensWhereAskedAndKeepsThePlaceOutsideTheSheet() async throws {
        let suite = "studio-guide-session-test"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite)); defaults.removePersistentDomain(forName: suite)
        let session = StudioGuideSession(defaults: defaults)
        session.open(.panel("audio"))
        for _ in 0..<200 where session.loaded == nil { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertNotNil(session.loaded, "the guide is read off the main thread and arrives")
        XCTAssertEqual(session.trail, [StudioGuidePlace(.topic, "audio")])
        session.trail.append(StudioGuidePlace(.topic, "titles"))
        session.query = "lower third"
        session.open(.resume)
        XCTAssertEqual(session.trail, [StudioGuidePlace(.topic, "titles")], "Help goes back to the page that was open")
        XCTAssertEqual(session.query, "lower third", "and keeps the search")
        session.open(.panel("rundown"))
        XCTAssertEqual(session.trail, [StudioGuidePlace(.topic, "rundown")])
        XCTAssertEqual(session.query, "", "a help button that names a page shows the page, not an old search")
        let relaunched = StudioGuideSession(defaults: defaults)
        relaunched.open(.resume)
        for _ in 0..<200 where relaunched.loaded == nil { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(relaunched.trail, [StudioGuidePlace(.topic, "rundown")], "the place is kept between launches")
        defaults.removePersistentDomain(forName: suite)
    }

    func testAPlaceIsRememberedAsText() {
        for place in [StudioGuidePlace.home, .start, StudioGuidePlace(.topic, "phone-camera"), StudioGuidePlace(.topic, "titles", anchor: "task-3"),
                      StudioGuidePlace(.example, "town-hall"), StudioGuidePlace(.glossary, anchor: "term-7"), StudioGuidePlace(.troubleshooting)] {
            XCTAssertEqual(StudioGuidePlace(stored: place.stored), place, place.stored)
        }
        XCTAssertEqual(StudioGuidePlace(.topic, "titles", anchor: "task-3").stored, "topic:titles#task-3")
        XCTAssertEqual(StudioGuidePlace(.topic, "titles", anchor: "task-3").page, StudioGuidePlace(.topic, "titles"))
        XCTAssertNil(StudioGuidePlace(stored: ""))
        XCTAssertNil(StudioGuidePlace(stored: "nowhere:x"))
    }

    // MARK: language

    func testTheGuideFollowsTheAppsLanguageAndFallsBackToEnglish() {
        XCTAssertEqual(StudioGuideLibrary.language(for: ["de"]), "de")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["de-AT", "en"]), "de")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["pt-BR"]), "pt-BR")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["pt-PT"]), "pt-BR")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["zh-Hans"]), "zh-Hans")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["zh-Hans-CN"]), "zh-Hans")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["zh-Hant-TW", "ja"]), "ja")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["zh-TW"]), "en")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["nl", "fr-CA"]), "fr")
        XCTAssertEqual(StudioGuideLibrary.language(for: ["sv"]), "en")
        XCTAssertEqual(StudioGuideLibrary.language(for: []), "en")
        // A language without a file gives the English guide, not nothing.
        XCTAssertEqual(StudioGuideLibrary.load(language: "sv", device: .mac)?.guide.language, "en")
        XCTAssertEqual(StudioGuideLibrary.load(language: "ko", device: .iphone)?.guide.language, "ko")
    }

    func testReadingTheGuideIsQuickEnoughToDoWhenHelpOpens() throws {
        let began = Date()
        for language in Self.languages { _ = StudioGuideIndex(try guide(language).shown(on: .ipad)) }
        XCTAssertLessThan(Date().timeIntervalSince(began), 5, "nine languages read, filtered and indexed")
    }

    // MARK: search

    func testSearchFindsATitleAWordOfTheBodyAndATermInEveryLanguage() throws {
        for language in Self.languages {
            for device in StudioGuideDevice.allCases {
                let g = try guide(language).shown(on: device)
                let index = StudioGuideIndex(g)
                // A topic by its title: it comes first.
                let audio = try XCTUnwrap(g.topic("audio"))
                XCTAssertEqual(index.search(audio.title).first?.place, StudioGuidePlace(.topic, "audio"), "\(language) \(device): the Audio topic by its title")
                // Words from the middle of a paragraph: the topic is found, with those words in what is shown.
                let line = StudioGuideText.plain(try XCTUnwrap(audio.why.first?.text))
                let from = line.index(line.startIndex, offsetBy: line.count / 2)
                let piece = String(line[from...].prefix(12)).trimmingCharacters(in: .whitespaces)
                let found = index.search(piece)
                let hit = try XCTUnwrap(found.first { $0.place == StudioGuidePlace(.topic, "audio") }, "\(language) \(device): \"\(piece)\" finds the Audio topic")
                XCTAssertTrue(hit.snippet.range(of: piece, options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive]) != nil, "\(language) \(device): the words are in the snippet: \(hit.snippet)")
                // A word Studio uses: the glossary entry, at its own place on the page.
                let term = StudioGuideText.plain(try XCTUnwrap(g.glossary.first?.term))
                XCTAssertTrue(index.search(term).contains { $0.place == StudioGuidePlace(.glossary, anchor: "term-0") }, "\(language) \(device): the word \(term)")
                // A task by its title: the topic, at that task.
                let task = try XCTUnwrap(g.topic("titles")?.how.first)
                XCTAssertTrue(index.search(task.title).contains { $0.place == StudioGuidePlace(.topic, "titles", anchor: "task-0") && $0.context == g.topic("titles")?.title },
                              "\(language) \(device): the task \(task.title)")
                // A troubleshooting question.
                let trouble = try XCTUnwrap(g.troubleshooting.first { $0.id == "no-sound" })
                XCTAssertTrue(index.search(trouble.question).contains { $0.place == StudioGuidePlace(.troubleshooting, anchor: "no-sound") }, "\(language) \(device): \(trouble.question)")
                XCTAssertTrue(index.search("qzxv-not-a-word").isEmpty)
                XCTAssertTrue(index.search("   ").isEmpty)
            }
        }
    }

    /// A control name in a question of "When something is wrong" is drawn as a name, and the search lists the question in plain words.
    func testNoHitShowsTheMarkersOfAControlName() throws {
        for language in Self.languages {
            let loaded = try XCTUnwrap(StudioGuideLibrary.load(language: language, device: .ipad))
            for word in ["lock", "Studio", "a", "e"] {
                for hit in loaded.index.search(word, limit: 400) {
                    XCTAssertFalse(hit.title.contains("[[") || hit.snippet.contains("[["), "\(language): \(hit.title)")
                }
            }
        }
    }

    func testSearchIgnoresCaseAndAccentsAndWantsEveryWord() throws {
        let en = StudioGuideIndex(try guide("en").shown(on: .mac))
        XCTAssertEqual(en.search("KEYBOARD shortcuts").first?.place, StudioGuidePlace(.topic, "keys"))
        XCTAssertFalse(en.search("microphone").isEmpty)
        XCTAssertTrue(en.search("microphone qzxv").isEmpty, "every word has to be there")
        XCTAssertEqual(en.search("take", limit: 5).count, 5)
        XCTAssertEqual(en.search("take").map(\.id), Array(0..<en.search("take").count), "hits are numbered in order")
        let fr = try guide("fr").shown(on: .mac)
        let title = try XCTUnwrap(fr.topic("privacy")?.title)
        let bare = title.folding(options: .diacriticInsensitive, locale: nil).uppercased()
        XCTAssertEqual(StudioGuideIndex(fr).search(bare).first?.place, StudioGuidePlace(.topic, "privacy"), "\(bare) finds \(title)")
    }

    func testControlNamesAreSetOffAndReadPlainly() {
        let pieces = StudioGuideText.pieces("Press [[Take]], or [[Cut]] to switch at once.")
        XCTAssertEqual(pieces.map(\.text), ["Press ", "Take", ", or ", "Cut", " to switch at once."])
        XCTAssertEqual(pieces.map(\.name), [false, true, false, true, false])
        XCTAssertEqual(StudioGuideText.plain("［[[Take]]］を押します"), "［Take］を押します")
        XCTAssertEqual(StudioGuideText.plain("no names"), "no names")
        XCTAssertEqual(StudioGuideText.pieces("[[Only]]").map(\.text), ["Only"])
        XCTAssertEqual(StudioGuideText.plain("an open [[bracket"), "an open [[bracket")
    }

    // MARK: paid

    func testPaidPagesCarryTheMarkAndTheSupportNote() throws {
        for language in Self.languages {
            for device in StudioGuideDevice.allCases {
                let g = try guide(language).shown(on: device)
                XCTAssertEqual(g.topic("recording")?.paid, true)
                XCTAssertEqual(g.topic("live")?.paid, true)
                // Setting up a destination is free inside the paid topic, and says so.
                XCTAssertTrue(g.topic("live")!.how.contains { $0.paid == false }, "\(language) \(device)")
                for id in ["recording", "live"] { XCTAssertTrue(g.showsPaid(StudioGuidePlace(.topic, id)), "\(language) \(device) \(id)") }
                XCTAssertTrue(g.showsPaid(.start), "\(language) \(device): Start here says what is paid")
                XCTAssertTrue(g.showsPaid(StudioGuidePlace(.example, "interview")))
                XCTAssertFalse(g.showsPaid(StudioGuidePlace(.glossary)))
                XCTAssertFalse(g.showsPaid(StudioGuidePlace(.topic, "titles")), "\(language) \(device): titles are free")
                // The plans topic asks for the note itself; every other paid page gets it at its foot.
                XCTAssertTrue(g.hasSupportNote(StudioGuidePlace(.topic, "plans")))
                XCTAssertFalse(g.hasSupportNote(StudioGuidePlace(.topic, "recording")))
            }
        }
    }

    func testTheGuideCarriesNoPrice() throws {
        let price = try NSRegularExpression(pattern: "[$€£¥₩]\\s?\\d|\\d\\s?(?:[$€£¥₩]|USD|EUR)")
        for language in Self.languages {
            for text in texts(try guide(language)) {
                XCTAssertEqual(price.numberOfMatches(in: text, range: NSRange(text.startIndex..., in: text)), 0, "\(language): \(text)")
            }
        }
    }
}

#if os(macOS)
import AppKit

/// The guide drawn at the size of the Mac's sheet, in three languages: the pictures a person looks at before a release.
/// (The narrow layout is an iPhone's and is photographed there, by the iOS app's UI tests.) Set SNAPEYE_HELP_GALLERY to a folder to keep them; without it every page is still
/// drawn and checked for not being empty.
@MainActor
final class StudioHelpGalleryTests: XCTestCase {
    func snapshot<V: View>(_ view: V, size: CGSize) throws -> NSImage {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height).studioSheet())
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: .darkAqua)
        win.contentView = hosting
        win.displayIfNeeded()
        hosting.layoutSubtreeIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        hosting.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        let image = NSImage(size: size); image.addRepresentation(rep)
        return image
    }

    func distinctColours(_ image: NSImage) -> Int {
        guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return 0 }
        let w = 96, h = 96
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        var seen = Set<UInt32>()
        for i in stride(from: 0, to: px.count, by: 4) { seen.insert(UInt32(px[i]) << 16 | UInt32(px[i + 1]) << 8 | UInt32(px[i + 2])) }
        return seen.count
    }

    func testEveryKindOfPageDrawsAtTheMacsSheetSize() throws {
        let out = ProcessInfo.processInfo.environment["SNAPEYE_HELP_GALLERY"].flatMap { $0.isEmpty ? nil : URL(fileURLWithPath: $0) }
        if let out { try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true) }
        let keys = [StudioGuideKey(chord: "Space", action: "Take"), StudioGuideKey(chord: "Return", action: "Cut"), StudioGuideKey(chord: "→", action: "Next step"),
                    StudioGuideKey(chord: "←", action: "Previous step"), StudioGuideKey(chord: "Ctrl+R", action: "Record"), StudioGuideKey(chord: "1", action: "Wide shot")]
        let pages: [(String, StudioGuidePlace)] = [
            ("start", .start), ("topic-stage", StudioGuidePlace(.topic, "stage")), ("topic-titles-task", StudioGuidePlace(.topic, "titles", anchor: "task-2")),
            ("topic-recording-paid", StudioGuidePlace(.topic, "recording")), ("topic-live-paid", StudioGuidePlace(.topic, "live")),
            ("topic-keys", StudioGuidePlace(.topic, "keys")), ("topic-plans", StudioGuidePlace(.topic, "plans")),
            ("example-interview", StudioGuidePlace(.example, "interview")), ("glossary", StudioGuidePlace(.glossary)),
            ("troubleshooting", StudioGuidePlace(.troubleshooting, anchor: "no-sound")),
        ]
        var made = 0
        for language in ["en", "de", "ja"] {
            let loaded = try XCTUnwrap(StudioGuideLibrary.load(language: language, device: .mac))
            for (name, place) in pages where language == "en" || ["start", "topic-stage", "topic-recording-paid", "example-interview", "troubleshooting"].contains(name) {
                let view = StudioGuideView(keys: keys, preloaded: loaded, opening: .place(place), columns: true) {}
                let image = try snapshot(view, size: CGSize(width: 940, height: 680))
                XCTAssertGreaterThan(distinctColours(image), 12, "\(language) \(name): the page is drawn")
                if let out, let rep = image.tiffRepresentation.flatMap(NSBitmapImageRep.init(data:)), let png = rep.representation(using: .png, properties: [:]) {
                    try png.write(to: out.appendingPathComponent("mac-\(language)-\(name).png"))
                }
                made += 1
            }
        }
        XCTAssertEqual(made, pages.count + 2 * 5)
    }
}
#endif
