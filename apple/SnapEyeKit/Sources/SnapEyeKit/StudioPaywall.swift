import SwiftUI
import MillerSuite

/// The sentence every paywall and plan row carries (App Store guideline 2.3.2): what is paid, that paying is optional, and what it
/// funds. The nine translations come from the shared `Licensing/i18n/optional-support.json`, with the app's name filled in.
enum StudioSupportNote {
    static let text = tr("Paid features are completely optional. Paying funds new features and the fixes each new device or operating system update requires. SnapEye is made and kept up by one person as a hobby project, not a full-time job, alongside more than twenty-four other apps. If you find it useful, your support is appreciated.")
    static let free = tr("The free app stays free either way.")
    static let paidThings = tr("Recording, going live and sending the picture to other apps or screens are the paid parts of Studio. Capture and trying everything else are free.")
}

/// A lock beside Record and Go Live (and every other paid output) while the plan is missing. Nothing is hidden or greyed out:
/// pressing them opens the paywall.
public struct StudioLockMark: View {
    public init() {}
    public var body: some View { Image(systemName: "lock.fill").imageScale(.small).accessibilityHidden(true) }
}

/// The label of a paid output an app runs itself (the Mac's virtual camera and microphone, program monitor window and displays;
/// the phone's Present to another screen): its title, and while the plan is missing the same lock as Go Live, with the same
/// help. Nothing is greyed out: turning it on opens the paywall (guideline 2.3.2: the paid control says so beside it).
public struct StudioPaidLabel: View {
    let title: String
    let locked: Bool
    public init(_ title: String, locked: Bool) { self.title = title; self.locked = locked }
    public var body: some View {
        HStack(spacing: StudioTheme.s1) { Text(tr(title)); if locked { StudioLockMark() } }
            .help(locked ? StudioView.lockedHelp : "")
            .accessibilityElement(children: .combine)
            .accessibilityHint(locked ? StudioView.lockedHelp : "")
    }
    /// The line under a group of paid outputs, always shown (paid or not) so nothing paid looks free.
    public static var note: String { tr("Part of the Studio plan.") }
}

/// "Free preview" in the top bar while something is locked, in the download Mac build (the App Store builds have `StudioPlansButton`
/// there): a quiet mark with a lock. Its help says what is locked; pressing it
/// opens the plan sheet.
struct StudioFreePreviewMark: View {
    var iconOnly = false
    let open: () -> Void
    var body: some View {
        Button(action: open) {
            if iconOnly { Image(systemName: "lock.fill") } else { Label(tr("Free preview"), systemImage: "lock.fill") }
        }
        .buttonStyle(StudioButtonStyle(.quiet, height: 32))
        .help(StudioView.lockedHelp).accessibilityLabel(tr("Free preview")).accessibilityHint(StudioView.lockedHelp)
        .accessibilityIdentifier("studio-free-preview")
    }
}

/// Presents the paywall when the engine refuses a paid press, and the plan sheet when the header mark is tapped. Only an app that
/// sells the plan injects a store; a view that shows another computer's Studio keeps the plain refusal message instead.
@MainActor private func paywall<P: StudioPlanProviding>(_ store: P, _ request: StudioPaywallRequest?) -> AnyView { AnyView(StudioPaywall(store: store, request: request)) }

/// The paywall as a sheet of its own, for a screen outside the Studio view that is refused (the phone's Present to another
/// screen): the same sheet the Studio opens.
public struct StudioPaywallSheet: View {
    let store: any StudioPlanProviding
    let request: StudioPaywallRequest?
    public init(store: any StudioPlanProviding, request: StudioPaywallRequest?) { self.store = store; self.request = request }
    public var body: some View { paywall(store, request).studioSheet() }
}

struct StudioPlanPresenter: ViewModifier {
    @ObservedObject var model: StudioModel
    @Environment(\.studioPlan) private var store
    @Binding var showPlan: Bool
    /// False while another presenter is in charge (the Studio itself always presents: its panels are never sheets).
    var active = true
    func body(content: Content) -> some View {
        content
            .onChange(of: model.paywall) { _, p in if active, p != nil, store != nil { model.clearMessage() } }
            .sheet(item: Binding(get: { store == nil || !active ? nil : model.paywall }, set: { model.paywall = $0 })) { request in
                if let store { paywall(store, request).studioSheet() }
            }
            .sheet(isPresented: Binding(get: { showPlan && active }, set: { showPlan = $0 })) { if let store { paywall(store, nil).studioSheet() } }
    }
}

/// Shows the Studio plan on its own, rarely, to someone who keeps working in the Studio and has bought nothing. The rule is the one
/// the owner's other apps use (SuiteOffer.swift, a copy). Recording and going live are the paid parts, so what counts here is a
/// Studio session of five minutes or more: five of them on three different days, three offers in all, weeks apart. It comes up as
/// the Studio is opened the next time, before anything is under way, and never later in a session.
@MainActor
enum StudioPlanOffer {
    /// Whether a plan is held; set by the view that sells it, asked again before an offer.
    static var isPaid: () -> Bool = { true }

    static let center = makeCenter()

    private static func makeCenter() -> SuiteOfferCenter {
        let center = SuiteOfferCenter(
            policy: SuiteOfferPolicy(appID: "com.blainemiller.snapeye", rules: .utility),
            productIDs: StudioProducts.all,
            ownership: { await .check(alreadyPaid: isPaid()) })
        let arguments = ProcessInfo.processInfo.arguments
        center.isEnabled = !["-SNAPEYE_UITEST", "--fake-capture", "--store-art"].contains(where: arguments.contains)
        return center
    }

    static let session: Duration = .seconds(300)
    private static let sessionKey = "studio.offer.longSession"

    /// The Studio came on screen. Counts the last session when it was a long one, then times this one until the task is cancelled.
    static func studioOpened(_ defaults: UserDefaults = .standard) async {
        if defaults.bool(forKey: sessionKey) {
            defaults.set(false, forKey: sessionKey)
            center.finishedSomething()
            center.calmMoment()
        }
        do { try await Task.sleep(for: session) } catch { return }
        defaults.set(true, forKey: sessionKey)
    }
}

/// On the Studio's root. Only an app that sells the plan injects a store, so a view of another computer's Studio never offers.
struct StudioPlanOfferHost: ViewModifier {
    @Environment(\.studioPlan) private var store

    func body(content: Content) -> some View {
        if let store {
            content
                .suiteOffer(StudioPlanOffer.center) { paywall(store, nil).studioSheet() }
                .task {
                    StudioPlanOffer.isPaid = { store.grant.isPaid }
                    await StudioPlanOffer.studioOpened()
                }
        } else {
            content
        }
    }
}

/// What the plan sheet shows for a state of the plan, kept apart from the view so the wording and the buttons can be tested:
/// the way out is "Done" when a plan is held (there is nothing left to keep trying) and "Keep trying everything else" only while
/// something is locked.
struct StudioPaywallLayout: Equatable {
    let paid: Bool
    let trial: Bool
    let renew: Bool
    init(paid: Bool, plan: String, request: StudioPaywallRequest?) {
        self.paid = paid; trial = paid && plan == "trial"; renew = !paid && request?.plan == "expired"
    }
    var heading: String { trial ? tr("Free trial") : paid ? tr("SnapEye Studio is on") : tr("SnapEye Studio") }
    var closeTitle: String { paid ? tr("Done") : tr("Keep trying everything else") }
    var closeIdentifier: String { paid ? "studio-paywall-done" : "studio-paywall-close" }
    var showsSubscribe: Bool { !paid }
    var showsManage: Bool { paid }
    /// A held plan is a short sheet that hugs its content (a half-height sheet that can be pulled up for large text); the offer
    /// is long (options, the support line) and opens full height.
    var compactSheet: Bool { paid }
}

/// The paywall (`request` set: a press was refused) and the plan sheet (`request` nil). Where the App Store sells (`store.showcase`)
/// the offer is the shared picture paywall with all seven purchases; the download Mac build shows its licence plans as a list. A held
/// plan shows what is held, Manage subscription and, while a larger plan is still for sale, the way to it.
struct StudioPaywall<Store: StudioPlanProviding>: View {
    @ObservedObject var store: Store
    let request: StudioPaywallRequest?
    @Environment(\.dismiss) private var dismiss
    @State private var chosen: String?
    /// The picture paywall is up. Decided as the sheet opens and not by the plan alone, so it does not vanish in the middle of a purchase.
    @State private var selling: Bool

    init(store: Store, request: StudioPaywallRequest?) {
        self.store = store; self.request = request
        _selling = State(initialValue: !store.grant.isPaid)
    }

    private var layout: StudioPaywallLayout { StudioPaywallLayout(paid: store.grant.isPaid, plan: store.grant.plan, request: request) }

    var body: some View {
        Group {
            if selling, let showcase = store.showcase { pictures(showcase) } else { sheet }
        }
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(StudioTheme.rLg)
        .onAppear { StudioPlanOffer.center.plansOpened() }
    }

    /// All seven purchases as pictures. Every locked feature is part of Studio, so a refused press opens on Studio's yearly plan and
    /// says why it was refused.
    private func pictures(_ showcase: StudioShowcaseStore) -> some View {
        SuiteShowcaseView(store: showcase, content: .snapeye(), style: .snapeye, focus: request.map { StudioProducts.behind($0.feature) },
                          onBought: { _ in finished() })
            .presentationDetents([.large])
            .onAppear { showcase.refused = request != nil }
            .onChange(of: store.grant.isPaid) { _, paid in if paid { finished() } }   // restored, or approved while the screen was up
    }
    /// After a purchase or a restore: back to what was refused, or to the plan that is held now.
    private func finished() { if request != nil { dismiss() } else { selling = false } }

    private var sheet: some View {
        let layout = layout
        return NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: StudioTheme.s2) {
                    if layout.paid { planCard } else {
                        Text(layout.heading).font(.title2.weight(.bold)).foregroundStyle(StudioTheme.text)
                        Text(tr("Recording and going live need SnapEye Studio. You can try everything else.")).accessibilityIdentifier("studio-paywall-sentence")
                        Text(StudioSupportNote.paidThings).studioHelper()
                        optionsList
                    }
                    if let notice = store.notice { Text(notice).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
                    HStack(spacing: StudioTheme.s1) {
                        Button(tr("Restore purchases")) { Task { await store.restore() } }.buttonStyle(StudioButtonStyle(.secondary)).disabled(store.busy).accessibilityIdentifier("studio-restore")
                        if layout.showsManage { Button(tr("Manage subscription")) { store.manage() }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-manage") }
                        Spacer(minLength: 0)
                    }
                    if layout.paid, store.showcase?.sellsMore == true {
                        Button(tr("See larger plans")) { selling = true }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-more-plans")
                        // The App Store does not end one plan for another in a different group.
                        if store.ends != nil { Text(tr("A larger plan includes Studio. After you switch, cancel the subscription you have now so you don’t pay twice.")).studioHelper() }
                    }
                    Text(StudioSupportNote.text + " " + StudioSupportNote.free).studioHelper()
                        .accessibilityIdentifier("studio-support-note")
                }
                .padding(StudioTheme.s3)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollBounceBehavior(.basedOnSize)
            .background(StudioTheme.bg)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                VStack(spacing: StudioTheme.s1) {
                    if layout.showsSubscribe, let option = options.first(where: { $0.id == (chosen ?? StudioProducts.yearly) }) ?? options.first {
                        Button(tr(layout.renew ? "Renew" : "Subscribe") + " · " + option.price) { Task { await store.purchase(option) } }
                            .buttonStyle(StudioButtonStyle(.primary, height: StudioTheme.barButtonHeight, wide: true)).disabled(store.busy).accessibilityIdentifier("studio-subscribe")
                    }
                    Button(layout.closeTitle) { dismiss() }
                        .buttonStyle(StudioButtonStyle(layout.paid ? .primary : .quiet, height: layout.paid ? StudioTheme.barButtonHeight : StudioTheme.buttonHeight, wide: true))
                        .accessibilityIdentifier(layout.closeIdentifier)
                }
                .padding(.horizontal, StudioTheme.s3).padding(.vertical, StudioTheme.s2)
                // The sheet's own surface, running under the home indicator: a system material over this dark sheet drew a
                // hard-edged grey slab that ran off the bottom.
                .background(alignment: .top) { StudioTheme.bg.overlay(alignment: .top) { StudioTheme.line.frame(height: 1) }.ignoresSafeArea(edges: .bottom) }
            }
        }
        .presentationDetents(layout.compactSheet ? [.medium, .large] : [.large])
        #if os(macOS)
        .frame(minWidth: 440, minHeight: layout.compactSheet ? 360 : 520)
        #endif
        .task { await store.loadProducts() }
        .onChange(of: store.grant) { _, g in if g.isPaid && request != nil { dismiss() } }
    }

    private var options: [StudioPlanOption] { store.options }

    private var optionsList: some View {
        VStack(spacing: StudioTheme.s1) {
            if options.isEmpty { ProgressView().frame(maxWidth: .infinity).padding() }
            ForEach(options) { o in
                let on = (chosen ?? StudioProducts.yearly) == o.id
                Button { chosen = o.id } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(o.title).font(StudioTheme.bodyStrong)
                            if o.trial { Text(tr("7-day free trial")).studioHelper() }
                        }
                        Spacer()
                        Text(o.price).font(StudioTheme.bodyStrong)
                        Image(systemName: on ? "checkmark.circle.fill" : "circle").foregroundStyle(on ? StudioTheme.accent : StudioTheme.muted)
                    }
                    .foregroundStyle(StudioTheme.text)
                    .padding(StudioTheme.s15).background(on ? StudioTheme.accentSoft : StudioTheme.surface, in: RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous).strokeBorder(on ? StudioTheme.accent : StudioTheme.line, lineWidth: 1))
                }.buttonStyle(.plain).accessibilityIdentifier("studio-option-" + o.id.split(separator: ".").last!)
            }
        }
    }

    /// Settings > Plan on this platform: what plan, until when.
    private var planCard: some View {
        let layout = layout
        return StudioCard {
            HStack(alignment: .top, spacing: StudioTheme.s15) {
                Image(systemName: "checkmark.seal.fill").font(.title2).foregroundStyle(StudioTheme.accent).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 4) {
                    Text(layout.heading).font(.title3.weight(.bold))
                    if let end = store.ends {
                        Text(trf("Renews or ends %@", end.formatted(date: .abbreviated, time: .omitted))).studioHelper()
                    } else { Text(tr("Never ends")).studioHelper() }
                }
                Spacer(minLength: 0)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("studio-plan-row")
    }
}
