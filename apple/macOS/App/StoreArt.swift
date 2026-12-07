import SwiftUI
import AppKit
import SnapEyeKit
import SnapEyeMacCore

/// `SnapEye --store-art <folder> -AppleLanguages "(de)"` draws this language's store pictures at 2880 x 1800 and exits: the real
/// views over the real engine with the sample studio, in real titled windows. Nothing is captured from the screen and nothing
/// of the owner's is read or written (own temporary folders; run it under a throwaway bundle id).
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
        let names = DemoStudioNames.host()
        // Raised above the floating controls so the whole strap is seen.
        _ = c.host.dispatch(["op": "press", "id": "design_add", "arg": ["preset": "lower-third-bar", "fields": ["name": names.name, "role": names.role], "anchor": "bottom_left", "margin_pct": 14, "size_pct": 30]])
        await c.model.refresh()
        let title = c.model.state.items("overlay").first { $0.raw["overlay_kind"]?.string == "design" }?.itemID
        // the sample studio's own name strap is already up on the program; the designed title is only opened in the designer
        try? await Task.sleep(for: .seconds(5))     // entrance done, pictures and meters moving
        func studio(_ panel: StudioPanel?, editing: String? = nil, ready: (@MainActor () -> Bool)? = nil) async -> NSImage? {
            await c.model.refresh()
            let view = StudioView(model: c.model, pictures: c.pictures, mediaImport: nil, chooseLogo: { nil }, layout: .wide, initialPanel: panel, editingTitle: editing)
            return await shot(AnyView(view), title: "SnapEye Studio", wait: 2.5, ready: ready)
        }
        let plain = await studio(nil)
        // the sample voices speak and pause: take the mixer while both are heard, so the meters show what they are for
        let mixer = await studio(.audio) {
            let peaks = ["demo-mic-host", "demo-mic-guest"].map { id in c.model.state.channels.first { $0.itemID == id }?.peakDB ?? -120 }
            return peaks.allSatisfy { $0 > -32 }
        }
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
        return await shot(AnyView(PresenterView(model: model).background(SE.bg)), title: tr("Presenter"), wait: 2.5)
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
        return await shot(AnyView(view.background(Color(nsColor: .windowBackgroundColor))), title: "SnapEye " + clip.lastPathComponent, wait: 1.5)
    }

    /// The app as it appears on a Mac: the view in a real titled window (title bar and traffic lights drawn by AppKit), on a quiet
    /// desktop backdrop, at 2880 x 1800. The window is on (but far off) the screen so its tasks run.
    static func shot(_ view: AnyView, title: String, wait seconds: Double, ready: (@MainActor () -> Bool)? = nil) async -> NSImage? {
        let content = CGSize(width: 1360, height: 822)
        let hosting = NSHostingView(rootView: view.frame(width: content.width, height: content.height).environment(\.colorScheme, .dark))
        let win = NSWindow(contentRect: NSRect(origin: .zero, size: content), styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        win.title = title
        win.appearance = NSAppearance(named: .darkAqua)
        win.contentView = hosting
        win.setFrameOrigin(NSPoint(x: -30_000, y: -30_000))
        // Never activated: every language gets the same quiet (grey) traffic lights, and the person at the Mac keeps their focus.
        win.orderFrontRegardless()
        try? await Task.sleep(for: .seconds(seconds))
        if let ready {
            var met = false
            for _ in 0..<600 where !met {            // up to half a minute for the moment wanted
                if ready() { try? await Task.sleep(for: .milliseconds(40)); met = ready() }     // still so once the view has drawn it
                if !met { try? await Task.sleep(for: .milliseconds(50)) }
            }
            if !met { print("store-art: the moment wanted never came"); return nil }
        }
        guard let frameView = hosting.superview else { return nil }
        frameView.layoutSubtreeIfNeeded()
        let windowSize = frameView.bounds.size
        func bitmap(_ s: CGSize) -> NSBitmapImageRep? {
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(s.width) * 2, pixelsHigh: Int(s.height) * 2, bitsPerSample: 8, samplesPerPixel: 4,
                                       hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
            rep?.size = s
            return rep
        }
        guard let windowRep = bitmap(windowSize), let canvas = bitmap(size) else { return nil }
        frameView.cacheDisplay(in: frameView.bounds, to: windowRep)
        win.orderOut(nil)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: canvas)
        NSGradient(colors: [NSColor(srgbRed: 0.09, green: 0.17, blue: 0.30, alpha: 1), NSColor(srgbRed: 0.20, green: 0.18, blue: 0.38, alpha: 1)])?
            .draw(in: NSRect(origin: .zero, size: size), angle: -35)
        let box = NSRect(x: (size.width - windowSize.width) / 2, y: (size.height - windowSize.height) / 2, width: windowSize.width, height: windowSize.height)
        let shape = NSBezierPath(roundedRect: box, xRadius: 12, yRadius: 12)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow(); shadow.shadowColor = NSColor.black.withAlphaComponent(0.5); shadow.shadowBlurRadius = 30; shadow.shadowOffset = NSSize(width: 0, height: -12); shadow.set()
        NSColor.black.setFill(); shape.fill()
        NSGraphicsContext.restoreGraphicsState()
        shape.addClip()
        windowRep.draw(in: box)
        NSGraphicsContext.restoreGraphicsState()
        let image = NSImage(size: size); image.addRepresentation(canvas)
        return image
    }

}

