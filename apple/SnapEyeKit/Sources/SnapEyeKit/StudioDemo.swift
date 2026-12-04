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
            ],
            "items": scenes + channels + cues + clips + [stream, bug],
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
        [["kind": "channel", "id": "mic1", "name": "Camera 1 mic", "mute": false, "peak_db": -18.0, "hold_db": -12.0, "gain_db": 0.0],
         ["kind": "channel", "id": "mic2", "name": "Room mic", "mute": true, "peak_db": -60.0, "hold_db": -40.0, "gain_db": -3.0],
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

    /// A test card standing in for the program and preview pictures (a different tint each, so they read apart).
    public static func testPicture(_ tint: Int, size: CGSize = CGSize(width: 960, height: 540)) -> CGImage? {
        let w = Int(size.width), h = Int(size.height)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        let colors: [[CGFloat]] = [[0.12, 0.22, 0.40, 1, 0.05, 0.45, 0.45, 1], [0.30, 0.18, 0.45, 1, 0.10, 0.35, 0.50, 1]]
        let c = colors[tint % 2]
        let g = CGGradient(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!, colorComponents: c, locations: [0, 1], count: 2)!
        ctx.drawLinearGradient(g, start: .zero, end: CGPoint(x: w, y: h), options: [])
        ctx.setFillColor(CGColor(gray: 1, alpha: 0.18))
        ctx.fillEllipse(in: CGRect(x: CGFloat(w) * 0.38, y: CGFloat(h) * 0.22, width: CGFloat(w) * 0.24, height: CGFloat(w) * 0.24))
        return ctx.makeImage()
    }
}
