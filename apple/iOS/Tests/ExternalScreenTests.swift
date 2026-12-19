import XCTest
import UIKit
import SnapEyeKit
@testable import SnapEye

/// A second screen registered with the real engine through the C interface: the engine draws slides at the screen's pixel
/// size, the controller shows them, Identify flashes the screen's number, unplugging removes it from the engine's list.
@MainActor
final class ExternalScreenTests: XCTestCase {
    /// The native presenter's slide on a second screen is part of the Studio plan: the app asks the engine's gate (the same one
    /// as every output) and the refusal is the paywall request; with a plan, or a lifetime purchase, it is allowed.
    func testTheSlideOnASecondScreenAsksTheEnginesGate() {
        let host = StudioHost(recordingsDirectory: FileManager.default.temporaryDirectory, keysFile: nil)
        XCTAssertNil(host.refusal("pres_output", ["on": true]), "not gated until the app speaks")
        XCTAssertTrue(host.setEntitlement("null"))
        let r = host.refusal("pres_output", ["on": true])
        XCTAssertEqual(r?.feature, "live"); XCTAssertEqual(r?.plan, "free")
        XCTAssertNil(host.refusal("pres_output", ["on": false]), "turning it off is never refused")
        XCTAssertTrue(host.setEntitlement(#"{"plan":"active","expires_at":null,"source":"test"}"#))
        XCTAssertNil(host.refusal("pres_output", ["on": true]))
        // The model asks it: refused, Present starts nothing; allowed, the slide goes to the screen.
        let m = PresentationModel(source: SampleDeck())
        m.secondScreenGate = { _ in host.refusal("pres_output", ["on": true]) == nil }
        m.externalScreenConnected("TV"); m.start()
        XCTAssertEqual(m.target, .externalDisplay(name: "TV"))
        m.stop(); XCTAssertTrue(host.setEntitlement("null")); m.start()
        XCTAssertFalse(m.presenting)
    }

    func testTheEngineDrawsSlidesOntoARegisteredExternalScreen() async throws {
        let host = StudioHost(recordingsDirectory: FileManager.default.temporaryDirectory, keysFile: nil)
        let c = StudioClient(transport: host)
        let screen = ExternalScreenController(id: "test-display-\\(UUID().uuidString.prefix(6))", name: "Test TV", number: 2)
        XCTAssertTrue(screen.register(pixels: CGSize(width: 640, height: 360)))
        defer { screen.unregister() }
        func output() throws -> StudioItem? { try c.state().items("presentation").first }
        // The engine lists it and the operator turns it on.
        var s = try c.press("pres_announce_add", arg: "Hello screen")
        let pres = try XCTUnwrap(s.items.first { $0.raw["outputs"] != nil }, "the presentation item")
        let listed = pres.raw["outputs"]?.array?.first { $0["id"]?.string == screen.id }
        XCTAssertEqual(listed?["name"]?.string, "Test TV"); XCTAssertEqual(listed?["kind"]?.string, "display")
        s = try c.press("pres_output", arg: ["id": screen.id, "on": true])
        s = try c.press("pres_step", arg: 1)
        // Pictures arrive at the screen's size.
        let t0 = Date()
        while screen.framesShown == 0 && Date().timeIntervalSince(t0) < 20 { try await Task.sleep(for: .milliseconds(100)); await Task.yield() }
        XCTAssertGreaterThan(screen.framesShown, 0, "the engine sent a slide picture")
        XCTAssertEqual(screen.lastSize.w, 640); XCTAssertEqual(screen.lastSize.h, 360)
        // Identify shows the number and stops again.
        _ = try c.press("pres_identify", arg: screen.id)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertTrue(screen.identifying)
        _ = try c.press("pres_identify_stop")
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertFalse(screen.identifying)
        // A resize changes the size of the next picture.
        screen.resize(CGSize(width: 960, height: 540))
        let before = screen.framesShown
        _ = try c.press("pres_announce_add", arg: "Another"); _ = try c.press("pres_step", arg: 1)
        let t1 = Date()
        while (screen.framesShown == before || screen.lastSize.w != 960) && Date().timeIntervalSince(t1) < 20 { try await Task.sleep(for: .milliseconds(100)) }
        XCTAssertEqual(screen.lastSize.w, 960)
        // Unplugged: gone from the engine's list.
        screen.unregister()
        let after = try c.state().items.first { $0.raw["outputs"] != nil }
        XCTAssertNil(after?.raw["outputs"]?.array?.first { $0["id"]?.string == screen.id })
    }
}
