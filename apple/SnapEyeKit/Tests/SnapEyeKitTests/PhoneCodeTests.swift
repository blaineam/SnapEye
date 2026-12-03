import XCTest
@testable import SnapEyeKit

final class PhoneCodeTests: XCTestCase {
    struct Golden: Decodable {
        struct Case: Decodable {
            struct D: Decodable { var type: String; var sdp: String }
            var name: String; var code: String; var description: D
        }
        var cases: [Case]
    }

    static func golden() throws -> Golden {
        // apple/SnapEyeKit/Tests/SnapEyeKitTests/PhoneCodeTests.swift -> repo root is 4 levels up.
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { url.deleteLastPathComponent() }
        let f = url.appendingPathComponent("web-tests/fixtures/codes.json")
        return try JSONDecoder().decode(Golden.self, from: Data(contentsOf: f))
    }

    func testGoldenCodesFromTheBrowserClientDecode() throws {
        let g = try Self.golden()
        XCTAssertGreaterThanOrEqual(g.cases.count, 3)
        for c in g.cases {
            let d = try PhoneCode.decode(c.code)
            XCTAssertEqual(d.type.rawValue, c.description.type, c.name)
            XCTAssertEqual(d.sdp, c.description.sdp, c.name)
        }
    }

    func testRoundTripAndCompression() throws {
        let sdp = String(repeating: "a=candidate:1 1 udp 2122260223 192.168.1.20 54321 typ host\r\n", count: 8) + "é✓"
        let code = try PhoneCode.encode(.init(type: .answer, sdp: sdp))
        XCTAssertEqual(code.first, "1")
        XCTAssertEqual(try PhoneCode.decode(code), .init(type: .answer, sdp: sdp))
        XCTAssertNil(code.firstIndex(where: { "+/=".contains($0) }))
    }

    func testTinyDescriptionStaysPlain() throws {
        let code = try PhoneCode.encode(.init(type: .offer, sdp: "v=0"))
        XCTAssertEqual(code.first, "0")
        XCTAssertEqual(try PhoneCode.decode(code).sdp, "v=0")
    }

    func testDecodesInsideLinkWithWhitespace() throws {
        let code = try PhoneCode.encode(.init(type: .offer, sdp: String(repeating: "x", count: 300)))
        let link = "https://blaineam.github.io/SnapEye/app/camera/#o=" + code
        XCTAssertEqual(PhoneCode.offerCode(fromLink: link), code)
        let spaced = code.prefix(20) + "\n " + code.dropFirst(20)
        XCTAssertEqual(try PhoneCode.decode(String(spaced)).type, .offer)
    }

    func testRejectsGarbage() {
        XCTAssertThrowsError(try PhoneCode.decode("")) { XCTAssertEqual($0 as? PhoneCodeError, .notACode) }
        XCTAssertThrowsError(try PhoneCode.decode("1AAAA")) { XCTAssertEqual($0 as? PhoneCodeError, .damaged) }
        XCTAssertThrowsError(try PhoneCode.decode("0e30")) { XCTAssertEqual($0 as? PhoneCodeError, .damaged) } // "{}"
    }

    /// CI feeds this file to web-tests/golden.test.mjs so the browser decodes what Swift makes.
    func testWriteSwiftCodesForTheBrowserCheck() throws {
        let g = try Self.golden()
        let cases = try g.cases.map { c -> [String: Any] in
            let d = SessionDescription(type: .init(rawValue: c.description.type)!, sdp: c.description.sdp)
            return ["name": "swift-" + c.name, "code": try PhoneCode.encode(d),
                    "description": ["type": c.description.type, "sdp": c.description.sdp]]
        }
        let out = ProcessInfo.processInfo.environment["SNAPEYE_SWIFT_CODES_OUT"] ?? NSTemporaryDirectory() + "swift-codes.json"
        try JSONSerialization.data(withJSONObject: ["cases": cases]).write(to: URL(fileURLWithPath: out))
    }
}
