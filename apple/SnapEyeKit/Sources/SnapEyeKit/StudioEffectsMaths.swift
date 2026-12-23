import CoreGraphics
import Foundation

/// The pure maths of the Effects panel (design/STUDIO-EFFECTS.md 3): turning, the crop box, mapping a finger on the turned
/// picture back to the source's own sides, fitting the picture on the stage, and which source the panel opens on. No views,
/// no engine: the kit tests check it against `picture-vectors.json`, the same vectors the web Studio's `picture-maths.js` uses.
enum EffectsMaths {
    /// The stage's height in a phone's scrolling Effects panel, from the width alone: 16:9 with room for the crop handles while the
    /// picture is upright, a square once it is turned on its side. It never depends on the panel's height, so the content's
    /// height is the real one and the panel can scroll to the very end of it.
    static func naturalStageHeight(width: CGFloat, upright: Bool) -> CGFloat {
        let flat = width * 9 / 16 + 28
        return upright ? min(width, flat) : width
    }

    /// A turn as a quarter (0, 90, 180 or 270) and a fine straightening angle in (-45, 45].
    static func splitTurn(_ deg: Double) -> (quarter: Int, fine: Double) {
        let d = wrap(deg)
        let q = Int(((d - 45) / 90).rounded(.up))
        return ((q % 4) * 90, clean(d - Double(q) * 90))
    }
    /// A quarter and a fine angle as one turn in [0, 360).
    static func joinTurn(quarter: Int, fine: Double) -> Double { wrap(Double(quarter) + fine) }
    static func wrap(_ deg: Double) -> Double {
        let w = deg.truncatingRemainder(dividingBy: 360)
        let v = w < 0 ? w + 360 : w
        return v >= 360 ? 0 : clean(v)
    }
    /// Rounds away float noise (90.00000000001), so a readout and a comparison agree.
    static func clean(_ v: Double) -> Double { (v * 1e6).rounded() / 1e6 }

    /// The straighten dial: -45 to +45 in steps of 0.5, snapping to 0 within a degree.
    static func dialValue(_ raw: Double) -> Double {
        let v = min(45, max(-45, raw))
        if abs(v) < 1 { return 0 }
        return (v * 2).rounded() / 2
    }
    /// "0°", "+2.5°", "-7°".
    static func angleLabel(_ fine: Double) -> String {
        let v = (fine * 2).rounded() / 2
        if v == 0 { return "0°" }
        return (v > 0 ? "+" : "-") + number(abs(v)) + "°"
    }
    /// At most one decimal, no trailing ".0": 90, 90.5, 12.3.
    static func number(_ v: Double) -> String {
        let r = (v * 10).rounded() / 10
        return r == r.rounded() ? String(Int(r)) : String(format: "%.1f", r)
    }

    // MARK: the crop box

    /// Fractions of the source's own picture (before turning) cut from each side. Each side is 0 to 0.9 and opposite sides
    /// leave at least a tenth (the engine's own rule, so a refused crop cannot come from this panel).
    struct CropBox: Equatable {
        var l: Double = 0, t: Double = 0, r: Double = 0, b: Double = 0
        static let limit = 0.9
        var isZero: Bool { l == 0 && t == 0 && r == 0 && b == 0 }
        /// Each side 0...0.9; where opposite sides leave under a tenth, the right (bottom) side gives way.
        func clamped() -> CropBox {
            let l = Self.side(l), t = Self.side(t)
            return CropBox(l: l, t: t, r: min(Self.side(r), EffectsMaths.clean(Self.limit - l)), b: min(Self.side(b), EffectsMaths.clean(Self.limit - t)))
        }
        static func side(_ v: Double) -> Double { v.isFinite ? min(limit, max(0, v)) : 0 }
        /// What the engine is sent: `{left, top, right, bottom}`.
        var press: [String: Double] { ["left": EffectsMaths.clean(l), "top": EffectsMaths.clean(t), "right": EffectsMaths.clean(r), "bottom": EffectsMaths.clean(b)] }
        func value(_ side: Side) -> Double { switch side { case .left: return l; case .top: return t; case .right: return r; case .bottom: return b } }
        /// Close enough to `o` that the engine's answer matches what was sent.
        func near(_ o: CropBox) -> Bool { abs(l - o.l) < 0.002 && abs(t - o.t) < 0.002 && abs(r - o.r) < 0.002 && abs(b - o.b) < 0.002 }
    }

    /// A side of the source's own picture, or of the picture as it is seen.
    enum Side: String, CaseIterable { case top, right, bottom, left
        /// Clockwise order: top, right, bottom, left.
        var index: Int { Self.allCases.firstIndex(of: self)! }
        static func at(_ i: Int) -> Side { allCases[((i % 4) + 4) % 4] }
    }

    /// What is being dragged: one side, a corner (two sides) or the whole box.
    enum Handle: Equatable {
        case side(Side), corner(Side, Side), box
        init?(_ name: String) {
            switch name {
            case "left", "top", "right", "bottom": self = .side(Side(rawValue: name)!)
            case "tl": self = .corner(.top, .left)
            case "tr": self = .corner(.top, .right)
            case "bl": self = .corner(.bottom, .left)
            case "br": self = .corner(.bottom, .right)
            case "box": self = .box
            default: return nil
            }
        }
        var sides: [Side] {
            switch self { case .side(let s): return [s]; case .corner(let a, let b): return [a, b]; case .box: return [] }
        }
    }

    /// The box after a drag of `handle` by `d` (fractions of the source's width and height, in the source's own directions).
    /// The moving side stops at the opposite one; the box slides as a whole and keeps its size.
    static func moved(_ box: CropBox, _ handle: Handle, _ d: (dx: Double, dy: Double)) -> CropBox {
        var c = box
        let lim = CropBox.limit
        if handle == .box {
            let dx = min(c.r, max(-c.l, d.dx)), dy = min(c.b, max(-c.t, d.dy))
            c.l += dx; c.r -= dx; c.t += dy; c.b -= dy
            return CropBox(l: clean(c.l), t: clean(c.t), r: clean(c.r), b: clean(c.b))
        }
        for s in handle.sides {
            switch s {
            case .left: c.l = min(lim - c.r, max(0, c.l + d.dx))
            case .right: c.r = min(lim - c.l, max(0, c.r - d.dx))
            case .top: c.t = min(lim - c.b, max(0, c.t + d.dy))
            case .bottom: c.b = min(lim - c.t, max(0, c.b - d.dy))
            }
        }
        return CropBox(l: clean(c.l), t: clean(c.t), r: clean(c.r), b: clean(c.b))
    }

    /// A drag seen on the stage (points, untransformed) as a move in the source's own picture: turned back by the whole turn,
    /// flipped when mirrored, divided by the size the picture is shown at (before turning). The handle under the finger moves
    /// with the finger at any turn: after Rotate right, dragging the edge on top down trims the source's left.
    static func toSource(dx: Double, dy: Double, turnDeg: Double, mirror: Bool, shown: CGSize) -> (dx: Double, dy: Double) {
        let a = turnDeg * .pi / 180
        let x = cos(a) * dx + sin(a) * dy
        let y = -sin(a) * dx + cos(a) * dy
        let w = max(1, Double(shown.width)), h = max(1, Double(shown.height))
        return (clean((mirror ? -x : x) / w), clean(y / h))
    }

    /// Where a point of the source's own picture (0...1 each way) is drawn on the stage: mirrored, turned about the stage centre.
    static func toStage(u: Double, v: Double, turnDeg: Double, mirror: Bool, shown: CGSize, stage: CGSize) -> CGPoint {
        var x = (u - 0.5) * Double(shown.width), y = (v - 0.5) * Double(shown.height)
        if mirror { x = -x }
        let a = turnDeg * .pi / 180
        return CGPoint(x: Double(stage.width) / 2 + x * cos(a) - y * sin(a), y: Double(stage.height) / 2 + x * sin(a) + y * cos(a))
    }

    /// Which side of the picture on screen a side of the source becomes: mirrored first, then turned clockwise by quarters.
    static func seenSide(_ source: Side, quarter: Int, mirror: Bool) -> Side {
        let m: Side = mirror ? (source == .left ? .right : source == .right ? .left : source) : source
        return Side.at(m.index + quarter / 90)
    }
    /// The side of the source under a side seen on screen.
    static func sourceSide(_ seen: Side, quarter: Int, mirror: Bool) -> Side {
        let m = Side.at(seen.index - quarter / 90)
        return mirror ? (m == .left ? .right : m == .right ? .left : m) : m
    }
    /// A corner of the source ("tl") named as it is seen ("tr" after a mirror).
    static func seenCorner(_ corner: String, quarter: Int, mirror: Bool) -> String {
        guard case .corner(let a, let b) = Handle(corner) else { return corner }
        let s = [seenSide(a, quarter: quarter, mirror: mirror), seenSide(b, quarter: quarter, mirror: mirror)]
        return (s.contains(.top) ? "t" : "b") + (s.contains(.left) ? "l" : "r")
    }

    /// The size to draw the source picture at (before turning) so that its turned bounding box fits the stage with `inset`
    /// all round (room for the handles when nothing is cropped).
    static func fit(aspect: Double, turnDeg: Double, stage: CGSize, inset: Double = 14) -> CGSize {
        let a = max(0.05, aspect.isFinite ? aspect : 16.0 / 9.0)
        let W = max(1, Double(stage.width) - 2 * inset), H = max(1, Double(stage.height) - 2 * inset)
        let r = turnDeg * .pi / 180
        let c = abs(cos(r)), s = abs(sin(r))
        let w = min(W / (c + s / a), H / (s + c / a))
        return CGSize(width: clean(w), height: clean(w / a))
    }

    /// Whole percents of the picture kept across and down: "Keeps 80% wide, 62% high".
    static func keptPercent(_ box: CropBox) -> (w: Int, h: Int) {
        (Int(((1 - box.l - box.r) * 100).rounded()), Int(((1 - box.t - box.b) * 100).rounded()))
    }
}

/// One source the Effects panel can show, read from its `source_orient` state item.
struct EffectsSource: Equatable, Identifiable {
    var id: String
    var name: String
    var turn: Double
    var mirror: Bool
    var crop: EffectsMaths.CropBox
    var kind: String
    var scenes: [String]
    var onAir: Bool
    var next: Bool
    var adjustable: Bool

    init(id: String, name: String, turn: Double = 0, mirror: Bool = false, crop: EffectsMaths.CropBox = .init(), kind: String = "camera",
         scenes: [String] = [], onAir: Bool = false, next: Bool = false, adjustable: Bool = true) {
        self.id = id; self.name = name; self.turn = turn; self.mirror = mirror; self.crop = crop; self.kind = kind
        self.scenes = scenes; self.onAir = onAir; self.next = next; self.adjustable = adjustable
    }

    init(_ item: JSONValue) {
        let c = item["crop"]
        id = item["id"]?.string ?? ""
        name = item["name"]?.string ?? id
        turn = EffectsMaths.wrap(item["turn_deg"]?.double ?? 0)
        mirror = item["mirror"]?.bool ?? false
        crop = EffectsMaths.CropBox(l: c?["left"]?.double ?? 0, t: c?["top"]?.double ?? 0, r: c?["right"]?.double ?? 0, b: c?["bottom"]?.double ?? 0)
        kind = item["source_kind"]?.string ?? ""
        scenes = (item["scenes"]?.array ?? []).compactMap { $0["name"]?.string ?? $0["id"]?.string }
        onAir = item["on_air"]?.bool ?? false
        next = item["next"]?.bool ?? false
        // An older engine sends no `adjustable`: everything but the engine's own two pictures.
        adjustable = item["adjustable"]?.bool ?? !["pause_card", "visualizer"].contains(id)
    }

    /// Nothing is set: no turn, no mirror, no crop.
    var isDefault: Bool { turn == 0 && !mirror && crop.isZero }

    /// The sentence assistive tools read for the stage, from engine state: "Showing 80 by 100 percent of the picture, turned 90°."
    var summary: String {
        let k = EffectsMaths.keptPercent(crop)
        let turned = EffectsMaths.number(turn)
        return mirror ? trf("Showing %@ by %@ percent of the picture, turned %@°, mirrored.", "\(k.w)", "\(k.h)", turned)
            : trf("Showing %@ by %@ percent of the picture, turned %@°.", "\(k.w)", "\(k.h)", turned)
    }

    /// The SF Symbol for a source with no picture yet.
    var glyph: String {
        switch kind {
        case "phone": return "iphone"
        case "ndi": return "network"
        case "screen": return "display"
        case "window": return "macwindow"
        case "image": return "photo"
        case "media": return "film"
        default: return "video"
        }
    }

    /// The adjustable sources of a state, in project order.
    static func all(_ state: StudioState) -> [EffectsSource] {
        state.items("source_orient").map { EffectsSource($0.raw) }.filter(\.adjustable)
    }

    /// The source the panel opens on: the first adjustable one that is next, else on air, else the first.
    static func defaultSource(_ items: [EffectsSource]) -> String? {
        let a = items.filter(\.adjustable)
        return (a.first(where: \.next) ?? a.first(where: \.onAir) ?? a.first)?.id
    }
}
