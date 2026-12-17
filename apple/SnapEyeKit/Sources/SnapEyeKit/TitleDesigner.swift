import SwiftUI
#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

// MARK: pure helpers (tested)

/// Where a designed title's box sits on the canvas, as fractions of the canvas, the way the engine places it
/// (`studio_core::bug::place_box`, safe area ignored): `size_pct` of the width wide, `aspect` times that tall, `margin_pct` of the width in.
public enum TitleGeometry {
    public static let canvasAspect = 16.0 / 9.0

    public static func inset(_ safeArea: String?) -> Double { safeArea == "action" ? 0.035 : safeArea == "title" ? 0.05 : 0 }

    public static func box(anchor: String, marginPct: Double, sizePct: Double, aspect: Double, safeArea: String? = nil) -> CGRect {
        let ch = 1 / canvasAspect                       // canvas height in widths
        let w = min(max(sizePct / 100, 0.01), 1)
        let h = min(w * aspect, ch)
        let m = marginPct / 100, ix = inset(safeArea), iy = inset(safeArea) * ch
        let left = ix + m, right = 1 - ix - m - w, top = iy + m, bottom = ch - iy - m - h
        let (x, y): (Double, Double)
        switch anchor {
        case "top_left": (x, y) = (left, top)
        case "top_right": (x, y) = (right, top)
        case "bottom_left": (x, y) = (left, bottom)
        case "bottom_right": (x, y) = (right, bottom)
        case "top_center": (x, y) = ((1 - w) / 2, top)
        case "bottom_center": (x, y) = ((1 - w) / 2, bottom)
        default: (x, y) = ((1 - w) / 2, (ch - h) / 2)
        }
        let cx = min(max(x, 0), max(1 - w, 0)), cy = min(max(y, 0), max(ch - h, 0))
        return CGRect(x: cx, y: cy / ch, width: w, height: h / ch)
    }

    /// Pull a value onto the nearest target when it is within `within` (edges and the middle of the box).
    public static func snap(_ v: Double, targets: [Double] = [0, 0.5, 1], within: Double = 0.025) -> Double {
        for t in targets where abs(v - t) <= within { return t }
        return v
    }

    /// A moved layer rectangle: both edges and the centre can snap; the rectangle stays inside the box.
    public static func snapped(_ r: CGRect, within: Double = 0.025) -> CGRect {
        var o = r
        let x0 = snap(r.minX, within: within), x1 = snap(r.maxX, within: within), xc = snap(r.midX, within: within)
        if x0 != r.minX { o.origin.x = x0 } else if x1 != r.maxX { o.origin.x = x1 - r.width } else if xc != r.midX { o.origin.x = xc - r.width / 2 }
        let y0 = snap(r.minY, within: within), y1 = snap(r.maxY, within: within), yc = snap(r.midY, within: within)
        if y0 != r.minY { o.origin.y = y0 } else if y1 != r.maxY { o.origin.y = y1 - r.height } else if yc != r.midY { o.origin.y = yc - r.height / 2 }
        o.origin.x = min(max(o.origin.x, 0), max(1 - o.width, 0)); o.origin.y = min(max(o.origin.y, 0), max(1 - o.height, 0))
        return o
    }
}

/// Moving a whole title by hand: kept inside the frame, catching on the places the anchors would put it and on the safe margins.
public enum TitlePlacement {
    public enum Result: Equatable { case anchor(String), free(x: Double, y: Double) }
    public static func moved(box: CGRect, by d: CGSize, anchors: [(anchor: String, x: Double, y: Double)], safeInset: Double, within: Double = 0.02) -> Result {
        var x = min(max(box.minX + d.width, 0), max(1 - box.width, 0))
        var y = min(max(box.minY + d.height, 0), max(1 - box.height, 0))
        if let hit = anchors.first(where: { abs($0.x - x) <= within && abs($0.y - y) <= within }) { return .anchor(hit.anchor) }
        for t in [safeInset, 1 - safeInset - box.width] where abs(x - t) <= within { x = t }
        for t in [safeInset, 1 - safeInset - box.height] where abs(y - t) <= within { y = t }
        return .free(x: x, y: y)
    }
}

/// The play button's timeline: entrance, a hold, exit; mapped to the preview's `moment` and `at_ms`.
public enum TitleTimeline {
    /// Total time of an animation with `steps` stagger groups (duration plus one stagger per step after the first).
    public static func total(durationMs: Int, staggerMs: Int, steps: Int) -> Int { durationMs + staggerMs * max(steps - 1, 0) }
    public static func moment(at t: Int, inMs: Int, holdMs: Int, outMs: Int) -> (moment: String, atMs: Int) {
        if t < inMs { return ("in", max(t, 0)) }
        if t < inMs + holdMs { return ("hold", 0) }
        return ("out", min(t - inMs - holdMs, outMs))
    }
    public static func length(inMs: Int, holdMs: Int, outMs: Int) -> Int { inMs + holdMs + outMs }
}

/// Scripts the title drawing does not shape yet (it would draw letters unjoined or in the wrong order).
public enum UnshapedScript {
    public static func contains(_ s: String) -> Bool {
        s.unicodeScalars.contains { u in
            switch u.value {
            case 0x0590...0x08FF, 0x0900...0x0DFF, 0x0E00...0x0EFF, 0x1000...0x109F, 0x1780...0x17FF, 0xFB1D...0xFDFF, 0xFE70...0xFEFF: return true
            default: return false
            }
        }
    }
}

public extension Color {
    init?(hex: String) {
        var s = hex.trimmingCharacters(in: .whitespaces); if s.hasPrefix("#") { s.removeFirst() }
        if s.count == 3 { s = s.map { "\($0)\($0)" }.joined() }
        guard s.count == 6 || s.count == 8, let v = UInt64(s, radix: 16) else { return nil }
        let a = s.count == 8 ? Double(v & 0xff) / 255 : 1, sh = s.count == 8 ? 8 : 0
        self.init(.sRGB, red: Double((v >> (16 + UInt64(sh))) & 0xff) / 255, green: Double((v >> (8 + UInt64(sh))) & 0xff) / 255, blue: Double((v >> UInt64(sh)) & 0xff) / 255, opacity: a)
    }
    /// `#rrggbb` (or `#rrggbbaa` when not opaque).
    var hexString: String {
        #if canImport(AppKit)
        let c = NSColor(self).usingColorSpace(.sRGB) ?? .white
        let (r, g, b, a) = (c.redComponent, c.greenComponent, c.blueComponent, c.alphaComponent)
        #else
        var r: CGFloat = 1, g: CGFloat = 1, b: CGFloat = 1, a: CGFloat = 1
        UIColor(self).getRed(&r, green: &g, blue: &b, alpha: &a)
        #endif
        func h(_ x: CGFloat) -> String { String(format: "%02x", Int((min(max(x, 0), 1) * 255).rounded())) }
        return "#" + h(r) + h(g) + h(b) + (a < 0.999 ? h(a) : "")
    }
}

/// A designed title as the state lists it (an `overlay` item with `overlay_kind: "design"`).
public struct TitleOverlay {
    public var item: StudioItem
    public init?(_ item: StudioItem) { guard item.kind == "overlay", item.raw["overlay_kind"]?.string == "design", item.raw["design"] != nil else { return nil }; self.item = item }
    public var id: String { item.itemID }
    public var name: String { item.name }
    var raw: JSONValue { item.raw }
    public var anchor: String { raw["anchor"]?.string ?? "bottom_left" }
    public var marginPct: Double { raw["margin_pct"]?.double ?? 4 }
    public var sizePct: Double { raw["size_pct"]?.double ?? 36 }
    public var opacity: Double { raw["opacity"]?.double ?? 1 }
    public var aspect: Double { raw["design"]?["aspect"]?.double ?? 0.2 }
    public var layers: [JSONValue] { raw["design"]?["layers"]?.array ?? [] }
    public var fieldDefs: [(id: String, label: String, def: String)] {
        (raw["design"]?["fields"]?.array ?? []).map { ($0["id"]?.string ?? "", $0["label"]?.string ?? $0["id"]?.string ?? "", $0["default"]?.string ?? "") }
    }
    public func value(_ field: String) -> String { raw["fields"]?[field]?.string ?? fieldDefs.first { $0.id == field }?.def ?? "" }
    public func anim(_ which: String) -> (kind: String, ms: Int, easing: String, staggerMs: Int) {
        let a = raw["design"]?[which]
        return (a?["kind"]?.string ?? "fade", Int((a?["duration_us"]?.double ?? 400_000) / 1000), a?["easing"]?.string ?? "ease_out", Int((a?["stagger_us"]?.double ?? 0) / 1000))
    }
    public var steps: Int { (layers.compactMap { $0["step"]?.double }.max().map { Int($0) } ?? 0) + 1 }
    public func output(_ key: String) -> Bool { raw["outputs"]?[key]?.bool ?? true }
    public func layer(_ id: String) -> JSONValue? { layers.first { $0["id"]?.string == id } }
    public var on: Bool { raw["on"]?.bool ?? false }
    /// A box dragged somewhere of its own (left and top as fractions of the frame); nil when it sits at an anchor.
    public var freePosition: (x: Double, y: Double)? { if let x = raw["x"]?.double, let y = raw["y"]?.double { return (x, y) }; return nil }
    /// The engine's own account of the box now (fractions of the frame), and where each anchor would put it (snap targets).
    public var placeBox: CGRect? {
        guard let b = raw["place_box"], let x = b["x"]?.double, let y = b["y"]?.double, let w = b["w"]?.double, let h = b["h"]?.double else { return nil }
        return CGRect(x: x, y: y, width: w, height: h)
    }
    public var anchorPoints: [(anchor: String, x: Double, y: Double)] {
        (raw["place_box"]?["anchors"]?.array ?? []).compactMap { a in
            guard let n = a["anchor"]?.string, let x = a["x"]?.double, let y = a["y"]?.double else { return nil }
            return (n, x, y)
        }
    }
}

extension JSONValue {
    /// Back to Foundation objects, for a request.
    var foundation: Any {
        switch self {
        case .null: return NSNull()
        case .bool(let b): return b
        case .number(let n): return n
        case .string(let s): return s
        case .array(let a): return a.map(\.foundation)
        case .object(let o): return o.mapValues(\.foundation)
        }
    }
}

// MARK: small controls

/// A slider that moves smoothly under the finger. While it is dragged each value goes to `preview` (the edit canvas redraws
/// from the local draft); the value is sent with `commit` once, on release. A change that is not a drag (a key, an assistive
/// tool) is committed at once.
struct LiveSlider: View {
    var title: LocalizedStringKey
    var value: Double
    var range: ClosedRange<Double>
    var format: (Double) -> String = { String(format: "%.2f", $0) }
    var id: String
    var preview: ((Double) -> Void)?
    var commit: (Double) -> Void
    @State private var local: Double = 0
    @State private var dragging = false

    init(title: LocalizedStringKey, value: Double, range: ClosedRange<Double>, format: @escaping (Double) -> String = { String(format: "%.2f", $0) }, id: String,
         preview: ((Double) -> Void)? = nil, commit: @escaping (Double) -> Void) {
        self.title = title; self.value = value; self.range = range; self.format = format; self.id = id; self.preview = preview; self.commit = commit
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack { Text(title).studioHelper(); Spacer(); Text(format(dragging ? local : value)).font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.text) }
            Slider(value: Binding(get: { dragging ? local : value }, set: { v in
                local = v
                if dragging { preview?(v) } else { commit(v) }
            }), in: range) { editing in
                if editing { local = value; dragging = true } else if dragging { dragging = false; commit(local) }
            }
            .accessibilityIdentifier(id).accessibilityLabel(title)
        }
    }
}

/// A colour well with a few ready colours and the ones used lately (no yellow, gold or amber among the ready colours).
/// `change` gets the colour and whether it is final: a swatch is, the system colour panel (which reports every movement) is not.
struct ColorRow: View {
    var title: LocalizedStringKey
    var hex: String
    var id: String
    var change: (String, Bool) -> Void
    @State private var recent: [String] = ColorRow.loadRecent()
    /// The colour last chosen in the system colour panel: remembered once it settles, not for every movement.
    @State private var picked: String?
    static let ready = ["#ffffff", "#0f172a", "#38bdf8", "#14b8a6", "#6366f1", "#a855f7", "#ef4444", "#22c55e", "#64748b", "#000000"]
    static let recentKey = "snapeye.title.recentColors"
    static func loadRecent() -> [String] { UserDefaults.standard.stringArray(forKey: recentKey) ?? [] }
    static func remember(_ hex: String, in list: [String]) -> [String] {
        Array(([hex] + list.filter { $0 != hex }).prefix(6))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s0 + 2) {
            HStack {
                Text(title).studioHelper()
                Spacer()
                ColorPicker("", selection: Binding(get: { Color(hex: hex) ?? .white }, set: { let c = $0.hexString; picked = c; set(c, final: false) }), supportsOpacity: true)
                    .labelsHidden().frame(width: 52, height: StudioTheme.inputHeight).accessibilityLabel(title).accessibilityIdentifier(id)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: StudioTheme.s1) {
                    ForEach(recent + Self.ready.filter { !recent.contains($0) }, id: \.self) { c in
                        Button { set(c, final: true) } label: {
                            Circle().fill(Color(hex: c) ?? .clear).frame(width: 28, height: 28)
                                .overlay(Circle().stroke(StudioTheme.line, lineWidth: 1))
                                .overlay(Circle().stroke(StudioTheme.accent, lineWidth: c.lowercased() == hex.lowercased() ? 3 : 0).padding(-3))
                        }.buttonStyle(.plain).accessibilityLabel(c).accessibilityIdentifier(id + "-swatch-" + c.dropFirst())
                    }
                }.padding(3)
            }
        }
        // A colour from the panel joins the recent ones when the person stops moving it.
        .task(id: picked) {
            guard let c = picked else { return }
            try? await Task.sleep(for: .milliseconds(600))
            if !Task.isCancelled { remember(c); picked = nil }
        }
    }
    private func remember(_ c: String) {
        recent = Self.remember(c, in: recent); UserDefaults.standard.set(recent, forKey: Self.recentKey)
    }
    private func set(_ c: String, final: Bool) {
        if final { picked = nil; remember(c) }
        change(c, final)
    }
}
