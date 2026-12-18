import SwiftUI
import SnapEyeKit

@MainActor
final class RemoteModel: ObservableObject {
    @Published var pairing: RemotePairing?
    @Published var state: RemoteState?
    @Published var error: String?
    @Published var pressing: String?
    /// True once the paired computer answers Studio requests: the whole mixer-and-scenes surface is offered then.
    @Published var studioAvailable = false
    private var poll: Task<Void, Never>?

    /// While the computer decides: the number it shows beside "Allow".
    @Published var waitingNumber: String?
    private var pairing_: Task<Void, Never>?
    /// UI tests stand in a fake computer.
    var protocols: [AnyClass]?

    func restore() { if pairing == nil { pairing = PairingStore.load(); if pairing != nil { startPolling() } } }

    func pair(link: String) {
        error = nil
        let invite: RemoteInvite
        do { invite = try RemoteInvite(link: link) } catch { self.error = error.localizedDescription; return }
        pairing_?.cancel()
        let pairer = RemotePairer(invite: invite, protocols: protocols), name = UIDevice.current.name
        pairing_ = Task { [weak self] in
            do {
                let waiting = try await Task.detached { try pairer.ask(name: name) }.value
                self?.waitingNumber = waiting.number
                for _ in 0..<60 {
                    try await Task.sleep(for: .seconds(1))
                    switch try await Task.detached(operation: { try pairer.answer(waiting.ticket) }).value {
                    case .pending: continue
                    case .denied: throw RemoteError.denied
                    case .allowed(let p):
                        self?.waitingNumber = nil; self?.pairing = p; PairingStore.save(p); self?.startPolling(); return
                    }
                }
                throw RemoteError.expired
            } catch is CancellationError {
            } catch { self?.waitingNumber = nil; self?.error = error.localizedDescription }
        }
    }

    func cancelPairing() { pairing_?.cancel(); waitingNumber = nil }

    /// "Forget this computer": tell it, then erase our copy.
    func unpair() {
        if let p = pairing { let client = RemoteClient(pairing: p, protocols: protocols); Task { await client.forget() } }
        erase()
    }

    private func erase() { poll?.cancel(); pairing = nil; state = nil; studioAvailable = false; PairingStore.clear() }

    func startPolling() {
        poll?.cancel()
        guard let p = pairing else { return }
        let client = RemoteClient(pairing: p, protocols: protocols)
        let studio = RemoteStudioTransport(pairing: p, protocols: protocols)
        poll = Task { [weak self] in
            self?.studioAvailable = await studio.studioIsThere()
            while !Task.isCancelled {
                do { let s = try await client.state(); self?.state = s; self?.error = nil }
                catch RemoteError.unauthorized { self?.erase(); self?.error = RemoteError.unauthorized.localizedDescription; return }
                catch { self?.error = error.localizedDescription }
                try? await Task.sleep(for: .seconds(1.5))
            }
        }
    }

    func press(_ id: String) async {
        guard let p = pairing else { return }
        pressing = id
        defer { pressing = nil }
        do { try await RemoteClient(pairing: p, protocols: protocols).press(id); error = nil }
        catch { self.error = error.localizedDescription }
    }
    func stop() { poll?.cancel() }
}

extension RemotePairing: Identifiable { public var id: String { device + pin } }

/// A Studio somewhere else, in the shared Studio view: program and preview pictures, scene strip with thumbnails, mixer, titles.
/// Everything, pictures included, comes through the Studio protocol, so the sample ("Try without a computer", an engine on this
/// device with the sample production) is exactly what a paired computer gets.
struct RemoteStudioView: View {
    @StateObject private var model: StudioModel
    @State private var pictures = StudioPictures()
    let transport: any StudioTransport
    let sample: Bool
    let close: () -> Void
    init(transport: any StudioTransport, sample: Bool, close: @escaping () -> Void) {
        _model = StateObject(wrappedValue: StudioModel(transport: transport))
        self.transport = transport; self.sample = sample; self.close = close
    }
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 1) {
                    Text("The computer's Studio").font(.headline)
                    if sample { Text("Sample: nothing is connected").font(.caption).foregroundStyle(SE.muted).accessibilityIdentifier("remote-subtitle") }
                }
                Spacer()
                Button("Done", action: close).accessibilityIdentifier("remote-studio-done")
            }.padding(.horizontal, 16).padding(.vertical, 8)
            StudioView(model: model, pictures: pictures).environment(\.studioRemote, true)   // the computer decides what a phone may change
        }
        .background(SE.bg).preferredColorScheme(.dark)
        .onAppear { model.startPolling() }
        .onDisappear { model.stopPolling() }
        .task {
            let t = transport
            var turn = 0
            var thumbs: [String: CGImage] = [:]
            while !Task.isCancelled {
                let ids = model.state.scenes.map(\.itemID)
                let watch = turn % 5 == 0, fetch = turn % 2 == 1
                let got = await Task.detached { () -> (CGImage?, CGImage?, [(String, CGImage)]) in
                    if watch && !ids.isEmpty { StudioPictureRequests.watchThumbnails(t, scenes: ids) }
                    let small = fetch ? ids.compactMap { id in StudioPictureRequests.thumbnail(t, id: id).map { (id, $0) } } : []
                    return (StudioPictureRequests.picture(t, which: "program"), StudioPictureRequests.picture(t, which: "preview"), small)
                }.value
                for (id, image) in got.2 { thumbs[id] = image }
                pictures = StudioPictures(program: got.0 ?? pictures.program, preview: got.1 ?? pictures.preview, thumbs: thumbs)
                turn += 1
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }
}

/// "Try without a computer": the sample production in an engine on this device, behind the same remote surface.
struct SampleRemoteStudio: View {
    @StateObject private var show = SampleShow()
    let close: () -> Void
    var body: some View {
        RemoteStudioView(transport: show.host, sample: true, close: close)
            .onDisappear { show.demo.stop() }
    }
}

@MainActor
final class SampleShow: ObservableObject {
    let host = StudioHost(recordingsDirectory: FileManager.default.temporaryDirectory, keysFile: nil)
    let demo: DemoStudioLoader
    init() {
        // Its own defaults, so trying the remote never marks the Studio tab's samples as cleared or removed.
        let defaults = UserDefaults(suiteName: "snapeye.remote-sample") ?? .standard
        defaults.removePersistentDomain(forName: "snapeye.remote-sample")
        demo = DemoStudioLoader(host: host, defaults: defaults)
        demo.load()
    }
}

struct RemoteScreen: View {
    @EnvironmentObject var env: AppEnvironment
    @StateObject private var model = RemoteModel()
    @State private var link = ""
    @State private var scanning = false
    @State private var studio: RemotePairing?
    @State private var trying = false

    var body: some View {
        Screen("Remote") {
            if let n = model.waitingNumber { waitingCard(n) } else if model.pairing == nil { pairCard } else { remoteCard }
            if let e = model.error {
                Text(e).font(.footnote).foregroundStyle(SE.rec).frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier("remote-error")
            }
        }
        .onAppear { model.protocols = env.remoteProtocols; model.restore() }
        .onDisappear { model.stop() }
        .fullScreenCover(item: $studio) { p in RemoteStudioView(transport: RemoteStudioTransport(pairing: p, protocols: env.remoteProtocols), sample: false) { studio = nil } }
        .fullScreenCover(isPresented: $trying) { SampleRemoteStudio { trying = false } }
        .sheet(isPresented: $scanning) { ScanSheet(title: "Scan the remote's code") { model.pair(link: $0) } }
    }

    var pairCard: some View {
        SECard {
            Label("Pair with SnapEye on your computer", systemImage: "link").font(.headline)
            Text("Open SnapEye's settings on the computer and scan the phone-remote code, or paste its link.")
                .font(.subheadline).foregroundStyle(SE.muted)
            Button { scanning = true } label: { Label("Scan code", systemImage: "qrcode.viewfinder") }
                .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("scan-remote")
            TextField("Paste the pairing link", text: $link)
                .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                .padding(12).background(SE.surface2, in: RoundedRectangle(cornerRadius: SE.rSm))
                .accessibilityIdentifier("remote-link")
            Button("Pair") { model.pair(link: link) }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("pair")
                .disabled(link.trimmingCharacters(in: .whitespaces).isEmpty)
            Button { trying = true } label: { Label("Try without a computer", systemImage: "play.rectangle") }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("try-remote")
            Text("Pairing: open SnapEye on your computer, show the phone-remote code, and scan it here. The buttons then run your real show.")
                .font(.footnote).foregroundStyle(SE.muted)
        }
    }

    func waitingCard(_ number: String) -> some View {
        SECard {
            Label("Waiting for the computer", systemImage: "hourglass").font(.headline)
            Text(trf("On the computer, choose Allow. It shows %@.", number)).font(.subheadline).accessibilityIdentifier("pair-number")
            Button("Cancel") { model.cancelPairing() }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("pair-cancel")
        }
    }

    var remoteCard: some View {
        VStack(spacing: 16) {
            SECard {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(model.state?.title ?? tr("Connecting…")).font(.headline).accessibilityIdentifier("remote-title")
                        Text(model.pairing.map { $0.computer.isEmpty ? $0.hosts.first ?? "" : $0.computer } ?? "").font(.footnote).foregroundStyle(SE.muted)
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
            Button("Unpair", role: .destructive) { model.unpair() }.accessibilityIdentifier("unpair")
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
