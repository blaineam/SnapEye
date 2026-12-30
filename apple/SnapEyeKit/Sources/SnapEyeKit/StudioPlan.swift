import Foundation

/// What the App Store proved about the paid Studio plan (design/studio-paid.md, section 2). The engine takes exactly this
/// shape through `snapeye_studio_set_entitlement`; nothing here talks to StoreKit, so the mapping is testable on its own.
public struct StudioGrant: Equatable, Sendable, Codable {
    /// `active`, `trial` or `free`.
    public var plan: String
    /// Unix seconds the paid period ends; nil for a period that never ends (the lifetime purchase). The engine adds the
    /// 7-day grace itself, so nothing is added here.
    public var expiresAt: Int?
    public var source: String

    public init(plan: String, expiresAt: Int? = nil, source: String = "storekit") { self.plan = plan; self.expiresAt = expiresAt; self.source = source }
    public static let free = StudioGrant(plan: "free", expiresAt: nil, source: "storekit")
    public var isPaid: Bool { plan == "active" || plan == "trial" }

    /// The JSON the engine reads: `{"plan":"active","expires_at":1767225600,"source":"storekit"}` (`expires_at` is null for lifetime).
    public var json: String {
        let end = expiresAt.map(String.init) ?? "null"
        return #"{"plan":"\#(plan)","expires_at":\#(end),"source":"\#(source)"}"#
    }
}

/// One verified transaction in the shape the mapping needs.
public struct StudioEntitlementRecord: Equatable, Sendable {
    public var productID: String
    public var expirationDate: Date?
    public var isFreeTrial: Bool
    public var revoked: Bool
    public init(productID: String, expirationDate: Date? = nil, isFreeTrial: Bool = false, revoked: Bool = false) {
        self.productID = productID; self.expirationDate = expirationDate; self.isFreeTrial = isFreeTrial; self.revoked = revoked
    }
}

/// The App Store products that carry Studio.
public enum StudioProducts {
    public static let monthly = "com.blainemiller.snapeye.studio.monthly"
    public static let yearly = "com.blainemiller.snapeye.studio.yearly"
    public static let lifetime = "com.blainemiller.snapeye.studio.lifetime"
    /// SnapEye's own purchases, in the order the paywall shows them.
    public static let standalone = [monthly, yearly, lifetime]
    /// Miller Suite and Miller Ultimate subscriptions include Studio; the paywall sells them after SnapEye's own.
    public static let suite = ["suite", "ultimate"].flatMap { tier in ["monthly", "yearly"].map { "com.blainemiller.snapeye.suite.\(tier).\($0)" } }
    /// Everything the App Store paywall sells, and everything that carries Studio.
    public static let all = standalone + suite
    /// What to offer first to someone who pressed a locked `feature`. Recording, going live and every other paid output are all part of
    /// Studio, so today each leads to the same yearly plan.
    static func behind(_ feature: String) -> String { yearly }
    public static func carriesStudio(_ id: String) -> Bool { all.contains(id) }
}

public enum StudioGrantMapper {
    /// The best grant the verified transactions prove at `now`. A lifetime purchase never lapses and beats everything; otherwise the
    /// period that ends last wins (a paid period over a trial that ends the same second). Revoked (refunded) transactions and
    /// products that do not carry Studio count for nothing. The end date is passed through untouched: a renewal that is being
    /// retried keeps its StoreKit entitlement past `expirationDate`, and the engine's own 7-day grace covers that.
    public static func grant(from records: [StudioEntitlementRecord], now: Date = Date()) -> StudioGrant {
        let live = records.filter { StudioProducts.carriesStudio($0.productID) && !$0.revoked }
        if live.contains(where: { $0.productID == StudioProducts.lifetime }) { return StudioGrant(plan: "active", expiresAt: nil) }
        let timed = live.compactMap { r in r.expirationDate.map { (r, $0) } }
        guard let best = timed.max(by: { a, b in
            if a.1 != b.1 { return a.1 < b.1 }
            return a.0.isFreeTrial && !b.0.isFreeTrial      // on a tie the paid one is the better
        }) else { return .free }
        return StudioGrant(plan: best.0.isFreeTrial ? "trial" : "active", expiresAt: Int(best.1.timeIntervalSince1970))
    }
}
