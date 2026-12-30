import MillerSuite
import XCTest
@testable import SnapEyeKit

/// The picture paywall sells all seven App Store purchases, first SnapEye's own and then the bundles, and nothing twice.
@MainActor final class StudioShowcaseTests: XCTestCase {
    private let seven = [
        "com.blainemiller.snapeye.studio.monthly", "com.blainemiller.snapeye.studio.yearly", "com.blainemiller.snapeye.studio.lifetime",
        "com.blainemiller.snapeye.suite.suite.monthly", "com.blainemiller.snapeye.suite.suite.yearly",
        "com.blainemiller.snapeye.suite.ultimate.monthly", "com.blainemiller.snapeye.suite.ultimate.yearly",
    ]
    /// As the App Store returns them: in no order of ours.
    private var options: [StudioPlanOption] {
        seven.reversed().map { StudioPlanOption(id: $0, title: $0, price: "price", trial: $0 == StudioProducts.yearly, trialDays: $0 == StudioProducts.yearly ? 7 : nil, amount: 1) }
    }
    private func theirs(_ held: Set<String>, paid: Bool = true) -> [String] {
        StudioShowcaseStore.offers(options, held: held, paid: paid).filter(\.owned).map(\.id)
    }

    func testTheScreenSellsExactlyTheSevenPurchases() {
        XCTAssertEqual(StudioProducts.all, seven)
        XCTAssertEqual(StudioProducts.standalone + StudioProducts.suite, StudioProducts.all)
        XCTAssertTrue(StudioProducts.all.allSatisfy(StudioProducts.carriesStudio), "everything sold here unlocks Studio")
        let offers = StudioShowcaseStore.offers(options, held: [], paid: false)
        XCTAssertEqual(offers.map(\.id), seven, "in the paywall's order")
        XCTAssertEqual(offers.map(\.bundle), [nil, nil, nil, .suite, .suite, .ultimate, .ultimate])
        XCTAssertFalse(offers.contains(where: \.owned))
        XCTAssertEqual(offers.map(\.term), [.monthly(trialDays: nil), .yearly(trialDays: 7), .once, .monthly(trialDays: nil), .yearly(trialDays: nil), .monthly(trialDays: nil), .yearly(trialDays: nil)])
    }

    func testAProductTheAppStoreDidNotReturnIsLeftOut() {
        let some = options.filter { $0.id != StudioProducts.lifetime } + [StudioPlanOption(id: "com.blainemiller.snapeye.other", title: "", price: "", trial: false)]
        XCTAssertEqual(StudioShowcaseStore.offers(some, held: [], paid: false).map(\.id), seven.filter { $0 != StudioProducts.lifetime })
    }

    func testThePageHasAPlaceForEveryPurchase() {
        let content = SuiteShowcaseContent.snapeye()
        XCTAssertEqual(content.featured, StudioProducts.standalone)
        XCTAssertEqual(content.preselected, StudioProducts.yearly)
        XCTAssertEqual(content.bundles.map(\.tier), [.suite, .ultimate])
        let placed = content.featured + StudioProducts.suite.filter { id in content.bundles.contains { $0.tier == SuiteProductID.parse(id)?.tier } }
        XCTAssertEqual(placed, StudioProducts.all)
        XCTAssertEqual(content.privacyURL.absoluteString, "https://wemiller.com/privacy/")
        XCTAssertTrue(content.supportNote.contains(StudioSupportNote.paidThings) && content.supportNote.contains(StudioSupportNote.text))
        XCTAssertTrue(content.supportNote.hasSuffix(StudioSupportNote.free))
        XCTAssertEqual(SuiteShowcaseStyle.snapeye.dark.forbiddenColors, [])
    }

    func testWhatIsHeldIsMarkedAndNeverSoldAgain() {
        for id in StudioProducts.standalone { XCTAssertEqual(theirs([id]), StudioProducts.standalone, "\(id): Studio is theirs, the bundles are not") }
        for period in ["monthly", "yearly"] {
            XCTAssertEqual(theirs(["com.blainemiller.snapeye.suite.suite.\(period)"]), Array(seven.prefix(5)), "Miller Suite includes Studio; Ultimate is still more")
            XCTAssertEqual(theirs(["com.blainemiller.snapeye.suite.ultimate.\(period)"]), seven, "Ultimate covers everything")
        }
        XCTAssertEqual(theirs([StudioProducts.lifetime, "com.blainemiller.snapeye.suite.ultimate.yearly"]), seven)
        XCTAssertEqual(theirs([], paid: true), StudioProducts.standalone, "a plan known from the last run, before the store answers")
        XCTAssertEqual(theirs([], paid: false), [])
    }

    func testEveryPurchaseUnlocksStudio() {
        let end = Date(timeIntervalSince1970: 1_800_100_000), now = Date(timeIntervalSince1970: 1_800_000_000)
        for id in seven {
            let lifetime = id == StudioProducts.lifetime
            let g = StudioGrantMapper.grant(from: [StudioEntitlementRecord(productID: id, expirationDate: lifetime ? nil : end)], now: now)
            XCTAssertTrue(g.isPaid, id)
            XCTAssertEqual(g.expiresAt, lifetime ? nil : 1_800_100_000, id)
        }
    }

    /// The adapter follows the plan store: products, what is held, and the reason a press was refused.
    func testTheAdapterFollowsThePlanStore() throws {
        let name = "snapeye.test.showcase.\(UUID().uuidString)", defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let plan = StudioPlanStore(defaults: defaults, arguments: ["-SNAPEYE_UITEST", "-SNAPEYE_STUDIO_PLAN", "free"])
        let showcase = try XCTUnwrap(plan.showcase)
        XCTAssertTrue(showcase === plan.showcase, "one adapter for the store's life")
        XCTAssertTrue(showcase.offers.isEmpty); XCTAssertFalse(showcase.sellsMore)
        plan.options = options
        XCTAssertEqual(showcase.offers.map(\.id), seven); XCTAssertTrue(showcase.sellsMore)
        plan.held = ["com.blainemiller.snapeye.suite.suite.yearly"]
        XCTAssertEqual(showcase.offers.filter(\.owned).count, 5); XCTAssertTrue(showcase.sellsMore)
        plan.held = ["com.blainemiller.snapeye.suite.ultimate.monthly"]
        XCTAssertFalse(showcase.sellsMore, "nothing is left to sell")
        plan.held = []; plan.grant = StudioGrant(plan: "active")
        XCTAssertEqual(showcase.offers.filter(\.owned).map(\.id), StudioProducts.standalone)
        XCTAssertNil(showcase.message)
        showcase.refused = true
        XCTAssertEqual(showcase.message, tr("Recording and going live need SnapEye Studio. You can try everything else."))
    }

    func testALockedFeatureOpensOnStudioAndAHeldStudioOpensOnTheBundles() {
        func settled(_ held: Set<String>, focus: String?) -> SuiteShowcaseSelection {
            var s = SuiteShowcaseSelection()
            s.settle(offers: StudioShowcaseStore.offers(options, held: held, paid: false), featured: StudioProducts.standalone, preselected: StudioProducts.yearly, focus: focus)
            return s
        }
        for feature in ["recording", "live"] {
            let s = settled([], focus: StudioProducts.behind(feature))
            XCTAssertEqual(s.selected, StudioProducts.yearly); XCTAssertNil(s.bundle)
        }
        XCTAssertEqual(settled([StudioProducts.lifetime], focus: nil).bundle, .suite)
        XCTAssertEqual(settled(["com.blainemiller.snapeye.suite.suite.monthly"], focus: nil).bundle, .ultimate)
    }

    /// The store file the simulator tests buy from sells the same seven, and every picture the page names is in the catalog.
    func testTheStoreFileAndThePicturesMatchThePage() throws {
        struct File: Decodable { struct P: Decodable { var productID: String }; struct G: Decodable { var subscriptions: [P] }; var products: [P]; var subscriptionGroups: [G] }
        let file = try JSONDecoder().decode(File.self, from: Data(contentsOf: StudioSourceScanTests.apple.appendingPathComponent("SnapEye.storekit")))
        XCTAssertEqual((file.products + file.subscriptionGroups.flatMap(\.subscriptions)).map(\.productID).sorted(), seven.sorted())
        let source = try String(contentsOf: StudioSourceScanTests.apple.appendingPathComponent("SnapEyeKit/Sources/SnapEyeKit/PaywallContent.swift"), encoding: .utf8)
        let names = source.matches(of: #/picture\("([a-z-]+)"/#).map { String($0.1) }
        XCTAssertEqual(names.count, 5)
        for name in names.flatMap({ [$0, $0 + "-wide"] }) {
            let set = StudioSourceScanTests.apple.appendingPathComponent("Paywall/SnapEye paywall.xcassets/Paywall-\(name).imageset")
            XCTAssertTrue(FileManager.default.fileExists(atPath: set.path), name)
        }
    }
}
