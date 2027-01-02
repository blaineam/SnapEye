import Combine
import SwiftUI
import StoreKit
import MillerSuite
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
    /// The free trial in days this person would really get, nil for none.
    public var trialDays: Int?
    /// The price as a number, only to work out "Save N%"; nil where the source gives text alone.
    public var amount: Decimal?
    /// What the App Store calls the purchase; nil where the source has no name of its own.
    public var storeName: String?
    public init(id: String, title: String, price: String, trial: Bool, trialDays: Int? = nil, amount: Decimal? = nil, storeName: String? = nil) {
        self.id = id; self.title = title; self.price = price; self.trial = trial; self.trialDays = trialDays; self.amount = amount; self.storeName = storeName
    }
}

/// What the paywall needs from a plan source. The App Store build uses `StudioPlanStore`; a build that proves its plan another way
/// (the licence, for the download Mac build) conforms and is injected with `\.studioPlan`, so the paywall is shared.
@MainActor
public protocol StudioPlanProviding: ObservableObject {
    var grant: StudioGrant { get }
    var options: [StudioPlanOption] { get }
    var busy: Bool { get }
    var notice: String? { get }
    /// The products proved to be held, for the member's card; empty where the source knows only that a plan is held.
    var held: Set<String> { get }
    /// The end of the paid period, nil for none or a lifetime purchase.
    var ends: Date? { get }
    /// Called once at launch: `apply` gets the grant JSON for `snapeye_studio_set_entitlement` at once ("null" for none) and on every change.
    func start(apply: @escaping (String) -> Void)
    func loadProducts() async
    func purchase(_ option: StudioPlanOption) async
    func restore() async
    func manage()
    /// The App Store's purchases for the picture paywall. nil keeps the plain list: the licence's plans are paid for and cancelled
    /// on the web, and the picture paywall's renewal terms and offer codes speak of the App Store.
    var showcase: StudioShowcaseStore? { get }
}
public extension StudioPlanProviding {
    var showcase: StudioShowcaseStore? { nil }
    var held: Set<String> { [] }
}

/// The paid Studio plan on Apple's stores: reads `Transaction.currentEntitlements`, listens to `Transaction.updates`, sells the
/// seven products (`StudioProducts.all`) and hands every grant to the engine (`apply`). A Miller Suite or Ultimate plan is shared with
/// the other apps it includes, both ways (`StudioPlanSharing`). Opening Studio never needs the network or an account:
/// the last proven grant is applied at launch, then StoreKit's own answer replaces it.
@MainActor
public final class StudioPlanStore: StudioPlanProviding {
    @Published public internal(set) var grant: StudioGrant
    @Published public internal(set) var options: [StudioPlanOption] = []
    @Published public private(set) var busy = false
    @Published public private(set) var notice: String?
    /// The products proved to be held now, with the one behind a plan bought in another app. Empty until the store was asked, or for a
    /// plan known only from the last run.
    @Published public internal(set) var held: Set<String> = []
    public private(set) lazy var showcase: StudioShowcaseStore? = StudioShowcaseStore(plan: self)
    /// The end of the paid period, for the plan row; nil for none or for a lifetime purchase.
    public var ends: Date? {
        if grant.source == "suite", let plan = sharedPlan {
            return plan.isLifetime ? nil : plan.expiresAt > Date() ? plan.expiresAt : plan.accessEndsAt
        }
        return grant.expiresAt.map { Date(timeIntervalSince1970: TimeInterval($0)) }
    }

    var apply: (String) -> Void = { _ in }
    /// What the App Store said was bought in SnapEye when it was last asked.
    var own: (records: [StudioEntitlementRecord], held: Set<String>) = ([], [])
    /// The shared plan that covers SnapEye, from this app or another; nil for none.
    private var sharedPlan: SuiteEntitlement?
    private let sharing: (any StudioPlanSharing)?
    private(set) var syncing: Task<Void, Never>?
    private var syncAgain = false
    private var returning: AnyCancellable?
    private var products: [String: Product] = [:]
    private var updates: Task<Void, Never>?
    private let defaults: UserDefaults
    nonisolated private static let savedKey = "studio.plan.lastGrant"
    /// UI tests and store pictures fix the plan instead of asking the store: `-SNAPEYE_STUDIO_PLAN free|active|trial`, in Debug builds only.
    private let fixed: StudioGrant?
    /// `-SNAPEYE_STORE_PRODUCTS`: keep the fixed plan but still ask the store for the real products (review pictures show the store's prices).
    private let askStore: Bool

    public convenience init(defaults: UserDefaults = .standard, arguments: [String] = ProcessInfo.processInfo.arguments) {
        self.init(defaults: defaults, arguments: arguments, sharing: AppPlanSharing.live)
    }

    init(defaults: UserDefaults, arguments: [String], sharing: (any StudioPlanSharing)?) {
        self.defaults = defaults
        self.sharing = sharing
        self.askStore = arguments.contains("-SNAPEYE_STORE_PRODUCTS")
        let fixed = Self.fixedGrant(arguments: arguments)
        self.fixed = fixed
        if let data = defaults.data(forKey: Self.savedKey), let saved = try? JSONDecoder().decode(StudioGrant.self, from: data) { grant = saved } else { grant = .free }
        #if DEBUG
        // With a fixed paid plan, a UI test or picture also says which purchase gives it: `-SNAPEYE_STUDIO_HELD <product id>`.
        if fixed?.isPaid == true, let i = arguments.firstIndex(of: "-SNAPEYE_STUDIO_HELD"), arguments.indices.contains(i + 1) { held = [arguments[i + 1]] }
        #endif
    }
    deinit { updates?.cancel() }

    /// The plan a UI test or store picture fixes with `-SNAPEYE_STUDIO_PLAN free|active|trial`; nil in a real run. Debug builds
    /// only: a build that ships knows only the store or the licence, and `scripts/ci/no-test-plan.sh` checks that in the program.
    nonisolated public static func fixedGrant(arguments: [String]) -> StudioGrant? {
        #if DEBUG
        let testing = arguments.contains("-SNAPEYE_UITEST") || arguments.contains("--fake-capture") || arguments.contains("--store-art")
        guard testing else { return nil }
        let asked = arguments.firstIndex(of: "-SNAPEYE_STUDIO_PLAN").flatMap { arguments.indices.contains($0 + 1) ? arguments[$0 + 1] : nil } ?? "active"
        let paid = asked != "free"
        return StudioGrant(plan: asked == "trial" ? "trial" : paid ? "active" : "free", expiresAt: paid ? Int(Date().timeIntervalSince1970) + 86_400 * 30 : nil, source: "test")
        #else
        return nil
        #endif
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
        // A plan may have been bought in another app meanwhile.
        #if os(iOS)
        let back = UIApplication.willEnterForegroundNotification
        #else
        let back = NSApplication.didBecomeActiveNotification
        #endif
        returning = NotificationCenter.default.publisher(for: back).sink { [weak self] _ in
            Task { @MainActor [weak self] in await self?.refresh() }
        }
        Task { await refresh(); await loadProducts() }
    }

    /// Reads what the store proves right now, and the shared plan this device knows of, and tells the engine. Passing a purchase on to the
    /// other apps and asking iCloud go on afterwards, because they wait for the network.
    public func refresh() async {
        guard fixed == nil else { return }
        var records: [StudioEntitlementRecord] = [], now: Set<String> = []
        for await result in StoreKit.Transaction.currentEntitlements {
            guard case .verified(let t) = result, StudioProducts.carriesStudio(t.productID) else { continue }
            records.append(Self.record(t))
            if t.revocationDate == nil { now.insert(t.productID) }
        }
        own = (records, now)
        if StudioGrantMapper.grant(from: records).isPaid { settle(shared: sharedPlan) }     // bought here: nothing to wait for
        let known = await sharing?.known()
        settle(shared: known ?? sharedPlan)     // only the full look below takes a shared plan away
        syncShared()
    }

    /// Passes on what was bought here and looks everywhere for a shared plan. One pass at a time; a call during one adds another.
    func syncShared() {
        syncAgain = true
        guard let sharing, syncing == nil else { return }
        syncing = Task { [weak self] in
            while let self, self.syncAgain {
                self.syncAgain = false
                let found = await sharing.sync()
                self.settle(shared: found)
            }
            self?.syncing = nil
        }
    }

    /// Puts SnapEye's own purchases and the shared plan together, and tells the paywall and the engine.
    func settle(shared found: SuiteEntitlement?) {
        let now = Date()
        sharedPlan = found.flatMap { $0.covers(family: .utility, at: now) ? $0 : nil }
        var all = own.held
        if let sharedPlan { all.insert(sharedPlan.productID) }
        held = all
        let next = StudioGrantMapper.grant(from: own.records, shared: sharedPlan, now: now)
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

    /// Everything the paywall sells, with the store's own prices.
    public func loadProducts() async {
        guard fixed == nil || askStore else { return }
        let unreachable = tr("The App Store can’t be reached right now. Check your connection and try again.")
        guard let found = try? await Product.products(for: StudioProducts.all), !found.isEmpty else {
            if options.isEmpty { notice = unreachable }
            return
        }
        if notice == unreachable { notice = nil }
        var out: [StudioPlanOption] = []
        products = Dictionary(uniqueKeysWithValues: found.map { ($0.id, $0) })
        for id in StudioProducts.all {
            guard let p = found.first(where: { $0.id == id }) else { continue }
            let trial = await Self.trialDays(p)
            let title = id.hasSuffix(".monthly") ? tr("Monthly") : id.hasSuffix(".yearly") ? tr("Yearly") : tr("Lifetime")
            out.append(StudioPlanOption(id: id, title: title, price: p.displayPrice, trial: trial != nil, trialDays: trial, amount: p.price, storeName: p.displayName))
        }
        options = out
    }

    /// The free trial this person would get, in days; nil when the plan has none or it was already used.
    private static func trialDays(_ p: Product) async -> Int? {
        guard let sub = p.subscription, let offer = sub.introductoryOffer, offer.paymentMode == .freeTrial, await sub.isEligibleForIntroOffer else { return nil }
        let unit = switch offer.period.unit { case .day: 1; case .week: 7; case .month: 30; case .year: 365; @unknown default: 1 }
        return offer.period.value * unit * max(1, offer.periodCount)
    }

    public func purchase(_ option: StudioPlanOption) async { _ = await buy(option.id) }

    /// Buys one of the loaded products and says how it ended.
    func buy(_ id: String) async -> SuiteShowcaseOutcome {
        guard let product = products[id] else { return .failed }
        busy = true; notice = nil; defer { busy = false }
        do {
            switch try await product.purchase() {
            case .success(let result):
                guard case .verified(let t) = result else { notice = tr("The App Store could not confirm that purchase."); return .failed }
                await t.finish(); await refresh()
                return .bought
            case .pending: notice = tr("The purchase is waiting for approval."); return .pending
            case .userCancelled: return .cancelled
            @unknown default: return .failed
            }
        } catch { notice = error.localizedDescription; return .failed }
    }

    public func restore() async {
        busy = true; notice = nil; defer { busy = false }
        do { try await AppStore.sync(); await refresh(); await syncing?.value } catch { notice = error.localizedDescription }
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
