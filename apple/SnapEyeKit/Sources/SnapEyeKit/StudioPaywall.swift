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

/// What the card on the picture paywall says to someone who has Studio, kept apart from the view so it can be tested.
struct StudioMemberWords: Equatable {
    let heading: String
    /// Where Studio comes from: the bundle's name, and the App Store's name of what was bought here. Empty for a plan known
    /// only from the last run.
    let sources: [String]
    /// A subscription is held, or a plan with an end date whose product is not known yet.
    let showsManage: Bool
    /// A subscription is held and a larger plan is still for sale: the App Store ends neither for the other.
    let switchNote: Bool

    /// nil while no plan is held.
    init?(grant: StudioGrant, held: Set<String>, options: [StudioPlanOption], ends: Date?, sellsMore: Bool) {
        guard grant.isPaid else { return nil }
        heading = grant.plan == "trial" ? tr("Free trial") : tr("SnapEye Studio is on")
        let tiers = Set(held.compactMap { SuiteProductID.parse($0)?.tier })
        var names: [String] = []
        if tiers.contains(.ultimate) { names.append(tr("Included with Miller Ultimate")) } else if tiers.contains(.suite) { names.append(tr("Included with Miller Suite")) }
        names += StudioProducts.standalone.filter(held.contains).compactMap { id in options.first { $0.id == id }?.storeName }
        sources = names
        showsManage = held.isEmpty ? ends != nil : held.contains { !$0.hasSuffix(".lifetime") }
        switchNote = showsManage && sellsMore
    }
}

/// The thank-you on the picture paywall, under its headline: where Studio comes from, until when, and the way to manage it.
/// The screen around it marks what is theirs and sells none of it again. Drawn in the paywall's own colors, dark in both appearances.
struct StudioMemberCard<Store: StudioPlanProviding>: View {
    @ObservedObject var store: Store

    private static var theme: SuiteTheme { SuiteShowcaseStyle.snapeye.dark }
    /// The paywall's colors are written as "#RRGGBB"; the package keeps its own reader to itself.
    private static func color(_ hex: String) -> Color {
        let value = UInt32(hex.dropFirst(), radix: 16) ?? 0
        return Color(red: Double(value >> 16 & 0xFF) / 255, green: Double(value >> 8 & 0xFF) / 255, blue: Double(value & 0xFF) / 255)
    }

    var body: some View {
        if let words = StudioMemberWords(grant: store.grant, held: store.held, options: store.options, ends: store.ends, sellsMore: store.showcase?.sellsMore == true) {
            card(words)
        }
    }

    private func card(_ words: StudioMemberWords) -> some View {
        let ink = Self.color(Self.theme.textPrimary), soft = Self.color(Self.theme.textSecondary)
        let accent = LinearGradient(colors: Self.theme.accent.map(Self.color), startPoint: .topLeading, endPoint: .bottomTrailing)
        // Nothing to manage means bought for good (or a plan with no end): no date to show.
        let until = Text(store.ends.flatMap { words.showsManage ? trf("Renews or ends %@", $0.formatted(date: .abbreviated, time: .omitted)) : nil } ?? tr("Never ends")).font(.footnote).foregroundStyle(soft)
        let manage = Button { store.manage() } label: {
            Label(tr("Manage subscription"), systemImage: "creditcard").font(.footnote.weight(.semibold)).underline().foregroundStyle(ink)
                .lineLimit(1).frame(minHeight: 28).contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityIdentifier("studio-manage")
        return VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "checkmark.seal.fill").font(.system(size: 26)).foregroundStyle(accent).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(words.heading).font(.headline).foregroundStyle(ink).accessibilityIdentifier("studio-member-heading")
                    ForEach(words.sources, id: \.self) { Text($0).font(.subheadline.weight(.semibold)).foregroundStyle(ink).accessibilityIdentifier("studio-member-source") }
                }
                Spacer(minLength: 0)
            }
            Text(tr("Thank you — every part of Studio is unlocked.")).font(.footnote).foregroundStyle(soft)
            if words.showsManage {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) { until.lineLimit(1); Spacer(minLength: 0); manage }
                    VStack(alignment: .leading, spacing: 0) { until; manage }
                }
            } else { until }
            if words.switchNote { Text(tr("A larger plan includes Studio. After you switch, cancel the subscription you have now so you don’t pay twice.")).font(.caption2).foregroundStyle(soft) }
        }
        .fixedSize(horizontal: false, vertical: true)
        .multilineTextAlignment(.leading)
        .padding(.horizontal, 12).padding(.vertical, 8)
        .frame(maxWidth: 640, alignment: .leading)
        .background(Self.color(Self.theme.surface), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Self.color(Self.theme.surfaceStroke)) }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("studio-plan-row")
    }
}

/// The paywall (`request` set: a press was refused) and the plan sheet (`request` nil). Where the App Store sells (`store.showcase`)
/// everyone gets the shared picture paywall with all seven purchases, and a member also gets a thank-you card on it. The download
/// Mac build shows its licence plans as a list, and a held licence plan as a short sheet.
struct StudioPaywall<Store: StudioPlanProviding>: View {
    @ObservedObject var store: Store
    let request: StudioPaywallRequest?
    @Environment(\.dismiss) private var dismiss
    @State private var chosen: String?

    private var layout: StudioPaywallLayout { StudioPaywallLayout(paid: store.grant.isPaid, plan: store.grant.plan, request: request) }

    var body: some View {
        Group {
            if let showcase = store.showcase { pictures(showcase) } else { sheet }
        }
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(StudioTheme.rLg)
        .onAppear { StudioPlanOffer.center.plansOpened() }
    }

    /// All seven purchases as pictures, for everyone. Every locked feature is part of Studio, so a refused press opens on Studio's
    /// yearly plan and says why it was refused. The same screen stays up through a purchase, so the member's card arrives on it.
    private func pictures(_ showcase: StudioShowcaseStore) -> some View {
        let member = store.grant.isPaid
        return SuiteShowcaseView(store: showcase, content: .snapeye(member: member), style: .snapeye, focus: request.map { StudioProducts.behind($0.feature) },
                                 onBought: { _ in finished() }, banner: member ? AnyViewBox(StudioMemberCard(store: store)) : nil,
                                 closeIdentifier: member ? "studio-paywall-done" : "SuiteShowcaseClose")
            .presentationDetents([.large])
            .onAppear { showcase.refused = request != nil }
            .onChange(of: store.grant.isPaid) { _, paid in if paid { finished() } }   // restored, or approved while the screen was up
    }
    /// After a purchase or a restore: back to what was refused. Opened on its own, the screen stays and thanks them.
    private func finished() { if request != nil { dismiss() } }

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
