#if os(macOS)
import XCTest
import SwiftUI
import AppKit
@testable import SnapEyeKit

/// Renders every Studio panel at Mac, iPad and iPhone sizes, light and dark, from the real views over a pretend engine.
/// The images are the owner's review gallery (design/screens/); set SNAPEYE_SCREENS to a folder to write them. Without it
/// the test still renders everything and checks that each picture is not blank.
@MainActor
final class ScreenshotTests: XCTestCase {
    struct Device { var name: String; var size: CGSize; var layout: StudioLayout }
    static let devices = [Device(name: "mac", size: CGSize(width: 1280, height: 800), layout: .wide),
                          Device(name: "ipad", size: CGSize(width: 1024, height: 768), layout: .wide),
                          Device(name: "iphone", size: CGSize(width: 390, height: 844), layout: .compact)]

    /// The real views in a real (offscreen) window, so AppKit-backed controls (menus, pickers, scroll views) draw as they do on a
    /// Mac. (SwiftUI's ImageRenderer cannot draw those: it leaves placeholders.) Note: iPad and iPhone sizes are the same views at
    /// those sizes with Mac controls; the iOS look of the controls is checked on the simulator by the iOS app's own tests.
    func snapshot<V: View>(_ view: V, size: CGSize, dark: Bool) throws -> NSImage {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height))
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        win.contentView = hosting
        win.displayIfNeeded()
        hosting.layoutSubtreeIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(0.35))      // let SwiftUI and the demo state settle
        hosting.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        let image = NSImage(size: size); image.addRepresentation(rep)
        return image
    }

    func render(_ device: Device, panel: StudioPanel?, dark: Bool) async throws -> NSImage {
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let ids = ["wide", "cam1", "closeup", "guest", "slides"]
        var thumbs: [String: CGImage] = [:]
        for (i, id) in ids.enumerated() { thumbs[id] = StudioDemoTransport.testPicture(i, size: CGSize(width: 320, height: 180)) }
        let pictures = StudioPictures(program: StudioDemoTransport.testPicture(0), preview: StudioDemoTransport.testPicture(1), thumbs: thumbs)
        let view = StudioView(model: model, pictures: pictures, cameras: [StudioCamera(id: "c", name: "Built-in camera", on: true)],
                              mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: device.layout,
                              initialPanel: device.layout == .wide ? panel : nil)
        return try snapshot(view, size: device.size, dark: dark)
    }

    /// A phone shows panels as a sheet; the gallery shows each panel's content in a phone-sized frame.
    func renderPhonePanel(_ panel: StudioPanel, dark: Bool) async throws -> NSImage {
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let host = StudioView(model: model, pictures: StudioPictures(), mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: .compact)
        let view = VStack(spacing: 0) {
            Text(panel.title).font(.headline).padding()
            host.panelBody(panel)
        }.background(SE.bg)
        return try snapshot(view, size: CGSize(width: 390, height: 844), dark: dark)
    }

    func png(_ image: NSImage) throws -> Data {
        let rep = try XCTUnwrap(image.tiffRepresentation.flatMap(NSBitmapImageRep.init(data:)))
        return try XCTUnwrap(rep.representation(using: .png, properties: [:]))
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

    func testEveryPanelRendersOnEveryDeviceLightAndDark() async throws {
        let out = ProcessInfo.processInfo.environment["SNAPEYE_SCREENS"].map { URL(fileURLWithPath: $0) }
        if let out { try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true) }
        var made = 0
        for dark in [false, true] {
            let scheme = dark ? "dark" : "light"
            for device in Self.devices {
                let main = try await render(device, panel: nil, dark: dark)
                XCTAssertGreaterThan(distinctColours(main), 8, "\(device.name) \(scheme): not blank")
                if let out { try png(main).write(to: out.appendingPathComponent("studio-\(device.name)-\(scheme).png")) }
                made += 1
                for panel in StudioPanel.allCases {
                    let img = device.layout == .wide ? try await render(device, panel: panel, dark: dark) : try await renderPhonePanel(panel, dark: dark)
                    XCTAssertGreaterThan(distinctColours(img), 6, "\(device.name) \(panel.rawValue) \(scheme): not blank")
                    if let out { try png(img).write(to: out.appendingPathComponent("studio-\(device.name)-\(panel.rawValue)-\(scheme).png")) }
                    made += 1
                }
            }
        }
        XCTAssertEqual(made, 2 * 3 * (1 + StudioPanel.allCases.count))
    }

    /// The About/support rows as they appear in Settings (Mac window and the iOS sheet use the same view).
    func testSettingsAboutSectionsRender() throws {
        let out = ProcessInfo.processInfo.environment["SNAPEYE_SCREENS"].map { URL(fileURLWithPath: $0) }
        if let out { try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true) }
        for dark in [false, true] {
            let view = Form {
                Section("General") { Toggle("Open at login", isOn: .constant(true)) }
                SnapEyeAboutSections()
            }.formStyle(.grouped)
            let img = try snapshot(view, size: CGSize(width: 460, height: 900), dark: dark)
            XCTAssertGreaterThan(distinctColours(img), 8, "settings about sections not blank")
            if let out { try png(img).write(to: out.appendingPathComponent("settings-about-\(dark ? "dark" : "light").png")) }
        }
    }

    /// A host with pretend devices, to render the mixer's input card and the add-channel sheet.
    @MainActor final class FakeInputs: StudioAudioInputHost {
        var devices = [AudioInputDevice(id: "usb", name: "USB audio interface", channels: 4), AudioInputDevice(id: "mic", name: "MacBook microphone", channels: 1)]
        var selectedDeviceID: String? = "usb"
        var state: AudioInputState = .ok
        var onChange: (() -> Void)?
        func select(deviceID: String?) { selectedDeviceID = deviceID }
    }

    func testAudioPanelWithInputsAndAddSheetRender() async throws {
        let out = ProcessInfo.processInfo.environment["SNAPEYE_SCREENS"].map { URL(fileURLWithPath: $0) }
        if let out { try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true) }
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let host = FakeInputs(); host.state = .missing
        let view = StudioView(model: model, pictures: StudioPictures(), mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: .wide, initialPanel: .audio, audioInputs: host)
        let img = try snapshot(view, size: CGSize(width: 1280, height: 1000), dark: false)
        XCTAssertGreaterThan(distinctColours(img), 8)
        let sheet = try snapshot(AddChannelSheet(model: model, host: host, done: {}).background(SE.bg), size: CGSize(width: 380, height: 300), dark: false)
        XCTAssertGreaterThan(distinctColours(sheet), 6)
        if let out { try png(img).write(to: out.appendingPathComponent("studio-mac-audio-inputs-light.png")); try png(sheet).write(to: out.appendingPathComponent("studio-add-channel-light.png")) }
    }

    func testTitlesPanelAndEditorRender() async throws {
        let out = ProcessInfo.processInfo.environment["SNAPEYE_SCREENS"].map { URL(fileURLWithPath: $0) }
        if let out { try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true) }
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let panel = StudioView(model: model, pictures: StudioPictures(), mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: .wide, initialPanel: .titles)
        let a = try snapshot(panel, size: CGSize(width: 1280, height: 900), dark: false)
        XCTAssertGreaterThan(distinctColours(a), 8)
        for dark in [false, true] {
            let editor = ScrollView { TitleEditor(model: model, overlayID: "lower-third-bar", chooseImage: { nil }, done: {}).padding(16) }.background(SE.bg)
            let b = try snapshot(editor, size: CGSize(width: 390, height: 1500), dark: dark)
            XCTAssertGreaterThan(distinctColours(b), 8)
            if let out { try png(b).write(to: out.appendingPathComponent("title-editor-phone-\(dark ? "dark" : "light").png")) }
            let editorMac = ScrollView { TitleEditor(model: model, overlayID: "lower-third-bar", chooseImage: { nil }, done: {}).padding(16) }.background(SE.bg)
            let c = try snapshot(editorMac, size: CGSize(width: 480, height: 1200), dark: dark)
            if let out, !dark { try png(c).write(to: out.appendingPathComponent("title-editor-mac-light.png")) }
        }
        if let out { try png(a).write(to: out.appendingPathComponent("studio-mac-titles-light.png")) }
    }
}
#endif
