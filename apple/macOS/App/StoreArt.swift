import SwiftUI
import AppKit
import SnapEyeKit
import SnapEyeMacCore

/// `SnapEye --store-art <folder>` draws the three store pictures at 2880 x 1800 from demo data only and exits.
/// Nothing is captured, no setting or file of the owner's is read or written; run it under a throwaway bundle id.
/// The pictures are the real views (the area picker's own drawing, the Studio window, the recorder's overlay maths)
/// over a drawn desktop, because a hosted runner cannot grant Screen Recording.
@MainActor
enum StoreArt {
    static let size = CGSize(width: 1440, height: 900)   // x2 = 2880 x 1800

    /// The localised pictures (this run's language) plus, in English, the two drawn desktop pictures.
    /// Run once per language:  SnapEye --store-art <folder> -AppleLanguages "(de)"
    static func run(into dir: URL) async {
        let lang = Bundle.main.preferredLocalizations.first ?? "en"
        let out = dir.appendingPathComponent(lang, isDirectory: true)
        try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        var shots: [(String, NSImage?)] = []
        if lang == "en" { shots += [("mac-1-quick-capture", render(AnyView(quickCapture))), ("mac-2-recording-camera", render(AnyView(recording)))] }
        shots += await studioShots(language: lang)
        shots.append(("mac-6-presenter", await presenter(language: lang)))
        shots.append(("mac-7-recording-review", await review()))
        for (name, img) in shots {
            guard let img, let tiff = img.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
                  let jpg = rep.representation(using: .jpeg, properties: [.compressionFactor: 0.9]) else { print("store-art: \(name) failed"); continue }
            try? jpg.write(to: out.appendingPathComponent("\(name).jpg"))
            print("store-art: \(lang)/\(name) \(rep.pixelsWide)x\(rep.pixelsHigh)")
        }
        StudioController.shared.stop()
    }

    /// Studio with the sample production on air, a title on, then the mixer and the title designer.
    static func studioShots(language: String) async -> [(String, NSImage?)] {
        let c = StudioController.shared
        c.start()
        try? await Task.sleep(for: .seconds(1))
        // The starter's empty microphones are removed and its flat colour placeholder scenes left out of the strip (the sample studio is what shows).
        for id in ["mic1", "mic2"] { _ = c.host.dispatch(["op": "press", "id": "channel_remove", "arg": ["id": id]]) }
        let names = DemoStudioNames.host()
        // Raised above the floating controls so the whole strap is seen.
        _ = c.host.dispatch(["op": "press", "id": "design_add", "arg": ["preset": "lower-third-bar", "fields": ["name": names.name, "role": names.role], "anchor": "bottom_left", "margin_pct": 14, "size_pct": 30]])
        await c.model.refresh()
        let title = c.model.state.items("overlay").first { $0.raw["overlay_kind"]?.string == "design" }?.itemID
        if let title { _ = c.host.dispatch(["op": "press", "id": "design_show", "arg": ["id": title]]) }
        try? await Task.sleep(for: .seconds(5))     // entrance done, pictures and meters moving
        let shown = StudioModel(transport: WithoutPlaceholders(c.host))
        await shown.refresh()
        func studio(_ panel: StudioPanel?, editing: String? = nil) async -> NSImage? {
            await shown.refresh()
            let view = StudioView(model: shown, pictures: c.pictures, mediaImport: nil, chooseLogo: { nil }, layout: .wide, initialPanel: panel, editingTitle: editing)
            return await shot(AnyView(view), wait: 2.5)
        }
        let plain = await studio(nil)
        let mixer = await studio(.audio)
        let designer = await studio(.titles, editing: title)
        return [("mac-3-studio", plain), ("mac-4-mixer", mixer), ("mac-5-title-designer", designer)]
    }

    static func presenter(language: String) async -> NSImage? {
        let t: [String: [String]] = [
            "de": ["Willkommen", "Unser Programm heute", "Neues aus der Redaktion", "Fragen und Antworten", "Danke"],
            "es": ["Bienvenidos", "Programa de hoy", "Novedades del equipo", "Preguntas y respuestas", "Gracias"],
            "fr": ["Bienvenue", "Au programme", "Nouvelles de l’équipe", "Questions et réponses", "Merci"],
            "it": ["Benvenuti", "Il programma di oggi", "Novità dalla redazione", "Domande e risposte", "Grazie"],
            "ja": ["ようこそ", "本日の内容", "チームからのお知らせ", "質疑応答", "ありがとうございました"],
            "ko": ["환영합니다", "오늘의 순서", "팀 소식", "질의응답", "감사합니다"],
            "pt-BR": ["Boas-vindas", "Programa de hoje", "Novidades da equipe", "Perguntas e respostas", "Obrigado"],
            "zh-Hans": ["欢迎", "今日议程", "团队动态", "问答环节", "谢谢"]]
        let titles = t[language] ?? ["Welcome", "On today’s show", "News from the team", "Questions and answers", "Thank you"]
        // a real PDF deck (the system draws the text, so every script has its font)
        guard let pdf = deckPDF(titles), let deck = try? SlideDeck(data: pdf) else { return nil }
        let model = PresentationModel(source: SlideDeckSource(deck: deck))
        model.start(); model.go(to: 1)
        return await shot(AnyView(PresenterView(model: model).background(SE.bg)), wait: 2.5)
    }

    static func deckPDF(_ titles: [String]) -> Data? {
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 960, height: 540)
        guard let consumer = CGDataConsumer(data: data), let ctx = CGContext(consumer: consumer, mediaBox: &box, nil) else { return nil }
        let colours: [CGColor] = [CGColor(red: 0.10, green: 0.18, blue: 0.40, alpha: 1), CGColor(red: 0.07, green: 0.30, blue: 0.38, alpha: 1),
                                  CGColor(red: 0.26, green: 0.12, blue: 0.42, alpha: 1), CGColor(red: 0.07, green: 0.30, blue: 0.20, alpha: 1), CGColor(red: 0.20, green: 0.22, blue: 0.30, alpha: 1)]
        for (i, t) in titles.enumerated() {
            ctx.beginPDFPage(nil)
            ctx.setFillColor(colours[i % colours.count]); ctx.fill(box)
            ctx.setFillColor(CGColor(red: 0.22, green: 0.74, blue: 0.97, alpha: 1)); ctx.fill(CGRect(x: 80, y: 205, width: 120, height: 8))
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: false)
            (t as NSString).draw(in: CGRect(x: 80, y: 240, width: 800, height: 120), withAttributes: [.font: NSFont.systemFont(ofSize: 52, weight: .bold), .foregroundColor: NSColor.white])
            NSGraphicsContext.restoreGraphicsState()
            ctx.endPDFPage()
        }
        ctx.closePDF()
        return data as Data
    }

    /// The review window over the sample clip (the demo studio's own video), with two moments marked.
    static func review() async -> NSImage? {
        guard let clip = Bundle.main.url(forResource: "demo-studio", withExtension: nil)?.appendingPathComponent("media/clip.mp4"),
              let poster = try? await RecordingTools.still(from: clip, at: 2.4) else { return nil }
        let m = ReviewModel(url: clip); await m.load()
        m.seek(1.2); m.mark(); m.seek(4.6); m.mark(); m.seek(2.4)
        m.trimStart = 1.0; m.trimEnd = max(m.duration - 1.0, 2)
        let view = ReviewView(model: m, stillsFolder: FileManager.default.temporaryDirectory, poster: poster)
        return await shot(AnyView(view.background(Color(nsColor: .windowBackgroundColor))), wait: 1.5)
    }

    /// Draw a view in a window that is on (but far off) the screen, so its tasks run, at 2880 x 1800.
    static func shot(_ view: AnyView, wait seconds: Double) async -> NSImage? {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height).environment(\.colorScheme, .dark))
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: .darkAqua)
        win.contentView = hosting
        win.setFrameOrigin(NSPoint(x: -30_000, y: -30_000))
        win.orderFrontRegardless()
        try? await Task.sleep(for: .seconds(seconds))
        hosting.layoutSubtreeIfNeeded()
        guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width) * 2, pixelsHigh: Int(size.height) * 2, bitsPerSample: 8, samplesPerPixel: 4,
                                         hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return nil }
        rep.size = size
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        win.orderOut(nil)
        let image = NSImage(size: size); image.addRepresentation(rep)
        return image
    }

    // MARK: pictures

    /// A desktop: soft wallpaper, a menu bar and a demo document window.
    static func desktop(recording: Bool, content: some View = EmptyView()) -> some View {
        ZStack(alignment: .top) {
            LinearGradient(colors: [Color(red: 0.10, green: 0.24, blue: 0.38), Color(red: 0.16, green: 0.42, blue: 0.52), Color(red: 0.30, green: 0.30, blue: 0.55)], startPoint: .topLeading, endPoint: .bottomTrailing)
            demoWindow.padding(.top, 90).padding(.horizontal, 150).padding(.bottom, 90)
            content
            menuBar(recording: recording)
        }
        .frame(width: size.width, height: size.height)
    }

    static var demoWindow: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Circle().fill(.red.opacity(0.8)).frame(width: 12)
                Circle().fill(Color.gray.opacity(0.5)).frame(width: 12); Circle().fill(.green.opacity(0.8)).frame(width: 12)
                Spacer(); Text("Launch plan").font(.system(size: 13, weight: .medium)).foregroundColor(.black.opacity(0.6)); Spacer()
            }.padding(.horizontal, 14).frame(height: 40).background(Color(white: 0.94))
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(["Overview", "Schedule", "Budget", "Team", "Notes"], id: \.self) { Text(LocalizedStringKey($0)).font(.system(size: 15)).foregroundColor(.black.opacity(0.65)) }
                    Spacer()
                }.padding(20).frame(width: 200, alignment: .leading).background(Color(white: 0.97))
                VStack(alignment: .leading, spacing: 18) {
                    Text("Spring launch").font(.system(size: 34, weight: .bold)).foregroundColor(.black.opacity(0.85))
                    Text("Everything the team needs for the first week, in one place.").font(.system(size: 17)).foregroundColor(.black.opacity(0.55))
                    HStack(spacing: 18) {
                        ForEach([("Posts", "24"), ("Videos", "6"), ("Emails", "3")], id: \.0) { k, v in
                            VStack(alignment: .leading, spacing: 4) { Text(v).font(.system(size: 38, weight: .bold)); Text(LocalizedStringKey(k)).font(.system(size: 14)).foregroundColor(.black.opacity(0.5)) }
                                .foregroundColor(.black.opacity(0.85)).padding(18).frame(maxWidth: .infinity, alignment: .leading)
                                .background(RoundedRectangle(cornerRadius: 14).fill(Color(red: 0.88, green: 0.94, blue: 0.97)))
                        }
                    }
                    ForEach(0..<4, id: \.self) { i in
                        HStack { Circle().fill(Color(red: 0.16, green: 0.5, blue: 0.6)).frame(width: 10); Text(LocalizedStringKey(["Finish the intro video", "Review captions", "Send the newsletter", "Post the announcement"][i])).font(.system(size: 16)).foregroundColor(.black.opacity(0.7)); Spacer() }
                    }
                    Spacer()
                }.padding(32).frame(maxWidth: .infinity, alignment: .leading)
            }.background(Color.white)
        }
        .clipShape(RoundedRectangle(cornerRadius: 14)).shadow(color: .black.opacity(0.35), radius: 30, y: 14)
    }

    static func menuBar(recording: Bool) -> some View {
        HStack(spacing: 18) {
            Image(systemName: "applelogo"); Text("SnapEye").fontWeight(.bold)
            Text("File"); Text("Edit"); Text("View"); Text("Window")
            Spacer()
            if recording {
                HStack(spacing: 6) { Circle().fill(Color(red: 0.89, green: 0.16, blue: 0.25)).frame(width: 9); Text("00:42").monospacedDigit() }
            }
            Image(nsImage: MenuBarIcon.image(recording: recording)).renderingMode(.template)
            Image(systemName: "wifi"); Image(systemName: "battery.100"); Text("Tue 9:41 AM")
        }
        .font(.system(size: 14)).foregroundColor(.white).padding(.horizontal, 16).frame(height: 30).frame(maxWidth: .infinity)
        .background(.black.opacity(0.35))
    }

    /// The area picker's real drawing (veil, selection, size readout) over the desktop.
    static var quickCapture: some View {
        desktop(recording: false, content: RegionDemo())
    }

    struct RegionDemo: NSViewRepresentable {
        func makeNSView(context: Context) -> NSView {
            let v = RegionPicker.DragView(frame: NSRect(origin: .zero, size: StoreArt.size)); v.scale = 2
            v.start = NSPoint(x: 300, y: 200); v.current = NSPoint(x: 1120, y: 660)
            return v
        }
        func updateNSView(_ v: NSView, context: Context) {}
    }

    /// A recording in progress: the screen with the camera overlay placed by the recorder's own rule, and the red badge.
    static var recording: some View {
        let cam = StudioDemoTransport.testPicture(1, size: CGSize(width: 640, height: 360))
        let r = Compositor.overlayRect(frame: (Int(size.width), Int(size.height)), camera: (16, 9), corner: .bottomRight, fraction: 0.22)
        return desktop(recording: true, content: ZStack(alignment: .topLeading) {
            Color.clear
            if let cam {
                Image(decorative: cam, scale: 1).resizable().scaledToFill()
                    .frame(width: r.width, height: r.height).clipShape(RoundedRectangle(cornerRadius: 18))
                    .overlay(RoundedRectangle(cornerRadius: 18).stroke(.white.opacity(0.8), lineWidth: 3))
                    .shadow(color: .black.opacity(0.4), radius: 14, y: 6)
                    .offset(x: r.minX, y: size.height - r.maxY)   // Core Image origin is bottom-left
            }
        })
    }

    // MARK: rendering

    static func render(_ view: AnyView) -> NSImage? {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height).environment(\.colorScheme, .light))
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: .aqua)
        win.contentView = hosting
        win.displayIfNeeded(); hosting.layoutSubtreeIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(0.6))
        guard let rep = hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) else { return nil }
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        let image = NSImage(size: size); image.addRepresentation(rep)
        return image
    }
}

/// The engine as it is, except that the flat colour placeholder scenes of a fresh set-up are not listed.
final class WithoutPlaceholders: StudioTransport, @unchecked Sendable {
    static let hidden: Set<String> = ["wide", "closeup", "standby", "pause-card", "audio-only"]
    private let base: StudioHost
    init(_ base: StudioHost) { self.base = base }
    func designPreview(_ request: String) -> (width: Int, height: Int, rgba: Data)? { base.designPreview(request) }
    func send(_ request: String) -> String? {
        let reply = base.send(request)
        guard let reply,
              var top = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any],
              var state = top["state"] as? [String: Any], let items = state["items"] as? [[String: Any]] else { return reply }
        state["items"] = items.filter { !($0["kind"] as? String == "scene" && Self.hidden.contains($0["id"] as? String ?? "")) }
        top["state"] = state
        return (try? JSONSerialization.data(withJSONObject: top)).map { String(decoding: $0, as: UTF8.self) } ?? reply
    }
}
