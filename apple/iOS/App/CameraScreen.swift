import SwiftUI
import AVFoundation
import WebRTC
import SnapEyeKit

struct RTCPreview: UIViewRepresentable {
    let link: WebRTCCameraLink
    func makeUIView(context: Context) -> RTCMTLVideoView {
        let v = RTCMTLVideoView()
        v.videoContentMode = .scaleAspectFill
        link.attachPreview(v)
        return v
    }
    func updateUIView(_ v: RTCMTLVideoView, context: Context) {}
}

/// The phone's own camera, shown on this screen only ("Try without a computer"): the real picture, nothing sent anywhere.
@MainActor
final class LocalCameraPreview: ObservableObject {
    let session = AVCaptureSession()
    @Published var position: AVCaptureDevice.Position = .back
    @Published var available = true
    @Published var denied = false
    private var input: AVCaptureDeviceInput?

    func start() async {
        // No camera at all (a simulator): show the sample picture and do not ask for access to nothing.
        guard AVCaptureDevice.default(for: .video) != nil else { available = false; return }
        guard await AVCaptureDevice.requestAccess(for: .video) else { denied = true; return }
        configure(position)
        let s = session
        DispatchQueue.global(qos: .userInitiated).async { s.startRunning() }
    }
    func stop() { let s = session; DispatchQueue.global(qos: .userInitiated).async { s.stopRunning() } }
    func flip() { configure(position == .back ? .front : .back) }

    private func configure(_ p: AVCaptureDevice.Position) {
        guard let device = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: p) ?? AVCaptureDevice.default(for: .video),
              let new = try? AVCaptureDeviceInput(device: device) else { available = false; return }   // the simulator has no camera
        session.beginConfiguration()
        if let input { session.removeInput(input) }
        if session.canAddInput(new) { session.addInput(new); input = new }
        session.commitConfiguration()
        position = p; available = true
    }
}

struct LocalPreviewView: UIViewRepresentable {
    let session: AVCaptureSession
    final class V: UIView { override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self } }
    func makeUIView(context: Context) -> V {
        let v = V(); (v.layer as! AVCaptureVideoPreviewLayer).session = session; (v.layer as! AVCaptureVideoPreviewLayer).videoGravity = .resizeAspectFill; return v
    }
    func updateUIView(_ v: V, context: Context) {}
}

struct LocalTrySession: View {
    @StateObject private var camera = LocalCameraPreview()
    @State private var microphone = true
    let back: () -> Void
    var body: some View {
        VStack(spacing: 16) {
            HStack {
                StatusPill(text: "Sample: not sent anywhere", tone: .idle).accessibilityIdentifier("try-camera-badge")
                Spacer()
            }
            Group {
                if camera.available && !camera.denied { LocalPreviewView(session: camera.session) }
                else { DemoPicture().overlay(alignment: .bottom) { Text(camera.denied ? "Allow the camera in Settings to see yourself here." : "This device has no camera, so a sample picture is shown.").font(.footnote).padding(8).foregroundStyle(.white) } }
            }
            .aspectRatio(3 / 4, contentMode: .fit)
            .clipShape(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous).stroke(SE.line))
            .accessibilityIdentifier("try-camera-picture")
            Text("A paired computer receives this picture and your sound, and can put it on the program.")
                .font(.subheadline).foregroundStyle(SE.muted)
            SECard {
                Toggle("Microphone", isOn: $microphone).accessibilityIdentifier("try-camera-mic")
                Button { camera.flip() } label: { Label("Flip camera", systemImage: "camera.rotate") }
                    .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("try-camera-flip")
            }
            Button("Back to pairing", action: back).accessibilityIdentifier("try-camera-back")
        }
        .task { await camera.start() }
        .onDisappear { camera.stop() }
    }
}

struct CameraScreen: View {
    @EnvironmentObject var env: AppEnvironment
    @State private var session: CameraSession?
    @State private var link: CameraLink?
    @State private var input = ""
    @State private var scanning = false
    @State private var dim = false
    @State private var copied = false
    @State private var trying = false
    /// The iPhone app running on a Mac: it is a computer, not a phone.
    private var onMac: Bool { ProcessInfo.processInfo.isiOSAppOnMac }

    var body: some View {
        Screen(onMac ? LocalizedStringKey("This Mac as a camera") : LocalizedStringKey("Phone camera")) {
            if trying { LocalTrySession { trying = false } }
            else if let session { SessionView(session: session, link: link, demo: env.demo, dim: $dim, copied: $copied, stop: stop) }
            else { startCard }
        }
        .overlay { if dim { dimOverlay } }
        .sheet(isPresented: $scanning) { ScanSheet(title: "Scan SnapEye's code") { begin($0) } }
        .onChange(of: dim) { _, on in setBrightness(on) }
    }

    var startCard: some View {
        SECard {
            Label(onMac ? LocalizedStringKey("Use this Mac as a camera") : LocalizedStringKey("Use this phone as a camera"), systemImage: onMac ? "web.camera" : "iphone.rear.camera").font(.headline)
            Text(onMac ? LocalizedStringKey("On the other computer, open SnapEye's phone camera and show its link or QR code. Scan it here or paste the link. The picture and sound go only to the computer you pair, which may record or stream them.")
                       : LocalizedStringKey("On your computer, open SnapEye's phone camera and show its link or QR code. Scan it here or paste the link. The picture and sound go only to the computer you pair, which may record or stream them."))
                .font(.subheadline).foregroundStyle(SE.muted)
            Button { scanning = true } label: { Label("Scan code", systemImage: "qrcode.viewfinder") }
                .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("scan-camera")
            TextField("Paste the link or code", text: $input, axis: .vertical)
                .lineLimit(1...4)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .padding(12).background(SE.surface2, in: RoundedRectangle(cornerRadius: SE.rSm))
                .accessibilityIdentifier("camera-input")
            Button("Start camera") { begin(input) }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("start-camera")
                .disabled(input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            Button { trying = true } label: { Label("Try without a computer", systemImage: "play.rectangle") }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("try-camera")
        }
    }

    var dimOverlay: some View {
        Color.black.ignoresSafeArea()
            .overlay(Text("Streaming. Tap to wake.").foregroundStyle(.white.opacity(0.4)))
            .onTapGesture { dim = false }
            .accessibilityIdentifier("dim-overlay")
    }

    func begin(_ text: String) {
        let l = env.makeCameraLink()
        let s = CameraSession(link: l)
        link = l; session = s
        Task { await s.start(offerInput: text) }
    }
    func stop() { session?.stop(); session = nil; link = nil; dim = false; input = "" }
}

private struct SessionView: View {
    @ObservedObject var session: CameraSession
    let link: CameraLink?
    let demo: Bool
    @Binding var dim: Bool
    @Binding var copied: Bool
    let stop: () -> Void

    var body: some View {
        VStack(spacing: 16) {
            HStack {
                StatusPill(text: label, tone: session.state == .connected ? .ok : .idle)
                Spacer()
            }
            if let rtc = link as? WebRTCCameraLink {
                RTCPreview(link: rtc).aspectRatio(3 / 4, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous).stroke(SE.line))
            }
            if demo, !(link is WebRTCCameraLink) {
                DemoPicture().aspectRatio(3 / 4, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous).stroke(SE.line))
                    .accessibilityIdentifier("demo-picture")
            }
            if let e = session.error {
                Text(e).foregroundStyle(SE.rec).font(.footnote).accessibilityIdentifier("camera-error")
            }
            if let code = session.answerCode { answerCard(code) }
            SECard {
                Toggle("Microphone", isOn: $session.microphone).onChange(of: session.microphone) { _, v in link?.setMicrophone(enabled: v) }
                Button { Task { await link?.switchCamera() } } label: { Label("Flip camera", systemImage: "camera.rotate") }
                    .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("flip")
                Button { dim = true } label: { Label("Dim screen while streaming", systemImage: "moon") }
                    .buttonStyle(SESecondaryButtonStyle())
            }
            Button("Stop", role: .destructive, action: stop).accessibilityIdentifier("stop-camera")
        }
    }

    var label: String {
        switch session.state {
        case .idle: return tr("Ready")
        case .connecting: return session.answerCode == nil ? tr("Starting…") : tr("Waiting for the computer")
        case .connected: return tr("Streaming")
        case .reconnecting: return tr("Reconnecting…")
        case .failed: return tr("Connection lost")
        }
    }

    func answerCard(_ code: String) -> some View {
        SECard {
            Label("Send this code back to your computer", systemImage: "arrow.turn.down.right").font(.headline)
            Text("In SnapEye, paste it into the answer box, or let the computer scan this QR code.")
                .font(.subheadline).foregroundStyle(SE.muted)
            if let qr = QRImage.make(code) {
                Image(uiImage: qr).interpolation(.none).resizable().scaledToFit().frame(maxWidth: 260)
                    .padding(10).background(.white, in: RoundedRectangle(cornerRadius: SE.rSm))
                    .frame(maxWidth: .infinity)
            }
            Text(code).font(.caption.monospaced()).lineLimit(3).foregroundStyle(SE.muted)
                .accessibilityIdentifier("answer-code")
            HStack {
                Button { UIPasteboard.general.string = code; copied = true } label: {
                    Label(copied ? tr("Copied") : tr("Copy"), systemImage: copied ? "checkmark" : "doc.on.doc")
                }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("copy-code")
                ShareLink(item: code) { Label("Share", systemImage: "square.and.arrow.up") }
                    .buttonStyle(SESecondaryButtonStyle())
            }
        }
    }
}

private var savedBrightness: CGFloat?
@MainActor private func setBrightness(_ dim: Bool) {
    let screen = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.screen }.first
    guard let screen else { return }
    if dim { savedBrightness = screen.brightness; screen.brightness = 0.01 }
    else if let b = savedBrightness { screen.brightness = b; savedBrightness = nil }
}


/// A drawn stand-in for the camera picture (store captures only; see `AppEnvironment.demo`): a dusk sky over hills.
private struct DemoPicture: View {
    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .bottom) {
                LinearGradient(colors: [Color(red: 0.10, green: 0.14, blue: 0.36), Color(red: 0.42, green: 0.30, blue: 0.62), Color(red: 0.93, green: 0.55, blue: 0.55)],
                               startPoint: .top, endPoint: .bottom)
                Circle().fill(Color.white.opacity(0.9)).frame(width: g.size.width * 0.16).offset(x: g.size.width * 0.18, y: -g.size.height * 0.46)
                Ellipse().fill(Color(red: 0.12, green: 0.22, blue: 0.34)).frame(width: g.size.width * 1.5, height: g.size.height * 0.5).offset(x: -g.size.width * 0.25, y: g.size.height * 0.22)
                Ellipse().fill(Color(red: 0.07, green: 0.13, blue: 0.22)).frame(width: g.size.width * 1.6, height: g.size.height * 0.42).offset(x: g.size.width * 0.3, y: g.size.height * 0.26)
            }
            .frame(width: g.size.width, height: g.size.height).clipped()
        }
    }
}
