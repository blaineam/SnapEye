import XCTest
import CoreGraphics
@testable import SnapEyeKit

/// The Effects panel's maths (design/STUDIO-EFFECTS.md 3), checked against the one vectors file the web Studio's
/// picture-maths.js checks too (web-tests/studio/picture-vectors.json, read from the checkout), plus what the panel reads from
/// the engine's `source_orient` items.
final class StudioEffectsTests: XCTestCase {
    typealias M = EffectsMaths

    func vectors() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()      // Tests/SnapEyeKitTests
            .appendingPathComponent("../../../../web-tests/studio/picture-vectors.json").standardizedFileURL
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any], url.path)
    }
    func list(_ v: [String: Any], _ key: String) throws -> [[String: Any]] { try XCTUnwrap(v[key] as? [[String: Any]], key) }
    func num(_ a: Any?) -> Double { (a as? NSNumber)?.doubleValue ?? 0 }
    func box(_ a: Any?) -> M.CropBox {
        let o = a as? [String: Any] ?? [:]
        return M.CropBox(l: num(o["left"]), t: num(o["top"]), r: num(o["right"]), b: num(o["bottom"]))
    }
    func size(_ a: Any?) -> CGSize { let o = a as? [String: Any] ?? [:]; return CGSize(width: num(o["w"]), height: num(o["h"])) }
    func json(_ a: Any?) -> JSONValue {
        guard let a, let data = try? JSONSerialization.data(withJSONObject: a) else { return .null }
        return (try? JSONDecoder().decode(JSONValue.self, from: data)) ?? .null
    }
    func assertBox(_ got: M.CropBox, _ want: M.CropBox, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        for (g, w) in [(got.l, want.l), (got.t, want.t), (got.r, want.r), (got.b, want.b)] {
            XCTAssertEqual(g, w, accuracy: 1e-4, "\(what): \(got) is not \(want)", file: file, line: line)
        }
    }

    func testTurnsSplitIntoAQuarterAndAFineAngleAndJoinBack() throws {
        let v = try vectors()
        for c in try list(v, "splitTurn") {
            let s = M.splitTurn(num(c["deg"]))
            XCTAssertEqual(s.quarter, Int(num(c["quarter"])), "split \(c)")
            XCTAssertEqual(s.fine, num(c["fine"]), accuracy: 1e-6, "split \(c)")
            XCTAssertEqual(M.joinTurn(quarter: s.quarter, fine: s.fine), M.wrap(num(c["deg"])), accuracy: 1e-6, "round trip \(c)")
        }
        for c in try list(v, "joinTurn") {
            XCTAssertEqual(M.joinTurn(quarter: Int(num(c["quarter"])), fine: num(c["fine"])), num(c["turn"]), accuracy: 1e-6, "join \(c)")
        }
        // The dial: half degrees, snapping to level within a degree, never past 45.
        XCTAssertEqual(M.dialValue(0.6), 0); XCTAssertEqual(M.dialValue(-0.9), 0); XCTAssertEqual(M.dialValue(7.3), 7.5)
        XCTAssertEqual(M.dialValue(60), 45); XCTAssertEqual(M.dialValue(-60), -45)
        XCTAssertEqual(M.angleLabel(0), "0°"); XCTAssertEqual(M.angleLabel(2.5), "+2.5°"); XCTAssertEqual(M.angleLabel(-7), "-7°")
    }

    func testTheCropBoxKeepsATenthAndEveryHandleMovesItsSides() throws {
        let v = try vectors()
        for c in try list(v, "clamped") { assertBox(box(c["box"]).clamped(), box(c["out"]), "clamped \(c)") }
        for c in try list(v, "moved") {
            let handle = try XCTUnwrap(M.Handle(c["handle"] as? String ?? ""), "handle \(c)")
            let got = M.moved(box(c["box"]), handle, (num(c["dx"]), num(c["dy"])))
            assertBox(got, box(c["out"]), "moved \(c)")
            XCTAssertLessThanOrEqual(got.l + got.r, 0.9 + 1e-9); XCTAssertLessThanOrEqual(got.t + got.b, 0.9 + 1e-9)
        }
        for c in try list(v, "keptPercent") {
            let k = M.keptPercent(box(c["box"]))
            XCTAssertEqual([k.w, k.h], [Int(num(c["w"])), Int(num(c["h"]))], "\(c)")
        }
    }

    func testADragOnTheTurnedPictureMovesTheSideUnderTheFinger() throws {
        for c in try list(try vectors(), "toSource") {
            let got = M.toSource(dx: num(c["dxView"]), dy: num(c["dyView"]), turnDeg: num(c["turn"]), mirror: c["mirror"] as? Bool ?? false, shown: size(c["shown"]))
            XCTAssertEqual(got.dx, num(c["dx"]), accuracy: 1e-5, c["name"] as? String ?? "")
            XCTAssertEqual(got.dy, num(c["dy"]), accuracy: 1e-5, c["name"] as? String ?? "")
        }
        // The named case, end to end: after Rotate right, dragging the edge seen on top downwards trims the source's left.
        let seenTop = M.sourceSide(.top, quarter: 90, mirror: false)
        XCTAssertEqual(seenTop, .left)
        let after = M.moved(M.CropBox(), .side(seenTop), M.toSource(dx: 0, dy: 50, turnDeg: 90, mirror: false, shown: CGSize(width: 200, height: 100)))
        XCTAssertEqual(after.l, 0.25, accuracy: 1e-9)
        XCTAssertEqual(M.keptPercent(after).h, 100, "the height is not touched")
    }

    func testSidesAndCornersAreNamedAsSeenAndBack() throws {
        let v = try vectors()
        for c in try list(v, "seenSide") {
            let side = try XCTUnwrap(M.Side(rawValue: c["side"] as? String ?? ""))
            XCTAssertEqual(M.seenSide(side, quarter: Int(num(c["quarter"])), mirror: c["mirror"] as? Bool ?? false).rawValue, c["seen"] as? String, "\(c)")
        }
        for c in try list(v, "seenCorner") {
            XCTAssertEqual(M.seenCorner(c["corner"] as? String ?? "", quarter: Int(num(c["quarter"])), mirror: c["mirror"] as? Bool ?? false), c["seen"] as? String, "\(c)")
        }
        for q in [0, 90, 180, 270] {
            for m in [false, true] {
                for s in M.Side.allCases { XCTAssertEqual(M.sourceSide(M.seenSide(s, quarter: q, mirror: m), quarter: q, mirror: m), s) }
            }
        }
    }

    func testThePictureFitsTheStageAtEveryTurn() throws {
        for c in try list(try vectors(), "fit") {
            let stage = size(c["stage"]), inset = num(c["inset"])
            let got = M.fit(aspect: num(c["aspect"]), turnDeg: num(c["turn"]), stage: stage, inset: inset)
            XCTAssertEqual(Double(got.width), num(c["w"]), accuracy: 0.01, "fit \(c)")
            XCTAssertEqual(Double(got.height), num(c["h"]), accuracy: 0.01, "fit \(c)")
            for (u, w) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let p = M.toStage(u: u, v: w, turnDeg: num(c["turn"]), mirror: false, shown: got, stage: stage)
                XCTAssertGreaterThanOrEqual(p.x, inset - 0.01); XCTAssertLessThanOrEqual(p.x, stage.width - inset + 0.01)
                XCTAssertGreaterThanOrEqual(p.y, inset - 0.01); XCTAssertLessThanOrEqual(p.y, stage.height - inset + 0.01)
            }
        }
    }

    func testThePanelOpensOnTheNextSourceAndOffersOnlyPicturesToFrame() throws {
        for c in try list(try vectors(), "defaultSource") {
            let items = (c["items"] as? [Any] ?? []).map { EffectsSource(json($0)) }
            XCTAssertEqual(EffectsSource.defaultSource(items), c["id"] as? String, c["name"] as? String ?? "")
        }
        let placeholder = JSONValue.object(["id": .string("demo-two-up"), "adjustable": .bool(false), "source_kind": .string("phone")])
        XCTAssertFalse(EffectsSource(placeholder).adjustable, "the engine's word wins")
    }

    func testTheSummaryIsReadFromTheEngineStateWithAtMostOneDecimal() throws {
        for c in try list(try vectors(), "summary") {
            XCTAssertEqual(EffectsSource(json(c["item"])).summary, c["text"] as? String)
        }
        let item = JSONValue.object(["id": .string("cam"), "name": .string("Cam"), "turn_deg": .number(270), "mirror": .bool(true),
                                     "crop": .object(["left": .number(0.1), "top": .number(0), "right": .number(0.1), "bottom": .number(0)]),
                                     "source_kind": .string("camera"), "scenes": .array([.object(["id": .string("a"), "name": .string("Host")])]),
                                     "on_air": .bool(true), "next": .bool(false), "adjustable": .bool(true)])
        let s = EffectsSource(item)
        XCTAssertEqual(s.scenes, ["Host"])
        XCTAssertTrue(s.onAir); XCTAssertFalse(s.isDefault)
        XCTAssertEqual(s.summary, "Showing 80 by 100 percent of the picture, turned 270°, mirrored.")
    }

    /// The pretend engine the screenshots use answers like the real one: only pictures to frame are adjustable, presses change
    /// the item, and `source:<id>` gives a picture.
    @MainActor
    func testTheDemoEngineFramesASourceAndGivesItsPicture() async throws {
        let t = StudioDemoTransport()
        let model = StudioModel(transport: t)
        await model.refresh()
        XCTAssertEqual(EffectsSource.all(model.state).map(\.id), ["wide", "cam1", "closeup", "guest", "slides"])
        XCTAssertEqual(EffectsSource.defaultSource(EffectsSource.all(model.state)), "cam1", "the next source first")
        await model.press("source_orient", arg: ["source": "cam1", "turn_by": 90])
        await model.press("source_orient", arg: ["source": "cam1", "crop": ["left": 0.2]])
        let cam = try XCTUnwrap(EffectsSource.all(model.state).first { $0.id == "cam1" })
        XCTAssertEqual(cam.turn, 90); XCTAssertEqual(cam.crop.l, 0.2, accuracy: 1e-9)
        let picture = await model.sourcePicture("cam1", width: 160)
        XCTAssertEqual(picture?.width, 160)
        t.effectsSources = false
        await model.refresh()
        XCTAssertTrue(EffectsSource.all(model.state).isEmpty)
    }

    /// A phone's scrolling Effects panel is laid out at its natural height: the stage depends on the width alone (never on a
    /// guessed panel height, which cut off the line under Straighten), 16:9 plus 28 for the handles while upright and a square
    /// once turned on its side, and never wider than the column.
    func testNaturalStageHeightDependsOnTheWidthAlone() {
        for w in [120, 296, 343, 398, 560] as [CGFloat] {
            XCTAssertEqual(M.naturalStageHeight(width: w, upright: true), min(w, w * 9 / 16 + 28), accuracy: 0.001)
            XCTAssertEqual(M.naturalStageHeight(width: w, upright: false), w, accuracy: 0.001)
            XCTAssertLessThanOrEqual(M.naturalStageHeight(width: w, upright: true), M.naturalStageHeight(width: w, upright: false))
        }
    }
}
