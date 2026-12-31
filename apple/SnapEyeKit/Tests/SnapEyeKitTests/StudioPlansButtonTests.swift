import Combine
import XCTest
@testable import SnapEyeKit

/// The Plans button in the Studio's top bar: loud enough to find while nothing is held, quiet once a plan is.
@MainActor final class StudioPlansButtonTests: XCTestCase {
    /// A plan proven another way than the App Store (the download Mac build's licence): no picture paywall.
    private final class LicencePlan: StudioPlanProviding {
        @Published var grant = StudioGrant.free
        var options: [StudioPlanOption] { [] }
        var busy: Bool { false }
        var notice: String? { nil }
        var ends: Date? { nil }
        func start(apply: @escaping (String) -> Void) {}
        func loadProducts() async {}
        func purchase(_ option: StudioPlanOption) async {}
        func restore() async {}
        func manage() {}
    }

    func testTheLookFollowsTheGrant() {
        XCTAssertEqual(StudioPlansLook(grant: .free), .offer)
        XCTAssertEqual(StudioPlansLook(grant: StudioGrant(plan: "expired")), .offer, "an ended plan can be bought again")
        for plan in ["active", "trial"] { XCTAssertEqual(StudioPlansLook(grant: StudioGrant(plan: plan)), .held, plan) }
        for id in StudioProducts.all {
            let now = Date(timeIntervalSince1970: 1_800_000_000)
            let end = id == StudioProducts.lifetime ? nil : now.addingTimeInterval(86_400)
            let grant = StudioGrantMapper.grant(from: [StudioEntitlementRecord(productID: id, expirationDate: end)], now: now)
            XCTAssertEqual(StudioPlansLook(grant: grant), .held, "\(id) makes the button quiet")
        }
    }

    func testOnlyTheOfferHasAWordAndOnlyWhereThereIsRoom() {
        XCTAssertTrue(StudioPlansLook.offer.showsTitle(iconOnly: false))
        XCTAssertFalse(StudioPlansLook.offer.showsTitle(iconOnly: true))
        XCTAssertFalse(StudioPlansLook.held.showsTitle(iconOnly: false))
        XCTAssertFalse(StudioPlansLook.held.showsTitle(iconOnly: true))
        XCTAssertNotEqual(StudioPlansLook.offer.hint, StudioPlansLook.held.hint)
    }

    func testItPulsesAtMostOnceAndNeverForAHeldPlanOrWithReduceMotion() {
        XCTAssertTrue(StudioPlansLook.offer.pulses(reduceMotion: false, alreadyPulsed: false))
        XCTAssertFalse(StudioPlansLook.offer.pulses(reduceMotion: false, alreadyPulsed: true))
        XCTAssertFalse(StudioPlansLook.offer.pulses(reduceMotion: true, alreadyPulsed: false))
        XCTAssertFalse(StudioPlansLook.held.pulses(reduceMotion: false, alreadyPulsed: false))
    }

    func testOnlyAnAppThatSellsThroughTheAppStoreShowsIt() throws {
        let name = "snapeye.test.plans.\(UUID().uuidString)", defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        XCTAssertTrue(StudioPlansLook.isShown(for: StudioPlanStore(defaults: defaults, arguments: [])))
        XCTAssertFalse(StudioPlansLook.isShown(for: LicencePlan()), "the download Mac build keeps its Free preview mark")
        XCTAssertFalse(StudioPlansLook.isShown(for: nil), "a view of another computer's Studio sells nothing")
    }
}
