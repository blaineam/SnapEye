import XCTest
import ImageIO

/// The asset catalogue the app ships: every Mac icon slot filled with a PNG of exactly the right pixel
/// size, and the menu bar images are template images at 1x and 2x.
final class AssetCatalogTests: XCTestCase {
    var catalog: URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("App/Resources/Assets.xcassets")
    }
    func json(_ path: String) throws -> [String: Any] {
        try JSONSerialization.jsonObject(with: Data(contentsOf: catalog.appendingPathComponent(path))) as! [String: Any]
    }
    func pixels(_ url: URL) throws -> (Int, Int) {
        let src = try XCTUnwrap(CGImageSourceCreateWithURL(url as CFURL, nil))
        let p = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any])
        return (p[kCGImagePropertyPixelWidth] as! Int, p[kCGImagePropertyPixelHeight] as! Int)
    }

    func testEveryMacIconSlotHasAPNGOfTheRightSize() throws {
        let images = try json("AppIcon.appiconset/Contents.json")["images"] as! [[String: String]]
        let required = Set(["16", "32", "128", "256", "512"].flatMap { ["\($0)x\($0)@1x", "\($0)x\($0)@2x"] })
        XCTAssertEqual(Set(images.map { "\($0["size"]!)@\($0["scale"]!)" }), required)
        for i in images {
            XCTAssertEqual(i["idiom"], "mac")
            let side = Int(i["size"]!.split(separator: "x")[0])! * (i["scale"] == "2x" ? 2 : 1)
            let url = catalog.appendingPathComponent("AppIcon.appiconset/\(try XCTUnwrap(i["filename"]))")
            let (w, h) = try pixels(url)
            XCTAssertEqual(w, side, i["filename"]!); XCTAssertEqual(h, side, i["filename"]!)
        }
    }

    func testMenuBarImagesAreTemplatesAt1xAnd2x() throws {
        for name in ["MenuBarIcon", "MenuBarIconRecording"] {
            let c = try json("\(name).imageset/Contents.json")
            XCTAssertEqual((c["properties"] as? [String: Any])?["template-rendering-intent"] as? String, "template", name)
            let images = c["images"] as! [[String: String]]
            XCTAssertEqual(Set(images.map { $0["scale"]! }), ["1x", "2x"])
            for i in images {
                let (w, h) = try pixels(catalog.appendingPathComponent("\(name).imageset/\(i["filename"]!)"))
                XCTAssertEqual(w, i["scale"] == "2x" ? 36 : 18, name); XCTAssertEqual(h, w)
            }
        }
    }

    func testAppIconIsTheBrandArtNotAPlaceholder() throws {
        // The 1024 icon has a transparent margin (Mac shape + shadow room) and opaque art in the middle.
        let src = CGImageSourceCreateWithURL(catalog.appendingPathComponent("AppIcon.appiconset/icon_512x512@2x.png") as CFURL, nil)!
        let img = CGImageSourceCreateImageAtIndex(src, 0, nil)!
        var px = [UInt8](repeating: 0, count: 4 * 1024 * 1024)
        let ctx = CGContext(data: &px, width: 1024, height: 1024, bitsPerComponent: 8, bytesPerRow: 4096, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(img, in: CGRect(x: 0, y: 0, width: 1024, height: 1024))
        XCTAssertEqual(px[3], 0, "corner is transparent")
        let mid = (512 * 1024 + 300) * 4
        XCTAssertEqual(px[mid + 3], 255, "art is opaque")
    }
}
