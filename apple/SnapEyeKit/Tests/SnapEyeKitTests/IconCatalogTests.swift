import XCTest

/// iPhone, iPad and Mac share one Icon Composer file, apple/AppIcon.icon. Both projects must build it, every
/// layer must be there, and no old flat icon set may come back beside it (the Mac would show a bare square).
final class IconCatalogTests: XCTestCase {
    private var apple: URL {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { url.deleteLastPathComponent() }
        return url
    }

    func testAppIconHasAllItsLayers() throws {
        let icon = apple.appendingPathComponent("AppIcon.icon")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: icon.appendingPathComponent("icon.json"))) as! [String: Any]
        let layers = (json["groups"] as! [[String: Any]]).flatMap { $0["layers"] as! [[String: Any]] }
        XCTAssertFalse(layers.isEmpty)
        for l in layers {
            let file = try XCTUnwrap(l["image-name"] as? String)
            XCTAssertTrue(FileManager.default.fileExists(atPath: icon.appendingPathComponent("Assets/\(file)").path), file)
        }
    }

    func testBothAppsBuildTheSharedIcon() throws {
        for project in ["iOS", "macOS"] {
            let yml = try String(contentsOf: apple.appendingPathComponent("\(project)/project.yml"), encoding: .utf8)
            XCTAssertTrue(yml.contains("path: ../AppIcon.icon"), project)
            XCTAssertTrue(yml.contains("ASSETCATALOG_COMPILER_APPICON_NAME: AppIcon"), project)
        }
        for old in ["iOS/Resources", "macOS/App/Resources"] {
            XCTAssertFalse(FileManager.default.fileExists(atPath: apple.appendingPathComponent("\(old)/Assets.xcassets/AppIcon.appiconset").path), old)
        }
    }
}
