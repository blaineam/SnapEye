import XCTest
@testable import SnapEyeKit

/// The engine's real replies (crates/studio-host/tests/wire_dump.rs writes them: three cameras added, the program at each size and
/// rate, and the session a phone saved), replayed through the app's client. One unreadable piece must never blank the Studio.
final class WireReplayTests: XCTestCase {
    final class Replay: StudioTransport, @unchecked Sendable {
        let dir: URL, tag: String
        var mangle: (String) -> String = { $0 }
        init(dir: URL, tag: String) { self.dir = dir; self.tag = tag }
        func send(_ request: String) -> String? {
            let r = (try? JSONSerialization.jsonObject(with: Data(request.utf8))) as? [String: Any] ?? [:]
            let file = r["op"] as? String == "catalog" ? "catalog-\(r["name"] as? String ?? "")-\(tag).json" : "state-\(tag).json"
            return (try? String(contentsOf: dir.appendingPathComponent(file), encoding: .utf8)).map(mangle)
        }
    }
    var dir: URL { Bundle.module.resourceURL!.appendingPathComponent("Fixtures/wire") }
    var tags: [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? []).filter { $0.hasPrefix("state-") }.map { String($0.dropFirst(6).dropLast(5)) }.sorted()
    }

    func testEveryRealStateAtEverySizeAndRateReadsWithItsScenesAndControls() throws {
        XCTAssertGreaterThanOrEqual(tags.count, 7, "six sizes and rates and the phone's session")
        for tag in tags {
            let s = try StudioClient(transport: Replay(dir: dir, tag: tag)).state()
            XCTAssertFalse(s.controls.isEmpty, tag)
            XCTAssertFalse(s.scenes.isEmpty, "\(tag): scenes")
            XCTAssertNotNil(s.control("take"), tag)
            if tag != "phone" { XCTAssertEqual(s.scenes.count, 8, "\(tag): the cameras' scenes are there") }
        }
    }

    func testAnUnreadableControlOptionOrItemOnlyLosesItself() throws {
        let t = Replay(dir: dir, tag: "1920x1080-30")
        let whole = try StudioClient(transport: t).state()
        t.mangle = { text in
            var o = try! JSONSerialization.jsonObject(with: Data(text.utf8)) as! [String: Any]
            guard var st = o["state"] as? [String: Any] else { return text }
            var controls = st["controls"] as! [[String: Any]]
            controls.insert(["label": "no id"], at: 0)          // no id
            controls.insert(["id": "odd", "label": 5, "active": "yes", "disabled": NSNull()], at: 1)
            st["controls"] = controls
            var options = st["options"] as? [[String: Any]] ?? []
            options.insert(["id": "odd", "type": 3, "choices": [[1, 2]], "min": "low"], at: 0)
            options.insert(["nothing": true], at: 0)
            st["options"] = options
            st["items"] = (st["items"] as! [Any]) + [42, "text", ["kind": 7]]
            st["title"] = 12
            o["state"] = st
            return String(decoding: try! JSONSerialization.data(withJSONObject: o), as: UTF8.self)
        }
        let s = try StudioClient(transport: t).state()
        XCTAssertEqual(s.scenes.count, whole.scenes.count, "every scene still there")
        XCTAssertEqual(s.controls.count, whole.controls.count + 1, "the odd control kept with usual values, the one without an id dropped")
        XCTAssertEqual(s.control("odd")?.active, false)
        XCTAssertEqual(s.options.count, whole.options.count + 1, "the one without an id dropped")
        XCTAssertEqual(s.option("odd")?.type, "note")
        XCTAssertEqual(s.title, "")
    }

    func testAMissingCatalogStillShowsTheScenesAndControls() throws {
        let t = Replay(dir: dir, tag: "3840x2160-30")
        final class NoCatalogs: StudioTransport, @unchecked Sendable {
            let inner: Replay; init(_ i: Replay) { inner = i }
            func send(_ request: String) -> String? { request.contains("\"catalog\"") && request.contains("\"op\":\"catalog\"") ? nil : inner.send(request) }
        }
        let s = try StudioClient(transport: NoCatalogs(t)).state()
        XCTAssertEqual(s.scenes.count, 8)
        XCTAssertNotNil(s.control("take"), "controls left out as the usual still read")
    }

    func testAnUnreadableReplyIsWrittenDownWithItsReasonAndLeavesAnOldStateAlone() async throws {
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("wire-diary-\(UUID().uuidString)")
        WireDiary.directory = tmp
        defer { try? FileManager.default.removeItem(at: tmp) }
        final class Garbage: StudioTransport, @unchecked Sendable { func send(_ r: String) -> String? { #"{"ok":true,"state":[1,2]}"# } }
        XCTAssertThrowsError(try StudioClient(transport: Garbage()).state()) { XCTAssertTrue(($0 as? StudioError)?.message.isEmpty == false) }
        let log = try String(contentsOf: tmp.appendingPathComponent(WireDiary.fileName), encoding: .utf8)
        XCTAssertTrue(log.contains("state") && log.contains("ok"), log)
    }

    func testAChoiceSavedByAnOlderBuildNeverBreaksStartup() {
        let d = UserDefaults(suiteName: "wire-old-\(UUID().uuidString)")!
        for old in [#"{"height":1080}"#, #"{"fps":60}"#, #"{"height":2160,"fps":60,"extra":1}"#, #"{"height":"big","fps":30}"#, "not json", "{}"] {
            d.set(Data(old.utf8), forKey: CameraQuality.key)
            _ = CameraQuality.load(d)      // never throws, falls back to Automatic
        }
        d.set("p9999", forKey: OutputSize.key); XCTAssertEqual(OutputSize.load(d), .automatic)
        d.set("zzz", forKey: PictureDetail.key); XCTAssertEqual(PictureDetail.load(d), .automatic)
    }
}
