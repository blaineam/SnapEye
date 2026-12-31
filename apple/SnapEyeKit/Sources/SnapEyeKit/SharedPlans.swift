import Foundation
import MillerSuite
import os

/// Miller Suite and Ultimate plans shared between the apps that include each other: one bought in another app opens Studio here, and one
/// bought here opens the others. Apple's signed record of the purchase is passed on in a keychain group the apps share and in the
/// person's own private iCloud database, never through a server of ours, and its signature is checked again on every read.
/// Only the App Store builds use it (`StudioPlanStore`).
protocol StudioPlanSharing: Sendable {
    /// The best shared plan this device already knows of. Reads the keychain only, so it is quick and works offline.
    func known() async -> SuiteEntitlement?
    /// Passes on what was bought in SnapEye, and reads iCloud too. Can take as long as the network does.
    func sync() async -> SuiteEntitlement?
}

enum SharedPlans {
    static let bundleID = "com.blainemiller.snapeye"
    /// The apps whose purchases count: the ones the bundles include, which are also the ones with an icon in
    /// `apple/Paywall/Bundle icons.xcassets` (a test compares the two). A record from any other app is refused.
    static let sellers: Set<String> = [
        "com.blaineam.Ari",
        "com.blaineam.Embr",
        "com.blaineam.Mi-Speaks",
        "com.blaineam.kith",
        "com.blaineam.revela",
        "com.blainemiller.Blip",
        "com.blainemiller.Deepsi",
        "com.blainemiller.Kern",
        "com.blainemiller.Luma",
        "com.blainemiller.Monkr",
        "com.blainemiller.OwlPano",
        "com.blainemiller.ReSpace",
        "com.blainemiller.Sami",
        "com.blainemiller.SightQuick",
        "com.blainemiller.Tilebreak",
        "com.blainemiller.Tom",
        "com.blainemiller.parlor",
        "com.blainemiller.pinline",
        "com.blainemiller.ridgeshot",
        "com.blainemiller.snapeye",
        "com.blainemiller.zap",
        "com.cenode.TechyOwlFlyer",
        "com.cenode.Tri-Add",
        "com.wemiller.afterglow",
        "com.wemiller.blade",
        "com.wemiller.keystone",
    ]

    static func access(verifier: SuiteVerifier, stores: [any SuiteEntitlementStore], own: (any SuiteOwnSource)?) -> SuiteAccess {
        SuiteAccess(verifier: verifier, stores: stores, own: own, catalog: SuiteCatalog(families: [bundleID: .utility]), family: .utility)
    }

    /// Apple Root CA - G3, which every App Store signature leads back to (public; from apple.com/certificateauthority).
    static func rootCertificate() -> Data? {
        Bundle.module.url(forResource: "AppleRootCA-G3", withExtension: "cer").flatMap { try? Data(contentsOf: $0) }
    }
}

/// The real thing: the shared places come from the MillerSuite package, so every app looks in the same ones.
actor AppPlanSharing: StudioPlanSharing {
    struct Places: Sendable { var near: SuiteAccess; var everywhere: SuiteAccess }

    static let live = AppPlanSharing {
        guard let root = SharedPlans.rootCertificate() else { return nil }
        #if DEBUG
        for problem in SuiteSharing.configurationProblems() {
            Logger(subsystem: SharedPlans.bundleID, category: "suite").info("\(problem, privacy: .public)")
        }
        #endif
        let verifier = SuiteVerifier.forThisBuild(trust: AppleChainTrust(rootCertificateDER: root), allowedBundleIDs: SharedPlans.sellers)
        return Places(near: SharedPlans.access(verifier: verifier, stores: SuiteSharing.stores(cloud: false), own: nil),
                      everywhere: SharedPlans.access(verifier: verifier, stores: SuiteSharing.stores(),
                                                     own: StoreKitSuiteSource(bundleID: SharedPlans.bundleID)))
    }

    private let make: @Sendable () -> Places?
    /// Made on first use, away from the main thread: looking up the shared places asks the keychain.
    private lazy var places: Places? = make()

    init(make: @escaping @Sendable () -> Places?) { self.make = make }

    func known() async -> SuiteEntitlement? {
        guard let near = places?.near else { return nil }
        return await near.refresh()
    }

    func sync() async -> SuiteEntitlement? {
        guard let everywhere = places?.everywhere else { return nil }
        return await everywhere.refresh()
    }
}

extension StudioGrantMapper {
    /// The engine keeps a plan going this long after its end date.
    private static let engineGrace: TimeInterval = 7 * 86_400

    /// The better of SnapEye's own purchases and a plan shared by another app. What was bought here wins a tie, because the App Store
    /// itself answers for it. A shared plan that covers only games counts for nothing.
    static func grant(from records: [StudioEntitlementRecord], shared: SuiteEntitlement?, now: Date = Date()) -> StudioGrant {
        let own = grant(from: records, now: now)
        guard let shared, shared.covers(family: .utility, at: now) else { return own }
        if own.isPaid {
            guard let end = own.expiresAt else { return own }
            if !shared.isLifetime, Int(shared.expiresAt.timeIntervalSince1970) <= end { return own }
        }
        guard !shared.isLifetime else { return StudioGrant(plan: "active", expiresAt: nil, source: "suite") }
        // A renewal reaches the shared record only when the app that sold the plan next runs, so the package honours a renewing plan for
        // longer than the engine does. The end is moved so that both stop on the same day.
        let end = max(shared.expiresAt, shared.accessEndsAt.addingTimeInterval(-engineGrace))
        return StudioGrant(plan: "active", expiresAt: Int(end.timeIntervalSince1970), source: "suite")
    }
}
