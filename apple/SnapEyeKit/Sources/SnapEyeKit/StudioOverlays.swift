import SwiftUI

/// What the overlay kinds are called and how a countdown's time is typed and shown. Every overlay (banner, news ticker,
/// countdown, picture, handle, comment, lower third, designed title) is listed and edited in the Titles panel (TitleEditor.swift).
public enum StudioOverlayKind {
    /// The kind in helper text, as an English key: "Title", "Lower third", "Banner", "News ticker", "Countdown", "Picture",
    /// "Social handle", "Comment".
    public static func label(_ kind: String) -> String {
        ["design": "Title", "lower_third": "Lower third", "banner": "Banner", "ticker": "News ticker", "countdown": "Countdown", "image": "Picture",
         "social": "Social handle", "comment": "Comment"][kind] ?? kind.replacingOccurrences(of: "_", with: " ").capitalized
    }
    /// The label of one of an overlay's fields, as an English key.
    public static func fieldLabel(_ field: String, kind: String) -> String {
        if field == "text" && kind == "comment" { return "Comment" }
        return ["title": "Title", "subtitle": "Subtitle", "text": "Text", "label": "Label", "name": "Name", "role": "Role", "handle": "Handle",
                "author": "Author", "platform": "Platform"][field] ?? field.replacingOccurrences(of: "_", with: " ").capitalized
    }
    /// The order fields are shown in.
    static let fieldOrder = ["title", "name", "subtitle", "role", "label", "handle", "author", "text", "platform"]

    /// "2:30", "90" (seconds) and "1:02:03" are all understood.
    public static func seconds(_ t: String) -> Int { t.trimmingCharacters(in: .whitespaces).split(separator: ":", omittingEmptySubsequences: false).reduce(0) { $0 * 60 + (Int($1) ?? 0) } }
    public static func clock(_ left_us: Double) -> String { let t = max(0, Int((left_us / 1_000_000).rounded(.up))); return String(format: "%02d:%02d", t / 60, t % 60) }
    /// A countdown's length the way it is typed: minutes:seconds.
    public static func typed(durationUs: Double) -> String {
        let ms = Int(durationUs / 1000)
        return "\(ms / 60000):" + String(format: "%02d", Int((Double(ms % 60000) / 1000).rounded()))
    }

    public static let anchors: [(String, String)] = [("top_left", "Top left"), ("top_center", "Top centre"), ("top_right", "Top right"), ("center", "Centre"),
                                                     ("bottom_left", "Bottom left"), ("bottom_center", "Bottom centre"), ("bottom_right", "Bottom right")]
    /// The entrances and exits every overlay has (a designed title lists its own in `design_anim`).
    public static let anims: [(String, String)] = [("none", "None"), ("fade", "Fade"), ("slide_left", "Slide left"), ("slide_right", "Slide right"),
                                                   ("slide_up", "Slide up"), ("slide_down", "Slide down"), ("zoom", "Zoom")]
    public static let outputKeys: [(String, String)] = [("stream", "Stream"), ("recording", "Recording"), ("virtual_camera", "Virtual camera"), ("ndi", "Network video"), ("srt", "SRT"), ("preview", "Preview")]
}

extension Color {
    init?(hex: String?) {
        guard var h = hex?.trimmingCharacters(in: .whitespaces), h.hasPrefix("#") else { return nil }
        h.removeFirst(); guard h.count == 6, let v = UInt32(h, radix: 16) else { return nil }
        self.init(red: Double((v >> 16) & 255) / 255, green: Double((v >> 8) & 255) / 255, blue: Double(v & 255) / 255)
    }
    /// "#rrggbb" of the colour in sRGB.
    var hex: String {
        let c = resolve(in: EnvironmentValues())
        func b(_ x: Float) -> Int { max(0, min(255, Int((x * 255).rounded()))) }
        return String(format: "#%02x%02x%02x", b(c.red), b(c.green), b(c.blue))
    }
}
