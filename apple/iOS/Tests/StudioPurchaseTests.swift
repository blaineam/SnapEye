import XCTest
import StoreKit
import StoreKitTest
import SwiftUI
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

    /// The plans screen is up when the purchase happens (restored, approved or made from its own button): it stays, and the
    /// member's card has what it needs. Opened by a refused press, it closes and goes back to what was refused.
    func testThePlansScreenSurvivesAPurchase() async throws {
        for id in [StudioProducts.yearly, "com.blainemiller.snapeye.suite.suite.yearly"] {
            session.clearTransactions()
            store = try await freshStore()
            await waitForStore("nothing bought") { !self.store.grant.isPaid }
            let screen = Screen(store: store, request: nil)
            try await screen.up()
            XCTAssertNil(StudioMemberWords(grant: store.grant, held: store.held, options: store.options, ends: store.ends, sellsMore: true))
            await store.purchase(try option(id))
            try await Task.sleep(for: .seconds(2))
            XCTAssertTrue(screen.isUp, "\(id): the screen is still there")
            let words = try XCTUnwrap(StudioMemberWords(grant: store.grant, held: store.held, options: store.options, ends: store.ends, sellsMore: true))
            let name = try XCTUnwrap(store.options.first { $0.id == id }?.storeName, "\(id): the App Store's name")
            XCTAssertFalse(name.isEmpty)
            XCTAssertEqual(words.sources, [id == StudioProducts.yearly ? name : tr("Included with Miller Suite")])
            XCTAssertTrue(words.showsManage)
            screen.down()
        }
    }

    func testARefusedPressClosesThePlansScreenAfterThePurchase() async throws {
        let request = try XCTUnwrap(StudioPaywallRequest(refusal: #"{"ok":false,"code":"paid_feature","feature":"live","plan":"free","error":"x"}"#))
        let screen = Screen(store: store, request: request)
        try await screen.up()
        await store.purchase(try option(StudioProducts.lifetime))
        for _ in 0..<40 where screen.isUp { try await Task.sleep(for: .milliseconds(250)) }
        XCTAssertFalse(screen.isUp, "back to what was refused")
        screen.down()
    }

    func testAFailedPurchaseChangesNothing() async throws {
        session.interruptedPurchasesEnabled = false
        try await session.setSimulatedError(.generic(.unknown), forAPI: .purchase)
        await store.purchase(try option(StudioProducts.yearly))
        XCTAssertFalse(store.grant.isPaid, "a failed purchase unlocks nothing")
        XCTAssertNotNil(store.notice, "and says so")
    }
}

/// The paywall presented as a sheet in a window of the hosting app, the way the Studio presents it.
@MainActor
private final class Screen {
    private let window: UIWindow
    private let host: UIViewController

    init(store: StudioPlanStore, request: StudioPaywallRequest?) {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first!
        window = UIWindow(windowScene: scene)
        host = UIHostingController(rootView: Host(store: store, request: request))
        window.rootViewController = host
        window.isHidden = false
    }

    var isUp: Bool { host.presentedViewController.map { !$0.isBeingDismissed } ?? false }

    func up() async throws {
        for _ in 0..<40 where !isUp { try await Task.sleep(for: .milliseconds(250)) }
        XCTAssertTrue(isUp, "the plans screen opens")
        try await Task.sleep(for: .seconds(1))
    }

    func down() { host.dismiss(animated: false); window.isHidden = true; window.rootViewController = nil }

    private struct Host: View {
        let store: StudioPlanStore
        let request: StudioPaywallRequest?
        @State private var shown = true
        var body: some View { Color.clear.sheet(isPresented: $shown) { StudioPaywall(store: store, request: request) } }
    }
}
