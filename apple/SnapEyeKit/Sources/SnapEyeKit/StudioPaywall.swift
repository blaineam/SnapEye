import SwiftUI

/// The sentence every paywall and plan row carries (App Store guideline 2.3.2): what is paid, that paying is optional, and what it
/// funds. The nine translations come from the shared `Licensing/i18n/optional-support.json`, with the app's name filled in.
enum StudioSupportNote {
    static let text = tr("Paid features are completely optional. Paying funds new features and the fixes each new device or operating system update requires. SnapEye is made and kept up by one person, in spare time, alongside more than twenty-four other apps, and it does not earn enough to live on. If you find it useful, your support is appreciated.")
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

/// "Free preview" in the top bar while something is locked: a quiet mark with a lock. Its help says what is locked; pressing it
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
            productIDs: StudioProducts.standalone,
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

/// The paywall (`request` set: a press was refused) and the plan sheet (`request` nil): the sentence, what the plan costs (the
/// store's own prices), the optional-support line, Subscribe or Renew, Restore purchases, and a way back to everything free.
struct StudioPaywall<Store: StudioPlanProviding>: View {
    @ObservedObject var store: Store
    let request: StudioPaywallRequest?
    @Environment(\.dismiss) private var dismiss
    @State private var chosen: String?

    private var paid: Bool { store.grant.isPaid }
    private var renew: Bool { request?.plan == "expired" }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: StudioTheme.s2) {
                    Text("SnapEye Studio").font(.title2.weight(.bold)).foregroundStyle(StudioTheme.text)
                    if paid { planRow } else {
                        Text(tr("Recording and going live need SnapEye Studio. You can try everything else.")).accessibilityIdentifier("studio-paywall-sentence")
                        Text(StudioSupportNote.paidThings).studioHelper()
                        optionsList
                    }
                    if let notice = store.notice { Text(notice).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
                    HStack {
                        Button(tr("Restore purchases")) { Task { await store.restore() } }.buttonStyle(StudioButtonStyle(.quiet)).disabled(store.busy).accessibilityIdentifier("studio-restore")
                        Spacer()
                        if paid { Button(tr("Manage subscription")) { store.manage() }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-manage") }
                    }
                    Text(StudioSupportNote.text + " " + StudioSupportNote.free).studioHelper()
                        .accessibilityIdentifier("studio-support-note")
                }
                .padding(StudioTheme.s3)
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: StudioTheme.s1) {
                    if !paid, let option = options.first(where: { $0.id == (chosen ?? StudioProducts.yearly) }) ?? options.first {
                        Button(tr(renew ? "Renew" : "Subscribe") + " · " + option.price) { Task { await store.purchase(option) } }
                            .buttonStyle(StudioButtonStyle(.primary, height: StudioTheme.barButtonHeight, wide: true)).disabled(store.busy).accessibilityIdentifier("studio-subscribe")
                    }
                    Button(tr("Keep trying everything else")) { dismiss() }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-paywall-close")
                }.padding(StudioTheme.s2).background(.bar)
            }
        }
        #if os(macOS)
        .frame(minWidth: 440, minHeight: 520)
        #endif
        .task { await store.loadProducts() }
        .onAppear { StudioPlanOffer.center.plansOpened() }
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
    private var planRow: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(store.grant.plan == "trial" ? tr("Free trial") : tr("SnapEye Studio is on")).font(StudioTheme.bodyStrong)
            if let end = store.ends {
                Text(trf("Renews or ends %@", end.formatted(date: .abbreviated, time: .omitted))).studioHelper()
            } else { Text(tr("Never ends")).studioHelper() }
        }.accessibilityIdentifier("studio-plan-row")
    }
}
