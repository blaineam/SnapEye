import Foundation
import CoreGraphics
import ImageIO

/// A pretend engine for previews, screenshots and tests of the Studio views: neutral names (design/STUDIO-UX.md "Words"),
/// every panel has something to show. It answers the same JSON protocol, so the views cannot tell the difference.
public final class StudioDemoTransport: StudioTransport, @unchecked Sendable {
    public var live = false, recording = false
    /// Off: no source can be framed (the Effects panel's empty state).
    public var effectsSources = true
    /// How each source is turned, mirrored and cropped, as `source_orient` presses left it.
    private var orient: [String: (turn: Double, mirror: Bool, crop: [String: Double])] = [:]
    private let lock = NSLock()
    public init() {}

    /// The pretend sources: what the Effects panel offers (cameras, a phone, a screen) and what it must not (the engine's own
    /// pictures, a scene's placeholder, words). id, name, kind, the scene that shows it, adjustable, test-picture tint.
    static let sources: [(id: String, name: String, kind: String, scene: String?, adjustable: Bool, tint: Int)] = [
        ("wide", "Wide camera", "camera", "wide", true, 0), ("cam1", "Camera 1", "camera", "cam1", true, 1),
        ("closeup", "Close-up camera", "camera", "closeup", true, 2), ("guest", "Guest phone", "phone", "guest", true, 3),
        ("slides", "Screen", "screen", "slides", true, 4),
        ("pause_card", "Paused", "generated", nil, false, 0), ("visualizer", "Audio only", "generated", nil, false, 0),
        ("two-up", "Two-up", "phone", nil, false, 0), ("words", "Words", "text", nil, false, 0),
    ]

    public func send(_ request: String) -> String? {
        let req = (try? JSONSerialization.jsonObject(with: Data(request.utf8))) as? [String: Any] ?? [:]
        if req["op"] as? String == "thumbnail" { return thumbnailReply(req) }
        if req["op"] as? String == "press", req["id"] as? String == "source_orient", let a = req["arg"] as? [String: Any] { orientPress(a) }
        let controls: [[String: Any]] = [
                ["id": "take", "label": "Take", "active": false, "primary": true, "disabled": false],
                ["id": "cut", "label": "Cut", "active": false, "primary": false, "disabled": false],
                ["id": "record", "label": "Record", "active": recording, "primary": false, "disabled": false],
                ["id": "standby", "label": "Standby", "active": false, "primary": false, "disabled": false],
                ["id": "auto", "label": "Auto-director", "active": false, "primary": false, "disabled": false],
            ]
        let label1 = tr("Camera 1 mic"), label2 = tr("Room mic")
        var options: [[String: Any]] = []
        options.append(["id": "transition", "label": "Transition", "type": "select", "value": "fade", "choices": [["cut", tr("Cut")], ["fade", tr("Fade")], ["wipe", tr("Wipe")]]] as [String: Any])
        options.append(["id": "duration_ms", "label": "Transition length (ms)", "type": "range", "value": 500, "min": 0, "max": 3000] as [String: Any])
        options.append(["id": "gain:mic1", "label": label1 + " level (dB)", "type": "range", "value": 0, "min": -60, "max": 12] as [String: Any])
        options.append(["id": "pan:mic1", "label": label1 + " pan", "type": "range", "value": -20, "min": -100, "max": 100] as [String: Any])
        options.append(["id": "monitor:mic1", "label": "Monitor", "type": "range", "value": 1, "min": 0, "max": 1] as [String: Any])
        options.append(["id": "gain:mic2", "label": label2 + " level (dB)", "type": "range", "value": -3, "min": -60, "max": 12] as [String: Any])
        var items: [[String: Any]] = scenes
        items += channels; items += cues; items += clips; items += titleItems; items += orientItems
        let tail: [[String: Any]] = [stream, bug, ["kind": "plugin_catalog", "id": "plugin_catalog", "plugins": [["id": "au:warm-eq", "name": "Warm EQ", "vendor": "Sample", "format": "AU"]]]]
        items += tail
        let state: [String: Any] = ["title": tr("Weekly show"), "status": tr(live ? "Live" : "Ready"), "live": live, "controls": controls, "options": options, "items": items,
                                    "preview": ["program": "wide", "preview": "cam1"] as [String: Any]]
        return String(data: try! JSONSerialization.data(withJSONObject: ["ok": true, "state": state]), encoding: .utf8)
    }

    var scenes: [[String: Any]] {
        [("wide", tr("Wide shot"), true, false), ("cam1", tr("Camera 1"), false, true), ("closeup", tr("Close-up"), false, false),
         ("guest", tr("Guest"), false, false), ("slides", tr("Slides"), false, false)]
            .map { ["kind": "scene", "id": $0.0, "name": $0.1, "program": $0.2, "preview": $0.3] }
    }
    /// One `source_orient` item per pretend source, as the engine sends it.
    var orientItems: [[String: Any]] {
        lock.lock(); defer { lock.unlock() }
        let names = Dictionary(uniqueKeysWithValues: scenes.map { ($0["id"] as! String, $0["name"] as! String) })
        var out: [[String: Any]] = Self.sources.map { s in
            let o = orient[s.id] ?? (0, false, [:])
            let used: [[String: Any]] = s.scene.map { [["id": $0, "name": names[$0] ?? $0]] } ?? []
            return ["kind": "source_orient", "id": s.id, "name": tr(s.name), "turn_deg": o.turn, "mirror": o.mirror,
                    "crop": ["left": o.crop["left"] ?? 0, "top": o.crop["top"] ?? 0, "right": o.crop["right"] ?? 0, "bottom": o.crop["bottom"] ?? 0],
                    "source_kind": s.kind, "scenes": used, "on_air": s.scene == "wide", "next": s.scene == "cam1",
                    "adjustable": s.adjustable && effectsSources]
        }
        out.append(["kind": "thumbnails", "sources": Self.sources.map(\.id), "scenes": [String](), "max_w": 480, "fps": 5,
                    "versions": Dictionary(uniqueKeysWithValues: Self.sources.map { ("source:" + $0.id, 1) })])
        return out
    }

    private func orientPress(_ a: [String: Any]) {
        guard let id = a["source"] as? String else { return }
        lock.lock(); defer { lock.unlock() }
        var o = orient[id] ?? (0, false, [:])
        func num(_ v: Any?) -> Double? { (v as? Double) ?? (v as? Int).map(Double.init) ?? (v as? NSNumber)?.doubleValue }
        if a["reset"] as? Bool == true { orient[id] = nil; return }
        if let by = num(a["turn_by"]) { o.turn = EffectsMaths.wrap(o.turn + by) }
        if let to = num(a["turn_deg"]) { o.turn = EffectsMaths.wrap(to) }
        if let m = a["mirror"] as? String, m == "toggle" { o.mirror.toggle() } else if let m = a["mirror"] as? Bool { o.mirror = m }
        if let c = a["crop"] as? [String: Any] { for (k, v) in c { if let n = num(v) { o.crop[k] = min(0.9, max(0, n)) } } }
        orient[id] = o
    }

    /// The raw picture of a pretend source (`source:<id>` or its bare id), as the engine's `thumbnail` answers it.
    private func thumbnailReply(_ req: [String: Any]) -> String? {
        let key = (req["id"] as? String ?? "").replacingOccurrences(of: "source:", with: "")
        let w = (req["w"] as? Int) ?? 320
        var uri: Any = NSNull()
        if let s = Self.sources.first(where: { $0.id == key && $0.adjustable }), effectsSources,
           let img = Self.testPicture(s.tint, size: CGSize(width: w, height: w * 9 / 16)), let png = Self.png(img) {
            uri = "data:image/png;base64," + png.base64EncodedString()
        }
        return String(data: try! JSONSerialization.data(withJSONObject: ["ok": true, "thumbnail": uri]), encoding: .utf8)
    }

    static func png(_ image: CGImage) -> Data? {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, image, nil)
        return CGImageDestinationFinalize(dest) ? data as Data : nil
    }

    var channels: [[String: Any]] {
        [["kind": "channel", "id": "mic1", "name": tr("Camera 1 mic"), "mute": false, "peak_db": -18.0, "hold_db": -12.0, "gain_db": 0.0,
          "slots": [["slot": 0, "name": "Warm EQ", "bypass": false], ["slot": 1, "name": "Compressor", "bypass": true]]],
         ["kind": "channel", "id": "mic2", "name": tr("Room mic"), "mute": true, "peak_db": -60.0, "hold_db": -40.0, "gain_db": -3.0, "device_state": "missing"],
         ["kind": "bus", "id": "master", "name": tr("Master"), "peak_db": -14.0, "hold_db": -9.0]]
    }
    /// A designed title in the show, the gallery, fonts and animations: what the Titles panel and editor show.
    var titleItems: [[String: Any]] {
        func text(_ id: String, _ field: String, _ y: Double, _ h: Double, _ size: Double, _ bold: Bool, _ color: String) -> [String: Any] {
            ["id": id, "type": "text", "field": field, "text": "", "family": bold ? "Montserrat" : "Inter", "bold": bold, "italic": false, "size": size, "color": color, "align": "left",
             "letter_spacing": 0.0, "line_height": 1.15, "uppercase": false, "fit": "shrink", "opacity": 1.0, "step": 1, "rect": ["x": 0.06, "y": y, "w": 0.9, "h": h]]
        }
        let design: [String: Any] = [
            "aspect": 0.2, "fields": [["id": "name", "label": "Name", "default": DemoStudioNames.host().name], ["id": "role", "label": "Role", "default": "Host"]],
            "anim_in": ["kind": "slide_left", "duration_us": 380_000, "easing": "ease_out", "stagger_us": 110_000],
            "anim_out": ["kind": "fade", "duration_us": 300_000, "easing": "ease_in", "stagger_us": 0],
            "layers": [["id": "panel", "type": "shape", "fill": ["kind": "solid", "color": "#0f172a"], "radius": 0.12, "border": NSNull(), "opacity": 1.0, "step": 0, "rect": ["x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0]],
                       ["id": "accent", "type": "shape", "fill": ["kind": "solid", "color": "#38bdf8"], "radius": 0.0, "border": NSNull(), "opacity": 1.0, "step": 0, "rect": ["x": 0.0, "y": 0.0, "w": 0.022, "h": 1.0]],
                       text("name", "name", 0.12, 0.46, 0.36, true, "#ffffff"), text("role", "role", 0.6, 0.3, 0.24, false, "#cbd5e1")]]
        return [
            ["kind": "overlay", "overlay_kind": "design", "id": "lower-third-bar", "name": "Lower third: bar", "on": false, "anchor": "bottom_left", "margin_pct": 4.0, "size_pct": 36.0, "opacity": 1.0,
             "fields": ["name": DemoStudioNames.host().name, "role": DemoStudioNames.host().role], "design": design, "outputs": ["stream": true, "recording": true, "virtual_camera": true, "ndi": true, "srt": true, "preview": true]],
            ["kind": "design_font", "family": "Inter", "style": "sans", "bold": true, "weights": [400, 700], "source": "bundled"],
            ["kind": "design_font", "family": "Montserrat", "style": "sans", "bold": true, "source": "bundled"],
            ["kind": "design_font", "family": "Oswald", "style": "condensed", "bold": true, "weights": [400, 700], "source": "bundled"],
            ["kind": "design_font", "family": "Pacifico", "style": "script", "bold": false, "weights": [400], "source": "bundled"],
            ["kind": "design_anim", "anims": [["id": "cut", "label": "Cut"], ["id": "fade", "label": "Fade"], ["id": "slide_left", "label": "Slide from left"], ["id": "scale", "label": "Scale up"]],
             "easings": [["id": "linear", "label": "Linear"], ["id": "ease_out", "label": "Ease out"], ["id": "back", "label": "Overshoot"]]],
            ["kind": "titles", "id": "titles", "gallery": [
                ["source": "design_preset", "type": "lower_third", "id": "lower-third-bar", "name": "Lower third: bar", "own": false, "add": ["press": "design_add", "arg": ["preset": "lower-third-bar"]]],
                ["source": "design_preset", "type": "lower_third", "id": "lower-third-glass", "name": "Lower third: glass", "own": false, "add": ["press": "design_add", "arg": ["preset": "lower-third-glass"]]],
                ["source": "design_preset", "type": "headline", "id": "headline-big", "name": "Headline", "own": false, "add": ["press": "design_add", "arg": ["preset": "headline-big"]]],
                ["source": "design", "type": "lower_third", "id": "lower-third-bar", "name": "Lower third: bar", "on": false,
                 "show": ["press": "design_show", "arg": ["id": "lower-third-bar"]], "hide": ["press": "design_hide", "arg": ["id": "lower-third-bar"]],
                 "outputs": ["stream": true, "recording": true, "virtual_camera": true, "ndi": true, "srt": true, "preview": true]],
                ["source": "overlay_preset", "type": "ticker", "id": "ticker-bottom", "name": "Ticker", "add": ["press": "overlay_add", "arg": ["preset": "ticker-bottom"]]]]],
        ]
    }

    /// A drawn stand-in for the engine's title preview: the pretend studio picture with a bar where the title sits.
    public func designPreview(_ request: String) -> (width: Int, height: Int, rgba: Data)? {
        let w = 640, h = 360
        var px = [UInt8](repeating: 0, count: w * h * 4)
        px.withUnsafeMutableBytes { raw in
            guard let ctx = CGContext(data: raw.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return }
            ctx.setFillColor(CGColor(red: 0.06, green: 0.09, blue: 0.16, alpha: 1)); ctx.fill(CGRect(x: 26, y: 26, width: 230, height: 46))
            ctx.setFillColor(CGColor(red: 0.22, green: 0.74, blue: 0.97, alpha: 1)); ctx.fill(CGRect(x: 26, y: 26, width: 5, height: 46))
            ctx.setFillColor(CGColor(gray: 1, alpha: 1)); ctx.fill(CGRect(x: 42, y: 48, width: 120, height: 12))
            ctx.setFillColor(CGColor(gray: 0.78, alpha: 1)); ctx.fill(CGRect(x: 42, y: 32, width: 70, height: 8))
        }
        return (w, h, Data(px))
    }

    /// Three steps that say what they do: the first is on (its scene is the one on air), the second is next.
    var cues: [[String: Any]] {
        func scene(_ id: String) -> [String: Any] { ["type": "scene", "scene": id] }
        func title(_ on: Bool) -> [String: Any] { ["type": "overlay", "overlay": "lower-third-bar", "on": on] }
        return [["kind": "cue", "id": "c1", "name": tr("Welcome"), "current": true, "next": false, "index": 0, "actions": [scene("wide"), title(true)]],
                ["kind": "cue", "id": "c2", "name": tr("Interview"), "current": false, "next": true, "index": 1,
                 "actions": [scene("guest"), ["type": "layout", "layout": "side-by-side"] as [String: Any], title(false)]],
                ["kind": "cue", "id": "c3", "name": tr("Wrap-up"), "current": false, "next": false, "index": 2,
                 "actions": [scene("wide"), ["type": "media", "clip": "intro", "command": ["type": "play"]] as [String: Any]]],
                ["kind": "rundown_run", "id": "rundown_run", "arm": true, "add_many": true, "armed": NSNull(), "next_in_us": NSNull()],
                // Follow speech before any words are loaded: one closed row under the rundown.
                ["kind": "follow", "loaded": false, "hasModel": false, "speech": "", "canInstall": true, "install": ["phase": "idle", "done": 0, "total": 0] as [String: Any]]]
    }
    var clips: [[String: Any]] {
        [["kind": "clip", "id": "intro", "name": tr("Intro bumper"), "state": "paused", "position_us": 1_200_000, "duration_us": 5_000_000,
          "hasAudio": true, "loop": false, "volume": 1.0, "playOnTake": true, "sceneId": "intro", "black": false],
         ["kind": "media_item", "id": "outro", "name": "Outro", "path": "/media/outro.mp4", "duration_us": 8_000_000, "has_audio": true, "in_use": false, "width": 1920, "height": 1080]]
    }
    var stream: [String: Any] {
        ["kind": "stream", "id": "stream", "live": live,
         "destinations": [
            ["id": "yt", "name": tr("Video site"), "kind": "rtmp", "url": "rtmp://example.invalid/live", "keySet": true, "state": live ? "live" : "idle", "message": "", "kbps": 4_200, "dropped": 0, "uptimeSecs": 125, "reconnects": 0],
            ["id": "backup", "name": tr("Backup"), "kind": "srt", "url": "srt://example.invalid:9000", "keySet": false, "state": "idle", "message": "", "kbps": 0, "dropped": 0, "uptimeSecs": 0, "reconnects": 0]],
         "backup": ["on": true, "dir": "/Movies"], "ndi": ["on": false, "name": "SnapEye", "note": ""], "notice": ""]
    }
    var bug: [String: Any] {
        ["kind": "bug", "id": "bug", "image": "/media/logo.png", "anchor": "top_right", "margin_pct": 3.0, "size_pct": 12.0, "opacity": 0.9,
         "fade_in_ms": 400, "fade_out_ms": 400, "only_while_live": false, "outputs": ["stream": true, "recording": true, "virtual_camera": true, "ndi": true, "srt": true, "preview": true],
         "enabled": true, "visible": true]
    }

    /// A pretend camera picture: a backdrop, one or two people, a lower-third bar and a moving dot (so a live preview
    /// visibly moves). `tint` picks the source: 0 wide, 1 camera, 2 close-up, 3 guest, 4 slides.
    public static func testPicture(_ tint: Int, size: CGSize = CGSize(width: 960, height: 540), phase: Double = 0.3) -> CGImage? {
        let w = Int(size.width), h = Int(size.height)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        let W = CGFloat(w), H = CGFloat(h)
        let backs: [[CGFloat]] = [[0.10, 0.20, 0.34, 1, 0.20, 0.38, 0.46, 1], [0.26, 0.16, 0.38, 1, 0.10, 0.30, 0.46, 1], [0.34, 0.22, 0.16, 1, 0.14, 0.18, 0.28, 1], [0.12, 0.30, 0.28, 1, 0.08, 0.16, 0.30, 1], [0.93, 0.94, 0.97, 1, 0.80, 0.84, 0.92, 1]]
        let g = CGGradient(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!, colorComponents: backs[tint % 5], locations: [0, 1], count: 2)!
        ctx.drawLinearGradient(g, start: CGPoint(x: 0, y: H), end: CGPoint(x: W, y: 0), options: [])
        func person(_ cx: CGFloat, _ scale: CGFloat, _ shade: CGFloat) {
            ctx.setFillColor(CGColor(gray: shade, alpha: 0.9))
            let r = H * 0.13 * scale
            ctx.fillEllipse(in: CGRect(x: cx - r, y: H * 0.40 + (scale - 1) * H * 0.05, width: r * 2, height: r * 2.2))
            ctx.fillEllipse(in: CGRect(x: cx - r * 2.3, y: -H * 0.25, width: r * 4.6, height: H * 0.55 + r))
        }
        switch tint % 5 {
        case 0: person(W * 0.34, 1, 0.16); person(W * 0.66, 1, 0.24)
        case 1: person(W * 0.5, 1.15, 0.18)
        case 2: person(W * 0.5, 1.9, 0.14)
        case 3: person(W * 0.5, 1.15, 0.2)
        default:
            ctx.setFillColor(CGColor(red: 0.3, green: 0.27, blue: 0.9, alpha: 1)); ctx.fill(CGRect(x: W * 0.08, y: H * 0.62, width: W * 0.5, height: H * 0.09))
            ctx.setFillColor(CGColor(gray: 0.55, alpha: 1))
            for i in 0..<3 { ctx.fill(CGRect(x: W * 0.08, y: H * (0.46 - 0.1 * CGFloat(i)), width: W * (0.7 - 0.12 * CGFloat(i)), height: H * 0.04)) }
        }
        if tint % 5 != 4 {                                   // lower third
            ctx.setFillColor(CGColor(gray: 0, alpha: 0.55)); ctx.fill(CGRect(x: W * 0.05, y: H * 0.24, width: W * 0.34, height: H * 0.11))
            ctx.setFillColor(CGColor(red: 0.18, green: 0.83, blue: 0.75, alpha: 1)); ctx.fill(CGRect(x: W * 0.05, y: H * 0.24, width: W * 0.008, height: H * 0.11))
        }
        ctx.setFillColor(CGColor(gray: 1, alpha: 0.85))      // the moving dot
        let dx = W * (0.08 + 0.84 * CGFloat(phase.truncatingRemainder(dividingBy: 1)))
        ctx.fillEllipse(in: CGRect(x: dx, y: H * 0.9, width: H * 0.03, height: H * 0.03))
        return ctx.makeImage()
    }
}
