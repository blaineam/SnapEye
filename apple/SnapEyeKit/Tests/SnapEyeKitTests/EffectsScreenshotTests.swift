#if os(macOS)
import XCTest
import SwiftUI
import AppKit
@testable import SnapEyeKit

/// The Effects panel drawn from the real views over the pretend engine (it frames five pretend sources and offers none of the
/// engine's own pictures): the Mac panel, the phone sheet in portrait and landscape, on air, cropped and turned, and empty.
/// Set SNAPEYE_EFFECTS_GALLERY to a folder to keep the pictures (CI uploads them as `effects-gallery-kit`); without it the test
/// still draws each one and checks it is not blank.
@MainActor
final class EffectsScreenshotTests: XCTestCase {
    func snapshot<V: View>(_ view: V, size: CGSize) async throws -> NSImage {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height))
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: .darkAqua)
        win.contentView = hosting
        win.displayIfNeeded()
        // The panel fetches its pictures on a task of its own: give it time to arrive and draw.
        for _ in 0..<12 { try await Task.sleep(for: .milliseconds(150)); hosting.layoutSubtreeIfNeeded() }
        let rep = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        let image = NSImage(size: size); image.addRepresentation(rep)
        return image
    }

    func model(_ setUp: (StudioDemoTransport) -> Void = { _ in }, presses: [[String: Any]] = [], pick: String? = nil) async -> StudioModel {
        let t = StudioDemoTransport()
        setUp(t)
        let m = StudioModel(transport: t)
        for p in presses { await m.press("source_orient", arg: p) }
        await m.refresh()
        m.effectsSource = pick
        return m
    }

    /// The phone's sheet: the title bar and the panel body, at a phone's size.
    /// The phone's sheet: an inline title bar (44 pt, 32 in landscape) over the panel body.
    func phone(_ m: StudioModel, size: CGSize) -> some View {
        let host = StudioView(model: m, pictures: StudioPictures(), mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: .compact)
        return VStack(spacing: 0) {
            ZStack { Text(StudioPanel.effects.title).font(.headline); HStack { Spacer(); Text("Done").font(.headline).foregroundStyle(StudioTheme.accent) } }
                .padding(.horizontal, 16).frame(height: size.width > size.height ? 32 : 44)
            host.panelBody(.effects)
        }
        .background(StudioTheme.surface)
        .studioDark()
    }

    func wide(_ m: StudioModel, size: CGSize) -> some View {
        let pictures = StudioPictures(program: StudioDemoTransport.testPicture(0), preview: StudioDemoTransport.testPicture(1))
        return StudioView(model: m, pictures: pictures, mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: .wide, initialPanel: .effects)
    }

    func keep(_ image: NSImage, _ name: String) throws {
        XCTAssertGreaterThan(distinctColours(image), 20, "\(name) is not blank")
        guard let dir = ProcessInfo.processInfo.environment["SNAPEYE_EFFECTS_GALLERY"] else { return }
        let out = URL(fileURLWithPath: dir)
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        let rep = try XCTUnwrap(image.tiffRepresentation.flatMap(NSBitmapImageRep.init(data:)))
        try XCTUnwrap(rep.representation(using: .png, properties: [:])).write(to: out.appendingPathComponent(name + ".png"))
    }

    func distinctColours(_ image: NSImage) -> Int {
        guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return 0 }
        let w = 48, h = 48
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        var seen = Set<UInt32>()
        for i in stride(from: 0, to: px.count, by: 4) { seen.insert(UInt32(px[i]) << 16 | UInt32(px[i + 1]) << 8 | UInt32(px[i + 2])) }
        return seen.count
    }

    static let framed: [[String: Any]] = [["source": "cam1", "turn_by": 90], ["source": "cam1", "crop": ["left": 0.12, "right": 0.08, "top": 0.1, "bottom": 0.2]]]

    func testTheEffectsPanelDrawsOnEverySize() async throws {
        let portrait = CGSize(width: 390, height: 844 - 100), landscape = CGSize(width: 844, height: 390)
        try keep(try await snapshot(phone(await model(), size: portrait), size: portrait), "effects-kit-iphone-portrait")
        try keep(try await snapshot(phone(await model(presses: Self.framed), size: portrait), size: portrait), "effects-kit-iphone-portrait-cropped")
        try keep(try await snapshot(phone(await model(), size: landscape), size: landscape), "effects-kit-iphone-landscape")
        try keep(try await snapshot(phone(await model(presses: Self.framed), size: landscape), size: landscape), "effects-kit-iphone-landscape-cropped")
        let small = CGSize(width: 375, height: 667 - 100), smallSide = CGSize(width: 667, height: 375)
        try keep(try await snapshot(phone(await model(), size: small), size: small), "effects-kit-iphone-se-portrait")
        try keep(try await snapshot(phone(await model(), size: smallSide), size: smallSide), "effects-kit-iphone-se-landscape")
        let mac = CGSize(width: 1280, height: 800)
        try keep(try await snapshot(wide(await model(), size: mac), size: mac), "effects-mac-panel")
        try keep(try await snapshot(wide(await model(presses: Self.framed), size: mac), size: mac), "effects-mac-panel-cropped")
        let ipad = CGSize(width: 1194, height: 834)
        try keep(try await snapshot(wide(await model(), size: ipad), size: ipad), "effects-kit-ipad-landscape")
        try keep(try await snapshot(phone(await model(pick: "wide"), size: portrait), size: portrait), "effects-onair")
        try keep(try await snapshot(phone(await model({ $0.effectsSources = false }), size: portrait), size: portrait), "effects-empty")
    }
}
#endif
