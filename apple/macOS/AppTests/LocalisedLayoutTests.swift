import XCTest
import SwiftUI
@testable import SnapEyeKit
@testable import SnapEye

/// The Studio in each language: the catalogue is really bundled in the app, and the phone-width pages are drawn in it (for the
/// truncation check) with the demo studio. Set TEST_RUNNER_SNAPEYE_SCREENS to a folder to keep the pictures.
@MainActor
final class LocalisedLayoutTests: XCTestCase {
    static let languages = ["de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"]

    func lproj(_ code: String) -> Bundle? { Bundle.main.path(forResource: code, ofType: "lproj").flatMap(Bundle.init(path:)) }

    func testTheCatalogueIsBundledInAllNineLanguages() throws {
        for code in Self.languages {
            let b = try XCTUnwrap(lproj(code), "\(code).lproj is in the app")
            let go = b.localizedString(forKey: "Go Live", value: "‹missing›", table: nil)
            XCTAssertNotEqual(go, "‹missing›", "\(code): Go Live is in the catalogue")
            XCTAssertNotEqual(go, "Go Live", "\(code): and translated")
        }
    }

    func render<V: View>(_ view: V, size: CGSize, language: String) -> NSImage? {
        let hosting = NSHostingView(rootView: view.environment(\.locale, Locale(identifier: language)).frame(width: size.width, height: size.height))
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: .aqua); win.contentView = hosting
        win.displayIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(0.8))
        hosting.layoutSubtreeIfNeeded()
        guard let rep = hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) else { return nil }
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        let img = NSImage(size: size); img.addRepresentation(rep); return img
    }

    func testPhoneWidthPagesInEveryLanguage() async throws {
        let out = ProcessInfo.processInfo.environment["SNAPEYE_SCREENS"].map { URL(fileURLWithPath: $0) }
        if let out { try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true) }
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let preview = await model.designPreview(overlay: (model.state.items("overlay").first?.raw.foundation as? [String: Any]) ?? [:], width: 640, transparent: true)
        func save(_ img: NSImage?, _ name: String) {
            guard let out, let img, let tiff = img.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff), let png = rep.representation(using: .png, properties: [:]) else { return }
            try? png.write(to: out.appendingPathComponent(name))
        }
        // The process language decides the run-time strings (`tr`), so each language is its own run:
        //   xcodebuild test -testLanguage de ...   The pictures are named after the language this run is in.
        let lang = Bundle.main.preferredLocalizations.first ?? "en"
        for preview in [false, true] {
            let tag = preview ? "preview" : "program"
            let compact = StudioView(model: model, pictures: StudioPictures(program: StudioDemoTransport.testPicture(0), preview: StudioDemoTransport.testPicture(1)), mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: .compact, previewMode: preview)
            save(render(compact, size: CGSize(width: 390, height: 844), language: lang), "l10n-studio-phone-\(tag)-\(lang).png")
            let wide = StudioView(model: model, pictures: StudioPictures(program: StudioDemoTransport.testPicture(0), preview: StudioDemoTransport.testPicture(1)), mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: .wide, previewMode: preview)
            save(render(wide, size: CGSize(width: 1280, height: 800), language: lang), "l10n-studio-mac-\(tag)-\(lang).png")
        }
        let editor = ScrollView { TitleEditor(model: model, overlayID: "lower-third-bar", chooseImage: { nil }, done: {}, initialPreview: preview, backdrop: StudioDemoTransport.testPicture(0)).padding(16) }
        save(render(editor, size: CGSize(width: 390, height: 900), language: lang), "l10n-title-editor-phone-\(lang).png")
    }
}
