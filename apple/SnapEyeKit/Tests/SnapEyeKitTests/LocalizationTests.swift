import XCTest
@testable import SnapEyeKit

/// Every string in the shared catalogs must carry all nine languages. New UI text needs its nine
/// translations (see apple/Localization/GLOSSARY.md and `python3 apple/scripts/l10n.py report`).
final class LocalizationTests: XCTestCase {
    static let languages = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"]

    private var apple: URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
    }

    private func catalog(_ path: String) throws -> [String: [String: Any]] {
        let data = try Data(contentsOf: apple.appendingPathComponent(path))
        let root = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        return try XCTUnwrap(root["strings"] as? [String: [String: Any]])
    }

    private func gaps(_ strings: [String: [String: Any]]) -> [String] {
        var out: [String] = []
        for (key, entry) in strings.sorted(by: { $0.key < $1.key }) {
            let loc = entry["localizations"] as? [String: [String: Any]] ?? [:]
            for lang in Self.languages {
                let unit = loc[lang]?["stringUnit"] as? [String: Any]
                let value = unit?["value"] as? String
                if value == nil && lang == "en" && loc.isEmpty { continue }  // the key is its own English text
                if value?.trimmingCharacters(in: .whitespaces).isEmpty ?? true { out.append("\(key) lacks \(lang)"); continue }
                if lang != "en", Self.placeholders(value!) != Self.placeholders(key) { out.append("\(key): placeholders differ in \(lang)") }
            }
        }
        return out
    }

    private static func placeholders(_ s: String) -> [String] {
        let rx = try! NSRegularExpression(pattern: "%(?:\\d\\$)?(?:lld|@|lf|d)")
        return rx.matches(in: s, range: NSRange(s.startIndex..., in: s)).map { String(s[Range($0.range, in: s)!]).replacingOccurrences(of: "\\d\\$", with: "", options: .regularExpression) }.sorted()
    }

    func testEveryStringHasAllNineLanguages() throws {
        let strings = try catalog("Localization/Localizable.xcstrings")
        XCTAssertGreaterThan(strings.count, 100, "the catalog should not be empty")
        XCTAssertEqual(gaps(strings), [])
    }

    func testPermissionTextsHaveAllNineLanguages() throws {
        for path in ["iOS/Resources/InfoPlist.xcstrings", "macOS/App/Resources/InfoPlist.xcstrings"] {
            let strings = try catalog(path)
            XCTAssertFalse(strings.isEmpty, path)
            XCTAssertEqual(gaps(strings), [], path)
        }
    }

    func testRuntimeLookupFallsBackToTheKey() {
        XCTAssertEqual(tr("A string that is in no catalog"), "A string that is in no catalog")
        XCTAssertEqual(trf("Slide %lld of %lld", 2, 5), "Slide 2 of 5")
    }
}
