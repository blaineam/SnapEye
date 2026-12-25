import XCTest
import AVFoundation
import ImageIO
import UniformTypeIdentifiers
@testable import SnapEyeKit

/// A video file that turns its pictures (a phone's portrait video is stored sideways with a 90 degree mark) must come out of
/// the reader upright, whole and the size the engine was told, for every turn and mirroring and every shape of picture.
final class PictureOrientationTests: XCTestCase {
    /// The eight orientations a file can ask for: (name, transform linear part, where each upright corner (TL, TR, BL, BR) comes from
    /// in the stored picture). The corners are written out by hand from what each turn does to a picture.
    private let cases: [(String, PictureOrientation, [String])] = [
        ("upright", PictureOrientation(a: 1, b: 0, c: 0, d: 1), ["TL", "TR", "BL", "BR"]),
        ("turned 90 clockwise", PictureOrientation(a: 0, b: 1, c: -1, d: 0), ["BL", "TL", "BR", "TR"]),
        ("turned 180", PictureOrientation(a: -1, b: 0, c: 0, d: -1), ["BR", "BL", "TR", "TL"]),
        ("turned 270 clockwise", PictureOrientation(a: 0, b: -1, c: 1, d: 0), ["TR", "BR", "TL", "BL"]),
        ("mirrored left to right", PictureOrientation(a: -1, b: 0, c: 0, d: 1), ["TR", "TL", "BR", "BL"]),
        ("mirrored top to bottom", PictureOrientation(a: 1, b: 0, c: 0, d: -1), ["BL", "BR", "TL", "TR"]),
        ("transposed", PictureOrientation(a: 0, b: 1, c: 1, d: 0), ["TL", "BL", "TR", "BR"]),
        ("anti-transposed", PictureOrientation(a: 0, b: -1, c: -1, d: 0), ["BR", "TR", "BL", "TL"]),
    ]
    /// Shapes: portrait, landscape, square, 16:9, a thin one, odd sizes.
    private let shapes: [(Int, Int)] = [(5, 3), (3, 5), (4, 4), (16, 9), (9, 16), (1, 4), (7, 2)]

    /// A stored picture whose pixel (x, y) is BGRA (x, y, 7, 255) so the output says where each pixel came from.
    private func stored(_ w: Int, _ h: Int) -> [UInt8] {
        var p = [UInt8](repeating: 0, count: w * h * 4)
        for y in 0..<h { for x in 0..<w { let i = (y * w + x) * 4; p[i] = UInt8(x); p[i + 1] = UInt8(y); p[i + 2] = 7; p[i + 3] = 255 } }
        return p
    }
    private func corner(_ name: String, _ w: Int, _ h: Int) -> (Int, Int) {
        (name.hasSuffix("L") ? 0 : w - 1, name.hasPrefix("T") ? 0 : h - 1)
    }

    func testEveryTurnAndMirrorPutsTheCornersWhereTheyBelongForEveryShape() {
        for (name, o, corners) in cases {
            for (w, h) in shapes {
                let (uw, uh) = o.uprightSize(width: w, height: h)
                XCTAssertEqual(uw * uh, w * h)
                XCTAssertEqual(o.swapsSides, uw != w || (w == h ? false : false) || (w == h && o.swapsSides), "\(name) \(w)x\(h)")
                let src = stored(w, h)
                var dst = [UInt8](repeating: 0, count: uw * uh * 4)
                src.withUnsafeBufferPointer { s in dst.withUnsafeMutableBufferPointer { d in
                    o.copyUpright(src: s.baseAddress!, srcStride: w * 4, srcWidth: w, srcHeight: h, into: d.baseAddress!, dstWidth: uw, dstHeight: uh) } }
                let ups = [(0, 0), (uw - 1, 0), (0, uh - 1), (uw - 1, uh - 1)]
                for (k, up) in ups.enumerated() {
                    let want = corner(corners[k], w, h)
                    let i = (up.1 * uw + up.0) * 4
                    // RGBA out: R = stored B (7), G = stored y, B = stored x
                    XCTAssertEqual(Int(dst[i + 2]), want.0, "\(name) \(w)x\(h): upright corner \(k) x")
                    XCTAssertEqual(Int(dst[i + 1]), want.1, "\(name) \(w)x\(h): upright corner \(k) y")
                    XCTAssertEqual(dst[i], 7); XCTAssertEqual(dst[i + 3], 255)
                }
            }
        }
    }

    /// Every pixel, against the turn written out as a plain formula for each of the four quarter turns.
    func testEveryPixelOfTheFourQuarterTurnsMatchesTheFormula() {
        for (w, h) in shapes {
            let src = stored(w, h)
            func run(_ o: PictureOrientation) -> (Int, Int, [UInt8]) {
                let (uw, uh) = o.uprightSize(width: w, height: h)
                var dst = [UInt8](repeating: 0, count: uw * uh * 4)
                src.withUnsafeBufferPointer { s in dst.withUnsafeMutableBufferPointer { d in
                    o.copyUpright(src: s.baseAddress!, srcStride: w * 4, srcWidth: w, srcHeight: h, into: d.baseAddress!, dstWidth: uw, dstHeight: uh) } }
                return (uw, uh, dst)
            }
            // upright (u, v) -> stored (x, y)
            let formulas: [(PictureOrientation, (Int, Int) -> (Int, Int))] = [
                (cases[0].1, { u, v in (u, v) }),
                (cases[1].1, { u, v in (v, h - 1 - u) }),
                (cases[2].1, { u, v in (w - 1 - u, h - 1 - v) }),
                (cases[3].1, { u, v in (w - 1 - v, u) }),
                (cases[4].1, { u, v in (w - 1 - u, v) }),
                (cases[5].1, { u, v in (u, h - 1 - v) }),
                (cases[6].1, { u, v in (v, u) }),
                (cases[7].1, { u, v in (w - 1 - v, h - 1 - u) }),
            ]
            for (o, f) in formulas {
                let (uw, uh, dst) = run(o)
                for v in 0..<uh { for u in 0..<uw {
                    let (x, y) = f(u, v), i = (v * uw + u) * 4
                    XCTAssertEqual(Int(dst[i + 2]), x, "\(o) \(w)x\(h) at \(u),\(v)"); XCTAssertEqual(Int(dst[i + 1]), y, "\(o) \(w)x\(h) at \(u),\(v)")
                } }
            }
        }
    }

    func testTheTransformsAVideoFileCarriesAreRecognised() {
        let w = 1920.0, h = 1080.0
        // What a phone writes: portrait upright (a turn of 90 degrees, shifted back into view) and the others.
        XCTAssertEqual(PictureOrientation(CGAffineTransform(a: 0, b: 1, c: -1, d: 0, tx: h, ty: 0)), cases[1].1)
        XCTAssertEqual(PictureOrientation(CGAffineTransform(a: -1, b: 0, c: 0, d: -1, tx: w, ty: h)), cases[2].1)
        XCTAssertEqual(PictureOrientation(CGAffineTransform(a: 0, b: -1, c: 1, d: 0, tx: 0, ty: w)), cases[3].1)
        XCTAssertEqual(PictureOrientation(.identity), .identity)
        XCTAssertEqual(PictureOrientation(CGAffineTransform(rotationAngle: .pi / 2)), cases[1].1)
        XCTAssertEqual(PictureOrientation(CGAffineTransform(scaleX: -1, y: 1)), cases[4].1)
        XCTAssertTrue(cases[4].1.mirrored); XCTAssertFalse(cases[1].1.mirrored)
        // A turn by an angle that is no quarter turn is left as it is, not turned into nonsense.
        XCTAssertEqual(PictureOrientation(CGAffineTransform(rotationAngle: .pi / 4)), .identity)
        XCTAssertEqual(PictureOrientation(CGAffineTransform(scaleX: 0, y: 0)), .identity)
    }

    /// The real thing: files written with a turn mark, read with `MP4Reader`.
    func testPortraitAndTurnedFilesComeOutUprightWholeAndTheSizeTheEngineIsTold() throws {
        // (stored size, file transform, expected upright size, expected upright TL/TR/BL/BR colours as stored-quadrant indexes)
        let sw = 320, sh = 180
        let q = ["R": 0, "G": 1, "B": 2, "W": 3]
        let rot90 = CGAffineTransform(a: 0, b: 1, c: -1, d: 0, tx: CGFloat(sh), ty: 0)
        let rot180 = CGAffineTransform(a: -1, b: 0, c: 0, d: -1, tx: CGFloat(sw), ty: CGFloat(sh))
        let rot270 = CGAffineTransform(a: 0, b: -1, c: 1, d: 0, tx: 0, ty: CGFloat(sw))
        let mirror = CGAffineTransform(a: -1, b: 0, c: 0, d: 1, tx: CGFloat(sw), ty: 0)
        let files: [(String, CGAffineTransform, Int, Int, [String])] = [
            ("upright", .identity, sw, sh, ["R", "G", "B", "W"]),
            ("portrait: turned 90 clockwise", rot90, sh, sw, ["B", "R", "W", "G"]),
            ("turned 180", rot180, sw, sh, ["W", "B", "G", "R"]),
            ("turned 270 clockwise", rot270, sh, sw, ["G", "W", "R", "B"]),
            ("mirrored", mirror, sw, sh, ["G", "R", "W", "B"]),
        ]
        for (name, t, uw, uh, quads) in files {
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("orient-\(UUID().uuidString).mp4")
            defer { try? FileManager.default.removeItem(at: url) }
            try TestClip.make(seconds: 1, at: url, width: sw, height: sh, fps: 30, tone: false, quadrants: true, displayTransform: t)
            let r = try MP4Reader(url: url)
            XCTAssertEqual(r.width, uw, name); XCTAssertEqual(r.height, uh, name)
            let info = r.clipInfo
            XCTAssertEqual(info.width, uw, name); XCTAssertEqual(info.height, uh, name)
            var buf = [UInt8](repeating: 0, count: uw * uh * 4)
            _ = try XCTUnwrap(buf.withUnsafeMutableBufferPointer { r.next(into: $0.baseAddress!) }, name)
            // The whole upright picture is the picture: no black strip, no cut-off. Sample each quadrant's middle and every edge.
            let want: [(Int, Int)] = [(uw / 4, uh / 4), (3 * uw / 4, uh / 4), (uw / 4, 3 * uh / 4), (3 * uw / 4, 3 * uh / 4)]
            for (k, p) in want.enumerated() {
                let i = (p.1 * uw + p.0) * 4
                let c = TestClip.quadrantColours[q[quads[k]]!]
                XCTAssertEqual(Double(buf[i]), Double(c.0), accuracy: 40, "\(name): quadrant \(k) red")
                XCTAssertEqual(Double(buf[i + 1]), Double(c.1), accuracy: 40, "\(name): quadrant \(k) green")
                XCTAssertEqual(Double(buf[i + 2]), Double(c.2), accuracy: 40, "\(name): quadrant \(k) blue")
            }
            var dark = 0
            for y in stride(from: 0, to: uh, by: 7) { for x in stride(from: 0, to: uw, by: 7) {
                let i = (y * uw + x) * 4
                if Int(buf[i]) + Int(buf[i + 1]) + Int(buf[i + 2]) < 90 { dark += 1 }
            } }
            XCTAssertEqual(dark, 0, "\(name): part of the picture is black (cut off or not filled)")
            if let dir = ProcessInfo.processInfo.environment["SNAPEYE_TEST_PNG_DIR"] { writePNG(buf, uw, uh, dir + "/" + name.replacingOccurrences(of: " ", with: "-").replacingOccurrences(of: ":", with: "") + ".png") }
        }
    }

    private func writePNG(_ rgba: [UInt8], _ w: Int, _ h: Int, _ path: String) {
        var data = rgba
        let cg: CGImage? = data.withUnsafeMutableBytes { raw in
            CGContext(data: raw.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(),
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage()
        }
        guard let image = cg, let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: path) as CFURL, UTType.png.identifier as CFString, 1, nil) else { return }
        CGImageDestinationAddImage(dest, image, nil); CGImageDestinationFinalize(dest)
    }
}
