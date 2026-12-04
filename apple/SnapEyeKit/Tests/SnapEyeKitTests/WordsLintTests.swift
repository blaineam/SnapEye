import XCTest

/// design/STUDIO-UX.md, "Words": no religious or venue-specific words in UI strings, sample data or tests' visible
/// strings. This scans every Swift source in the Apple apps and the kit. (The engine's own sample show is the engine
/// workers' to rename; this guards what the Apple code says.)
final class WordsLintTests: XCTestCase {
    static let forbidden = ["pulpit", "choir", "sanctuary", "sermon", "pastor", "scripture", "hymn", "congregation", "ccli", "church", "worship", "bible", "prayer"]

    func testNoForbiddenWordsInAppleSources() throws {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { root.deleteLastPathComponent() }          // apple/
        let skip = ["/.build/", "/build/", "/DerivedData/", "WordsLintTests.swift"]
        let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil)
        var hits: [String] = []
        while let url = walker?.nextObject() as? URL {
            let path = url.path
            guard url.pathExtension == "swift", !skip.contains(where: { path.contains($0) }) else { continue }
            let text = try String(contentsOf: url, encoding: .utf8).lowercased()
            for w in Self.forbidden where text.contains(w) {
                let line = text.split(separator: "\n", omittingEmptySubsequences: false).firstIndex { $0.contains(w) }.map { $0 + 1 } ?? 0
                hits.append("\(path.replacingOccurrences(of: root.path + "/", with: "")):\(line) \(w)")
            }
        }
        XCTAssertTrue(hits.isEmpty, "forbidden words (design/STUDIO-UX.md \"Words\"):\n" + hits.joined(separator: "\n"))
    }
}
