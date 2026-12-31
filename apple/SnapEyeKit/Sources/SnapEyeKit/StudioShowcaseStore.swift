import Combine
import Foundation
import MillerSuite

/// SnapEye's App Store purchases as the shared picture paywall wants them. It buys nothing itself: `StudioPlanStore` keeps doing the
/// buying, verifying and unlocking for all seven products, and its answers are copied here whenever they change.
@MainActor @Observable
public final class StudioShowcaseStore: SuiteShowcaseStore {
    public private(set) var offers: [SuiteShowcaseOffer] = []
    public private(set) var busy = false
    /// The store's own message; without one, why a press was refused.
    public var message: String? { notice ?? (refused ? tr("Recording and going live need SnapEye Studio. You can try everything else.") : nil) }
    /// Set while the paywall is up because a paid press was refused.
    var refused = false
    /// Something is for sale that is not theirs yet.
    var sellsMore: Bool { offers.contains { !$0.owned } }

    private var notice: String?
    @ObservationIgnored private weak var plan: StudioPlanStore?
    @ObservationIgnored private var watch: Set<AnyCancellable> = []

    init(plan: StudioPlanStore) {
        self.plan = plan
        plan.$options.combineLatest(plan.$held, plan.$grant)
            .sink { [weak self] options, held, grant in self?.offers = Self.offers(options, held: held, paid: grant.isPaid) }.store(in: &watch)
        plan.$busy.sink { [weak self] in self?.busy = $0 }.store(in: &watch)
        plan.$notice.sink { [weak self] in self?.notice = $0 }.store(in: &watch)
    }

    public func load() async { await plan?.refresh(); await plan?.loadProducts() }
    public func buy(_ id: String) async -> SuiteShowcaseOutcome { await plan?.buy(id) ?? .failed }
    public func restore() async { await plan?.restore() }

    /// The offers in the paywall's order, SnapEye's own first, each with the App Store's price and marked when it is already theirs.
    nonisolated static func offers(_ options: [StudioPlanOption], held: Set<String>, paid: Bool) -> [SuiteShowcaseOffer] {
        let theirs = owned(held: held, paid: paid)
        return StudioProducts.all.compactMap { id in
            guard let o = options.first(where: { $0.id == id }) else { return nil }
            let term: SuiteShowcaseOffer.Term = id.hasSuffix(".monthly") ? .monthly(trialDays: o.trialDays) : id.hasSuffix(".yearly") ? .yearly(trialDays: o.trialDays) : .once
            return SuiteShowcaseOffer(id: id, name: o.title, displayPrice: o.price, price: o.amount ?? 0, term: term, owned: theirs.contains(id),
                                      bundle: SuiteProductID.parse(id)?.tier)
        }
    }

    /// What is not sold again. Any plan holds Studio, so all three Studio purchases are theirs (another period is chosen under Manage
    /// subscription). A bundle counts whichever app sold it. Miller Suite adds both Suite plans, and Ultimate covers everything. `paid` is a plan known without its product:
    /// from the last run, before the store has answered.
    nonisolated static func owned(held: Set<String>, paid: Bool) -> Set<String> {
        let tiers = Set(held.compactMap { SuiteProductID.parse($0)?.tier })
        if tiers.contains(.ultimate) { return Set(StudioProducts.all) }
        if tiers.contains(.suite) { return Set(StudioProducts.all.filter { SuiteProductID.parse($0)?.tier != .ultimate }) }
        return paid || !held.isDisjoint(with: StudioProducts.standalone) ? Set(StudioProducts.standalone) : []
    }
}
