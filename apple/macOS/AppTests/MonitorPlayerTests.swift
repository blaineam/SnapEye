import XCTest
@testable import SnapEye

final class MonitorPlayerTests: XCTestCase {
    func testTheQueueKeepsOrderDropsTheOldestAndGivesSilenceWhenEmpty() {
        let ring = MonitorRing(limit: 6)
        var l: [Float] = [1, 2, 3, 4], r: [Float] = [-1, -2, -3, -4]
        ring.push(&l, &r, 4)
        var a = [Float](repeating: 9, count: 2), b = a
        ring.pull(&a, &b, 2)
        XCTAssertEqual(a, [1, 2]); XCTAssertEqual(b, [-1, -2])
        l = [5, 6, 7, 8, 9, 10]; r = l
        ring.push(&l, &r, 6)
        XCTAssertEqual(ring.queued, 6, "never grows past the limit")
        var c = [Float](repeating: 0, count: 8), d = c
        ring.pull(&c, &d, 8)
        XCTAssertEqual(c, [5, 6, 7, 8, 9, 10, 0, 0], "the oldest was dropped; past the end is silence")
    }

    func testSilenceDoesNotCountAsSound() {
        var z = [Float](repeating: 0, count: 100), s = z; s[40] = 0.2
        XCTAssertFalse(MonitorPlayer.hasSound(&z, &z, 100))
        XCTAssertTrue(MonitorPlayer.hasSound(&z, &s, 100))
    }

    @MainActor func testAHostWithAMonitorOffersTheSwitchAndFeedsIt() throws {
        let player = MonitorPlayer()
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil, monitor: player)
        XCTAssertEqual(host.dispatch(["op": "press", "id": "channel_add", "arg": ["id": "voice", "name": "Voice", "demo": "voice"]])?["ok"] as? Bool, true)
        let options = ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["options"] as? [[String: Any]]) ?? []
        XCTAssertTrue(options.contains { $0["id"] as? String == "monitor:voice" }, "the Monitor switch is offered")
        XCTAssertEqual(host.dispatch(["op": "set_option", "id": "monitor:voice", "value": 1.0])?["ok"] as? Bool, true)
        var heard = false
        for _ in 0..<80 where !heard {
            Thread.sleep(forTimeInterval: 0.05)
            var l = [Float](repeating: 0, count: 1600), r = l
            player.ring.pull(&l, &r, 1600)
            heard = MonitorPlayer.hasSound(&l, &r, 1600)
        }
        XCTAssertTrue(heard, "the monitored demo voice reaches the player")
        player.close()
    }
}
