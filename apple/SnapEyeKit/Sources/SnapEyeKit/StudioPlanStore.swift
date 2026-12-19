import SwiftUI
import StoreKit
#if canImport(AppKit)
import AppKit
#endif

/// One thing the paywall sells, with the App Store's own price text (never typed into the app).
public struct StudioPlanOption: Identifiable, Equatable {
    public var id: String
    public var title: String
    public var price: String
    /// The yearly plan's 7-day free trial, shown only while this person is still eligible for it.
    public var trial: Bool
    public init(id: String, title: String, price: String, trial: Bool) { self.id = id; self.title = title; self.price = price; self.trial = trial }
}

/// What the paywall needs from a plan source. The App Store build uses `StudioPlanStore`; a build that proves its plan another way
/// (the licence, for the download Mac build) conforms and is injected with `\.studioPlan`, so the paywall is shared.
@MainActor
public protocol StudioPlanProviding: ObservableObject {
    var grant: StudioGrant { get }
    var options: [StudioPlanOption] { get }
    var busy: Bool { get }
    var notice: String? { get }
    /// The end of the paid period, nil for none or a lifetime purchase.
    var ends: Date? { get }
    /// Called once at launch: `apply` gets the grant JSON for `snapeye_studio_set_entitlement` at once ("null" for none) and on every change.
    func start(apply: @escaping (String) -> Void)
    func loadProducts() async
    func purchase(_ option: StudioPlanOption) async
    func restore() async
    func manage()
}

/// The paid Studio plan on Apple's stores: reads `Transaction.currentEntitlements`, listens to `Transaction.updates`, sells the
/// standalone products and hands every grant to the engine (`apply`). Opening Studio never needs the network or an account:
/// the last proven grant is applied at launch, then StoreKit's own answer replaces it.
@MainActor
public final class StudioPlanStore: StudioPlanProviding {
    @Published public private(set) var grant: StudioGrant
    @Published public private(set) var options: [StudioPlanOption] = []
    @Published public private(set) var busy = false
    @Published public private(set) var notice: String?
    /// The end of the paid period, for the plan row; nil for none or for a lifetime purchase.
    public var ends: Date? { grant.expiresAt.map { Date(timeIntervalSince1970: TimeInterval($0)) } }

    private var apply: (String) -> Void = { _ in }
    private var products: [String: Product] = [:]
    private var updates: Task<Void, Never>?
    private let defaults: UserDefaults
    nonisolated private static let savedKey = "studio.plan.lastGrant"
    /// UI tests and store pictures fix the plan instead of asking the store: `-SNAPEYE_STUDIO_PLAN free|active|trial`.
    private let fixed: StudioGrant?
    /// `-SNAPEYE_STORE_PRODUCTS`: keep the fixed plan but still ask the store for the real products (review pictures show the store's prices).
    private let askStore: Bool

    public init(defaults: UserDefaults = .standard, arguments: [String] = ProcessInfo.processInfo.arguments) {
        self.defaults = defaults
        self.askStore = arguments.contains("-SNAPEYE_STORE_PRODUCTS")
        let fixed = Self.fixedGrant(arguments: arguments)
        self.fixed = fixed
        if let data = defaults.data(forKey: Self.savedKey), let saved = try? JSONDecoder().decode(StudioGrant.self, from: data) { grant = saved } else { grant = .free }
    }
    deinit { updates?.cancel() }

    /// The plan a UI test or store picture fixes with `-SNAPEYE_STUDIO_PLAN free|active|trial`; nil in a real run.
    nonisolated public static func fixedGrant(arguments: [String]) -> StudioGrant? {
        let testing = arguments.contains("-SNAPEYE_UITEST") || arguments.contains("--fake-capture") || arguments.contains("--store-art")
        guard testing else { return nil }
        let asked = arguments.firstIndex(of: "-SNAPEYE_STUDIO_PLAN").flatMap { arguments.indices.contains($0 + 1) ? arguments[$0 + 1] : nil } ?? "active"
        let paid = asked != "free"
        return StudioGrant(plan: asked == "trial" ? "trial" : paid ? "active" : "free", expiresAt: paid ? Int(Date().timeIntervalSince1970) + 86_400 * 30 : nil, source: "test")
    }

    /// Writes down the grant that was just proven, so a screen that must not start the store (the Mac capture window's display list)
    /// can show the lock truthfully from the last run. Both Mac builds write it; only the engine's gate decides.
    nonisolated public static func remember(_ grant: StudioGrant, defaults: UserDefaults = .standard) {
        if let data = try? JSONEncoder().encode(grant) { defaults.set(data, forKey: savedKey) }
    }

    /// Whether the paid plan was missing at the last proof, read from what is stored (no StoreKit, no licence call, no engine). A
    /// plan that was proven and has not ended (the engine's own 7-day grace included) is not locked. With no record at all (the
    /// first run, or a download build that has not opened the Studio since this was written down) nothing is known, so no lock is
    /// drawn and the plain "Part of the Studio plan." line carries the label. This only draws a mark: pressing the control still
    /// asks the engine.
    nonisolated public static func lastKnownLocked(defaults: UserDefaults = .standard, arguments: [String] = ProcessInfo.processInfo.arguments, now: Date = Date()) -> Bool {
        guard let grant = fixedGrant(arguments: arguments)
            ?? defaults.data(forKey: savedKey).flatMap({ try? JSONDecoder().decode(StudioGrant.self, from: $0) }) else { return false }
        guard grant.isPaid else { return true }
        guard let end = grant.expiresAt else { return false }
        return now.timeIntervalSince1970 >= Double(end) + 7 * 86_400
    }

    /// Call once at launch. `apply` receives the grant's JSON for `snapeye_studio_set_entitlement`, immediately (the stored grant, or
    /// "null" for none) and again on every change: purchase, restore, renewal, lapse, refund.
    public func start(apply: @escaping (String) -> Void) {
        self.apply = apply
        if let fixed { grant = fixed; apply(fixed.isPaid ? fixed.json : "null"); return }
        apply(grant.isPaid ? grant.json : "null")           // the gate is on from this moment, even for no plan
        updates = Task { [weak self] in
            for await result in StoreKit.Transaction.updates {
                if case .verified(let t) = result { await t.finish() }
                await self?.refresh()
            }
        }
        Task { await refresh(); await loadProducts() }
    }

    /// Reads what the store proves right now and tells the engine.
    public func refresh() async {
        guard fixed == nil else { return }
        var records: [StudioEntitlementRecord] = []
        for await result in StoreKit.Transaction.currentEntitlements {
            guard case .verified(let t) = result, StudioProducts.carriesStudio(t.productID) else { continue }
            records.append(Self.record(t))
        }
        let next = StudioGrantMapper.grant(from: records)
        grant = next
        if let data = try? JSONEncoder().encode(next) { defaults.set(data, forKey: Self.savedKey) }
        apply(next.isPaid ? next.json : "null")
    }

    static func record(_ t: StoreKit.Transaction) -> StudioEntitlementRecord {
        StudioEntitlementRecord(productID: t.productID, expirationDate: t.expirationDate, isFreeTrial: isFreeTrial(t), revoked: t.revocationDate != nil)
    }
    private static func isFreeTrial(_ t: StoreKit.Transaction) -> Bool {
        if #available(iOS 17.2, macOS 14.2, *) { return t.offer?.type == .introductory && t.offer?.paymentMode == .freeTrial }
        struct Raw: Decodable { var offerType: Int? }
        return (try? JSONDecoder().decode(Raw.self, from: t.jsonRepresentation))?.offerType == 1
    }

    /// The standalone products with the store's own prices.
    public func loadProducts() async {
        guard fixed == nil || askStore, let found = try? await Product.products(for: StudioProducts.standalone) else { return }
        var out: [StudioPlanOption] = []
        products = Dictionary(uniqueKeysWithValues: found.map { ($0.id, $0) })
        for id in StudioProducts.standalone {
            guard let p = found.first(where: { $0.id == id }) else { continue }
            var trial = false
            if id == StudioProducts.yearly, let sub = p.subscription, sub.introductoryOffer?.paymentMode == .freeTrial { trial = await sub.isEligibleForIntroOffer }
            let title = id == StudioProducts.monthly ? tr("Monthly") : id == StudioProducts.yearly ? tr("Yearly") : tr("Lifetime")
            out.append(StudioPlanOption(id: id, title: title, price: p.displayPrice, trial: trial))
        }
        options = out
    }

    public func purchase(_ option: StudioPlanOption) async {
        guard let product = products[option.id] else { return }
        busy = true; notice = nil; defer { busy = false }
        do {
            switch try await product.purchase() {
            case .success(let result):
                if case .verified(let t) = result { await t.finish(); await refresh() } else { notice = tr("The App Store could not confirm that purchase.") }
            case .pending: notice = tr("The purchase is waiting for approval.")
            case .userCancelled: break
            @unknown default: break
            }
        } catch { notice = error.localizedDescription }
    }

    public func restore() async {
        busy = true; notice = nil; defer { busy = false }
        do { try await AppStore.sync(); await refresh() } catch { notice = error.localizedDescription }
    }

    /// Opens the App Store's own subscription page, where a plan is changed or cancelled.
    public func manage() {
        #if os(iOS)
        if let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first {
            Task { try? await AppStore.showManageSubscriptions(in: scene) }
        }
        #else
        if let url = URL(string: "https://apps.apple.com/account/subscriptions") { NSWorkspace.shared.open(url) }
        #endif
    }
}

private struct StudioPlanKey: EnvironmentKey { static let defaultValue: (any StudioPlanProviding)? = nil }
public extension EnvironmentValues {
    /// The plan store of an app that sells Studio; nil in a view that shows another computer's Studio (that computer decides).
    var studioPlan: (any StudioPlanProviding)? {
        get { self[StudioPlanKey.self] }
        set { self[StudioPlanKey.self] = newValue }
    }
}
