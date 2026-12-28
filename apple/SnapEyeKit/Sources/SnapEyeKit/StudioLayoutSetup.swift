import Foundation

// Setting up a layout on a phone (design/STUDIO-LAYOUTS-PHONE.md). The engine already has everything: a layout is a template over
// named slots (`content`, `cam1` ..), a scene says which source fills each slot (`layout:<id>` with `slots`), and a tile has a
// rectangle plus a style with a crop and a zoom window (`layout_save`). The web Studio's editor (ui/studio/layouts.js) drives the same
// presses. Nothing here is a model of its own: it reads the engine's `layout` and `scene_layout` items and writes the same
// presses, with the arithmetic (split, corner, size, crop) kept pure so it can be tested.

/// The three layouts a phone can set up.
public enum StudioLayoutKind: String, CaseIterable, Sendable {
    case sideBySide, pictureInPicture, fourAcross

    /// The slots the layout's tiles use, in the order the panes are listed.
    public var slots: [String] {
        switch self {
        case .sideBySide: return ["content", "cam1"]
        case .pictureInPicture: return ["content", "cam1"]
        case .fourAcross: return ["cam1", "cam2", "cam3", "cam4"]
        }
    }
    /// The built-in layout the layout picker's card switches to.
    public var presetID: String {
        switch self {
        case .sideBySide: return "side-by-side"
        case .pictureInPicture: return "pip-br"
        case .fourAcross: return "gallery-4"
        }
    }
    /// The name of the project's own copy that carries a person's changes. It is stored in the project, so it is one fixed
    /// English name (it is never shown as a layout name on the phone, where the cards are the built-in ones).
    public var customName: String {
        switch self {
        case .sideBySide: return "Side by side (set up)"
        case .pictureInPicture: return "Picture in picture (set up)"
        case .fourAcross: return "Four across (set up)"
        }
    }

    /// The copy that carries one scene's changes. Each scene has its own: a picture in picture moved on one scene never moves on
    /// another (before, one copy per kind was shared by every scene that used it, so a change on one scene changed them all).
    public func customName(scene: String) -> String { customName + Self.sceneMark + scene }
    static let sceneMark = " \u{00B7} "

    /// The kind's name as a person reads it (the English key; `tr` it where it is shown).
    var plainName: String {
        switch self {
        case .sideBySide: return "Side by side"
        case .pictureInPicture: return "Picture in picture"
        case .fourAcross: return "Four across"
        }
    }

    /// What a person is shown for a layout the project owns. A scene's own copy is stored under `<kind> · <scene id>` (see
    /// `customName(scene:)`); the id is a key, never words, so it is shown as the kind and the scene's own name (and as the kind alone
    /// when the scene is gone). Any other layout keeps its name.
    public static func shownName(_ name: String, scenes: [StudioItem]) -> String {
        for kind in allCases {
            if name == kind.customName { return tr(kind.plainName) }
            if name.hasPrefix(kind.customName + sceneMark) {
                let id = String(name.dropFirst((kind.customName + sceneMark).count))
                guard let scene = scenes.first(where: { $0.itemID == id }) else { return tr(kind.plainName) }
                return tr(kind.plainName) + sceneMark + scene.name
            }
        }
        return name
    }

    /// Which of the three a layout is: a built-in by its id, the project's own copy by its name (a scene's own copy or the older
    /// one shared by every scene).
    public static func of(id: String?, name: String? = nil, custom: Bool = false) -> StudioLayoutKind? {
        if custom { return allCases.first { name == $0.customName || (name?.hasPrefix($0.customName + sceneMark) ?? false) } }
        guard let id else { return nil }
        if id == "side-by-side" { return .sideBySide }
        if id.hasPrefix("pip-") { return .pictureInPicture }
        if id == "gallery-4" { return .fourAcross }
        return nil
    }
}

public enum StudioPipCorner: CaseIterable, Sendable {
    case topLeft, topRight, bottomLeft, bottomRight
    /// The engine's id for the corner's built-in layout (`pip-tl` ..).
    public var code: String {
        switch self {
        case .topLeft: return "tl"
        case .topRight: return "tr"
        case .bottomLeft: return "bl"
        case .bottomRight: return "br"
        }
    }
    public var presetID: String { "pip-" + code }
}

/// One tile of a layout as the engine sends it (`Tile::to_wire`): the whole style is kept as it came, so what this code does not
/// touch (border, shadow, label, mirror, luma key) goes back unchanged.
public struct StudioLayoutTile: Equatable, Sendable {
    public var slot: String
    public var x: Double, y: Double, w: Double, h: Double
    public var z: Int
    public var style: [String: JSONValue]

    public init(slot: String, x: Double, y: Double, w: Double, h: Double, z: Int = 0, style: [String: JSONValue] = [:]) {
        self.slot = slot; self.x = x; self.y = y; self.w = w; self.h = h; self.z = z; self.style = style
    }

    public init?(_ v: JSONValue) {
        guard let slot = v["slot"]?.string, let r = v["rect"],
              let x = r["x"]?.double, let y = r["y"]?.double, let w = r["w"]?.double, let h = r["h"]?.double else { return nil }
        self.init(slot: slot, x: x, y: y, w: w, h: h, z: Int(v["z"]?.double ?? 0), style: v["style"]?.object ?? [:])
    }

    /// The shape `layout_save` reads.
    public var wire: [String: Any] {
        ["slot": slot, "rect": ["x": x, "y": y, "w": w, "h": h], "z": z, "style": style.mapValues(\.foundation)]
    }

    /// How much is trimmed from each side, as `[left, top, right, bottom]`.
    public var crop: [Double] {
        get {
            let a = style["crop"]?.array?.map { $0.double ?? 0 } ?? []
            return a.count == 4 ? a : [0, 0, 0, 0]
        }
        set { style["crop"] = .array(newValue.map { .number($0) }) }
    }
    /// 1 shows the whole picture; 2 shows the middle half.
    public var zoom: Double {
        get { style["zoom"]?.double ?? 1 }
        set { style["zoom"] = .number(newValue) }
    }
    /// The centre of the zoom window in the picture (0 to 1 each way).
    public var zoomAt: [Double] {
        get {
            let a = style["zoom_at"]?.array?.map { $0.double ?? 0.5 } ?? []
            return a.count == 2 ? a : [0.5, 0.5]
        }
        set { style["zoom_at"] = .array(newValue.map { .number($0) }) }
    }
    /// Whether the picture is framed in any way.
    public var isFramed: Bool { zoom > 1.0001 || crop.contains { $0 > 0.0001 } || zoomAt != [0.5, 0.5] }
}

/// The arithmetic of the setup controls. All pure.
public enum StudioLayoutMaths {
    /// How much of the width the left picture may take.
    public static let splitRange: ClosedRange<Double> = 0.2...0.8
    /// How wide the small picture may be, as a fraction of the picture's width.
    public static let pipSizeRange: ClosedRange<Double> = 0.15...0.6
    public static let zoomRange: ClosedRange<Double> = 1...3
    /// One trimmed side, and two opposite sides together, never take more than this of the picture.
    public static let cropSideMax = 0.45
    public static let pipMargin = 0.02
    public static let pipAspect = 16.0 / 9.0
    /// The studio canvas the built-in layouts are drawn for.
    public static let studioCanvasAspect = 16.0 / 9.0
    /// The default width of the corner picture (the engine's `PIP_FRACTION`): a whole face with headroom.
    public static let pipDefaultFraction = 0.3

    public static func clamp(_ v: Double, _ r: ClosedRange<Double>) -> Double { min(r.upperBound, max(r.lowerBound, v.isFinite ? v : r.lowerBound)) }
    public static func clampSplit(_ v: Double) -> Double { clamp(v, splitRange) }

    /// Side by side with the left picture taking `split` of the width: the `content` tile on the left, `cam1` filling the rest.
    public static func sideBySide(_ tiles: [StudioLayoutTile], split: Double) -> [StudioLayoutTile] {
        let s = clampSplit(split)
        return tiles.map { t in
            var t = t
            if t.slot == "content" { t.x = 0; t.w = s }
            else if t.slot == "cam1" { t.x = s; t.w = 1 - s }
            return t
        }
    }
    /// The share of the width the left picture has (the `content` tile).
    public static func split(of tiles: [StudioLayoutTile]) -> Double {
        clampSplit(tiles.first { $0.slot == "content" }?.w ?? 0.5)
    }

    /// The small picture's rectangle (the engine's `Rect::pip_on`): `fraction` of the width, `aspect` wide over high *on screen*,
    /// `pipMargin` from the edges. Rectangles are in canvas units, so the height is `w * canvasAspect / aspect`: dividing by the
    /// aspect alone made the 16:9 corner picture 3.2:1 (a 285x90 strip in a 1141x643 picture) and cut a face to the forehead.
    public static func pipRect(corner: StudioPipCorner, fraction: Double, aspect: Double = pipAspect, canvasAspect: Double = studioCanvasAspect)
        -> (x: Double, y: Double, w: Double, h: Double) {
        let w = clamp(fraction, pipSizeRange)
        let h = min(1, w * max(0.1, canvasAspect) / max(0.1, aspect))
        let left = corner == .topLeft || corner == .bottomLeft
        let top = corner == .topLeft || corner == .topRight
        return (left ? pipMargin : 1 - pipMargin - w, top ? pipMargin : 1 - pipMargin - h, w, h)
    }
    /// Put the `cam1` tile in a corner at a size and shape; the `content` tile is left as it is.
    public static func pip(_ tiles: [StudioLayoutTile], corner: StudioPipCorner, fraction: Double, aspect: Double = pipAspect) -> [StudioLayoutTile] {
        let r = pipRect(corner: corner, fraction: fraction, aspect: aspect)
        return tiles.map { t in
            var t = t
            if t.slot == "cam1" { t.x = r.x; t.y = r.y; t.w = r.w; t.h = r.h }
            return t
        }
    }
    /// The corner a small picture sits in (by its centre) and its width.
    public static func pipCorner(of tile: StudioLayoutTile) -> StudioPipCorner {
        let left = tile.x + tile.w / 2 < 0.5, top = tile.y + tile.h / 2 < 0.5
        switch (left, top) {
        case (true, true): return .topLeft
        case (false, true): return .topRight
        case (true, false): return .bottomLeft
        case (false, false): return .bottomRight
        }
    }
    public static func pipFraction(of tile: StudioLayoutTile) -> Double { clamp(tile.w, pipSizeRange) }
    /// How wide over high the small picture looks on screen.
    public static func pipAspectOnScreen(of tile: StudioLayoutTile) -> Double { tile.h > 0 ? tile.w * studioCanvasAspect / tile.h : pipAspect }
    /// The shape a small picture is closest to, and the shapes offered.
    public static let pipShapes: [Double] = [16.0 / 9.0, 4.0 / 3.0, 1.0]
    public static func pipShape(of tile: StudioLayoutTile) -> Double {
        let a = pipAspectOnScreen(of: tile)
        return pipShapes.min { abs($0 - a) < abs($1 - a) } ?? pipAspect
    }
    /// The geometry the version 2 setup gave the corner picture: 25% wide and 3.2:1 on screen. The engine moves a saved one to the
    /// 16:9 picture when it loads the project; this is for a picture the phone still holds.
    public static func isOldStripShape(_ t: StudioLayoutTile) -> Bool {
        abs(t.w - 0.25) < 1e-4 && abs(t.h - 0.25 * 9.0 / 16.0) < 1e-4
    }

    // MARK: free placement of the small picture (drag, pinch, snap)
    /// How near (of the canvas, each way) an edge or the centre must be to a guide to be pulled onto it.
    public static let pipSnapDistance = 0.03

    /// `v` pulled onto the nearest of `guides` when within `distance`.
    public static func snapped(_ v: Double, to guides: [Double], within distance: Double = pipSnapDistance) -> Double {
        guard let g = guides.min(by: { abs($0 - v) < abs($1 - v) }), abs(g - v) <= distance else { return v }
        return g
    }
    /// The small picture's lowest and highest top-left that keep `pipMargin` clear of every edge (a picture too big for the margins is centred).
    static func pipBounds(size: Double) -> ClosedRange<Double> {
        let lo = pipMargin, hi = 1 - pipMargin - size
        return hi >= lo ? lo...hi : (0.5 - size / 2)...(0.5 - size / 2)
    }
    /// The small picture moved by (`dx`, `dy`) canvas units, kept inside the margins and pulled onto the four corners, the edges' margin lines and
    /// the centre lines when it comes within `snap` of them.
    public static func pipMoved(_ tiles: [StudioLayoutTile], dx: Double, dy: Double, snap: Double = pipSnapDistance) -> [StudioLayoutTile] {
        tiles.map { t in
            guard t.slot == "cam1" else { return t }
            var t = t
            let bx = pipBounds(size: t.w), by = pipBounds(size: t.h)
            let x = clamp(t.x + dx, bx), y = clamp(t.y + dy, by)
            t.x = snapped(x, to: [bx.lowerBound, 0.5 - t.w / 2, bx.upperBound], within: snap)
            t.y = snapped(y, to: [by.lowerBound, 0.5 - t.h / 2, by.upperBound], within: snap)
            return t
        }
    }
    /// The small picture's guides it is on now: `x` and `y` are true when it sits on a margin line or the centre.
    public static func pipGuides(of t: StudioLayoutTile) -> (x: Bool, y: Bool) {
        let bx = pipBounds(size: t.w), by = pipBounds(size: t.h)
        let on = { (v: Double, g: [Double]) in g.contains { abs($0 - v) < 1e-6 } }
        return (on(t.x, [bx.lowerBound, 0.5 - t.w / 2, bx.upperBound]), on(t.y, [by.lowerBound, 0.5 - t.h / 2, by.upperBound]))
    }
    /// The small picture at a new width and shape, keeping the corner it is nearest to where it is (so the picture grows away from it), inside the margins.
    public static func pipResized(_ tiles: [StudioLayoutTile], fraction: Double, aspect: Double) -> [StudioLayoutTile] {
        tiles.map { t in
            guard t.slot == "cam1" else { return t }
            var t = t
            let c = pipCorner(of: t)
            // Never taller than the canvas less its margins (a square at 60 % of the width would be).
            let w = min(clamp(fraction, pipSizeRange), (1 - 2 * pipMargin) * max(0.1, aspect) / studioCanvasAspect)
            let h = w * studioCanvasAspect / max(0.1, aspect)
            let left = c == .topLeft || c == .bottomLeft, top = c == .topLeft || c == .topRight
            let x = left ? t.x : t.x + t.w - w, y = top ? t.y : t.y + t.h - h
            t.x = clamp(x, pipBounds(size: w)); t.y = clamp(y, pipBounds(size: h)); t.w = w; t.h = h
            return t
        }
    }
    /// A pinch: the width times `scale`, the shape kept (`aspect` is the chosen Shape).
    public static func pipPinched(_ tiles: [StudioLayoutTile], scale: Double, aspect: Double) -> [StudioLayoutTile] {
        guard let t = tiles.first(where: { $0.slot == "cam1" }), scale.isFinite, scale > 0 else { return tiles }
        return pipResized(tiles, fraction: t.w * scale, aspect: aspect)
    }

    /// A crop with one side set. The side stays within `cropSideMax`, and with its opposite side leaves at least a tenth of the
    /// picture (the engine refuses nothing here, but a picture trimmed to nothing is a mistake the slider should not allow).
    public static func crop(_ current: [Double], side: Int, to value: Double) -> [Double] {
        var c = current.count == 4 ? current : [0, 0, 0, 0]
        guard (0..<4).contains(side) else { return c }
        let opposite = c[(side + 2) % 4]
        c[side] = clamp(value, 0...min(cropSideMax, max(0, 0.9 - opposite)))
        return c
    }
    public static func clampZoom(_ v: Double) -> Double { clamp(v, zoomRange) }
    public static func clampPosition(_ v: Double) -> Double { clamp(v, 0...1) }

    /// The slots with two panes' sources swapped (an empty pane moves too).
    public static func swapped(_ slots: [String: String], _ a: String, _ b: String) -> [String: String] {
        var s = slots
        let sa = s[a], sb = s[b]
        s[a] = sb; s[b] = sa
        return s
    }
    /// The slots with one pane given a source (nil empties it).
    public static func assigning(_ slots: [String: String], slot: String, source: String?) -> [String: String] {
        var s = slots
        s[slot] = source
        return s
    }
    /// Tiles kept inside the canvas with a size, as `layout_save` insists.
    public static func normalised(_ tiles: [StudioLayoutTile]) -> [StudioLayoutTile] {
        tiles.map { t in
            var t = t
            t.w = clamp(t.w, 0.02...1); t.h = clamp(t.h, 0.02...1)
            t.x = clamp(t.x, 0...(1 - t.w)); t.y = clamp(t.y, 0...(1 - t.h))
            t.zoom = clampZoom(t.zoom)
            t.zoomAt = t.zoomAt.map(clampPosition)
            return t
        }
    }
}

/// What the Scenes panel shows for the layout on air: the layout, its tiles, who fills each slot, and the sources to choose from.
public struct StudioLayoutSetup: Equatable, Sendable {
    public var kind: StudioLayoutKind
    public var layoutID: String
    public var isCustom: Bool
    public var tiles: [StudioLayoutTile]
    /// The scene the layout is on (the program scene): layouts apply to it.
    public var scene: String
    public var slots: [String: String]
    public var sources: [(id: String, name: String)]
    /// The project's own copy that carries this kind's changes, once one is saved.
    public var customID: String?

    public static func == (a: StudioLayoutSetup, b: StudioLayoutSetup) -> Bool {
        a.kind == b.kind && a.layoutID == b.layoutID && a.isCustom == b.isCustom && a.tiles == b.tiles && a.scene == b.scene
            && a.slots == b.slots && a.customID == b.customID && a.sources.map(\.id) == b.sources.map(\.id) && a.sources.map(\.name) == b.sources.map(\.name)
    }

    /// The layout the program scene uses now, when it is one of the three. Nil when the scene has no layout or another one.
    public init?(_ s: StudioState) {
        let layouts = s.items("layout")
        let current = s.preview["layout"]?["current"]?.string ?? layouts.first { $0.raw["active"]?.bool == true }?.itemID
        guard let current, let item = layouts.first(where: { $0.itemID == current }) else { return nil }
        let custom = item.raw["custom"]?.bool ?? false
        guard let kind = StudioLayoutKind.of(id: current, name: item.raw["name"]?.string, custom: custom) else { return nil }
        let tiles = (item.raw["tiles"]?.array ?? []).compactMap(StudioLayoutTile.init)
        guard !tiles.isEmpty, let scene = s.scenes.first(where: { $0.program })?.itemID ?? s.preview["layout"]?["scene"]?.string else { return nil }
        self.kind = kind; layoutID = current; isCustom = custom; self.tiles = tiles; self.scene = scene
        let use = s.items("scene_layout").first { $0.raw["scene"]?.string == scene }
        slots = (use?.raw["slots"]?.object ?? [:]).compactMapValues(\.string)
        let pictures = s.items("source_orient")
        sources = (pictures.isEmpty ? s.scenes : pictures).map { (id: $0.itemID, name: $0.name) }
        customID = layouts.first { ($0.raw["custom"]?.bool ?? false) && $0.raw["name"]?.string == kind.customName(scene: scene) }?.itemID
    }

    public func tile(_ slot: String) -> StudioLayoutTile? { tiles.first { $0.slot == slot } }
    /// The tiles of the panes, in the order they are listed. A slot the layout lacks is left out.
    public var panes: [StudioLayoutTile] { kind.slots.compactMap(tile) }

    /// What a pane is called: by where it is in the picture, or for picture in picture by its job.
    public func paneName(_ t: StudioLayoutTile) -> String {
        switch kind {
        case .pictureInPicture: return t.slot == "content" ? tr("Main picture") : tr("Small picture")
        case .sideBySide: return t.x + t.w / 2 < 0.5 ? tr("Left picture") : tr("Right picture")
        case .fourAcross:
            let left = t.x + t.w / 2 < 0.5, top = t.y + t.h / 2 < 0.5
            return tr(top ? (left ? "Top left" : "Top right") : (left ? "Bottom left" : "Bottom right"))
        }
    }
    /// The name of the source in a slot, or nil when the slot is empty or the source is gone.
    public func sourceName(in slot: String) -> String? {
        slots[slot].flatMap { id in sources.first { $0.id == id }?.name }
    }
}

extension StudioModel {
    /// Who fills each pane: one atomic `layout:` press with the whole slot list (the engine glides the tiles that keep their
    /// source and fades the others), on the scene on air.
    public func setLayoutSlots(_ slots: [String: String]) async {
        guard let setup = StudioLayoutSetup(state) else { return }
        await press("layout:" + setup.layoutID, arg: ["scene": setup.scene, "slots": slots])
    }

    /// Change the layout's tiles: the change is made on the tiles the layout has now and saved as the project's own copy for this
    /// kind and scene (one copy per kind on each scene, made the first time and updated after; another scene's is never touched), which then goes on air. A refusal is shown as a message
    /// and nothing else changes.
    public func editLayoutTiles(_ change: ([StudioLayoutTile]) -> [StudioLayoutTile]) async {
        guard let setup = StudioLayoutSetup(state) else { return }
        let tiles = StudioLayoutMaths.normalised(change(setup.tiles))
        guard tiles != setup.tiles else { return }
        let name = setup.kind.customName(scene: setup.scene)
        var arg: [String: Any] = ["name": name, "tiles": tiles.map(\.wire)]
        if let id = setup.customID { arg["id"] = id }
        await press("layout_save", arg: arg)
        let copy = state.items("layout").first { ($0.raw["custom"]?.bool ?? false) && $0.raw["name"]?.string == name }
        // A refused save leaves the copy as it was (or absent): then nothing goes on air.
        guard let copy, StudioLayoutSetup.tilesMatch(copy, tiles) else { return }
        let saved = copy.itemID
        if setup.layoutID != saved { await press("layout:" + saved, arg: ["scene": setup.scene]) }
    }

    /// Back to the built-in layout of this kind (the project's own copy stays and is used again by the next change).
    public func resetLayout(_ kind: StudioLayoutKind) async {
        guard let setup = StudioLayoutSetup(state) else { return }
        await press("layout:" + kind.presetID, arg: ["scene": setup.scene])
    }
}

extension StudioLayoutSetup {
    /// Whether a layout item's tiles are these tiles (a saved copy is what was sent).
    static func tilesMatch(_ item: StudioItem, _ tiles: [StudioLayoutTile]) -> Bool {
        let have = (item.raw["tiles"]?.array ?? []).compactMap(StudioLayoutTile.init)
        guard have.count == tiles.count else { return false }
        return zip(have, tiles).allSatisfy { a, b in
            a.slot == b.slot && abs(a.x - b.x) < 1e-4 && abs(a.y - b.y) < 1e-4 && abs(a.w - b.w) < 1e-4 && abs(a.h - b.h) < 1e-4
                && abs(a.zoom - b.zoom) < 1e-4 && zip(a.crop, b.crop).allSatisfy { abs($0 - $1) < 1e-4 }
        }
    }
}
