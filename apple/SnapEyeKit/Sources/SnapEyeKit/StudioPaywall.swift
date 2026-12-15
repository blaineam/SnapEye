import SwiftUI

/// The sentence every paywall and plan row carries (App Store guideline 2.3.2): what is paid, that paying is optional, and what it
/// funds. The nine translations come from the shared `Licensing/i18n/optional-support.json`, with the app's name filled in.
enum StudioSupportNote {
    static let text = tr("Paid features are completely optional. Paying funds new features and the fixes each new device or operating system update requires. SnapEye is made and kept up by one person, in spare time, alongside more than twenty-four other apps, and it does not earn enough to live on. If you find it useful, your support is appreciated.")
    static let free = tr("The free app stays free either way.")
    static let paidThings = tr("Recording and going live are the paid parts of Studio. Capture and trying everything else are free.")
}

/// A lock beside Record and Go Live while the plan is missing. Nothing is hidden or greyed out: pressing them opens the paywall.
struct StudioLockMark: View {
    var body: some View { Image(systemName: "lock.fill").imageScale(.small).accessibilityHidden(true) }
}

/// "Free preview" in the Studio header; tapping it opens the plan sheet.
struct StudioFreePreviewMark: View {
    let open: () -> Void
    var body: some View {
        Button(action: open) { Label(tr("Free preview"), systemImage: "lock.fill").font(.caption.weight(.semibold)) }
            .buttonStyle(.bordered).controlSize(.small).accessibilityIdentifier("studio-free-preview")
    }
}

/// Presents the paywall when the engine refuses a paid press, and the plan sheet when the header mark is tapped. Only an app that
/// sells the plan injects a store; a view that shows another computer's Studio keeps the plain refusal message instead.
@MainActor private func paywall<P: StudioPlanProviding>(_ store: P, _ request: StudioPaywallRequest?) -> AnyView { AnyView(StudioPaywall(store: store, request: request)) }

struct StudioPlanPresenter: ViewModifier {
    @ObservedObject var model: StudioModel
    @Environment(\.studioPlan) private var store
    @Binding var showPlan: Bool
    func body(content: Content) -> some View {
        content
            .onChange(of: model.paywall) { _, p in if p != nil, store != nil { model.clearMessage() } }
            .sheet(item: Binding(get: { store == nil ? nil : model.paywall }, set: { model.paywall = $0 })) { request in
                if let store { paywall(store, request) }
            }
            .sheet(isPresented: $showPlan) { if let store { paywall(store, nil) } }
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
                VStack(alignment: .leading, spacing: 16) {
                    Text("SnapEye Studio").font(.title2.weight(.bold))
                    if paid { planRow } else {
                        Text(tr("Recording and going live need SnapEye Studio. You can try everything else.")).accessibilityIdentifier("studio-paywall-sentence")
                        Text(StudioSupportNote.paidThings).font(.footnote).foregroundStyle(SE.muted)
                        optionsList
                    }
                    if let notice = store.notice { Text(notice).font(.footnote).foregroundStyle(SE.rec) }
                    HStack {
                        Button(tr("Restore purchases")) { Task { await store.restore() } }.disabled(store.busy).accessibilityIdentifier("studio-restore")
                        Spacer()
                        if paid { Button(tr("Manage subscription")) { store.manage() }.accessibilityIdentifier("studio-manage") }
                    }.font(.callout)
                    Text(StudioSupportNote.text + " " + StudioSupportNote.free).font(.footnote).foregroundStyle(SE.muted)
                        .accessibilityIdentifier("studio-support-note")
                }
                .padding(20)
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 10) {
                    if !paid, let option = options.first(where: { $0.id == (chosen ?? StudioProducts.yearly) }) ?? options.first {
                        Button(tr(renew ? "Renew" : "Subscribe") + " · " + option.price) { Task { await store.purchase(option) } }
                            .buttonStyle(SEPrimaryButtonStyle()).disabled(store.busy).accessibilityIdentifier("studio-subscribe")
                    }
                    Button(tr("Keep trying everything else")) { dismiss() }.accessibilityIdentifier("studio-paywall-close")
                }.padding(16).background(.bar)
            }
            .accessibilityIdentifier("studio-paywall")
        }
        #if os(macOS)
        .frame(minWidth: 440, minHeight: 520)
        #endif
        .task { await store.loadProducts() }
        .onChange(of: store.grant) { _, g in if g.isPaid && request != nil { dismiss() } }
    }

    private var options: [StudioPlanOption] { store.options }

    private var optionsList: some View {
        VStack(spacing: 8) {
            if options.isEmpty { ProgressView().frame(maxWidth: .infinity).padding() }
            ForEach(options) { o in
                let on = (chosen ?? StudioProducts.yearly) == o.id
                Button { chosen = o.id } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(o.title).font(.headline)
                            if o.trial { Text(tr("7-day free trial")).font(.caption).foregroundStyle(SE.muted) }
                        }
                        Spacer()
                        Text(o.price).font(.headline)
                        Image(systemName: on ? "checkmark.circle.fill" : "circle").foregroundStyle(on ? AnyShapeStyle(.tint) : AnyShapeStyle(SE.muted))
                    }
                    .padding(12).background(SE.surface, in: RoundedRectangle(cornerRadius: SE.rMd, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: SE.rMd, style: .continuous).stroke(on ? Color.accentColor : SE.line))
                }.buttonStyle(.plain).accessibilityIdentifier("studio-option-" + o.id.split(separator: ".").last!)
            }
        }
    }

    /// Settings > Plan on this platform: what plan, until when.
    private var planRow: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(store.grant.plan == "trial" ? tr("Free trial") : tr("SnapEye Studio is on")).font(.headline)
            if let end = store.ends {
                Text(trf("Renews or ends %@", end.formatted(date: .abbreviated, time: .omitted))).foregroundStyle(SE.muted)
            } else { Text(tr("Never ends")).foregroundStyle(SE.muted) }
        }.accessibilityIdentifier("studio-plan-row")
    }
}
