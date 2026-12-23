import XCTest
import ImageIO

/// The asset catalogue the app ships: the menu bar images are template images at 1x and 2x.
/// The app icon is apple/AppIcon.icon, checked by SnapEyeKit's IconCatalogTests.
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

    func testMenuBarImagesAreTemplatesAt1xAnd2x() throws {
        for name in ["MenuBarIcon"] {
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
}
