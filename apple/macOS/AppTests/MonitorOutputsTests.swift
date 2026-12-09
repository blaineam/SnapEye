import XCTest
@testable import SnapEyeKit
@testable import SnapEye

/// The monitor's output choice and the per-device mixer inputs. Which real device sounds (headphones, a USB interface) is the owner's check.
@MainActor
final class MonitorOutputsTests: XCTestCase {
    func testOutputsHaveUniqueIDsAndAnUnknownOneIsNotFound() {
        let list = MonitorOutputs.list()
        XCTAssertEqual(Set(list.map(\.id)).count, list.count)
        XCTAssertNil(MonitorOutputs.deviceID(forUID: "no-such-device-\(UUID().uuidString)"))
        for o in list { XCTAssertNotNil(MonitorOutputs.deviceID(forUID: o.id), o.name) }
    }

    func testTheEngineOffersTheReportedOutputsAndRemembersThePick() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil, monitor: MonitorPlayer())   // a host that plays the monitor itself
        let model = StudioModel(transport: host)
        host.dispatch(["op": "press", "id": "output_devices", "arg": ["devices": [["id": "hp", "name": "Headphones"], ["id": "usb", "name": "USB DAC"]]]])
        await model.refresh()
        let option = try XCTUnwrap(model.state.option("monitor_output"), "the monitor output option")
        XCTAssertEqual(option.type, "select")
        XCTAssertTrue((option.choices ?? []).contains { $0.contains("hp") }, "choices: \(option.choices ?? [])")
        host.dispatch(["op": "set_option", "id": "monitor_output", "value": "usb"])
        await model.refresh()
        XCTAssertEqual(model.state.option("monitor_output")?.text, "usb")
    }

    func testAChannelBoundToAnotherDeviceStillGetsItsSound() {
        func channel(_ id: String, device: String, ch: [Int]) -> StudioItem {
            let json = ["kind": "channel", "id": id, "input": ["device": device, "channels": ch]] as [String: Any]
            return try! JSONDecoder().decode(StudioItem.self, from: JSONSerialization.data(withJSONObject: json))
        }
        let b = MacAudioInputs.bindings(from: [channel("mic1", device: "usb-interface", ch: [1]), channel("mic2", device: "usb-interface", ch: [2]),
                                               channel("host", device: "built-in", ch: [1])])
        XCTAssertEqual(Set(b.keys), ["usb-interface", "built-in"])
        XCTAssertEqual(b["usb-interface"]?.map(\.mixerID), ["mic1", "mic2"])
        XCTAssertEqual(b["usb-interface"]?.map(\.deviceChannels), [[0], [1]], "engine channels are 1-based, the mapper's 0-based")
    }
}
