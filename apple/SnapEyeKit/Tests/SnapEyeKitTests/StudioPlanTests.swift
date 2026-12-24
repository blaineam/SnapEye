import XCTest
@testable import SnapEyeKit

/// The paid Studio plan (design/studio-paid.md): the store's transactions become one grant for the engine.
final class StudioPlanTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private func rec(_ id: String, _ end: Double? = nil, trial: Bool = false, revoked: Bool = false) -> StudioEntitlementRecord {
        StudioEntitlementRecord(productID: id, expirationDate: end.map { Date(timeIntervalSince1970: $0) }, isFreeTrial: trial, revoked: revoked)
    }

    func testNothingIsFree() {
        XCTAssertEqual(StudioGrantMapper.grant(from: [], now: now), .free)
        XCTAssertFalse(StudioGrant.free.isPaid)
    }

    func testASubscriptionIsActiveUntilItsEndDate() {
        let g = StudioGrantMapper.grant(from: [rec(StudioProducts.monthly, 1_800_100_000)], now: now)
        XCTAssertEqual(g, StudioGrant(plan: "active", expiresAt: 1_800_100_000, source: "storekit"))
    }

    func testTheYearlyFreeTrialIsATrial() {
        let g = StudioGrantMapper.grant(from: [rec(StudioProducts.yearly, 1_800_600_000, trial: true)], now: now)
        XCTAssertEqual(g.plan, "trial"); XCTAssertEqual(g.expiresAt, 1_800_600_000)
    }

    func testLifetimeNeverEndsAndBeatsEverything() {
        let g = StudioGrantMapper.grant(from: [rec(StudioProducts.yearly, 1_900_000_000), rec(StudioProducts.lifetime)], now: now)
        XCTAssertEqual(g, StudioGrant(plan: "active", expiresAt: nil, source: "storekit"))
        XCTAssertTrue(g.json.contains(#""expires_at":null"#))
    }

    func testSuiteAndUltimateCarryStudio() {
        for id in StudioProducts.suite {
            XCTAssertEqual(StudioGrantMapper.grant(from: [rec(id, 1_800_100_000)], now: now).plan, "active", id)
        }
        XCTAssertEqual(StudioProducts.suite.count, 4)
        XCTAssertTrue(StudioProducts.suite.contains("com.blainemiller.snapeye.suite.ultimate.yearly"))
    }

    func testTheLaterPeriodWinsAndAPaidOneBeatsATrialOnATie() {
        let later = StudioGrantMapper.grant(from: [rec(StudioProducts.monthly, 1_800_100_000), rec("com.blainemiller.snapeye.suite.suite.yearly", 1_810_000_000)], now: now)
        XCTAssertEqual(later.expiresAt, 1_810_000_000)
        let tie = StudioGrantMapper.grant(from: [rec(StudioProducts.yearly, 1_800_100_000, trial: true), rec(StudioProducts.monthly, 1_800_100_000)], now: now)
        XCTAssertEqual(tie.plan, "active")
    }

    func testARefundOrAnotherProductGrantsNothing() {
        XCTAssertEqual(StudioGrantMapper.grant(from: [rec(StudioProducts.monthly, 1_800_100_000, revoked: true)], now: now), .free)
        XCTAssertEqual(StudioGrantMapper.grant(from: [rec("com.blainemiller.snapeye.something.else", 1_800_100_000)], now: now), .free)
        // a refunded lifetime does not hide a live subscription, nor grant on its own
        XCTAssertEqual(StudioGrantMapper.grant(from: [rec(StudioProducts.lifetime, revoked: true)], now: now), .free)
        XCTAssertEqual(StudioGrantMapper.grant(from: [rec(StudioProducts.lifetime, revoked: true), rec(StudioProducts.monthly, 1_800_100_000)], now: now).expiresAt, 1_800_100_000)
    }

    func testTheEndDateIsPassedThroughWithoutAGraceOfItsOwn() {
        // the engine adds the 7 days; a retried renewal keeps its StoreKit entitlement past this date
        let g = StudioGrantMapper.grant(from: [rec(StudioProducts.monthly, 1_799_999_000)], now: now)
        XCTAssertEqual(g.expiresAt, 1_799_999_000)
    }

    func testTheGrantIsTheJSONTheEngineReads() throws {
        let json = StudioGrant(plan: "trial", expiresAt: 1_800_600_000).json
        let o = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        XCTAssertEqual(o["plan"] as? String, "trial"); XCTAssertEqual(o["expires_at"] as? Int, 1_800_600_000); XCTAssertEqual(o["source"] as? String, "storekit")
    }

    func testProductIdsMatchTheDesign() {
        XCTAssertEqual(StudioProducts.standalone, ["com.blainemiller.snapeye.studio.monthly", "com.blainemiller.snapeye.studio.yearly", "com.blainemiller.snapeye.studio.lifetime"])
    }

    // MARK: the plan sheet (owner report: Studio on, yet "Keep trying everything else", a mostly empty sheet)

    func testAHeldPlanSheetSaysDoneAndNeverOffersToKeepTrying() {
        for plan in ["active", "trial"] {
            let l = StudioPaywallLayout(paid: true, plan: plan, request: nil)
            XCTAssertEqual(l.closeTitle, tr("Done"), plan)
            XCTAssertNotEqual(l.closeTitle, tr("Keep trying everything else"), plan)
            XCTAssertEqual(l.closeIdentifier, "studio-paywall-done")
            XCTAssertTrue(l.showsManage); XCTAssertFalse(l.showsSubscribe)
            XCTAssertTrue(l.compactSheet, "a short sheet hugs its content instead of leaving a mostly empty page")
        }
        XCTAssertEqual(StudioPaywallLayout(paid: true, plan: "trial", request: nil).heading, tr("Free trial"))
        XCTAssertEqual(StudioPaywallLayout(paid: true, plan: "active", request: nil).heading, tr("SnapEye Studio is on"))
    }

    func testAnUnpaidSheetOffersTheWayBackToTheFreeApp() {
        let l = StudioPaywallLayout(paid: false, plan: "free", request: nil)
        XCTAssertEqual(l.closeTitle, tr("Keep trying everything else"))
        XCTAssertEqual(l.closeIdentifier, "studio-paywall-close")
        XCTAssertTrue(l.showsSubscribe); XCTAssertFalse(l.showsManage); XCTAssertFalse(l.compactSheet); XCTAssertFalse(l.renew)
        let expired = StudioPaywallRequest(refusal: refusal)
        XCTAssertTrue(StudioPaywallLayout(paid: false, plan: "expired", request: expired).renew, "an ended plan reads Renew")
    }

    // MARK: what the engine's answers do in the model

    private let refusal = #"{"ok":false,"error":"x","code":"paid_feature","feature":"live","plan":"expired"}"#

    @MainActor func testAPaidFeatureRefusalOpensThePaywallWithItsFeature() async {
        let model = StudioModel(transport: FakeStudio([refusal]))
        await model.press("stream_start")
        XCTAssertEqual(model.paywall?.feature, "live"); XCTAssertEqual(model.paywall?.plan, "expired")
        XCTAssertEqual(model.message, "Recording and going live need SnapEye Studio. You can try everything else.")
    }

    /// The Mac's own outputs and the phone's second screen ask the engine directly (`snapeye_studio_refusal`); its answer becomes the
    /// same paywall request a refused press makes.
    func testAnOutputRefusalReadsAsThePaywallRequest() {
        let r = StudioPaywallRequest(refusal: #"{"ok":false,"code":"paid_feature","feature":"live","plan":"free","error":"x"}"#)
        XCTAssertEqual(r?.feature, "live"); XCTAssertEqual(r?.plan, "free")
        XCTAssertEqual(StudioPaywallRequest(refusal: refusal)?.plan, "expired")
        XCTAssertNil(StudioPaywallRequest(refusal: #"{"ok":false,"error":"busy"}"#), "only a paid-feature refusal opens the paywall")
        XCTAssertNil(StudioPaywallRequest(refusal: "not json"))
        XCTAssertFalse(StudioSupportNote.paidThings.isEmpty)
        XCTAssertTrue(StudioSupportNote.paidThings.contains("other apps or screens"), "the paid sentence names the outputs as paid")
    }

    func testTheEntitlementItemReadsAsLocks() throws {
        let reply = #"{"ok":true,"state":{"title":"","status":"","live":false,"controls":[],"options":[],"items":[{"kind":"entitlement","id":"entitlement","plan":"free","paid":false,"locked":["recording","live"],"enforced":true}],"preview":{}}}"#
        let s = try StudioClient(transport: FakeStudio([reply])).state()
        XCTAssertEqual(s.entitlement, StudioEntitlementState(plan: "free", locked: ["recording", "live"], enforced: true))
        XCTAssertTrue(s.entitlement?.isLocked("recording") == true)
        XCTAssertNil(StudioState.empty.entitlement)
    }

    /// The Mac capture window's display list draws its lock from the last proven grant without starting the store or the engine.
    func testTheLastKnownGrantDrawsTheLockWithoutStartingAnything() {
        let suite = "snapeye.test.plan.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        func locked(_ args: [String] = []) -> Bool { StudioPlanStore.lastKnownLocked(defaults: defaults, arguments: args, now: now) }
        XCTAssertFalse(locked(), "nothing is known yet: no lock, the plain line says it is part of the plan")
        StudioPlanStore.remember(.free, defaults: defaults)
        XCTAssertTrue(locked())
        StudioPlanStore.remember(StudioGrant(plan: "active", expiresAt: nil), defaults: defaults)
        XCTAssertFalse(locked(), "a lifetime purchase")
        StudioPlanStore.remember(StudioGrant(plan: "active", expiresAt: 1_800_100_000), defaults: defaults)
        XCTAssertFalse(locked())
        StudioPlanStore.remember(StudioGrant(plan: "active", expiresAt: 1_800_000_000 - 3 * 86_400), defaults: defaults)
        XCTAssertFalse(locked(), "inside the engine's 7-day grace")
        StudioPlanStore.remember(StudioGrant(plan: "active", expiresAt: 1_800_000_000 - 8 * 86_400), defaults: defaults)
        XCTAssertTrue(locked(), "ended")
        XCTAssertTrue(locked(["-SNAPEYE_UITEST", "-SNAPEYE_STUDIO_PLAN", "free"]), "a UI test's fixed plan wins")
        XCTAssertFalse(locked(["-SNAPEYE_UITEST", "-SNAPEYE_STUDIO_PLAN", "active"]))
    }
}
