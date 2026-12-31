import XCTest
import SwiftUI
@testable import SnapEyeKit

/// design/STUDIO-POLISH.md: one design language, one title list, one editor, and a preview that never goes on air.
/// Everything here is checked without drawing a window and without an engine.

private func object(_ request: String) -> [String: Any] {
    (try? JSONSerialization.jsonObject(with: Data(request.utf8)) as? [String: Any]) ?? [:]
}

/// A state with one overlay of every kind (the banner is hidden, the ticker is on air) and two destinations.
private let polishState = """
{"ok":true,"state":{"title":"My show","status":"","live":false,"controls":[],"options":[],
"items":[
{"kind":"overlay","id":"d1","name":"Host strap","overlay_kind":"design","on":false,"design":{"layers":[],"anim_in":{"kind":"fade","duration_us":300000},"anim_out":{"kind":"fade","duration_us":300000}}},
{"kind":"overlay","id":"l1","name":"Guest","overlay_kind":"lower_third","on":false,"fields":{"title":"Ada","subtitle":"Guest"}},
{"kind":"overlay","id":"b1","name":"Top banner","overlay_kind":"banner","on":false,"fields":{"title":"Welcome"},"anchor":"top_center","size_pct":80,"anim_in":{"kind":"fade","duration_ms":400},"anim_out":{"kind":"fade","duration_ms":300},"hold_ms":null},
{"kind":"overlay","id":"t1","name":"News","overlay_kind":"ticker","on":true,"ticker":{"items":["One","Two"],"speed_pct":50,"direction":"left"}},
{"kind":"overlay","id":"c1","name":"Starting soon","overlay_kind":"countdown","on":false,"countdown":{"duration_us":300000000,"hide_at_zero":true,"zero_text":"","manual_start":false}},
{"kind":"overlay","id":"i1","name":"Sponsor","overlay_kind":"image","on":false},
{"kind":"overlay","id":"s1","name":"Follow us","overlay_kind":"social","on":false,"fields":{"handle":"@show","platform":"web"}},
{"kind":"overlay","id":"m1","name":"Viewer","overlay_kind":"comment","on":false,"fields":{"author":"Sam","text":"Hello"}},
{"kind":"scene","id":"wide","name":"Wide","preview":false,"program":true}],
"preview":{"program":"wide","preview":"wide"}}}
"""

final class StudioThemeTests: XCTestCase {
    func testThePaletteIsTheOneInTheDesign() {
        let want: [String: UInt32] = ["bg": 0x0e1018, "surface": 0x161925, "surface2": 0x1f2332, "line": 0x2a2f42, "text": 0xeceef7, "muted": 0x9aa0b8,
                                      "accent": 0x2dd4bf, "accent2": 0x5eead4, "onAccent": 0x04201d, "live": 0xd6303a, "liveText": 0xff5a64,
                                      "ok": 0x3ccf98, "info": 0x6db6ff, "picture": 0x05060a]
        XCTAssertEqual(StudioTheme.palette, want)
        XCTAssertEqual([StudioTheme.rXs, StudioTheme.rSm, StudioTheme.rMd, StudioTheme.rLg], [6, 10, 14, 20])
        XCTAssertEqual([StudioTheme.s0, StudioTheme.s1, StudioTheme.s15, StudioTheme.s2, StudioTheme.s3], [4, 8, 12, 16, 24])
        XCTAssertEqual(StudioTheme.goLiveHeight, 48); XCTAssertEqual(StudioTheme.barButtonHeight, 40)
        XCTAssertGreaterThanOrEqual(StudioTheme.iconButton, 32); XCTAssertGreaterThanOrEqual(StudioTheme.buttonHeight, 32)
    }

    /// No yellow, gold or amber: no saturated colour of the palette sits between orange-red and yellow-green.
    func testNoColourOfThePaletteIsYellowGoldOrAmber() {
        for (role, v) in StudioTheme.palette {
            let r = Double((v >> 16) & 255) / 255, g = Double((v >> 8) & 255) / 255, b = Double(v & 255) / 255
            let hi = max(r, g, b), lo = min(r, g, b), d = hi - lo
            guard d > 0.0001, hi > 0 else { continue }
            var hue: Double
            if hi == r { hue = ((g - b) / d).truncatingRemainder(dividingBy: 6) } else if hi == g { hue = (b - r) / d + 2 } else { hue = (r - g) / d + 4 }
            hue *= 60; if hue < 0 { hue += 360 }
            let saturation = d / hi
            XCTAssertFalse(saturation > 0.25 && hue >= 25 && hue <= 75, "\(role) is a yellow, gold or amber (hue \(Int(hue)))")
        }
    }

    /// One primary look, one on-air look, one selected look: a state never borrows another state's colour.
    func testButtonTiersAndStatesAreDrawnFromTheTheme() {
        XCTAssertEqual(StudioButtonStyle.look(.primary, selected: false, onAir: false, filled: false).fill, StudioTheme.accent)
        XCTAssertEqual(StudioButtonStyle.look(.primary, selected: false, onAir: false, filled: false).label, StudioTheme.onAccent)
        XCTAssertEqual(StudioButtonStyle.look(.secondary, selected: false, onAir: false, filled: false).fill, StudioTheme.surface2)
        XCTAssertEqual(StudioButtonStyle.look(.quiet, selected: false, onAir: false, filled: false).fill, Color.clear)
        XCTAssertEqual(StudioButtonStyle.look(.destructive, selected: false, onAir: false, filled: false).label, StudioTheme.liveText, "a destructive button is quiet until it confirms")
        XCTAssertEqual(StudioButtonStyle.look(.destructive, selected: false, onAir: false, filled: true).fill, StudioTheme.live)
        XCTAssertEqual(StudioButtonStyle.look(.secondary, selected: true, onAir: false, filled: false).label, StudioTheme.accent, "selected is the accent")
        XCTAssertEqual(StudioButtonStyle.look(.secondary, selected: false, onAir: true, filled: false).label, StudioTheme.liveText, "on air is red")
        XCTAssertEqual(StudioButtonStyle.look(.secondary, selected: true, onAir: true, filled: false).label, StudioTheme.liveText, "on air wins over selected")
    }
}

/// The Studio screens use the theme and its button styles only.
final class StudioSourceScanTests: XCTestCase {
    static var apple: URL {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { root.deleteLastPathComponent() }          // apple/
        return root
    }
    static let studioFiles: [String] = {
        let kit = "SnapEyeKit/Sources/SnapEyeKit/"
        return ["StudioShell", "StudioPhoneLayout", "StudioView", "StudioOverlays", "StudioPicture", "StudioSlides", "StudioPaywall", "StudioPlansButton", "StudioShowcaseStore", "PaywallContent", "PaywallArt", "StudioProjects", "TitleEditor", "TitleDesigner",
                "BrandMark", "MixerEditing", "AudioInputs"].map { kit + $0 + ".swift" } + ["macOS/App/ProgramMonitor.swift", "macOS/App/StudioWindow.swift", "iOS/App/StudioScreen.swift"]
    }()

    func testNoStudioScreenUsesAnotherDesignLanguage() throws {
        let banned = ["SEPrimaryButtonStyle", "SESecondaryButtonStyle", "buttonStyle(.bordered", "buttonStyle(.borderless", "SECard(", "SE.accent", "SE.bg", "SE.surface",
                      "SE.text", "SE.muted", "SE.line", "SE.rec", "accentGradient", "Color.accentColor", "Color.yellow", "Color.orange", ".foregroundStyle(.yellow", ".foregroundStyle(.orange",
                      "preferredColorScheme"]
        var hits: [String] = []
        for file in Self.studioFiles {
            let text = try String(contentsOf: Self.apple.appendingPathComponent(file), encoding: .utf8)
            for (n, line) in text.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
                for b in banned where line.contains(b) { hits.append("\(file):\(n + 1) \(b)") }
            }
        }
        XCTAssertTrue(hits.isEmpty, "Studio screens use StudioTheme and its button styles only:\n" + hits.joined(separator: "\n"))
    }

    /// The top bar's two pickers are gone for good, and so is the iPhone's "Panel" picker.
    func testTheRemovedControlsStayRemoved() throws {
        let gone = ["studio-source-picker", "studio-output-mode", "StudioOutputMode", "outputMode", "OverlaysCard", "OverlayEditor"]
        var hits: [String] = []
        for dir in ["SnapEyeKit/Sources", "macOS/App", "iOS/App"] {
            let walker = FileManager.default.enumerator(at: Self.apple.appendingPathComponent(dir), includingPropertiesForKeys: nil)
            while let url = walker?.nextObject() as? URL {
                guard url.pathExtension == "swift" else { continue }
                let text = try String(contentsOf: url, encoding: .utf8)
                for g in gone where text.contains(g) { hits.append("\(url.lastPathComponent) \(g)") }
            }
        }
        XCTAssertTrue(hits.isEmpty, hits.joined(separator: "\n"))
    }

    /// Always dark, from one place: the shell's root. No Studio screen sets a colour scheme of its own.
    func testTheDarkOverrideIsInOnePlace() throws {
        let design = try String(contentsOf: Self.apple.appendingPathComponent("SnapEyeKit/Sources/SnapEyeKit/Design.swift"), encoding: .utf8)
        XCTAssertTrue(design.contains("func studioDark()"))
        let shell = try String(contentsOf: Self.apple.appendingPathComponent("SnapEyeKit/Sources/SnapEyeKit/StudioShell.swift"), encoding: .utf8)
        XCTAssertTrue(shell.contains(".studioDark()"))
    }
}

final class StudioPanelOrderTests: XCTestCase {
    func testTheRailIsInTheDesignedOrder() {
        XCTAssertEqual(StudioPanel.allCases.map(\.rawValue), ["scenes", "titles", "audio", "effects", "media", "slides", "rundown", "destinations", "settings"])
    }
    func testEveryPanelHasANameALabelAndAnIcon() {
        for p in StudioPanel.allCases {
            XCTAssertFalse(p.title.isEmpty); XCTAssertFalse(p.short.isEmpty); XCTAssertFalse(p.symbol.isEmpty)
        }
        XCTAssertEqual(Set(StudioPanel.allCases.map(\.symbol)).count, StudioPanel.allCases.count, "no two panels share an icon")
        XCTAssertEqual(Set(StudioPanel.allCases.map(\.short)).count, StudioPanel.allCases.count, "no two panels share a label")
        XCTAssertEqual(StudioPanel.destinations.short, StudioPanel.destinations.title, "Outputs is called the same on the rail and on its page")
    }
}

@MainActor
final class StudioTitleRowTests: XCTestCase {
    func testEveryKindOfOverlayIsARowWithEditShowAndDelete() throws {
        let s = try StudioClient(transport: FakeStudio([polishState])).state()
        let rows = StudioTitleRow.rows(s)
        XCTAssertEqual(rows.map(\.id), ["d1", "l1", "b1", "t1", "c1", "i1", "s1", "m1"], "one list, in the engine's order")
        XCTAssertEqual(rows.map(\.kind), ["design", "lower_third", "banner", "ticker", "countdown", "image", "social", "comment"])
        XCTAssertEqual(rows.map(\.kindLabel), ["Title", "Lower third", "Banner", "News ticker", "Countdown", "Picture", "Social handle", "Comment"])
        for r in rows {
            XCTAssertEqual(r.editID, "studio-title-edit-" + r.id, "every row has Edit")
            XCTAssertEqual(r.togglePress.id, r.on ? "overlay_hide" : "overlay_show")
            XCTAssertEqual(r.togglePress.arg["id"] as? String, r.id)
            XCTAssertEqual(r.deletePress.id, r.isDesign ? "design_delete" : "overlay_delete")
            XCTAssertEqual(r.deletePress.arg["id"] as? String, r.id)
            XCTAssertEqual(r.canDuplicate, r.isDesign)
        }
        XCTAssertEqual(rows.filter(\.on).map(\.id), ["t1"])
    }
    func testThingsThatAreNotOverlaysAreNotRows() throws {
        let s = try StudioClient(transport: FakeStudio([polishState])).state()
        XCTAssertNil(StudioTitleRow(try XCTUnwrap(s.items("scene").first)))
        XCTAssertTrue(StudioTitleRow.rows(.empty).isEmpty)
    }
    func testFieldLabelsAreTheSharedWords() {
        XCTAssertEqual(StudioOverlayKind.fieldLabel("text", kind: "comment"), "Comment")
        XCTAssertEqual(StudioOverlayKind.fieldLabel("text", kind: "banner"), "Text")
        XCTAssertEqual(StudioOverlayKind.fieldLabel("handle", kind: "social"), "Handle")
        XCTAssertEqual(StudioOverlayKind.seconds("2:30"), 150); XCTAssertEqual(StudioOverlayKind.seconds("90"), 90)
        XCTAssertEqual(StudioOverlayKind.typed(durationUs: 150_000_000), "2:30")
    }
}

final class StudioPreviewRequestTests: XCTestCase {
    func testABannersRequestCarriesItsKindAndItsEntranceInMicroseconds() throws {
        let item: [String: Any] = ["kind": "overlay", "id": "b1", "overlay_kind": "banner", "fields": ["title": "Welcome"], "anchor": "top_center",
                                   "anim_in": ["kind": "slide_down", "duration_ms": 400], "anim_out": ["kind": "fade", "duration_ms": 250]]
        let req = StudioModel.previewRequest(overlay: item, width: 1280, moment: "in", atMs: 120, safeArea: "title", transparent: true)
        XCTAssertEqual(req["op"] as? String, "design_preview")
        XCTAssertEqual(req["width"] as? Int, 1280); XCTAssertEqual(req["moment"] as? String, "in"); XCTAssertEqual(req["at_ms"] as? Int, 120)
        XCTAssertEqual(req["safe_area"] as? String, "title"); XCTAssertEqual(req["bg"] as? String, "none")
        let o = try XCTUnwrap(req["overlay"] as? [String: Any])
        XCTAssertEqual(o["kind"] as? String, "banner", "the overlay's own kind, not the state item's")
        XCTAssertNil(o["overlay_kind"])
        XCTAssertEqual((o["fields"] as? [String: String])?["title"], "Welcome"); XCTAssertEqual(o["anchor"] as? String, "top_center")
        let a = try XCTUnwrap(o["anim_in"] as? [String: Any])
        XCTAssertEqual(a["duration_us"] as? Int, 400_000); XCTAssertNil(a["duration_ms"]); XCTAssertEqual(a["kind"] as? String, "slide_down")
        XCTAssertEqual((o["anim_out"] as? [String: Any])?["duration_us"] as? Int, 250_000)
        XCTAssertNoThrow(try JSONSerialization.data(withJSONObject: req), "it is sent as JSON")
    }
    func testADesignedTitlesRequestIsItsStateItemUnchanged() throws {
        let design: [String: Any] = ["layers": [["id": "name", "kind": "text"]], "anim_in": ["kind": "fade", "duration_us": 300_000]]
        let req = StudioModel.previewRequest(overlay: ["kind": "overlay", "id": "d1", "overlay_kind": "design", "design": design])
        let o = try XCTUnwrap(req["overlay"] as? [String: Any])
        XCTAssertEqual(o["kind"] as? String, "design")
        XCTAssertEqual(((o["design"] as? [String: Any])?["anim_in"] as? [String: Any])?["duration_us"] as? Int, 300_000)
        XCTAssertEqual(req["width"] as? Int, 640); XCTAssertEqual(req["moment"] as? String, "hold"); XCTAssertEqual(req["at_ms"] as? Int, 0)
        XCTAssertNil(req["safe_area"]); XCTAssertNil(req["bg"], "opaque unless the canvas asks for a clear background")
    }
    func testAnItemWithNoKindIsTreatedAsADesignedTitle() {
        let req = StudioModel.previewRequest(overlay: ["id": "x"])
        XCTAssertEqual((req["overlay"] as? [String: Any])?["kind"] as? String, "design")
    }
}

@MainActor
final class StudioEditPreviewTests: XCTestCase {
    func testOpeningAnEditorPutsNothingOnAir() async throws {
        let t = FakeStudio([polishState])
        let model = StudioModel(transport: t)
        await model.refresh()
        XCTAssertNil(model.editPreview)
        model.beginEditPreview(overlayID: "b1")
        XCTAssertEqual(model.editPreview?.overlayID, "b1"); XCTAssertEqual(model.editPreview?.onAir, false)
        XCTAssertEqual(t.requests.count, 1, "only the state was asked for: opening the editor sends nothing")
        XCTAssertFalse(t.requests.contains { ["overlay_show", "design_show"].contains(object($0)["id"] as? String ?? "") })
        model.endEditPreview()
        XCTAssertNil(model.editPreview)
    }
    func testAnItemOnAirIsNotDrawnASecondTime() async throws {
        let model = StudioModel(transport: FakeStudio([polishState]))
        await model.refresh()
        model.beginEditPreview(overlayID: "t1")
        XCTAssertEqual(model.editPreview?.onAir, true); XCTAssertNil(model.editPreview?.image, "the program picture already has it")
        let item = try XCTUnwrap(model.state.items("overlay").first { $0.itemID == "t1" }?.raw.foundation as? [String: Any])
        await model.refreshEditPreview(overlay: item, width: 640)
        XCTAssertEqual(model.editPreview?.onAir, true); XCTAssertNil(model.editPreview?.image); XCTAssertEqual(model.editPreview?.unavailable, false)
    }
    func testAHostThatCannotDrawSaysSoAndAnotherItemsPictureIsIgnored() async throws {
        let model = StudioModel(transport: FakeStudio([polishState]))      // this transport has no picture to give
        await model.refresh()
        let banner = try XCTUnwrap(model.state.items("overlay").first { $0.itemID == "b1" }?.raw.foundation as? [String: Any])
        await model.refreshEditPreview(overlay: banner, width: 640)
        XCTAssertNil(model.editPreview, "no editor is open, so nothing is drawn")
        model.beginEditPreview(overlayID: "b1")
        await model.refreshEditPreview(overlay: banner, width: 640)
        XCTAssertEqual(model.editPreview?.unavailable, true); XCTAssertNil(model.editPreview?.image)
        model.beginEditPreview(overlayID: "l1")
        await model.refreshEditPreview(overlay: banner, width: 640)
        XCTAssertEqual(model.editPreview?.overlayID, "l1"); XCTAssertEqual(model.editPreview?.unavailable, false, "the banner's answer is not the lower third's")
    }
    func testTheSampleStudioDrawsThePictureOfTheItemBeingEdited() async throws {
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let item = try XCTUnwrap(model.state.items("overlay").first)
        let on = item.raw["on"]?.bool ?? false
        model.beginEditPreview(overlayID: item.itemID)
        await model.refreshEditPreview(overlay: try XCTUnwrap(item.raw.foundation as? [String: Any]), width: 640, safeArea: "off")
        XCTAssertEqual(model.editPreview?.onAir, on)
        if on { XCTAssertNil(model.editPreview?.image) } else { XCTAssertEqual(model.editPreview?.image?.width, 640) }
    }
}

@MainActor
final class TitleEditSessionTests: XCTestCase {
    private func edits(_ t: FakeStudio, _ op: String = "overlay_edit") -> [[String: Any]] {
        t.requests.map(object).filter { $0["op"] as? String == "press" && $0["id"] as? String == op }.compactMap { $0["arg"] as? [String: Any] }
    }

    func testTheSessionKnowsItsKindAndItsTabs() async {
        let model = StudioModel(transport: FakeStudio([polishState]))
        await model.refresh()
        let banner = TitleEditSession(model: model, overlayID: "b1")
        XCTAssertEqual(banner.kind, "banner"); XCTAssertFalse(banner.isDesign); XCTAssertFalse(banner.isOn)
        XCTAssertEqual(banner.tabs.map(\.rawValue), ["text", "look", "position", "timing"])
        XCTAssertEqual(model.editPreview?.overlayID, "b1", "opening the session opens the edit canvas")
        let design = TitleEditSession(model: model, overlayID: "d1", begin: false)
        XCTAssertEqual(design.tabs.map(\.rawValue), ["text", "look", "position", "timing", "layers"])
        XCTAssertEqual(design.tabs.map(\.title), ["Text", "Look", "Position", "Timing", "Layers"])
        XCTAssertEqual(model.editPreview?.overlayID, "b1", "a session that has not begun leaves the canvas alone")
    }

    func testTypingIsDrawnAtOnceAndSentOnceAfterAPause() async throws {
        let t = FakeStudio([polishState, polishState, polishState])
        let model = StudioModel(transport: t)
        await model.refresh()
        let session = TitleEditSession(model: model, overlayID: "b1")
        session.debounce = .milliseconds(60)
        for words in ["H", "He", "Hello"] { session.edit(["fields": ["title": words]], .soon) }
        XCTAssertEqual(session.draft?.raw["fields"]?["title"]?.string, "Hello", "the canvas has the words before the engine does")
        XCTAssertTrue(edits(t).isEmpty, "nothing is sent while the keys are still going down")
        try await Task.sleep(for: .milliseconds(600))
        let sent = edits(t)
        XCTAssertEqual(sent.count, 1, "one edit for the burst")
        XCTAssertEqual(sent.first?["id"] as? String, "b1")
        XCTAssertEqual((sent.first?["fields"] as? [String: String])?["title"], "Hello")
        XCTAssertTrue(session.local.isEmpty, "once the engine has it the draft is the state again")
    }

    func testLeavingAFieldSendsAtOnceAndOnlyOnce() async throws {
        let t = FakeStudio([polishState, polishState, polishState])
        let model = StudioModel(transport: t)
        await model.refresh()
        let session = TitleEditSession(model: model, overlayID: "b1")
        session.debounce = .milliseconds(60)
        session.edit(["fields": ["title": "Welcome back"]], .soon)
        await session.flush()
        XCTAssertEqual(edits(t).count, 1)
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertEqual(edits(t).count, 1, "the pause that follows does not send it again")
    }

    func testASliderPreviewsWhileItMovesAndCommitsWhenLetGo() async throws {
        let t = FakeStudio([polishState, polishState, polishState])
        let model = StudioModel(transport: t)
        await model.refresh()
        let session = TitleEditSession(model: model, overlayID: "b1")
        for v in [70.0, 60.0, 52.0] { session.edit(["size_pct": v], .preview) }
        XCTAssertEqual(session.draft?.raw["size_pct"]?.double, 52)
        try await Task.sleep(for: .milliseconds(250))
        XCTAssertTrue(edits(t).isEmpty, "a drag draws, it does not send")
        session.edit(["size_pct": 52.0], .now)
        await session.flush()
        XCTAssertEqual(edits(t).count, 1); XCTAssertEqual(edits(t).first?["size_pct"] as? Double, 52)
    }

    func testADesignedTitleIsEditedWithItsOwnOperations() async throws {
        let t = FakeStudio([polishState, polishState, polishState, polishState])
        let model = StudioModel(transport: t)
        await model.refresh()
        let session = TitleEditSession(model: model, overlayID: "d1")
        session.edit(["anchor": "top_left"], .soon); session.editLayer("name", ["text": "Ada"], .soon)
        await session.flush()
        XCTAssertTrue(edits(t).isEmpty)
        XCTAssertEqual(edits(t, "design_edit").first?["anchor"] as? String, "top_left")
        let layer = try XCTUnwrap(edits(t, "design_layer_edit").first)
        XCTAssertEqual(layer["layer"] as? String, "name"); XCTAssertEqual((layer["patch"] as? [String: String])?["text"], "Ada")
    }

    func testClosingSendsWhatIsWaitingAndTakesTheCanvasAway() async throws {
        let t = FakeStudio([polishState, polishState, polishState])
        let model = StudioModel(transport: t)
        await model.refresh()
        let session = TitleEditSession(model: model, overlayID: "b1")
        session.debounce = .seconds(5)
        session.edit(["fields": ["title": "Last words"]], .soon)
        await session.close()
        XCTAssertEqual(edits(t).count, 1); XCTAssertNil(model.editPreview)
    }

    func testTheDraftKeepsTheStateItemsOwnNames() {
        let banner: [String: Any] = ["overlay_kind": "banner", "fields": ["title": "A", "subtitle": "B"], "anim_in": ["kind": "fade", "duration_ms": 400, "duration_us": 400_000]]
        let b = TitleEditSession.applied(["fields": ["title": "C"], "anim_in": ["kind": "slide_left", "duration_ms": 250]], to: banner)
        XCTAssertEqual(b["fields"] as? [String: String], ["title": "C", "subtitle": "B"], "a field edit keeps the other fields")
        let a = b["anim_in"] as? [String: Any]
        XCTAssertEqual(a?["kind"] as? String, "slide_left"); XCTAssertEqual(a?["duration_ms"] as? Int, 250); XCTAssertNil(a?["duration_us"])
        let design: [String: Any] = ["overlay_kind": "design", "design": ["anim_in": ["kind": "fade", "duration_us": 300_000]]]
        let d = TitleEditSession.applied(["anim_in": ["duration_ms": 500]], to: design)
        let da = (d["design"] as? [String: Any])?["anim_in"] as? [String: Any]
        XCTAssertEqual(da?["duration_us"] as? Int, 500_000); XCTAssertEqual(da?["kind"] as? String, "fade")
        let merged = TitleEditSession.merged(["ticker": ["speed_pct": 80]], into: ["ticker": ["direction": "left"], "opacity": 1.0])
        XCTAssertEqual((merged["ticker"] as? [String: Any])?.count, 2); XCTAssertEqual(merged["opacity"] as? Double, 1)
    }
}

@MainActor
final class StudioMessageKindTests: XCTestCase {
    func testAHintIsAHintAndARefusalIsAnError() async {
        let model = StudioModel(transport: FakeStudio([polishState, #"{"ok":false,"error":"No encoder."}"#, polishState]))
        await model.refresh()
        await model.showMessage("Add a destination first.")
        XCTAssertEqual(model.message, "Add a destination first."); XCTAssertEqual(model.messageKind, .hint)
        await model.press("record")
        XCTAssertEqual(model.message, "No encoder."); XCTAssertEqual(model.messageKind, .error)
        await model.showMessage("Could not read that file.", kind: .error)
        XCTAssertEqual(model.messageKind, .error)
        await model.showMessage("Pick a scene first")
        XCTAssertEqual(model.messageKind, .hint, "a hint after an error is drawn as a hint")
        XCTAssertEqual(StudioMessageKind.hint.rawValue, "hint"); XCTAssertEqual(StudioMessageKind.error.rawValue, "error")
    }
}

final class StudioDestinationRowTests: XCTestCase {
    private func row(_ id: String, _ state: String, selected: Bool = true) -> StudioDestinationRow {
        StudioDestinationRow(JSONValue(any: ["id": id, "name": id.capitalized, "kind": "rtmp", "state": state, "selected": selected, "keySet": true, "kbps": 4500.0, "dropped": 2.0]))
    }
    func testTheStateIsSaidInTheSameWordsEverywhere() {
        XCTAssertEqual(["idle", "connecting", "live", "reconnecting", "error"].map { row("a", $0).stateLabel }, ["Ready", "Starting…", "On air", "Reconnecting…", "Problem"])
        XCTAssertEqual(row("a", "live").kbps, 4500); XCTAssertEqual(row("a", "live").dropped, 2); XCTAssertEqual(row("main", "idle").name, "Main")
    }
    func testADestinationThatIsSendingCanBeStoppedButNotRemoved() {
        for state in ["connecting", "live", "reconnecting"] { XCTAssertTrue(row("a", state).isLive); XCTAssertFalse(row("a", state).canRemove) }
        for state in ["idle", "error"] { XCTAssertFalse(row("a", state).isLive); XCTAssertTrue(row("a", state).canRemove) }
        XCTAssertEqual(row("a", "live").stopPress.id, "stream_stop"); XCTAssertEqual(row("a", "live").stopPress.arg["id"] as? String, "a")
        XCTAssertEqual(row("a", "idle").removePress.id, "stream_dest_remove"); XCTAssertEqual(row("a", "idle").removePress.arg["id"] as? String, "a")
    }
    func testIncludeInGoLiveSendsTheNewSelection() {
        let rows = [row("a", "idle"), row("b", "idle"), row("c", "idle", selected: false)]
        let off = StudioDestinationRow.selectPress("b", on: false, among: rows)
        XCTAssertEqual(off.id, "stream_select"); XCTAssertEqual(off.arg["ids"] as? [String], ["a"])
        let on = StudioDestinationRow.selectPress("c", on: true, among: rows)
        XCTAssertNil(on.arg["ids"], "every destination chosen is said as no list at all")
        let none = StudioDestinationRow.selectPress("a", on: false, among: [row("a", "idle")])
        XCTAssertEqual(none.arg["ids"] as? [String], [])
    }
    func testMissingFieldsReadAsAReadyChosenDestination() {
        let r = StudioDestinationRow(JSONValue(any: ["id": "x"]))
        XCTAssertEqual(r.name, "x"); XCTAssertEqual(r.stateLabel, "Ready"); XCTAssertTrue(r.selected); XCTAssertTrue(r.canRemove)
    }
}

/// Owner decision 2026-12-17: panels float. The picture fills the room between the persistent bars whether a panel is open or
/// not; the panel lies over the picture; the controls and the strip are never under it.
final class StudioFloatingPanelTests: XCTestCase {
    static let windows = [CGSize(width: 1280, height: 800), CGSize(width: 1024, height: 768), CGSize(width: 1728, height: 1080), CGSize(width: 834, height: 1194)]

    func testThePictureKeepsItsRoomWhenAPanelOpens() {
        for w in Self.windows {
            let picture = StudioStage.pictureArea(in: w)
            XCTAssertEqual(picture.minX, StudioTheme.s1); XCTAssertEqual(picture.minY, StudioStage.top)
            XCTAssertEqual(picture.maxX, w.width - StudioStage.railWidth - StudioTheme.s2, "it ends beside the rail, the one bar on its right")
            XCTAssertEqual(picture.maxY, w.height - StudioStage.bottom)
            XCTAssertTrue(picture.intersects(StudioStage.panelFrame(in: w)), "an open panel lies over the picture, not beside it")
        }
    }

    func testThePanelFloatsInsideTheWindowBesideTheRail() {
        for w in Self.windows {
            let panel = StudioStage.panelFrame(in: w)
            XCTAssertEqual(panel.width, 392)
            XCTAssertEqual(panel.maxX, w.width - StudioTheme.s1 - StudioStage.railWidth - StudioTheme.s1, "the rail stays uncovered")
            XCTAssertGreaterThanOrEqual(panel.minY, StudioStage.top, "under the top bar")
            XCTAssertLessThanOrEqual(panel.maxY, w.height)
            XCTAssertGreaterThan(panel.minX, StudioStage.pictureArea(in: w).minX, "part of the picture is always clear of the panel")
        }
    }

    func testRecordGoLiveAndTheStripAreNeverUnderThePanel() {
        for w in Self.windows {
            let open = StudioStage.barsArea(in: w, panelOpen: true), closed = StudioStage.barsArea(in: w, panelOpen: false)
            XCTAssertLessThanOrEqual(open.maxX, StudioStage.panelFrame(in: w).minX - StudioTheme.s1, "the bars sit beside an open panel")
            XCTAssertGreaterThanOrEqual(open.width, StudioTheme.goLiveMinWidth, "Go Live still fits")
            XCTAssertEqual(closed.maxX, StudioStage.pictureArea(in: w).maxX, "with no panel they are as wide as the picture's room")
            XCTAssertEqual(closed.minY, StudioStage.pictureArea(in: w).maxY, "and directly under it")
        }
    }

    /// The shell lays the picture out from `StudioStage` alone: nothing about the picture depends on the panel.
    func testTheShellTakesNoRoomFromThePictureForAPanel() throws {
        let shell = try String(contentsOf: StudioSourceScanTests.apple.appendingPathComponent("SnapEyeKit/Sources/SnapEyeKit/StudioShell.swift"), encoding: .utf8)
        XCTAssertFalse(shell.contains("stageTrailing"), "the inset that grew with an open panel is gone")
        XCTAssertTrue(shell.contains(".padding(.trailing, StudioStage.trailing)"), "the picture's right inset is the rail's, always")
        XCTAssertTrue(shell.contains("StudioStage.barsTrailing(panelOpen: panel != nil)"), "only the bars move beside the panel")
        let editor = try String(contentsOf: StudioSourceScanTests.apple.appendingPathComponent("SnapEyeKit/Sources/SnapEyeKit/TitleEditor.swift"), encoding: .utf8)
        XCTAssertTrue(editor.contains(".overlay(alignment: .topLeading) { badge"), "the edit badge is on the side away from the panel")
    }
}

/// Owner decision 2026-12-17: neutral wording. No string of the Apple apps names another company's product. Apple's own
/// system features are allowed in the Apple apps; open protocol acronyms (RTMP, SRT, WHIP) are not names and are not checked.
final class StudioNeutralWordingTests: XCTestCase {
    /// Names only: a word that is also an ordinary word in some language (windows, edge, zoom, teams) is not listed, because
    /// a label such as "All windows" names no product.
    static let names = ["blackhole", "soundflower", "vb-cable", "youtube", "twitch", "facebook", "linkedin", "instagram", "tiktok", "vimeo", "skype", "discord",
                        "stream deck", "elgato", "blackmagic", "reolink", "dahua", "hikvision", "ptzoptics", "logitech", "powerpoint", "chromecast", "miracast",
                        "android", "chrome", "firefox", "google", "microsoft", "adobe", "dropbox", "ndi"]

    /// The names found in a text as whole words, whatever their case: "Monochrome" has no "chrome" in it, and "NDI" is found
    /// between characters of a script without spaces ("映像をNDIで"). A Latin letter on either side means another word.
    static func namesFound(in text: String) -> [String] {
        names.filter { name in
            let pattern = "(?<![\\p{Latin}])" + NSRegularExpression.escapedPattern(for: name) + "(?![\\p{Latin}])"
            return text.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
        }
    }

    func testNamesAreMatchedAsWholeWords() {
        XCTAssertEqual(Self.namesFound(in: "Monochrome"), [])
        XCTAssertEqual(Self.namesFound(in: "Candid shots and bandit Ündinen"), [])
        XCTAssertEqual(Self.namesFound(in: "Send the picture out as NDI"), ["ndi"])
        XCTAssertEqual(Self.namesFound(in: "映像をNDIで送出"), ["ndi"])
        XCTAssertEqual(Self.namesFound(in: "Open it in Chrome."), ["chrome"])
        XCTAssertEqual(Self.namesFound(in: "Install a virtual cable such as BlackHole first."), ["blackhole"])
    }

    func testNoCatalogStringNamesAnotherCompanysProduct() throws {
        var hits: [String] = []
        for file in ["Localization/Localizable.xcstrings", "iOS/Resources/InfoPlist.xcstrings", "macOS/App/Resources/InfoPlist.xcstrings"] {
            let data = try Data(contentsOf: StudioSourceScanTests.apple.appendingPathComponent(file))
            let strings = ((try JSONSerialization.jsonObject(with: data) as? [String: Any])?["strings"] as? [String: Any]) ?? [:]
            XCTAssertFalse(strings.isEmpty, file)
            for (key, entry) in strings {
                let localizations = ((entry as? [String: Any])?["localizations"] as? [String: Any]) ?? [:]
                let values = localizations.values.compactMap { (($0 as? [String: Any])?["stringUnit"] as? [String: Any])?["value"] as? String }
                for text in [key] + values {
                    for name in Self.namesFound(in: text) { hits.append("\(file): \(name) in \"\(text)\"") }
                }
            }
        }
        XCTAssertTrue(hits.isEmpty, hits.sorted().joined(separator: "\n"))
    }

    /// The network video output keeps its wire id and is shown by what it does, in the toggle, the "Shows on" lists and the
    /// App Store build's note.
    func testTheNetworkVideoOutputIsShownWithoutAProductName() throws {
        XCTAssertEqual(StudioOverlayKind.outputKeys.first { $0.0 == "ndi" }?.1, "Network video")
        XCTAssertEqual(BugMark.outputNames.first { $0.id == "ndi" }?.label, "Network video")
        for (_, label) in StudioOverlayKind.outputKeys { XCTAssertEqual(Self.namesFound(in: label), [], label) }
        for o in BugMark.outputNames { XCTAssertEqual(Self.namesFound(in: o.label), [], o.label) }
        let shell = try String(contentsOf: StudioSourceScanTests.apple.appendingPathComponent("SnapEyeKit/Sources/SnapEyeKit/StudioShell.swift"), encoding: .utf8)
        XCTAssertTrue(shell.contains("Toggle(\"Send the picture to other apps on this network\""))
        XCTAssertTrue(shell.contains("model.press(\"stream_ndi\""), "the engine's command keeps its name")
        let flavour = try String(contentsOf: StudioSourceScanTests.apple.appendingPathComponent("macOS/App/BuildFlavour.swift"), encoding: .utf8)
        XCTAssertTrue(flavour.contains("tr(\"network video to and from other apps\")"))
        XCTAssertFalse(flavour.contains("append(\"NDI\")"))
    }

    /// A layer's size has controls in the inspector, so the grip on the picture (which a floating panel can cover) is never the only way.
    func testALayersSizeCanBeSetInTheInspector() throws {
        let editor = try String(contentsOf: StudioSourceScanTests.apple.appendingPathComponent("SnapEyeKit/Sources/SnapEyeKit/TitleEditor.swift"), encoding: .utf8)
        for id in ["studio-title-layer-width", "studio-title-layer-height"] { XCTAssertTrue(editor.contains(id), id) }
    }

    /// The "Add a title or overlay" grid: as many equal columns as the panel is wide, every chip placed (none left for later),
    /// rows as tall as their tallest chip.
    func testTheAddGridPlacesEveryChipInEqualColumns() {
        XCTAssertEqual(StudioAdaptiveGrid.columns(width: 326, minimum: 140, spacing: 8), 2, "a phone sheet and the wide panel: two columns")
        XCTAssertEqual(StudioAdaptiveGrid.columns(width: 120, minimum: 140, spacing: 8), 1, "never fewer than one")
        XCTAssertEqual(StudioAdaptiveGrid.columns(width: 700, minimum: 140, spacing: 8), 4, "a phone on its side")
        // 20 designs with a picture (92 tall) and 7 overlays without one (32 tall): 27 chips in two columns.
        let placed = StudioAdaptiveGrid.frames(width: 326, minimum: 140, spacing: 8, count: 27) { i, _ in i < 20 ? 92 : 32 }
        XCTAssertEqual(placed.frames.count, 27, "every chip has a place")
        XCTAssertEqual(placed.frames[0].width, 159, accuracy: 0.01)
        XCTAssertEqual(placed.frames[1].minX, 167, accuracy: 0.01)
        XCTAssertEqual(placed.frames[20].minY, 10 * 100, accuracy: 0.01, "the overlays start under the ten rows of designs")
        XCTAssertEqual(placed.frames[26].minY, 1000 + 3 * 40, accuracy: 0.01, "the last chip is alone on its row")
        XCTAssertEqual(placed.height, 1000 + 3 * 40 + 32, accuracy: 0.01)
        XCTAssertEqual(StudioAdaptiveGrid.frames(width: 326, minimum: 140, spacing: 8, count: 0) { _, _ in 0 }.height, 0)
    }

    /// Every "…" menu goes through the one menu view. On iPhone and iPad its menu belongs to a UIKit button that keeps it while
    /// the list around it redraws (a SwiftUI menu open in a phone's panel sheet never came to rest); on the Mac it is the
    /// system's own borderless menu.
    func testEveryMoreMenuGoesThroughTheOneMenuView() throws {
        let kit = StudioSourceScanTests.apple.appendingPathComponent("SnapEyeKit/Sources/SnapEyeKit")
        let design = try String(contentsOf: kit.appendingPathComponent("Design.swift"), encoding: .utf8)
        let menu = try XCTUnwrap(design.range(of: "public struct StudioStableMenu"))
        let end = try XCTUnwrap(design.range(of: "struct StudioMenuButtonHost"))
        let body = String(design[menu.lowerBound..<end.lowerBound])
        XCTAssertTrue(body.contains("StudioMenuButtonHost(label: label, id: id, items: items)"), "on touch devices the menu is the UIKit button's")
        XCTAssertTrue(body.contains("showsMenuAsPrimaryAction = true"), "a tap opens it")
        XCTAssertTrue(body.contains(".menuStyle(.borderlessButton)"), "and it is borderless on the Mac")
        XCTAssertEqual(body.components(separatedBy: "Menu {").count - 1, 1, "one SwiftUI menu, for the Mac only")
        for file in ["TitleEditor.swift", "StudioShell.swift"] {
            let text = try String(contentsOf: kit.appendingPathComponent(file), encoding: .utf8)
            for line in text.split(separator: "\n") where line.contains("-more-") && line.contains("accessibilityIdentifier") {
                XCTFail("a \"…\" menu outside StudioMoreMenu / StudioStableMenu in \(file): \(line.trimmingCharacters(in: .whitespaces).prefix(120))")
            }
            XCTAssertNil(text.range(of: #"(?<![A-Za-z.])Menu\s*[({]"#, options: .regularExpression), "\(file) builds a menu of its own")
        }
    }

    /// A menu is built again only when it would look different: not when only what its items do has changed.
    @MainActor func testAMenusLookIsItsTitlesPicturesAndStates() {
        var pressed = ""
        let a = [StudioMenuItem("Duplicate") { pressed = "a" }, StudioMenuItem("Delete…", destructive: true) { pressed = "a" }]
        let sameLook = [StudioMenuItem("Duplicate") { pressed = "b" }, StudioMenuItem("Delete…", destructive: true) { pressed = "b" }]
        XCTAssertEqual(StudioMenuItem.look(a), StudioMenuItem.look(sameLook))
        XCTAssertNotEqual(StudioMenuItem.look(a), StudioMenuItem.look(Array(a.dropFirst())), "an item fewer")
        XCTAssertNotEqual(StudioMenuItem.look(a), StudioMenuItem.look([a[0], StudioMenuItem("Delete…") {}]), "no longer destructive")
        XCTAssertNotEqual(StudioMenuItem.look(a), StudioMenuItem.look([a[0], StudioMenuItem("Delete…", destructive: true, enabled: false) {}]), "switched off")
        XCTAssertNotEqual(StudioMenuItem.look(a), StudioMenuItem.look([a[0], StudioMenuItem("Delete…", systemImage: "trash", destructive: true) {}]), "a picture added")
        XCTAssertNotEqual(StudioMenuItem.look([StudioMenuItem("ab") {}, StudioMenuItem("c") {}]), StudioMenuItem.look([StudioMenuItem("a") {}, StudioMenuItem("bc") {}]), "titles do not run together")
        sameLook[1].action()
        XCTAssertEqual(pressed, "b")
    }

    func testTheVirtualMicrophoneMessageNamesNoProduct() throws {
        let window = try String(contentsOf: StudioSourceScanTests.apple.appendingPathComponent("macOS/App/StudioWindow.swift"), encoding: .utf8)
        XCTAssertTrue(window.contains("tr(\"No audio output device found. Install a virtual audio cable first.\")"))
    }
}
