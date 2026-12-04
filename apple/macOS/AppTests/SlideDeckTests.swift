import XCTest
import SnapEyeKit
@testable import SnapEye

/// The Rust slides engine through the C interface: a synthetic deck, its pictures and stage information.
final class SlideDeckTests: XCTestCase {
    func testSyntheticDeckRendersAndReportsStageInfo() throws {
        let deck = try SlideDeck(titles: ["Welcome", "Interview", "Closing"], notes: ["hi", "", "closing"])
        XCTAssertEqual(deck.count, 3)
        let img = try XCTUnwrap(deck.image(0, width: 640, height: 360))
        XCTAssertEqual(img.width, 640); XCTAssertEqual(img.height, 360)
        let st = try XCTUnwrap(deck.stage(0))
        XCTAssertEqual(st, .init(index: 0, count: 3, title: "Welcome", next: "Interview", notes: "hi", clicks: 0))
        XCTAssertNil(try XCTUnwrap(deck.stage(2)).next, "no next slide after the last")
    }

    func testBadFileGivesAMessage() {
        XCTAssertThrowsError(try SlideDeck(data: Data("not a deck".utf8))) { e in
            XCTAssertFalse((e as? LocalizedError)?.errorDescription?.isEmpty ?? true)
        }
    }

    func testPresentationWindowsGetCurrentAndNextSlide() throws {
        let src = DeckFrameSource(deck: try SlideDeck(titles: ["A", "B", "C"]))
        let main0 = try XCTUnwrap(src.frame(for: .main, pixelSize: .init(width: 320, height: 180)))
        let stage0 = try XCTUnwrap(src.frame(for: .stage, pixelSize: .init(width: 320, height: 180)))
        func bytes(_ i: CGImage) -> Data { i.dataProvider!.data! as Data }
        XCTAssertNotEqual(bytes(main0), bytes(stage0), "stage shows the next slide")
        src.current = 1
        XCTAssertEqual(src.stage?.title, "B")
        src.current = 99                      // clamps to the last slide
        XCTAssertEqual(src.stage?.index, 2)
        XCTAssertEqual(bytes(try XCTUnwrap(src.frame(for: .stage, pixelSize: .init(width: 320, height: 180)))),
                       bytes(try XCTUnwrap(src.frame(for: .main, pixelSize: .init(width: 320, height: 180)))),
                       "on the last slide the stage shows it too")
    }
}

/// Real files: the .pptx fixtures and the PDF that the slides engine's own tests use
/// (`crates/studio-slides/tests/decks`), read through the same C interface the app uses.
final class SlideDeckFileTests: XCTestCase {
    static let decks = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent()      // apple/macOS
        .deletingLastPathComponent().deletingLastPathComponent()      // apple -> repo root
        .appendingPathComponent("crates/studio-slides/tests/decks")

    func decksJSON() throws -> [String: [String: Any]] {
        let d = try Data(contentsOf: Self.decks.appendingPathComponent("expectations.json"))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: d) as? [String: [String: Any]])
    }

    func distinctColours(_ img: CGImage) -> Int {
        let w = 32, h = 32
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
        var seen = Set<UInt32>()
        for i in stride(from: 0, to: px.count, by: 4) { seen.insert(UInt32(px[i]) << 16 | UInt32(px[i + 1]) << 8 | UInt32(px[i + 2])) }
        return seen.count
    }

    func testEveryPptxFixtureLoadsRendersAndReportsStage() throws {
        let exp = try decksJSON()
        XCTAssertGreaterThanOrEqual(exp.count, 4)
        for (name, e) in exp {
            let deck = try SlideDeck(url: Self.decks.appendingPathComponent(name))
            XCTAssertEqual(deck.count, e["slides"] as? Int, "\(name): slide count")
            let aspect = try XCTUnwrap(e["aspect"] as? Double)
            let h = 270, w = Int(Double(h) * aspect)
            let img = try XCTUnwrap(deck.image(0, width: w, height: h), "\(name): picture")
            XCTAssertEqual(img.width, w, name); XCTAssertEqual(img.height, h, name)
            XCTAssertGreaterThan(distinctColours(img), 1, "\(name): slide 0 is not blank")
            let st = try XCTUnwrap(deck.stage(0), "\(name): stage info")
            XCTAssertEqual(st.count, deck.count, name)
            let texts = (e["texts"] as? [[String]])?.first ?? []
            if let first = texts.first, let notes = (e["notes"] as? [String])?.first {
                XCTAssertTrue(st.title.contains(first) || first.contains(st.title), "\(name): title '\(st.title)' vs '\(first)'")
                XCTAssertEqual(st.notes, notes, "\(name): notes")
            }
        }
    }

    func testManySlidesDeckStepsThroughAllTwelve() throws {
        let deck = try SlideDeck(url: Self.decks.appendingPathComponent("many.pptx"))
        XCTAssertEqual(deck.count, 12)
        XCTAssertNil(try XCTUnwrap(deck.stage(11)).next)
        XCTAssertEqual(try XCTUnwrap(deck.stage(3)).next, try XCTUnwrap(deck.stage(4)).title)
    }

    func testPDFLoadsAndRenders() throws {
        let deck = try SlideDeck(url: Self.decks.appendingPathComponent("text.pdf"))
        XCTAssertGreaterThanOrEqual(deck.count, 1)
        let img = try XCTUnwrap(deck.image(0, width: 320, height: 240))
        XCTAssertEqual(img.width, 320)
        XCTAssertGreaterThan(distinctColours(img), 1)
    }

    /// A PDF made here with Core Graphics (not a checked-in file), two pages.
    func testPDFMadeWithCoreGraphicsHasTwoSlides() throws {
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 612, height: 792)
        let ctx = try XCTUnwrap(CGContext(consumer: try XCTUnwrap(CGDataConsumer(data: data)), mediaBox: &box, nil))
        for label in ["First", "Second"] {
            ctx.beginPDFPage(nil)
            ctx.setFillColor(CGColor(srgbRed: 0.1, green: 0.2, blue: 0.7, alpha: 1)); ctx.fill(CGRect(x: 50, y: 50, width: 300, height: 200))
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: label, attributes: [.font: NSFont.systemFont(ofSize: 48)]))
            ctx.textPosition = CGPoint(x: 60, y: 600); CTLineDraw(line, ctx)
            ctx.endPDFPage()
        }
        ctx.closePDF()
        let deck = try SlideDeck(data: data as Data)
        XCTAssertEqual(deck.count, 2)
        XCTAssertGreaterThan(distinctColours(try XCTUnwrap(deck.image(1, width: 306, height: 396))), 1)
    }
}
