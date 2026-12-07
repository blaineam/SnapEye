import SwiftUI
import AppKit
import CoreImage.CIFilterBuiltins
import SnapEyeKit

/// The computer's side of pairing a phone (the secure remote, wire v2). The server does the cryptography, the codes and the
/// device list; this is what the person sees: a code to scan, a question to answer, and the phones that are paired.
struct PairingCode: Equatable { var link: String; var expiresIn: Int }
struct PendingPhone: Equatable { var name: String; var number: String }
struct PairedPhone: Equatable, Identifiable { var id: String; var name: String; var pairedAt: Date?; var lastUsed: Date? }

protocol PhonePairingServer: AnyObject {
    func newCode() throws -> PairingCode
    func cancelCode()
    func pending() -> PendingPhone?
    /// `number` is the one the question showed, so a phone that took its place is not the one allowed.
    func answer(_ number: String, allow: Bool)
    func devices() -> [PairedPhone]
    func revoke(_ id: String) throws
    func removeAll() throws
    func reset() throws
    /// True once if a code that had been used was tried again.
    func reused() -> Bool
}

@MainActor
final class PhonePairingModel: ObservableObject {
    @Published private(set) var code: PairingCode?
    @Published private(set) var secondsLeft = 0
    @Published private(set) var phones: [PairedPhone] = []
    /// Why the remote isn't running or couldn't make a code, in the person's language.
    @Published private(set) var problem: String?
    @Published private(set) var codeReused = false
    @Published private(set) var server: PhonePairingServer?
    /// "Reset pairing" while the remote can't start: forget what is saved and start again.
    var recover: () -> Void = {}
    /// Asks the person; true only when they chose Allow. Deny is the default (see `askWithAlert`).
    var ask: (PendingPhone) -> Bool = PhonePairingModel.askWithAlert
    private var timer: Timer?
    private var asking = false

    func use(_ server: PhonePairingServer?, problem: String? = nil) {
        stopShowingCode()
        self.server = server
        self.problem = problem.map { tr($0) }
        codeReused = false
        refresh()
    }

    func refresh() {
        phones = server?.devices() ?? []
        if server?.reused() == true { codeReused = true }
    }

    func pairAPhone() {
        guard let server else { return }
        let c: PairingCode
        do { c = try server.newCode() } catch { problem = tr(error.localizedDescription); return }
        problem = nil; codeReused = false
        code = c; secondsLeft = c.expiresIn
        timer?.invalidate()
        let t = Timer(timeInterval: 1, repeats: true) { [weak self] _ in Task { @MainActor in self?.tick() } }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    func stopShowingCode() {
        timer?.invalidate(); timer = nil
        if code != nil { server?.cancelCode() }
        code = nil; secondsLeft = 0
    }

    /// Once a second while a code is shown: the countdown, and whether a phone is asking.
    func tick() {
        guard code != nil, !asking else { return }
        if let phone = server?.pending() {
            asking = true
            let allow = ask(phone)
            server?.answer(phone.number, allow: allow)
            asking = false
            stopShowingCode()
            refresh()
            return
        }
        secondsLeft -= 1
        if secondsLeft <= 0 { stopShowingCode() }
    }

    func remove(_ phone: PairedPhone) { change { try server?.revoke(phone.id) } }
    func removeAll() { change { try server?.removeAll() } }
    func resetPairing() {
        stopShowingCode()
        if server != nil { change { try server?.reset() } } else { recover() }
    }
    private func change(_ what: () throws -> Void) {
        do { try what(); problem = nil } catch { problem = tr(error.localizedDescription) }
        refresh()
    }

    /// "Allow this phone?" with Deny as the button the Return key presses.
    static func askWithAlert(_ phone: PendingPhone) -> Bool {
        let a = NSAlert()
        a.messageText = tr("Allow this phone?")
        a.informativeText = trf("%@ wants to control SnapEye. It should show %@.", phone.name, phone.number)
        a.addButton(withTitle: tr("Deny"))
        a.addButton(withTitle: tr("Allow"))
        NSApp.activate(ignoringOtherApps: true)
        let giveUp = Timer(timeInterval: 60, repeats: false) { _ in NSApp.abortModal() }   // no answer is Deny
        RunLoop.main.add(giveUp, forMode: .common)
        defer { giveUp.invalidate() }
        return a.runModal() == .alertSecondButtonReturn
    }

    static func countdown(_ seconds: Int) -> String { String(format: "%d:%02d", max(seconds, 0) / 60, max(seconds, 0) % 60) }

    static func qr(_ text: String) -> NSImage? {
        let f = CIFilter.qrCodeGenerator(); f.message = Data(text.utf8); f.correctionLevel = "M"
        guard let out = f.outputImage?.transformed(by: CGAffineTransform(scaleX: 6, y: 6)),
              let cg = CIContext().createCGImage(out, from: out.extent) else { return nil }
        return NSImage(cgImage: cg, size: NSSize(width: out.extent.width / 2, height: out.extent.height / 2))
    }
}

/// The Settings rows: pair a phone, and the phones that are paired.
struct PhonePairingSection: View {
    @ObservedObject var model: PhonePairingModel
    @State private var confirmingReset = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Pair a phone or tablet that runs the SnapEye app, on your home or office network. Off until you turn it on.")
                .font(.caption).foregroundStyle(.secondary)
            if let problem = model.problem {
                Text(problem).font(.callout).foregroundStyle(.red).accessibilityIdentifier("pair-problem")
            }
            if let code = model.code {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Scan this with the SnapEye app. It works once, for two minutes.").font(.callout)
                    if let img = PhonePairingModel.qr(code.link) {
                        Image(nsImage: img).interpolation(.none).padding(8).background(Color.white).accessibilityLabel(Text("Pairing code")).accessibilityIdentifier("pair-qr")
                    }
                    Text(code.link).font(.caption.monospaced()).textSelection(.enabled).lineLimit(4).accessibilityIdentifier("pair-link")
                    HStack {
                        Text(trf("The code expires in %@", PhonePairingModel.countdown(model.secondsLeft))).font(.caption).foregroundStyle(.secondary).accessibilityIdentifier("pair-countdown")
                        Spacer()
                        Button("Cancel") { model.stopShowingCode() }.accessibilityIdentifier("pair-cancel")
                    }
                }
            } else {
                Button("Pair a phone") { model.pairAPhone() }.disabled(model.server == nil).accessibilityIdentifier("pair-phone")
            }
            if model.codeReused {
                Text("Someone tried a code that had already been used. Check the list of phones.").font(.callout).foregroundStyle(.red)
            }
            if model.phones.isEmpty {
                Text("No phone is paired.").font(.caption).foregroundStyle(.secondary).accessibilityIdentifier("paired-none")
            } else {
                ForEach(model.phones) { phone in
                    HStack {
                        VStack(alignment: .leading) {
                            Text(phone.name)
                            Text(phone.lastUsed.map { trf("Last used %@", $0.formatted(date: .abbreviated, time: .shortened)) } ?? tr("Not used yet"))
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Remove") { model.remove(phone) }.accessibilityIdentifier("paired-remove-" + phone.id)
                    }
                }
                Button("Remove all") { model.removeAll() }.accessibilityIdentifier("paired-remove-all")
            }
            Button("Reset pairing", role: .destructive) { confirmingReset = true }.accessibilityIdentifier("pair-reset")
                .confirmationDialog("Reset pairing? Every phone must pair again.", isPresented: $confirmingReset) {
                    Button("Reset pairing", role: .destructive) { model.resetPairing() }
                }
        }
        .onAppear { model.refresh() }
        .onDisappear { model.stopShowingCode() }
        .onReceive(Timer.publish(every: 5, on: .main, in: .common).autoconnect()) { _ in model.refresh() }
    }
}
