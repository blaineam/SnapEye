import XCTest
@testable import SnapEyeMacCore

/// The same `core.json` is asserted by `crates/snapeye-core/tests/golden.rs`.
final class GoldenTests: XCTestCase {
    func golden() throws -> [String: Any] {
        let url = try XCTUnwrap(Bundle.module.url(forResource: "core", withExtension: "json", subdirectory: "Golden"))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }
    func floats(_ v: Any?) -> [Float] { (v as! [NSNumber]).map(\.floatValue) }

    func testFileName() throws {
        let s = Naming.Stamp(year: 2026, month: 12, day: 2, hour: 14, minute: 3, second: 9)
        XCTAssertEqual(Naming.fileName(prefix: "SnapEye", stamp: s, ext: "png"), try golden()["file_name"] as? String)
    }
    func testHotkeys() throws {
        let inputs = ["ctrl+shift+4", "Alt+F9", "cmd+option+K", "Control+Shift+7"]
        XCTAssertEqual(try inputs.map { try Hotkey($0).description }, try golden()["hotkeys"] as? [String])
    }
    func testSoftClipMixPCM() throws {
        let g = try golden()
        let ins = floats(g["soft_clip_in"])
        for (a, b) in zip(ins.map(AudioMath.softClip), floats(g["soft_clip"])) { XCTAssertEqual(a, b, accuracy: 1e-5) }
        for (a, b) in zip(AudioMath.mix([0.5, 0.95, 0.1], [0.5, 0.95]), floats(g["mix"])) { XCTAssertEqual(a, b, accuracy: 1e-5) }
        XCTAssertEqual(AudioMath.toPCM16([0, 1, -1, 0.5, 2, -0.25]).map(Int.init), (g["pcm16"] as! [NSNumber]).map(\.intValue))
    }
    func testDefaultSettingsFromRustDecodeAndMatch() throws {
        let g = try golden()
        let data = try JSONSerialization.data(withJSONObject: g["settings"]!)
        let s = try JSONDecoder().decode(Settings.self, from: data)
        XCTAssertEqual(s, Settings())
        XCTAssertEqual(s.captureWait, Double(g["capture_wait_ms_0"] as! Int) / 1000)
        XCTAssertEqual(s.video.fps, 60)
        // Swift output decodes again (round trip) and keeps Rust's key names.
        let out = try JSONSerialization.jsonObject(with: JSONEncoder().encode(s)) as! [String: Any]
        XCTAssertNotNil(out["start_at_login"]); XCTAssertNotNil((out["video"] as! [String: Any])["show_cursor"])
        XCTAssertEqual((out["hotkeys"] as! [String: Any])["region"] as? String, "Ctrl+Shift+4")
    }
    func testOlderSettingsStillLoad() throws {
        let s = try JSONDecoder().decode(Settings.self, from: Data("{}".utf8))
        XCTAssertEqual(s, Settings())
    }
    func testCaptureWaitCapped() {
        var s = Settings(); s.captureDelaySeconds = 9999
        XCTAssertEqual(s.captureWait, 30.25)
    }
    func testHotkeyRejects() {
        for bad in ["A", "Shift+A", "Ctrl+A+B", ""] { XCTAssertThrowsError(try Hotkey(bad)) }
        XCTAssertNoThrow(try Hotkey("F9"))
    }
}
