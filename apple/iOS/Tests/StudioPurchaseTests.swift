import XCTest
import StoreKit
import StoreKitTest
@testable import SnapEyeKit

/// Really buys each of the seven products through StoreKit's test session (no dialog, no account) and checks what the store
/// hands the engine: the plan turns on, a lifetime purchase never ends, a refund or a lapse turns it off again, and restoring
/// finds the purchase on a fresh store. Runs in the iOS unit suite (GitHub, or the Hank guest), never on the host.
@MainActor
final class StudioPurchaseTests: XCTestCase {
    private var session: SKTestSession!
    private var store: StudioPlanStore!
    private var applied: [String] = []

    override func setUp() async throws {
        try await super.setUp()
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: "SnapEye", withExtension: "storekit"), "the store file in the test bundle")
        session = try SKTestSession(contentsOf: url)
        session.resetToDefaultState()
        session.clearTransactions()
        session.disableDialogs = true
        session.askToBuyEnabled = false
        store = try await freshStore()
        // The session clears the last test's purchase a moment after being asked: start only from a store that really shows none.
        await waitForStore("a clean slate") { !self.store.grant.isPaid && self.store.held.isEmpty }
    }

    override func tearDown() async throws {
        session?.clearTransactions()
        session = nil; store = nil
        try await super.tearDown()
    }

    /// A store as the app starts it (no fixed test plan, no shared-plan source), with its own defaults so runs never leak.
    private func freshStore() async throws -> StudioPlanStore {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "studio-purchase-" + UUID().uuidString))
        let s = StudioPlanStore(defaults: defaults, arguments: [], sharing: nil)
        applied = []
        s.start { [weak self] json in self?.applied.append(json) }
        await s.loadProducts()
        return s
    }

    /// The test session applies a refund, a lapse or a clear a moment after it is asked: ask the store again until `done`, or fail after 10 s.
    private func waitForStore(_ what: String, file: StaticString = #filePath, line: UInt = #line, until done: () -> Bool) async {
        for _ in 0..<40 {
            await store.refresh()
            if done() { return }
            try? await Task.sleep(nanoseconds: 250_000_000)
        }
        XCTFail("StoreKit never showed: \(what)", file: file, line: line)
    }

    private func option(_ id: String) throws -> StudioPlanOption { try XCTUnwrap(store.options.first { $0.id == id }, "\(id) is sold") }

    func testTheStoreSellsAllSevenProducts() {
        XCTAssertEqual(Set(store.options.map(\.id)), Set(StudioProducts.all))
        XCTAssertEqual(store.options.count, 7)
        XCTAssertFalse(store.grant.isPaid, "nothing is bought yet")
        XCTAssertEqual(applied.last, "null")
    }

    func testEveryProductUnlocksStudioWhenBought() async throws {
        for id in StudioProducts.all {
            session.clearTransactions()
            store = try await freshStore()
            await waitForStore("\(id): nothing bought") { !self.store.grant.isPaid }
            XCTAssertFalse(store.grant.isPaid, "\(id): locked before the purchase")
            await store.purchase(try option(id))
            XCTAssertNil(store.notice, "\(id): no error shown")
            XCTAssertTrue(store.grant.isPaid, "\(id): unlocked by the purchase")
            XCTAssertTrue(store.held.contains(id), "\(id): held")
            XCTAssertEqual(store.grant.source, "storekit", id)
            let json = try XCTUnwrap(applied.last, "\(id): the engine was told")
            XCTAssertEqual(json, store.grant.json, id)
            XCTAssertTrue(json.contains(#""plan":"active""#) || json.contains(#""plan":"trial""#), "\(id): \(json)")
            if id == StudioProducts.lifetime { XCTAssertNil(store.grant.expiresAt, "lifetime never ends"); XCTAssertNil(store.ends) }
            else { XCTAssertNotNil(store.grant.expiresAt, "\(id) is a period"); XCTAssertNotNil(store.ends, id) }
        }
    }

    func testAPurchaseSurvivesRestartAndRestore() async throws {
        await store.purchase(try option(StudioProducts.lifetime))
        XCTAssertTrue(store.grant.isPaid)
        let again = try await freshStore()        // a new launch: the store proves it again
        await again.refresh()
        XCTAssertTrue(again.grant.isPaid, "still unlocked after a restart")
        await again.restore()
        XCTAssertTrue(again.grant.isPaid); XCTAssertNil(again.notice)
    }

    func testARefundLocksStudioAgain() async throws {
        await store.purchase(try option(StudioProducts.lifetime))
        XCTAssertTrue(store.grant.isPaid)
        let t = try XCTUnwrap(session.allTransactions().first { $0.productIdentifier == StudioProducts.lifetime }, "the lifetime transaction")
        try session.refundTransaction(identifier: UInt(t.identifier))
        await waitForStore("the refund") { !self.store.grant.isPaid }
        XCTAssertFalse(store.grant.isPaid, "a refunded purchase no longer unlocks")
        XCTAssertEqual(applied.last, "null")
    }

    func testALapsedSubscriptionLocksStudioAgain() async throws {
        await store.purchase(try option(StudioProducts.monthly))
        XCTAssertTrue(store.grant.isPaid)
        try session.expireSubscription(productIdentifier: StudioProducts.monthly)
        await waitForStore("the lapse") { !self.store.held.contains(StudioProducts.monthly) }
        // The engine adds its own 7-day grace to the end date; the store's side is that the period ended and is not held.
        XCTAssertFalse(store.held.contains(StudioProducts.monthly), "an expired subscription is not held")
    }

    func testAFailedPurchaseChangesNothing() async throws {
        session.interruptedPurchasesEnabled = false
        try await session.setSimulatedError(.generic(.unknown), forAPI: .purchase)
        await store.purchase(try option(StudioProducts.yearly))
        XCTAssertFalse(store.grant.isPaid, "a failed purchase unlocks nothing")
        XCTAssertNotNil(store.notice, "and says so")
    }
}
