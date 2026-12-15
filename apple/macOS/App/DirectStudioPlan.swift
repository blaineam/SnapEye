import AppKit
import SnapEyeKit

/// The paid Studio plan of the download Mac build. The licensing service's signed licence is verified offline by the Rust
/// `snapeye-licence` crate (reached through `snapeye_licence_*`); this class turns its answers into what the shared paywall shows
/// and hands every grant to the engine through `start(apply:)`. Prices and the free-trial offer come from the service, never from
/// the app. The App Store build uses `StudioPlanStore` (StoreKit) instead and never touches this.
@MainActor
final class DirectStudioPlan: StudioPlanProviding {
    @Published private(set) var grant: StudioGrant = .free
    @Published private(set) var options: [StudioPlanOption] = []
    @Published private(set) var busy = false
    @Published private(set) var notice: String?
    var ends: Date? { grant.expiresAt.map { Date(timeIntervalSince1970: TimeInterval($0)) } }

    private var apply: (String) -> Void = { _ in }
    private var licence: OpaquePointer?
    private var polling: Task<Void, Never>?
    /// UI tests and store pictures fix the plan like the store build does: `-SNAPEYE_STUDIO_PLAN free|active|trial`.
    private let fixed: StudioGrant?
    private let storePath: String?
    /// The Mac's app id at the licensing service.
    static let appID = "snapeye-mac"

    init(arguments: [String] = ProcessInfo.processInfo.arguments, supportDirectory: URL? = nil) {
        let testing = arguments.contains("-SNAPEYE_UITEST") || arguments.contains("--fake-capture") || arguments.contains("--store-art")
        if testing {
            let asked = arguments.firstIndex(of: "-SNAPEYE_STUDIO_PLAN").flatMap { arguments.indices.contains($0 + 1) ? arguments[$0 + 1] : nil } ?? "active"
            let paid = asked != "free"
            fixed = StudioGrant(plan: asked == "trial" ? "trial" : paid ? "active" : "free", expiresAt: paid ? Int(Date().timeIntervalSince1970) + 86_400 * 30 : nil, source: "test")
        } else { fixed = nil }
        let dir = supportDirectory ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye", isDirectory: true)
        if let dir { try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true) }
        storePath = dir?.appendingPathComponent("studio-plan.json").path
    }
    deinit { polling?.cancel() }   // the licence handle lives as long as the app; the process end frees it

    /// The licence layer calls this on its own threads: decode the grant for the paywall on the main actor.
    private static let callback: @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<CChar>?) -> Void = { user, json in
        guard let user, let json else { return }
        let me = Unmanaged<DirectStudioPlan>.fromOpaque(user).takeUnretainedValue()
        let text = String(cString: json)
        Task { @MainActor in me.received(text) }
    }

    /// Call once at launch. `apply` gets the proven grant now (the stored licence, or "null" for none) and on every change.
    func start(apply: @escaping (String) -> Void) {
        self.apply = apply
        if let fixed { grant = fixed; apply(fixed.isPaid ? fixed.json : "null"); return }
        licence = snapeye_licence_new(Self.appID, storePath, Self.callback, Unmanaged.passUnretained(self).toOpaque())
        guard let licence else { apply("null"); return }     // the gate is on even when the licence layer cannot start
        snapeye_licence_start(licence)
        Task { await loadProducts() }
    }

    private struct Wire: Decodable { var plan: String; var expires_at: Int?; var source: String? }
    private func received(_ text: String) {
        if let data = text.data(using: .utf8), let w = try? JSONDecoder().decode(Wire.self, from: data), w.plan == "active" || w.plan == "trial" {
            grant = StudioGrant(plan: w.plan, expiresAt: w.expires_at, source: w.source ?? "licence")
        } else { grant = .free }
        apply(grant.isPaid ? text : "null")
    }

    // MARK: the paywall

    private struct Reply: Decodable {
        struct Plan: Decodable { var id: String; var period: String; var price: String?; var trial_days: Int? }
        var plans: [Plan]?; var url: String?; var outcome: String?; var error: String?
    }
    /// Runs a blocking licence call off the main thread and decodes its JSON reply.
    private func call(_ body: @escaping @Sendable (OpaquePointer) -> UnsafeMutablePointer<CChar>?) async -> Reply? {
        guard let licence else { return nil }
        nonisolated(unsafe) let handle = licence
        return await Task.detached { () -> Reply? in
            guard let raw = body(handle) else { return nil }
            defer { snapeye_studio_string_free(raw) }
            return try? JSONDecoder().decode(Reply.self, from: Data(String(cString: raw).utf8))
        }.value
    }

    func loadProducts() async {
        guard fixed == nil, let r = await call({ snapeye_licence_plans($0) }), let plans = r.plans else { return }
        options = plans.compactMap { p in
            guard let price = p.price else { return nil }       // no price from the service, nothing to sell
            let title = p.period == "month" ? tr("Monthly") : p.period == "year" ? tr("Yearly") : tr("Lifetime")
            return StudioPlanOption(id: p.id, title: title, price: price, trial: (p.trial_days ?? 0) > 0)
        }
    }

    /// Opens Stripe Checkout in the browser, then claims the licence when the payment lands.
    func purchase(_ option: StudioPlanOption) async {
        busy = true; notice = nil; defer { busy = false }
        let id = option.id
        guard let r = await call({ id.withCString { p in snapeye_licence_checkout($0, p) } }) else { notice = tr("Could not reach the licensing service. Check your connection and try again."); return }
        guard let s = r.url, let url = URL(string: s), url.scheme == "https" else { notice = say("offline"); return }
        NSWorkspace.shared.open(url)
        notice = say("checkout")
        watchForPayment()
    }

    private func watchForPayment() {
        polling?.cancel()
        polling = Task { [weak self] in
            for _ in 0..<300 {                                  // about 20 minutes, then the next launch and refresh pick it up
                try? await Task.sleep(nanoseconds: 4_000_000_000)
                if Task.isCancelled { return }
                guard let self else { return }
                let r = await self.call { snapeye_licence_claim_pending($0) }
                switch r?.outcome {
                case "active": self.notice = self.say("active"); return
                case "pending", "offline", nil: continue
                default: return
                }
            }
        }
    }

    /// Restore: a licence key on the clipboard, else a re-check of what is stored or waiting. (The shared paywall has no text field.)
    func restore() async {
        busy = true; notice = nil; defer { busy = false }
        let copied = NSPasteboard.general.string(forType: .string)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        // Only a key or a code-shaped string is ever sent; whatever else is on the clipboard stays on this Mac.
        let input = copied.hasPrefix("SNP1.") || copied.hasPrefix("cs_") || looksLikeCode(copied) ? copied : ""
        let r = await call { h in input.withCString { snapeye_licence_restore(h, $0) } }
        notice = say(r?.outcome ?? "offline")
    }
    private func looksLikeCode(_ s: String) -> Bool { (6...40).contains(s.count) && s.contains("-") && s.allSatisfy { $0.isLetter || $0.isNumber || $0 == "-" } }

    /// Where a plan is changed or cancelled (a page on the site; the billing portal is not reachable from the app).
    func manage() {
        guard let raw = snapeye_licence_manage_url() else { return }
        defer { snapeye_studio_string_free(raw) }
        if let url = URL(string: String(cString: raw)), url.scheme == "https" { NSWorkspace.shared.open(url) }
    }

    private func say(_ code: String) -> String {
        switch code {
        case "checkout": tr("Finish the purchase in your browser. Studio unlocks here when it is done.")
        case "active": tr("Your plan is active.")
        case "pending": tr("The payment is still going through. Try again in a moment.")
        case "nothing": tr("Nothing to restore yet. Copy your licence key, then choose Restore purchases.")
        case "invalid": tr("That key or code was not accepted.")
        default: tr("Could not reach the licensing service. Check your connection and try again.")
        }
    }
}
