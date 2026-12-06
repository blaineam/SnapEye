import Foundation
import CoreGraphics

/// A pretend engine for previews, screenshots and tests of the Studio views: neutral names (design/STUDIO-UX.md "Words"),
/// every panel has something to show. It answers the same JSON protocol, so the views cannot tell the difference.
public final class StudioDemoTransport: StudioTransport, @unchecked Sendable {
    public var live = false, recording = false
    public init() {}

    public func send(_ request: String) -> String? {
        let state: [String: Any] = [
            "title": "Weekly show", "status": live ? "Live" : "Ready", "live": live,
            "controls": [
                ["id": "take", "label": "Take", "active": false, "primary": true, "disabled": false],
                ["id": "cut", "label": "Cut", "active": false, "primary": false, "disabled": false],
                ["id": "record", "label": "Record", "active": recording, "primary": false, "disabled": false],
                ["id": "standby", "label": "Standby", "active": false, "primary": false, "disabled": false],
                ["id": "auto", "label": "Auto-director", "active": false, "primary": false, "disabled": false],
            ],
            "options": [
                ["id": "transition", "label": "Transition", "type": "select", "value": "fade", "choices": [["cut", "Cut"], ["fade", "Fade"], ["wipe", "Wipe"]]],
                ["id": "duration_ms", "label": "Duration", "type": "range", "value": 500, "min": 0, "max": 3000],
                ["id": "gain:mic1", "label": "Level", "type": "range", "value": 0, "min": -60, "max": 12],
                ["id": "pan:mic1", "label": "Pan", "type": "range", "value": -20, "min": -100, "max": 100],
                ["id": "monitor:mic1", "label": "Monitor", "type": "range", "value": 1, "min": 0, "max": 1],
                ["id": "gain:mic2", "label": "Level", "type": "range", "value": -3, "min": -60, "max": 12],
            ],
            "items": scenes + channels + cues + clips + [stream, bug, ["kind": "plugin_catalog", "id": "plugin_catalog", "plugins": [["id": "au:warm-eq", "name": "Warm EQ", "vendor": "Sample", "format": "AU"]]]],
            "preview": ["program": "wide", "preview": "cam1"],
        ]
        return String(data: try! JSONSerialization.data(withJSONObject: ["ok": true, "state": state]), encoding: .utf8)
    }

    var scenes: [[String: Any]] {
        [("wide", "Wide shot", true, false), ("cam1", "Camera 1", false, true), ("closeup", "Close-up", false, false),
         ("guest", "Guest", false, false), ("slides", "Slides", false, false)]
            .map { ["kind": "scene", "id": $0.0, "name": $0.1, "program": $0.2, "preview": $0.3] }
    }
    var channels: [[String: Any]] {
        [["kind": "channel", "id": "mic1", "name": "Camera 1 mic", "mute": false, "peak_db": -18.0, "hold_db": -12.0, "gain_db": 0.0,
          "slots": [["slot": 0, "name": "Warm EQ", "bypass": false], ["slot": 1, "name": "Compressor", "bypass": true]]],
         ["kind": "channel", "id": "mic2", "name": "Room mic", "mute": true, "peak_db": -60.0, "hold_db": -40.0, "gain_db": -3.0, "device_state": "missing"],
         ["kind": "bus", "id": "master", "name": "Master", "peak_db": -14.0, "hold_db": -9.0]]
    }
    var cues: [[String: Any]] {
        [["kind": "cue", "id": "c1", "name": "Welcome", "current": true, "next": false, "index": 0],
         ["kind": "cue", "id": "c2", "name": "Interview", "current": false, "next": true, "index": 1],
         ["kind": "cue", "id": "c3", "name": "Wrap-up", "current": false, "next": false, "index": 2]]
    }
    var clips: [[String: Any]] {
        [["kind": "clip", "id": "intro", "name": "Intro bumper", "state": "paused", "position_us": 1_200_000, "duration_us": 5_000_000,
          "hasAudio": true, "loop": false, "volume": 1.0, "playOnTake": true, "sceneId": "intro", "black": false],
         ["kind": "media_item", "id": "outro", "name": "Outro", "path": "/media/outro.mp4", "duration_us": 8_000_000, "has_audio": true, "in_use": false, "width": 1920, "height": 1080]]
    }
    var stream: [String: Any] {
        ["kind": "stream", "id": "stream", "live": live,
         "destinations": [
            ["id": "yt", "name": "Video site", "kind": "rtmp", "url": "rtmp://example.invalid/live", "keySet": true, "state": live ? "live" : "idle", "message": "", "kbps": 4_200, "dropped": 0, "uptimeSecs": 125, "reconnects": 0],
            ["id": "backup", "name": "Backup", "kind": "srt", "url": "srt://example.invalid:9000", "keySet": false, "state": "idle", "message": "", "kbps": 0, "dropped": 0, "uptimeSecs": 0, "reconnects": 0]],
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
