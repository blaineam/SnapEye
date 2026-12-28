import XCTest
@testable import SnapEyeKit

/// Setting up a layout on a phone (design/STUDIO-LAYOUTS-PHONE.md): the arithmetic of the controls, the reading of the engine's
/// `layout` and `scene_layout` items, and the presses that go back.
@MainActor
final class StudioLayoutSetupTests: XCTestCase {
    // MARK: fixtures
    static func tile(_ slot: String, _ x: Double, _ y: Double, _ w: Double, _ h: Double, extra: String = "") -> String {
        #"{"slot":"\#(slot)","rect":{"x":\#(x),"y":\#(y),"w":\#(w),"h":\#(h)},"z":0,"style":{"border":null,"corner_radius":0.0,"shadow":false,"label":false,"highlight_speaking":false,"mirror":false,"crop":[0.0,0.0,0.0,0.0],"zoom":1.0,"zoom_at":[0.5,0.5],"luma_key":null\#(extra)}}"#
    }
    static let sideBySide = "[" + tile("content", 0, 0, 0.5, 1) + "," + tile("cam1", 0.5, 0, 0.5, 1) + "]"
    static let pipBR = "[" + tile("content", 0, 0, 1, 1) + "," + tile("cam1", 0.73, 0.7075, 0.25, 0.140625) + "]"
    static let four = "[" + [("cam1", 0.003, 0.003), ("cam2", 0.503, 0.003), ("cam3", 0.003, 0.503), ("cam4", 0.503, 0.503)].map { tile($0.0, $0.1, $0.2, 0.494, 0.494) }.joined(separator: ",") + "]"

    /// A state with the layouts given as `(id, name, custom, tiles)`, the one on air, and the program scene's slots.
    static func state(layouts: [(String, String, Bool, String)], current: String, slots: String = #"{"content":"cam-a","cam1":"cam-b"}"#) -> String {
        let items = layouts.map { #"{"kind":"layout","id":"\#($0.0)","name":"\#($0.1)","custom":\#($0.2),"active":\#($0.0 == current),"tiles":\#($0.3)}"# }
        let scenes = #"{"kind":"scene","id":"wide","name":"Wide","program":true,"preview":false},{"kind":"scene","id":"talk","name":"Talk","program":false,"preview":true}"#
        let sources = #"{"kind":"source_orient","id":"cam-a","name":"Camera A"},{"kind":"source_orient","id":"cam-b","name":"Camera B"},{"kind":"source_orient","id":"deck","name":"Slides"}"#
        return #"{"ok":true,"state":{"title":"T","status":"","live":false,"controls":[],"options":[],"items":[\#(scenes),\#(sources),{"kind":"scene_layout","scene":"wide","layout":"full-content","slots":\#(slots)},\#(items.joined(separator: ","))],"preview":{"program":"wide","layout":{"current":"\#(current)","scene":"wide"}}}}"#
    }
    static let standard = [("side-by-side", "Side by side", false, sideBySide), ("pip-br", "Picture in picture", false, pipBR), ("gallery-4", "Gallery", false, four)]

    func setup(_ json: String) throws -> StudioLayoutSetup {
        let s = try StudioClient(transport: FakeStudio([json])).state()
        return try XCTUnwrap(StudioLayoutSetup(s))
    }
    func request(_ s: String) -> [String: Any] { try! JSONSerialization.jsonObject(with: Data(s.utf8)) as! [String: Any] }

    // MARK: pane and slot assignment, swap
    func testSwapExchangesTheTwoSources() {
        XCTAssertEqual(StudioLayoutMaths.swapped(["content": "a", "cam1": "b"], "content", "cam1"), ["content": "b", "cam1": "a"])
    }
    func testSwapMovesASourceIntoAnEmptyPane() {
        XCTAssertEqual(StudioLayoutMaths.swapped(["content": "a"], "content", "cam1"), ["cam1": "a"])
        XCTAssertEqual(StudioLayoutMaths.swapped([:], "content", "cam1"), [:])
    }
    func testAssigningFillsAndEmptiesAPane() {
        let s = StudioLayoutMaths.assigning(["content": "a"], slot: "cam1", source: "b")
        XCTAssertEqual(s, ["content": "a", "cam1": "b"])
        XCTAssertEqual(StudioLayoutMaths.assigning(s, slot: "content", source: nil), ["cam1": "b"])
    }

    // MARK: split
    func testSplitIsClampedAndTheTwoPanesAlwaysFillTheWidth() {
        XCTAssertEqual(StudioLayoutMaths.clampSplit(0.01), 0.2); XCTAssertEqual(StudioLayoutMaths.clampSplit(0.99), 0.8)
        XCTAssertEqual(StudioLayoutMaths.clampSplit(.nan), 0.2)
        let tiles = try! setup(Self.state(layouts: Self.standard, current: "side-by-side")).tiles
        for v in [0.0, 0.3, 0.5, 0.65, 1.0] {
            let out = StudioLayoutMaths.sideBySide(tiles, split: v)
            let l = out.first { $0.slot == "content" }!, r = out.first { $0.slot == "cam1" }!
            XCTAssertEqual(l.x, 0); XCTAssertEqual(l.w + r.w, 1, accuracy: 1e-9); XCTAssertEqual(r.x, l.w, accuracy: 1e-9)
            XCTAssertEqual(StudioLayoutMaths.split(of: out), StudioLayoutMaths.clampSplit(v), accuracy: 1e-9)
        }
    }

    // MARK: picture in picture
    func testPipRectIsTheEnginesCornerMapping() {
        // Rect::pip(corner, 0.3, 16/9, 0.02) on the 16:9 canvas: 30% wide and 30% high is 16:9 on screen, x 0.68, y 0.68.
        let br = StudioLayoutMaths.pipRect(corner: .bottomRight, fraction: 0.3)
        XCTAssertEqual(br.x, 0.68, accuracy: 1e-9); XCTAssertEqual(br.w, 0.3, accuracy: 1e-9)
        XCTAssertEqual(br.h, 0.3, accuracy: 1e-9); XCTAssertEqual(br.y, 0.68, accuracy: 1e-9)
        let tl = StudioLayoutMaths.pipRect(corner: .topLeft, fraction: 0.25)
        XCTAssertEqual(tl.x, 0.02, accuracy: 1e-9); XCTAssertEqual(tl.y, 0.02, accuracy: 1e-9)
        let tr = StudioLayoutMaths.pipRect(corner: .topRight, fraction: 0.4)
        XCTAssertEqual(tr.x, 1 - 0.02 - 0.4, accuracy: 1e-9); XCTAssertEqual(tr.y, 0.02, accuracy: 1e-9)
    }
    /// The owner's report: 285x90 in a 1141x643 picture. Whatever the size and shape, the picture looks the shape it says.
    func testPipLooksTheShapeItIsAskedForOnTheCanvasItIsOn() {
        for canvas in [16.0 / 9.0, 9.0 / 16.0, 1.0, 4.0 / 3.0] {
            for shape in StudioLayoutMaths.pipShapes {
                for f in [0.15, 0.3, 0.5] {
                    let r = StudioLayoutMaths.pipRect(corner: .bottomRight, fraction: f, aspect: shape, canvasAspect: canvas)
                    if r.h < 1 { XCTAssertEqual(r.w * canvas / r.h, shape, accuracy: 1e-9, "canvas \(canvas) shape \(shape) fraction \(f)") }
                }
            }
        }
        let r = StudioLayoutMaths.pipRect(corner: .bottomRight, fraction: StudioLayoutMaths.pipDefaultFraction)
        let (w, h) = (r.w * 1141, r.h * 643)
        XCTAssertEqual(w / h, 16.0 / 9.0, accuracy: 0.02); XCTAssertGreaterThan(h, 150)
        XCTAssertEqual(StudioLayoutMaths.pipShape(of: StudioLayoutTile(slot: "cam1", x: 0.68, y: 0.68, w: 0.3, h: 0.3)), 16.0 / 9.0)
    }
    /// The square and 4:3 shapes are read back, and the old strip is recognised exactly (and nothing near it).
    func testPipShapeIsReadBackAndTheOldStripIsRecognisedExactly() {
        var tiles = try! setup(Self.state(layouts: Self.standard, current: "pip-br")).tiles
        for a in StudioLayoutMaths.pipShapes {
            tiles = StudioLayoutMaths.pip(tiles, corner: .topLeft, fraction: 0.3, aspect: a)
            XCTAssertEqual(StudioLayoutMaths.pipShape(of: tiles.first { $0.slot == "cam1" }!), a)
        }
        var strip = tiles.first { $0.slot == "cam1" }!
        strip.w = 0.25; strip.h = 0.140625
        XCTAssertTrue(StudioLayoutMaths.isOldStripShape(strip))
        strip.h = 0.15; XCTAssertFalse(StudioLayoutMaths.isOldStripShape(strip))
    }
    // MARK: drag, pinch, snap
    func pipTiles(x: Double, y: Double, w: Double, aspect: Double = 16.0 / 9.0) -> [StudioLayoutTile] {
        [StudioLayoutTile(slot: "content", x: 0, y: 0, w: 1, h: 1),
         StudioLayoutTile(slot: "cam1", x: x, y: y, w: w, h: w * StudioLayoutMaths.studioCanvasAspect / aspect)]
    }
    func cam(_ t: [StudioLayoutTile]) -> StudioLayoutTile { t.first { $0.slot == "cam1" }! }

    func testDragMovesAnywhereAndStaysInsideTheMargin() {
        let t = pipTiles(x: 0.3, y: 0.3, w: 0.3)
        let m = cam(StudioLayoutMaths.pipMoved(t, dx: 0.1, dy: 0.1, snap: 0))
        XCTAssertEqual(m.x, 0.4, accuracy: 1e-9); XCTAssertEqual(m.y, 0.4, accuracy: 1e-9)
        XCTAssertEqual(StudioLayoutMaths.pipMoved(t, dx: 0.1, dy: 0, snap: 0).first { $0.slot == "content" }!.x, 0, "the large picture is left")
        for (dx, dy) in [(5.0, 5.0), (-5.0, -5.0), (5.0, -5.0), (-5.0, 5.0)] {
            let c = cam(StudioLayoutMaths.pipMoved(t, dx: dx, dy: dy, snap: 0))
            XCTAssertGreaterThanOrEqual(c.x, 0.02 - 1e-9); XCTAssertLessThanOrEqual(c.x + c.w, 0.98 + 1e-9)
            XCTAssertGreaterThanOrEqual(c.y, 0.02 - 1e-9); XCTAssertLessThanOrEqual(c.y + c.h, 0.98 + 1e-9)
        }
    }
    func testDragSnapsToTheCornersEdgesAndCentreWithinTheThresholdOnly() {
        let t = pipTiles(x: 0.3, y: 0.3, w: 0.3)
        // Near the bottom right corner: onto it, exactly the corner's own place.
        let br = cam(StudioLayoutMaths.pipMoved(t, dx: 0.66 - 0.3, dy: 0.66 - 0.3))
        XCTAssertEqual(br.x, 0.68, accuracy: 1e-9); XCTAssertEqual(br.y, 0.68, accuracy: 1e-9)
        XCTAssertEqual(StudioLayoutMaths.pipCorner(of: br), .bottomRight)
        // Near the centre line one way only.
        let c = cam(StudioLayoutMaths.pipMoved(t, dx: 0.36 - 0.3, dy: 0.1))
        XCTAssertEqual(c.x, 0.35, accuracy: 1e-9, "the horizontal centre"); XCTAssertEqual(c.y, 0.4, accuracy: 1e-9, "no guide near: left where it is")
        XCTAssertTrue(StudioLayoutMaths.pipGuides(of: c).x); XCTAssertFalse(StudioLayoutMaths.pipGuides(of: c).y)
        // Outside the threshold nothing is pulled.
        let far = cam(StudioLayoutMaths.pipMoved(t, dx: 0.1 - 0.0, dy: 0.1))
        XCTAssertEqual(far.x, 0.4, accuracy: 1e-9)
    }
    func testPinchResizesKeepingTheShapeAndStaysWithinTheSizeRange() {
        for shape in StudioLayoutMaths.pipShapes {
            let t = pipTiles(x: 0.68, y: 0.5, w: 0.3, aspect: shape)
            let up = cam(StudioLayoutMaths.pipPinched(t, scale: 1.5, aspect: shape))
            XCTAssertEqual(up.w, 0.45, accuracy: 1e-9)
            XCTAssertEqual(StudioLayoutMaths.pipAspectOnScreen(of: up), shape, accuracy: 1e-9, "the shape is kept")
            XCTAssertEqual(up.x + up.w, 0.98, accuracy: 1e-9, "it grows away from the nearest edge")
            XCTAssertEqual(cam(StudioLayoutMaths.pipPinched(t, scale: 10, aspect: shape)).w, min(0.6, 0.96 * shape / (16.0 / 9.0)), accuracy: 1e-9)
            XCTAssertEqual(cam(StudioLayoutMaths.pipPinched(t, scale: 0.01, aspect: shape)).w, 0.15, accuracy: 1e-9)
            let big = cam(StudioLayoutMaths.pipPinched(t, scale: 10, aspect: shape))
            XCTAssertGreaterThanOrEqual(big.x, 0.02 - 1e-9); XCTAssertLessThanOrEqual(big.y + big.h, 0.98 + 1e-9)
        }
        XCTAssertEqual(StudioLayoutMaths.pipPinched(pipTiles(x: 0.5, y: 0.5, w: 0.3), scale: .nan, aspect: 16.0 / 9.0), pipTiles(x: 0.5, y: 0.5, w: 0.3))
    }
    func testSizeAndShapeChipsKeepWhereThePictureIs() {
        // Dragged to the middle left, then the shape changed: it stays on the left, same top-left corner side.
        let t = pipTiles(x: 0.02, y: 0.3, w: 0.3)
        let sq = cam(StudioLayoutMaths.pipResized(t, fraction: 0.3, aspect: 1))
        XCTAssertEqual(sq.x, 0.02, accuracy: 1e-9); XCTAssertEqual(sq.y, 0.3, accuracy: 1e-9)
        XCTAssertEqual(StudioLayoutMaths.pipShape(of: sq), 1)
        // The same numbers the corner chips make.
        let c = cam(StudioLayoutMaths.pip(t, corner: .topRight, fraction: 0.3))
        XCTAssertEqual(StudioLayoutMaths.pipCorner(of: c), .topRight)
        XCTAssertEqual(cam(StudioLayoutMaths.pipMoved(StudioLayoutMaths.pip(t, corner: .topRight, fraction: 0.3), dx: 0, dy: 0)), c, "a corner is already a snap point")
    }
    func testPipSizeIsClampedAndTheCornerIsReadBack() {
        var tiles = try! setup(Self.state(layouts: Self.standard, current: "pip-br")).tiles
        for c in StudioPipCorner.allCases {
            for f in [0.0, 0.15, 0.3, 0.5, 2.0] {
                tiles = StudioLayoutMaths.pip(tiles, corner: c, fraction: f)
                let small = tiles.first { $0.slot == "cam1" }!
                XCTAssertEqual(StudioLayoutMaths.pipCorner(of: small), c)
                XCTAssertEqual(small.w, StudioLayoutMaths.clamp(f, StudioLayoutMaths.pipSizeRange), accuracy: 1e-9)
                XCTAssertGreaterThanOrEqual(small.x, 0); XCTAssertLessThanOrEqual(small.x + small.w, 1.0000001)
                XCTAssertGreaterThanOrEqual(small.y, 0); XCTAssertLessThanOrEqual(small.y + small.h, 1.0000001)
            }
        }
        // the large picture is not touched
        let main = tiles.first { $0.slot == "content" }!
        XCTAssertEqual([main.x, main.y, main.w, main.h], [0, 0, 1, 1])
    }

    // MARK: crop and position
    func testCropSidesStayInRangeAndOppositeSidesLeaveAPicture() {
        XCTAssertEqual(StudioLayoutMaths.crop([0, 0, 0, 0], side: 0, to: 0.9)[0], 0.45)
        XCTAssertEqual(StudioLayoutMaths.crop([0, 0, 0, 0], side: 1, to: -1)[1], 0)
        XCTAssertEqual(StudioLayoutMaths.crop([0.45, 0, 0.4, 0], side: 0, to: 0.45)[0], 0.45)       // 0.45 + 0.4 <= 0.9
        let c = StudioLayoutMaths.crop([0, 0, 0.45, 0], side: 0, to: 0.45)
        XCTAssertLessThanOrEqual(c[0] + c[2], 0.9 + 1e-9)
        XCTAssertEqual(StudioLayoutMaths.crop([0.1], side: 0, to: 0.2), [0.2, 0, 0, 0])             // a malformed crop is read as none
        XCTAssertEqual(StudioLayoutMaths.crop([0, 0, 0, 0], side: 7, to: 0.2), [0, 0, 0, 0])
    }
    func testZoomAndPositionAreClamped() {
        XCTAssertEqual(StudioLayoutMaths.clampZoom(0.5), 1); XCTAssertEqual(StudioLayoutMaths.clampZoom(9), 3)
        XCTAssertEqual(StudioLayoutMaths.clampPosition(-1), 0); XCTAssertEqual(StudioLayoutMaths.clampPosition(2), 1)
        var t = StudioLayoutTile(slot: "cam1", x: 0.9, y: 0.9, w: 0.5, h: 0.5, style: [:])
        t.zoom = 7; t.zoomAt = [3, -3]
        let n = StudioLayoutMaths.normalised([t])[0]
        XCTAssertEqual(n.zoom, 3); XCTAssertEqual(n.zoomAt, [1, 0])
        XCTAssertEqual(n.x, 0.5, accuracy: 1e-9); XCTAssertEqual(n.y, 0.5, accuracy: 1e-9)           // kept inside the canvas
        XCTAssertFalse(StudioLayoutTile(slot: "x", x: 0, y: 0, w: 1, h: 1).isFramed)
        XCTAssertTrue(n.isFramed)
    }
    func testATileKeepsEveryStyleFieldItWasNotAskedToChange() throws {
        let s = try setup(Self.state(layouts: [("side-by-side", "Side by side", false, "[" + Self.tile("content", 0, 0, 0.5, 1, extra: #","border_note":"keep""#) + "," + Self.tile("cam1", 0.5, 0, 0.5, 1) + "]")], current: "side-by-side"))
        var t = s.tiles[0]
        t.zoom = 2
        let style = t.wire["style"] as! [String: Any]
        XCTAssertEqual(style["border_note"] as? String, "keep"); XCTAssertEqual(style["zoom"] as? Double, 2)
        XCTAssertEqual((style["crop"] as? [Double]), [0, 0, 0, 0])
        XCTAssertTrue(style["border"] is NSNull)
    }

    // MARK: reading the engine
    func testTheThreeLayoutsAreRecognisedAndTheirPanesNamed() throws {
        let sbs = try setup(Self.state(layouts: Self.standard, current: "side-by-side"))
        XCTAssertEqual(sbs.kind, .sideBySide); XCTAssertEqual(sbs.scene, "wide")
        XCTAssertEqual(sbs.panes.map(sbs.paneName), ["Left picture", "Right picture"])
        XCTAssertEqual(sbs.sourceName(in: "content"), "Camera A"); XCTAssertEqual(sbs.sources.map(\.name), ["Camera A", "Camera B", "Slides"])
        let pip = try setup(Self.state(layouts: Self.standard, current: "pip-br"))
        XCTAssertEqual(pip.kind, .pictureInPicture); XCTAssertEqual(pip.panes.map(pip.paneName), ["Main picture", "Small picture"])
        let four = try setup(Self.state(layouts: Self.standard, current: "gallery-4", slots: #"{"cam1":"cam-a","cam3":"deck"}"#))
        XCTAssertEqual(four.kind, .fourAcross)
        XCTAssertEqual(four.panes.map(four.paneName), ["Top left", "Top right", "Bottom left", "Bottom right"])
        XCTAssertEqual(four.slots, ["cam1": "cam-a", "cam3": "deck"]); XCTAssertNil(four.sourceName(in: "cam2"))
    }
    func testOtherLayoutsHaveNoSetupCard() throws {
        let full = Self.standard + [("full-content", "Full screen content", false, "[" + Self.tile("content", 0, 0, 1, 1) + "]")]
        XCTAssertNil(StudioLayoutSetup(try StudioClient(transport: FakeStudio([Self.state(layouts: full, current: "full-content")])).state()))
        XCTAssertNil(StudioLayoutSetup(try StudioClient(transport: FakeStudio([Self.state(layouts: Self.standard, current: "nope")])).state()))
    }
    func testTheProjectsOwnCopyIsFoundByItsName() throws {
        let own = Self.standard + [("custom-1", StudioLayoutKind.pictureInPicture.customName(scene: "wide"), true, Self.pipBR), ("custom-2", "My own", true, Self.pipBR)]
        let on = try setup(Self.state(layouts: own, current: "custom-1"))
        XCTAssertEqual(on.kind, .pictureInPicture); XCTAssertTrue(on.isCustom); XCTAssertEqual(on.customID, "custom-1")
        XCTAssertEqual(try setup(Self.state(layouts: own, current: "pip-br")).customID, "custom-1")
        XCTAssertNil(try setup(Self.state(layouts: own, current: "side-by-side")).customID)
        XCTAssertNil(StudioLayoutSetup(try StudioClient(transport: FakeStudio([Self.state(layouts: own, current: "custom-2")])).state()))
        XCTAssertEqual(StudioLayoutKind.of(id: "pip-tl"), .pictureInPicture); XCTAssertNil(StudioLayoutKind.of(id: "gallery-9"))
    }

    // MARK: the presses
    func testChoosingASourceSendsTheWholeSlotListToTheSceneOnAir() async throws {
        let first = Self.state(layouts: Self.standard, current: "side-by-side")
        let t = FakeStudio([first, first, first])
        let m = StudioModel(transport: t)
        await m.refresh()
        await m.setLayoutSlots(StudioLayoutMaths.assigning(try XCTUnwrap(StudioLayoutSetup(m.state)).slots, slot: "cam1", source: "deck"))
        let r = request(t.requests[1])
        XCTAssertEqual(r["op"] as? String, "press"); XCTAssertEqual(r["id"] as? String, "layout:side-by-side")
        let arg = try XCTUnwrap(r["arg"] as? [String: Any])
        XCTAssertEqual(arg["scene"] as? String, "wide"); XCTAssertEqual(arg["slots"] as? [String: String], ["content": "cam-a", "cam1": "deck"])
    }
    func testASplitIsSavedAsTheProjectsOwnCopyAndPutOnAir() async throws {
        let before = Self.state(layouts: Self.standard, current: "side-by-side")
        let moved = "[" + Self.tile("content", 0, 0, 0.7, 1) + "," + Self.tile("cam1", 0.7, 0, 0.3, 1) + "]"
        let saved = Self.state(layouts: Self.standard + [("custom-1", StudioLayoutKind.sideBySide.customName(scene: "wide"), true, moved)], current: "side-by-side")
        let onAir = Self.state(layouts: Self.standard + [("custom-1", StudioLayoutKind.sideBySide.customName(scene: "wide"), true, moved)], current: "custom-1")
        let t = FakeStudio([before, saved, onAir])
        let m = StudioModel(transport: t)
        await m.refresh()
        await m.editLayoutTiles { StudioLayoutMaths.sideBySide($0, split: 0.7) }
        XCTAssertEqual(t.requests.count, 3)
        let save = request(t.requests[1]); XCTAssertEqual(save["id"] as? String, "layout_save")
        let arg = try XCTUnwrap(save["arg"] as? [String: Any])
        XCTAssertEqual(arg["name"] as? String, StudioLayoutKind.sideBySide.customName(scene: "wide")); XCTAssertNil(arg["id"])
        let tiles = try XCTUnwrap(arg["tiles"] as? [[String: Any]])
        XCTAssertEqual((tiles[0]["rect"] as? [String: Double])?["w"], 0.7); XCTAssertEqual((tiles[1]["rect"] as? [String: Double])?["x"], 0.7)
        let go = request(t.requests[2]); XCTAssertEqual(go["id"] as? String, "layout:custom-1")
        XCTAssertEqual((go["arg"] as? [String: Any])?["scene"] as? String, "wide")
    }
    func testASecondChangeUpdatesTheSameCopy() async throws {
        let own = Self.standard + [("custom-1", StudioLayoutKind.sideBySide.customName(scene: "wide"), true, Self.sideBySide)]
        let before = Self.state(layouts: own, current: "custom-1")
        let moved = "[" + Self.tile("content", 0, 0, 0.4, 1) + "," + Self.tile("cam1", 0.4, 0, 0.6, 1) + "]"
        let after = Self.state(layouts: Self.standard + [("custom-1", StudioLayoutKind.sideBySide.customName(scene: "wide"), true, moved)], current: "custom-1")
        let t = FakeStudio([before, after])
        let m = StudioModel(transport: t)
        await m.refresh()
        await m.editLayoutTiles { StudioLayoutMaths.sideBySide($0, split: 0.4) }
        XCTAssertEqual(t.requests.count, 2, "already on air: no second press")
        XCTAssertEqual((request(t.requests[1])["arg"] as? [String: Any])?["id"] as? String, "custom-1")
    }
    func testARefusedSaveChangesNothingElse() async {
        let before = Self.state(layouts: Self.standard, current: "side-by-side")
        let t = FakeStudio([before, #"{"ok":false,"error":"tile 'cam1' is empty or outside the canvas"}"#])
        let m = StudioModel(transport: t)
        await m.refresh()
        await m.editLayoutTiles { StudioLayoutMaths.sideBySide($0, split: 0.7) }
        XCTAssertEqual(t.requests.count, 2, "no layout press after a refusal")
        XCTAssertNotNil(m.message)
    }
    func testAChangeThatChangesNothingSendsNothing() async {
        let before = Self.state(layouts: Self.standard, current: "side-by-side")
        let t = FakeStudio([before])
        let m = StudioModel(transport: t)
        await m.refresh()
        await m.editLayoutTiles { $0 }
        XCTAssertEqual(t.requests.count, 1)
    }

    // MARK: a scene's changes stay on that scene
    /// The report: moving the small picture on one scene moved it on every scene that used picture in picture, because the project
    /// kept one copy per kind. Each scene now has its own copy, named by the scene.
    func testEachScenesCopyIsItsOwnAndAnotherScenesIsNeverFoundOrChanged() async throws {
        let talkCopy = ("custom-7", StudioLayoutKind.pictureInPicture.customName(scene: "talk"), true, Self.pipBR)
        let before = Self.state(layouts: Self.standard + [talkCopy], current: "pip-br")
        // The scene on air (wide) has no copy of its own, though another scene (talk) does.
        XCTAssertNil(try setup(before).customID)
        let moved = "[" + Self.tile("content", 0, 0, 1, 1) + "," + Self.tile("cam1", 0.1, 0.1, 0.3, 0.3) + "]"
        let saved = Self.state(layouts: Self.standard + [talkCopy, ("custom-8", StudioLayoutKind.pictureInPicture.customName(scene: "wide"), true, moved)], current: "pip-br")
        let t = FakeStudio([before, saved, saved])
        let m = StudioModel(transport: t)
        await m.refresh()
        await m.editLayoutTiles { tiles in tiles.map { var x = $0; if x.slot == "cam1" { x.x = 0.1; x.y = 0.1; x.w = 0.3; x.h = 0.3 }; return x } }
        let save = request(t.requests[1])
        let arg = try XCTUnwrap(save["arg"] as? [String: Any])
        XCTAssertEqual(arg["name"] as? String, StudioLayoutKind.pictureInPicture.customName(scene: "wide"))
        XCTAssertNil(arg["id"], "a new copy for this scene: the other scene's copy (custom-7) is not overwritten")
    }
    func testTheOlderCopyEveryScenePicturesSharedStillReadsAsPictureInPictureButIsNotOverwritten() throws {
        let shared = Self.standard + [("custom-1", StudioLayoutKind.pictureInPicture.customName, true, Self.pipBR)]
        let on = try setup(Self.state(layouts: shared, current: "custom-1"))
        XCTAssertEqual(on.kind, .pictureInPicture)
        XCTAssertNil(on.customID, "an edit makes this scene its own copy")
    }
}
