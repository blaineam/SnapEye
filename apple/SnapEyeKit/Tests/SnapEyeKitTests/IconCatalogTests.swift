import XCTest
import ImageIO

/// The iOS app icon set must have every slot iOS 18 asks for (any, dark, tinted), each a 1024 px square
/// without transparency. Asset-catalogue compile errors would catch a missing file, not a wrong size.
final class IconCatalogTests: XCTestCase {
    func testAppIconSetHasEveryRequiredSlot() throws {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { url.deleteLastPathComponent() }
        let dir = url.appendingPathComponent("apple/iOS/Resources/Assets.xcassets/AppIcon.appiconset")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: dir.appendingPathComponent("Contents.json"))) as! [String: Any]
        let images = json["images"] as! [[String: Any]]
        var seen = Set<String>()
        for i in images {
            let appearance = ((i["appearances"] as? [[String: String]])?.first?["value"]) ?? "any"
            seen.insert(appearance)
            XCTAssertEqual(i["size"] as? String, "1024x1024")
            let file = try XCTUnwrap(i["filename"] as? String)
            let src = try XCTUnwrap(CGImageSourceCreateWithURL(dir.appendingPathComponent(file) as CFURL, nil), file)
            let props = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any])
            XCTAssertEqual(props[kCGImagePropertyPixelWidth] as? Int, 1024, file)
            XCTAssertEqual(props[kCGImagePropertyPixelHeight] as? Int, 1024, file)
            XCTAssertNotEqual(props[kCGImagePropertyHasAlpha] as? Bool, true, "\(file) must have no alpha")
        }
        XCTAssertEqual(seen, ["any", "dark", "tinted"])
    }
}
