import MillerSuite
import XCTest
@testable import SnapEyeKit

/// A member gets the picture paywall like everyone else, with a thank-you card saying where Studio comes from.
@MainActor final class StudioMemberTests: XCTestCase {
    private let suite = "com.blainemiller.snapeye.suite.suite.yearly"
    private let ultimate = "com.blainemiller.snapeye.suite.ultimate.monthly"
    private let end = Date(timeIntervalSince1970: 1_800_100_000)
    private var options: [StudioPlanOption] {
        StudioProducts.all.map { StudioPlanOption(id: $0, title: "t", price: "p", trial: false, storeName: "Store " + $0.split(separator: ".").suffix(2).joined(separator: " ")) }
    }
    private func words(_ held: Set<String>, plan: String = "active", ends: Date? = nil, sellsMore: Bool = true) -> StudioMemberWords? {
        StudioMemberWords(grant: StudioGrant(plan: plan), held: held, options: options, ends: ends, sellsMore: sellsMore)
    }

    func testThereIsNoCardWithoutAPlan() {
        XCTAssertNil(words([], plan: "free"))
        XCTAssertNil(words([suite], plan: "free"))
    }

    func testABundleIsNamedAsWhereStudioComesFrom() throws {
        let s = try XCTUnwrap(words([suite], ends: end))
        XCTAssertEqual(s.heading, tr("SnapEye Studio is on"))
        XCTAssertEqual(s.sources, [tr("Included with Miller Suite")])
        XCTAssertTrue(s.showsManage); XCTAssertTrue(s.switchNote)
        let u = try XCTUnwrap(words([ultimate], ends: end, sellsMore: false))
        XCTAssertEqual(u.sources, [tr("Included with Miller Ultimate")])
        XCTAssertTrue(u.showsManage); XCTAssertFalse(u.switchNote, "nothing larger is left")
        XCTAssertEqual(try XCTUnwrap(words([suite, ultimate])).sources, [tr("Included with Miller Ultimate")], "the larger bundle is enough")
    }

    func testAPurchaseMadeHereCarriesTheAppStoresName() throws {
        let yearly = try XCTUnwrap(words([StudioProducts.yearly], plan: "trial", ends: end))
        XCTAssertEqual(yearly.heading, tr("Free trial"))
        XCTAssertEqual(yearly.sources, ["Store studio yearly"])
        XCTAssertTrue(yearly.showsManage)
        let lifetime = try XCTUnwrap(words([StudioProducts.lifetime]))
        XCTAssertEqual(lifetime.sources, ["Store studio lifetime"])
        XCTAssertFalse(lifetime.showsManage, "nothing to manage for a purchase that never ends")
        XCTAssertFalse(lifetime.switchNote)
        let both = try XCTUnwrap(words([StudioProducts.lifetime, suite]))
        XCTAssertEqual(both.sources, [tr("Included with Miller Suite"), "Store studio lifetime"])
        XCTAssertTrue(both.showsManage, "the subscription can be cancelled")
        XCTAssertFalse(try XCTUnwrap(words(["com.blainemiller.other.suite.ultimate.lifetime"])).showsManage)
    }

    /// Before the store has answered, only the last run's grant is known.
    func testAPlanKnownOnlyFromTheLastRunNamesNothing() throws {
        let dated = try XCTUnwrap(words([], ends: end))
        XCTAssertTrue(dated.sources.isEmpty); XCTAssertTrue(dated.showsManage)
        XCTAssertFalse(try XCTUnwrap(words([])).showsManage)
    }

    /// The test option that says which purchase gives a fixed plan (debug builds only).
    func testAUITestCanSayWhichPurchaseIsHeld() throws {
        func store(_ arguments: [String]) throws -> StudioPlanStore {
            let name = "snapeye.test.member.\(UUID().uuidString)", defaults = try XCTUnwrap(UserDefaults(suiteName: name))
            addTeardownBlock { defaults.removePersistentDomain(forName: name) }
            return StudioPlanStore(defaults: defaults, arguments: arguments, sharing: nil)
        }
        let member = try store(["-SNAPEYE_UITEST", "-SNAPEYE_STUDIO_PLAN", "active", "-SNAPEYE_STUDIO_HELD", suite])
        XCTAssertEqual(member.held, [suite])
        XCTAssertTrue(try store(["-SNAPEYE_UITEST", "-SNAPEYE_STUDIO_PLAN", "free", "-SNAPEYE_STUDIO_HELD", suite]).held.isEmpty)
        XCTAssertTrue(try store(["-SNAPEYE_STUDIO_HELD", suite]).held.isEmpty, "never in a real run")
    }
}
