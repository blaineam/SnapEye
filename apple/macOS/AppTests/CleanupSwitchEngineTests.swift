import XCTest
@testable import SnapEyeKit
@testable import SnapEye

/// One truth for a channel's clean-up: the switch and the detail's compare-with-original follow each other, and the sample
/// voices start with it working.
@MainActor
final class CleanupSwitchEngineTests: XCTestCase {
    func testTheSampleVoicesStartCleanedAndTheSwitchAndBypassAgree() async throws {
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let loader = DemoStudioLoader(host: host, folder: DemoStudioLoaderTests.pack, defaults: UserDefaults(suiteName: "snapeye.clean.\(UUID().uuidString)")!)
        XCTAssertTrue(loader.load()); defer { loader.stop() }
        let model = StudioModel(transport: host)
        await model.refresh()
        func cleanup(_ id: String) throws -> StudioItem { try XCTUnwrap(model.state.cleanup(for: id), "clean-up item for \(id)") }
        for voice in ["demo-mic-host", "demo-mic-guest"] { XCTAssertTrue(CleanupSwitch.isOn(try cleanup(voice)), "\(voice) starts with clean-up working") }
        XCTAssertFalse(CleanupSwitch.isOn(try cleanup("demo-music")), "music is left alone")
        func flip(_ on: Bool) async throws {
            for p in CleanupSwitch.presses(on: on, channel: "demo-mic-host", cleanup: try cleanup("demo-mic-host")) { await model.press(p.id, arg: p.arg) }
        }
        try await flip(false)
        XCTAssertFalse(CleanupSwitch.isOn(try cleanup("demo-mic-host")))
        XCTAssertEqual(try cleanup("demo-mic-host").raw["bypass"]?.bool, true, "the detail's compare switch shows it too")
        try await flip(true)
        XCTAssertTrue(CleanupSwitch.isOn(try cleanup("demo-mic-host")))
        // the other way round: the detail's bypass moves the main switch
        await model.press("cleanup_bypass", arg: ["id": "demo-mic-host", "on": true])
        XCTAssertFalse(CleanupSwitch.isOn(try cleanup("demo-mic-host")))
    }
}
