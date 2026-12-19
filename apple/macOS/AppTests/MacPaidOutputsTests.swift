import XCTest
import AppKit
@testable import SnapEyeKit
@testable import SnapEye

/// The Mac's own outputs (virtual camera, virtual microphone, program monitor window, a picture on a display) are part of the
/// Studio plan (owner decision 2026-12-18). They ask the engine's gate, the one Record and Go Live pass: without the plan each
/// refuses and opens the paywall; with it (a subscription, a trial, a lifetime purchase) each starts as before. Turning one off,
/// or moving one that is running, is never refused (a plan that lapses cuts nothing).
@MainActor
final class MacPaidOutputsTests: XCTestCase {
    private let starts: [(String, Any)] = [("vcam_on", true), ("vmic_on", true), ("monitor_on", true), ("pres_output", ["on": true])]
    private let lifetime = #"{"plan":"active","expires_at":null,"source":"test"}"#

    private func host(_ grant: String?) -> StudioHost {
        let h = StudioHost(recordingsDirectory: nil, keysFile: nil)
        if let grant { XCTAssertTrue(h.setEntitlement(grant)) }
        return h
    }

    func testWithoutThePlanEveryMacOutputIsRefusedAsGoingLive() {
        let h = host("null")
        for (id, arg) in starts {
            let r = h.refusal(id, arg)
            XCTAssertEqual(r?.feature, "live", id); XCTAssertEqual(r?.plan, "free", id)
        }
        XCTAssertNil(h.refusal("monitor_on", false), "turning off is never refused")
        XCTAssertNil(h.refusal("vmic_on", false))
        // The C interface refuses too, whatever the app asked first.
        let ring = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-ring-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: ring) }
        XCTAssertEqual(h.vcamStart(ringFile: ring), .refused)
        XCTAssertFalse(FileManager.default.fileExists(atPath: ring.path), "a refused camera makes no ring")
        XCTAssertEqual(h.micStart(device: "No such device 7f3a"), .refused)
    }

    func testWithThePlanOrALifetimePurchaseTheyStart() {
        for grant in [lifetime, #"{"plan":"trial","expires_at":\#(Int(Date().timeIntervalSince1970) + 86_400),"source":"test"}"#] {
            let h = host(grant)
            for (id, arg) in starts { XCTAssertNil(h.refusal(id, arg), "\(id) with \(grant)") }
            let ring = FileManager.default.temporaryDirectory.appendingPathComponent("snapeye-ring-\(UUID().uuidString)")
            XCTAssertEqual(h.vcamStart(ringFile: ring), .started)
            h.vcamStop(); try? FileManager.default.removeItem(at: ring)
            XCTAssertEqual(h.micStart(device: "No such device 7f3a"), .failed, "a missing device fails; the plan does not refuse it")
        }
        // An app that has not spoken about the plan is not gated (headless tests, the command line).
        XCTAssertNil(host(nil).refusal("vmic_on", true))
    }

    /// The monitor's sound output can be a virtual cable (a microphone by another door), so choosing one is the same paid step
    /// as the virtual microphone; the system default is always free.
    func testChoosingTheMonitorsOutputAsksTheSameGate() async throws {
        let h = StudioHost(recordingsDirectory: nil, keysFile: nil, monitor: MonitorPlayer())
        XCTAssertTrue(h.setEntitlement("null"))
        let model = StudioModel(transport: h)
        _ = h.dispatch(["op": "press", "id": "output_devices", "arg": ["devices": [["id": "cable", "name": "Virtual cable"]]]])
        XCTAssertEqual(h.refusal("monitor_output", "cable")?.feature, "live")
        XCTAssertNil(h.refusal("monitor_output", ""), "the default is never refused")
        let refused = h.dispatch(["op": "set_option", "id": "monitor_output", "value": "cable"])
        XCTAssertEqual(refused?["code"] as? String, "paid_feature")
        await model.refresh()
        XCTAssertEqual(model.state.option("monitor_output")?.text ?? "", "", "a refused choice leaves the default")
        XCTAssertTrue(h.setEntitlement(lifetime))
        _ = h.dispatch(["op": "set_option", "id": "monitor_output", "value": "cable"])
        await model.refresh()
        XCTAssertEqual(model.state.option("monitor_output")?.text, "cable")
    }

    func testAnExpiredPlanIsRefusedAsExpiredSoThePaywallOffersToRenew() {
        let h = host(#"{"plan":"active","expires_at":1,"source":"test"}"#)
        XCTAssertEqual(h.refusal("monitor_on", true)?.plan, "expired")
    }

    func testARefusalPutsThePaywallOnTheStudioModel() {
        let h = host("null"), model = StudioModel(transport: h)
        XCTAssertFalse(StudioController.allowStart("vmic_on", true, host: h, model: model))
        XCTAssertEqual(model.paywall?.feature, "live")
        XCTAssertEqual(model.paywall?.plan, "free")
        let paid = host(lifetime), quiet = StudioModel(transport: paid)
        XCTAssertTrue(StudioController.allowStart("monitor_on", true, host: paid, model: quiet))
        XCTAssertNil(quiet.paywall)
    }

    // MARK: the program monitor window

    func testTheMonitorWindowAsksThePlanOnlyToOpen() {
        let monitor = ProgramMonitorController(source: EngineFrameSource())
        var asked = 0, allow = false
        monitor.gate = { asked += 1; return allow }
        monitor.toggle()
        XCTAssertFalse(monitor.isOpen, "refused: no window")
        XCTAssertFalse(NSApp.windows.contains { $0.accessibilityIdentifier() == "program-monitor" && $0.isVisible })
        allow = true
        monitor.toggle(); defer { monitor.close() }
        XCTAssertTrue(monitor.isOpen)
        XCTAssertEqual(asked, 2)
        // The plan lapses while it is open: moving it and bringing it forward are not starts, and closing always works.
        allow = false
        monitor.show(); monitor.send(to: nil)
        XCTAssertTrue(monitor.isOpen); XCTAssertEqual(asked, 2)
        monitor.close()
        XCTAssertFalse(monitor.isOpen)
    }

    // MARK: a picture on a display

    func testADisplayAsksThePlanOnlyWhenItStartsShowingSomething() {
        let c = PresentationController()
        c.model.update(displays: [PresentationDisplay(id: "1", name: "A", size: CGSize(width: 1920, height: 1080)),
                                  PresentationDisplay(id: "2", name: "B", size: CGSize(width: 1920, height: 1080))])
        var asked = 0, allow = false
        c.gate = { asked += 1; return allow }
        c.assign(.main, to: "1")
        XCTAssertNil(c.model.feed(on: "1"), "refused: the display stays off")
        allow = true
        c.assign(.main, to: "1")
        XCTAssertEqual(c.model.feed(on: "1"), .main)
        // The plan lapses: switching a display that is on between Audience and Presenter, or turning it off, never asks.
        allow = false
        c.assign(.stage, to: "1")
        XCTAssertEqual(c.model.feed(on: "1"), .stage)
        c.assign(nil, to: "1")
        XCTAssertNil(c.model.feed(on: "1"))
        XCTAssertEqual(asked, 2)
        // Another display starting is a new start: refused.
        c.assign(.main, to: "2")
        XCTAssertNil(c.model.feed(on: "2"))
        XCTAssertEqual(asked, 3)
    }

    // MARK: the real wiring (what connects each control to the gate)

    func testTheStudioControllersOwnControlsAreWiredToTheGate() {
        let c = StudioController()
        XCTAssertTrue(c.host.setEntitlement("null"))
        XCTAssertFalse(c.programMonitor.gate(), "the monitor window asks the gate")
        XCTAssertEqual(c.model.paywall?.feature, "live")
        c.model.paywall = nil
        c.setVirtualMic(true)
        XCTAssertFalse(c.micOn); XCTAssertEqual(c.model.paywall?.feature, "live")
        c.model.paywall = nil
        c.setVirtualCamera(true)
        XCTAssertFalse(c.vcamOn); XCTAssertEqual(c.model.paywall?.feature, "live")
    }

    func testTheDisplayListsGateIsTheStudioControllersGate() {
        // Installed by AppModel, so the capture window's list and Studio's list ask the same engine.
        let shared = StudioController.shared
        XCTAssertTrue(shared.host.setEntitlement("null"))
        XCTAssertFalse(AppModel.shared.presentation.gate())
        XCTAssertEqual(shared.model.paywall?.feature, "live")
        shared.model.paywall = nil
    }
}
