import SwiftUI
import SnapEyeKit

@MainActor
final class RemoteModel: ObservableObject {
    @Published var pairing: RemotePairing?
    @Published var state: RemoteState?
    @Published var error: String?
    @Published var pressing: String?
    /// "Try without a computer": a pretend studio answering the same buttons, so a person (or a reviewer) with only a phone sees them work.
    @Published var sample: SampleRemote?
    /// True once the paired computer answers Studio requests: the whole mixer-and-scenes surface is offered then.
    @Published var studioAvailable = false
    private var poll: Task<Void, Never>?
    var session: URLSession = .shared

    func restore() { if pairing == nil { pairing = PairingStore.load(); if pairing != nil { startPolling() } } }

    func pair(link: String) {
        do {
            let p = try RemotePairing(link: link)
            pairing = p; PairingStore.save(p); error = nil
            startPolling()
        } catch { self.error = error.localizedDescription }
    }

    func unpair() {
        poll?.cancel(); pairing = nil; state = nil; PairingStore.clear()
    }

    func startPolling() {
        poll?.cancel()
        guard let p = pairing else { return }
        let client = RemoteClient(pairing: p, session: session)
        let studio = RemoteStudioTransport(pairing: p, session: session)
        poll = Task { [weak self] in
            self?.studioAvailable = await studio.studioIsThere()
            while !Task.isCancelled {
                do { let s = try await client.state(); self?.state = s; self?.error = nil }
                catch RemoteError.unauthorized { self?.error = RemoteError.unauthorized.localizedDescription; self?.state = nil }
                catch { self?.error = error.localizedDescription }
                try? await Task.sleep(for: .seconds(1.5))
            }
        }
    }

    func startSample() { sample = SampleRemote(); state = sample?.state; error = nil }
    func endSample() { sample = nil; state = nil }

    func press(_ id: String) async {
        if sample != nil { sample?.press(id); state = sample?.state; return }
        guard let p = pairing else { return }
        pressing = id
        defer { pressing = nil }
        do { try await RemoteClient(pairing: p, session: session).press(id); error = nil }
        catch { self.error = error.localizedDescription }
    }
    func stop() { poll?.cancel() }
}

extension RemotePairing: Identifiable { public var id: String { base.absoluteString + token } }

/// The paired computer's Studio in the shared Studio view: scene strip with on air and preview, mixer with meters, mutes, faders,
/// titles. Pictures stay on the computer; this is the control surface.
struct RemoteStudioView: View {
    @StateObject private var model: StudioModel
    let close: () -> Void
    init(pairing: RemotePairing, session: URLSession, close: @escaping () -> Void) {
        _model = StateObject(wrappedValue: StudioModel(transport: RemoteStudioTransport(pairing: pairing, session: session)))
        self.close = close
    }
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("The computer's Studio").font(.headline)
                Spacer()
                Button("Done", action: close).accessibilityIdentifier("remote-studio-done")
            }.padding(.horizontal, 16).padding(.vertical, 8)
            StudioView(model: model)
        }
        .background(SE.bg).preferredColorScheme(.dark)
        .onAppear { model.startPolling() }
        .onDisappear { model.stopPolling() }
    }
}

struct RemoteScreen: View {
    @EnvironmentObject var env: AppEnvironment
    @StateObject private var model = RemoteModel()
    @State private var link = ""
    @State private var scanning = false
    @State private var studio: RemotePairing?

    var body: some View {
        Screen("Remote") {
            if model.pairing == nil && model.sample == nil { pairCard } else { remoteCard }
            if let e = model.error {
                Text(e).font(.footnote).foregroundStyle(SE.rec).frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier("remote-error")
            }
        }
        .onAppear { model.session = env.urlSession; model.restore() }
        .onDisappear { model.stop() }
        .fullScreenCover(item: $studio) { p in RemoteStudioView(pairing: p, session: env.urlSession) { studio = nil } }
        .sheet(isPresented: $scanning) { ScanSheet(title: "Scan the remote's code") { model.pair(link: $0) } }
    }

    var pairCard: some View {
        SECard {
            Label("Pair with SnapEye on your computer", systemImage: "link").font(.headline)
            Text("Open SnapEye's settings on the computer and scan the phone-remote code, or paste its link.")
                .font(.subheadline).foregroundStyle(SE.muted)
            Button { scanning = true } label: { Label("Scan code", systemImage: "qrcode.viewfinder") }
                .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("scan-remote")
            TextField("Paste the remote link", text: $link)
                .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                .padding(12).background(SE.surface2, in: RoundedRectangle(cornerRadius: SE.rSm))
                .accessibilityIdentifier("remote-link")
            Button("Pair") { model.pair(link: link) }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("pair")
                .disabled(link.trimmingCharacters(in: .whitespaces).isEmpty)
            Button { model.startSample() } label: { Label("Try without a computer", systemImage: "play.rectangle") }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("try-remote")
            Text("Pairing: open SnapEye on your computer, show the phone-remote code, and scan it here. The buttons then run your real show.")
                .font(.footnote).foregroundStyle(SE.muted)
        }
    }

    var remoteCard: some View {
        VStack(spacing: 16) {
            SECard {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(model.state?.title ?? tr("Connecting…")).font(.headline).accessibilityIdentifier("remote-title")
                        Text(model.sample != nil ? tr("Sample: nothing is connected") : model.pairing?.base.host() ?? "").font(.footnote).foregroundStyle(SE.muted)
                            .accessibilityIdentifier("remote-subtitle")
                    }
                    Spacer()
                    StatusPill(text: model.state?.status.isEmpty == false ? model.state!.status : "…",
                               tone: model.state?.live == true ? .rec : .idle)
                }
            }
            if model.studioAvailable, let p = model.pairing {
                Button { studio = p } label: { Label("Open the computer's Studio", systemImage: "slider.horizontal.3") }
                    .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("remote-open-studio")
            }
            if let controls = model.state?.controls, !controls.isEmpty {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 140), spacing: 12)], spacing: 12) {
                    ForEach(controls) { c in
                        Button { Task { await model.press(c.id) } } label: {
                            Text(c.label).frame(maxWidth: .infinity, minHeight: 44)
                        }
                        .buttonStyle(RemoteButtonStyle(active: c.active, primary: c.primary))
                        .disabled(model.pressing != nil)
                        .accessibilityIdentifier("btn-\(c.id)")
                        .hoverEffect()
                    }
                }
            }
            if model.sample != nil {
                Button("Back to pairing") { model.endSample() }.accessibilityIdentifier("end-sample")
            } else {
                Button("Unpair", role: .destructive) { model.unpair() }.accessibilityIdentifier("unpair")
            }
        }
    }
}

struct RemoteButtonStyle: ButtonStyle {
    var active: Bool, primary: Bool
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.headline)
            .foregroundStyle(active || primary ? .white : SE.text)
            .padding(10)
            .background(active ? AnyShapeStyle(SE.rec) : primary ? AnyShapeStyle(SE.accentGradient) : AnyShapeStyle(SE.surface),
                        in: RoundedRectangle(cornerRadius: SE.rMd, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: SE.rMd, style: .continuous).stroke(SE.line))
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
    }
}
