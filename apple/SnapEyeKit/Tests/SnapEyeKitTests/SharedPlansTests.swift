import CryptoKit
import MillerSuite
import XCTest
@testable import SnapEyeKit

/// Suite and Ultimate plans shared between the apps: one bought in another app opens Studio, one bought in SnapEye is passed on. The whole
/// path runs with a key of our own standing in for Apple's, and stores in memory standing in for the shared keychain and iCloud.
@MainActor final class SharedPlansTests: XCTestCase {
    private struct OneKey: SuiteTrust {
        let key: P256.Signing.PublicKey
        func leafKey(chain: [Data], at date: Date) throws -> P256.Signing.PublicKey { key }
    }
    private struct Bought: SuiteOwnSource {
        let pairs: [SuiteJWSPair]
        func currentTransactions() async -> [SuiteJWSPair] { pairs }
    }
    /// Answers in turn, the last one for ever.
    private actor Script: StudioPlanSharing {
        private var answers: [SuiteEntitlement?]
        private(set) var syncs = 0
        init(_ answers: [SuiteEntitlement?]) { self.answers = answers }
        func known() async -> SuiteEntitlement? { nil }
        func sync() async -> SuiteEntitlement? {
            syncs += 1
            return answers.count > 1 ? answers.removeFirst() : answers[0]
        }
    }

    private let apple = P256.Signing.PrivateKey()
    private let snapeye = "com.blainemiller.snapeye"
    private let utility = "com.blainemiller.Luma", game = "com.blainemiller.zap"

    private func url64(_ data: Data) -> String {
        data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }
    /// A purchase as the App Store signs it.
    private func signed(_ seller: String, _ tier: SuiteTier, _ period: SuitePeriod, by signer: P256.Signing.PrivateKey? = nil) throws -> String {
        var payload: [String: Any] = ["bundleId": seller, "productId": SuiteProductID(bundleID: seller, tier: tier, period: period).string,
                                      "originalTransactionId": "7", "environment": "Xcode"]
        if period != .lifetime { payload["expiresDate"] = (Date().timeIntervalSince1970 + 86_400).rounded() * 1000 }
        let body = try url64(JSONSerialization.data(withJSONObject: ["alg": "ES256", "x5c": ["AA=="]])) + "." + url64(JSONSerialization.data(withJSONObject: payload))
        return try body + "." + url64((signer ?? apple).signature(for: Data(body.utf8)).rawRepresentation)
    }
    private func plan(_ seller: String, _ tier: SuiteTier, _ period: SuitePeriod, ends: Date = Date().addingTimeInterval(86_400), renews: Bool = false, jws: String = "") -> SuiteEntitlement {
        SuiteEntitlement(tier: tier, productID: SuiteProductID(bundleID: seller, tier: tier, period: period).string, sourceBundleID: seller, originalTransactionID: "7",
                         expiresAt: period == .lifetime ? SuiteEntitlement.neverExpires : ends, willAutoRenew: renews, environment: .xcode, transactionJWS: jws)
    }
    private func access(_ stores: [any SuiteEntitlementStore], own: Bought? = nil) -> SuiteAccess {
        SharedPlans.access(verifier: SuiteVerifier(trust: OneKey(key: apple.publicKey), allowedBundleIDs: SharedPlans.sellers, acceptedEnvironments: [.xcode]), stores: stores, own: own)
    }
    /// What SnapEye makes of the record another app left in the shared place.
    private func found(_ seller: String, _ tier: SuiteTier, _ period: SuitePeriod, by signer: P256.Signing.PrivateKey? = nil) async throws -> StudioGrant {
        let left = plan(seller, tier, period, jws: try signed(seller, tier, period, by: signer))
        let shared = access([InMemoryEntitlementStore(value: left)])
        let sharing = AppPlanSharing { AppPlanSharing.Places(near: shared, everywhere: shared) }
        let known = await sharing.known(), synced = await sharing.sync()
        XCTAssertEqual(known, synced)
        return StudioGrantMapper.grant(from: [], shared: known)
    }

    func testAPlanBoughtInAnotherAppOpensStudio() async throws {
        for seller in [utility, game] {
            for (tier, period) in [(SuiteTier.suite, SuitePeriod.monthly), (.suite, .yearly), (.ultimate, .monthly), (.ultimate, .yearly)] {
                let grant = try await found(seller, tier, period)
                XCTAssertEqual(grant.plan, "active", "\(seller) \(tier) \(period)"); XCTAssertEqual(grant.source, "suite")
                XCTAssertNotNil(grant.expiresAt)
            }
            let forGood = try await found(seller, .ultimate, .lifetime)
            XCTAssertEqual(forGood, StudioGrant(plan: "active", expiresAt: nil, source: "suite"))
        }
    }

    func testAGamesPlanAForgedRecordAndAStrangersOpenNothing() async throws {
        let games = try await found(game, .playerWon, .yearly)
        XCTAssertEqual(games, .free, "it covers games only")
        let forged = try await found(utility, .ultimate, .lifetime, by: P256.Signing.PrivateKey())
        XCTAssertEqual(forged, .free)
        let stranger = try await found("com.example.other", .ultimate, .lifetime)
        XCTAssertEqual(stranger, .free)
    }

    func testAPlanBoughtHereIsPassedOn() async throws {
        for (tier, period) in [(SuiteTier.suite, SuitePeriod.yearly), (.ultimate, .monthly)] {
            let id = "\(snapeye).suite.\(tier.rawValue).\(period.rawValue)"
            XCTAssertTrue(StudioProducts.suite.contains(id), "one of the plans SnapEye sells")
            let keychain = InMemoryEntitlementStore(name: "keychain"), cloud = InMemoryEntitlementStore(name: "cloud")
            let here = access([keychain, cloud], own: Bought(pairs: [SuiteJWSPair(transaction: try signed(snapeye, tier, period), renewal: nil)]))
            let mine = await here.refresh()
            XCTAssertEqual(mine?.productID, id)
            for store in [keychain, cloud] {
                let left = try await store.load(), forUtilities = try await store.load(family: .utility)
                XCTAssertEqual(left?.productID, id, store.name); XCTAssertEqual(left?.sourceBundleID, snapeye)
                XCTAssertEqual(forUtilities?.productID, id, store.name)
            }
            // Another app, which has bought nothing itself, reads it back.
            let elsewhere = await access([cloud]).refresh()
            XCTAssertEqual(elsewhere?.productID, id)
        }
    }

    func testTheBetterOfAPurchaseHereAndASharedPlanCounts() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        func at(_ days: Double) -> Date { now.addingTimeInterval(days * 86_400) }
        func seconds(_ days: Double) -> Int { Int(at(days).timeIntervalSince1970) }
        func bought(_ id: String, _ days: Double?) -> [StudioEntitlementRecord] { [StudioEntitlementRecord(productID: id, expirationDate: days.map(at))] }
        let suite = plan(utility, .suite, .monthly, ends: at(20))
        XCTAssertEqual(StudioGrantMapper.grant(from: [], shared: nil, now: now), .free)
        XCTAssertEqual(StudioGrantMapper.grant(from: [], shared: suite, now: now), StudioGrant(plan: "active", expiresAt: seconds(20), source: "suite"))
        XCTAssertEqual(StudioGrantMapper.grant(from: bought(StudioProducts.monthly, 5), shared: suite, now: now).source, "suite", "the later end")
        XCTAssertEqual(StudioGrantMapper.grant(from: bought(StudioProducts.yearly, 90), shared: suite, now: now), StudioGrant(plan: "active", expiresAt: seconds(90)))
        XCTAssertEqual(StudioGrantMapper.grant(from: bought("\(snapeye).suite.suite.monthly", 20), shared: suite, now: now).source, "storekit", "a tie is the App Store's to answer")
        let forGood = plan(utility, .ultimate, .lifetime)
        XCTAssertEqual(StudioGrantMapper.grant(from: bought(StudioProducts.lifetime, nil), shared: forGood, now: now).source, "storekit")
        XCTAssertNil(StudioGrantMapper.grant(from: bought(StudioProducts.yearly, 90), shared: forGood, now: now).expiresAt)
        XCTAssertEqual(StudioGrantMapper.grant(from: [], shared: plan(utility, .suite, .monthly, ends: at(-1)), now: now), .free, "ended, and not set to renew")
        // Set to renew: honoured for 16 days past the end, of which the engine adds the last 7 itself.
        let renewing = plan(utility, .suite, .monthly, ends: at(-1), renews: true)
        XCTAssertEqual(StudioGrantMapper.grant(from: [], shared: renewing, now: now).expiresAt, seconds(8))
        XCTAssertEqual(StudioGrantMapper.grant(from: [], shared: plan(utility, .suite, .monthly, ends: at(-17), renews: true), now: now), .free)
    }

    /// The store tells the engine and the paywall about a shared plan, sells nothing that is held elsewhere, and lets it go when it ends.
    func testThePlanStoreFollowsTheSharedPlan() async throws {
        let name = "snapeye.test.shared.\(UUID().uuidString)", defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let script = Script([plan(utility, .suite, .yearly), plan(game, .ultimate, .lifetime), nil])
        let store = StudioPlanStore(defaults: defaults, arguments: [], sharing: script)
        var told: [String] = []
        store.apply = { told.append($0) }

        store.syncShared(); await store.syncing?.value
        XCTAssertTrue(store.grant.isPaid); XCTAssertEqual(store.grant.source, "suite"); XCTAssertNotNil(store.ends)
        XCTAssertEqual(StudioShowcaseStore.owned(held: store.held, paid: store.grant.isPaid), Set(StudioProducts.all.filter { !$0.contains(".ultimate.") }), "Ultimate is still more")
        XCTAssertFalse(StudioPlanStore.lastKnownLocked(defaults: defaults, arguments: []))

        store.syncShared(); await store.syncing?.value
        XCTAssertNil(store.ends); XCTAssertEqual(StudioShowcaseStore.owned(held: store.held, paid: true), Set(StudioProducts.all))

        store.own = ([StudioEntitlementRecord(productID: StudioProducts.lifetime)], [StudioProducts.lifetime])
        store.syncShared(); await store.syncing?.value
        XCTAssertEqual(store.grant, StudioGrant(plan: "active", expiresAt: nil), "what was bought here stays when the shared plan is gone")
        XCTAssertEqual(store.held, [StudioProducts.lifetime])
        store.own = ([], [])
        store.settle(shared: nil)
        XCTAssertEqual(store.grant, .free); XCTAssertEqual(told.last, "null"); XCTAssertEqual(told.count, 4)
    }

    /// A purchase made while a pass is under way is still passed on.
    func testACallDuringAPassAddsAnother() async throws {
        let name = "snapeye.test.shared.\(UUID().uuidString)", defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let script = Script([nil]), store = StudioPlanStore(defaults: defaults, arguments: [], sharing: script)
        store.syncShared()
        while await script.syncs == 0 { await Task.yield() }
        store.syncShared()
        await store.syncing?.value
        let syncs = await script.syncs
        XCTAssertGreaterThanOrEqual(syncs, 2)
        XCTAssertNil(store.syncing)
    }

    func testTheSellersAreTheAppsTheBundlesShow() throws {
        let icons = try FileManager.default.contentsOfDirectory(atPath: StudioSourceScanTests.apple.appendingPathComponent("Paywall/Bundle icons.xcassets").path)
            .filter { $0.hasPrefix("SuiteIcon-") && $0.hasSuffix(".imageset") }.map { String($0.dropFirst("SuiteIcon-".count).dropLast(".imageset".count)) }
        XCTAssertEqual(SharedPlans.sellers, Set(icons))
        XCTAssertTrue(SharedPlans.sellers.contains(SharedPlans.bundleID))
    }

    func testTheRootCertificateIsApples() throws {
        let hash = SHA256.hash(data: try XCTUnwrap(SharedPlans.rootCertificate())).map { String(format: "%02X", $0) }.joined()
        XCTAssertEqual(hash, "63343ABFB89A6A03EBB57E9B3F5FA7BE7C4F5C756F3017B3A8C488C3653E9179", "Apple Root CA - G3, as published by Apple")
    }
}
