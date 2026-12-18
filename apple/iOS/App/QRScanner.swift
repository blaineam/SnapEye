import SwiftUI
import AVFoundation

/// Scans one QR code and reports its text. Camera permission is asked on first use. The picture is turned upright in every
/// orientation by the system's rotation coordinator, as the camera screen's viewfinder is.
struct QRScanner: UIViewControllerRepresentable {
    var front = false
    var onCode: (String) -> Void
    /// The camera was refused, or there is none: the caller says so instead of showing a black screen.
    var onUnavailable: (_ denied: Bool) -> Void = { _ in }
    func makeUIViewController(context: Context) -> ScannerController { ScannerController(front: front, onCode: onCode, onUnavailable: onUnavailable) }
    func updateUIViewController(_ vc: ScannerController, context: Context) { vc.use(front: front) }

    final class ScannerController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
        let onCode: (String) -> Void
        let onUnavailable: (Bool) -> Void
        private let session = AVCaptureSession()
        private var preview: AVCaptureVideoPreviewLayer?
        private var input: AVCaptureDeviceInput?
        private var coordinator: AVCaptureDevice.RotationCoordinator?
        private var observation: NSKeyValueObservation?
        private var front: Bool
        private var done = false
        init(front: Bool, onCode: @escaping (String) -> Void, onUnavailable: @escaping (Bool) -> Void) {
            self.front = front; self.onCode = onCode; self.onUnavailable = onUnavailable
            super.init(nibName: nil, bundle: nil)
        }
        required init?(coder: NSCoder) { fatalError() }

        override func viewDidLoad() {
            super.viewDidLoad()
            view.backgroundColor = .black
            guard AVCaptureDevice.default(for: .video) != nil else { onUnavailable(false); return }
            AVCaptureDevice.requestAccess(for: .video) { ok in
                DispatchQueue.main.async { ok ? self.configure() : self.onUnavailable(true) }
            }
        }
        private func configure() {
            let out = AVCaptureMetadataOutput()
            session.beginConfiguration()
            if session.isMultitaskingCameraAccessSupported { session.isMultitaskingCameraAccessEnabled = true }
            guard session.canAddOutput(out) else { session.commitConfiguration(); onUnavailable(false); return }
            session.addOutput(out)
            session.commitConfiguration()
            let layer = AVCaptureVideoPreviewLayer(session: session)
            layer.videoGravity = .resizeAspectFill
            layer.frame = view.bounds
            view.layer.addSublayer(layer)
            preview = layer
            guard attach(front: front) else { onUnavailable(false); return }
            out.setMetadataObjectsDelegate(self, queue: .main)
            if out.availableMetadataObjectTypes.contains(.qr) { out.metadataObjectTypes = [.qr] }
            let s = session
            DispatchQueue.global().async { s.startRunning() }
        }
        @discardableResult private func attach(front: Bool) -> Bool {
            guard let dev = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: front ? .front : .back) ?? AVCaptureDevice.default(for: .video),
                  let new = try? AVCaptureDeviceInput(device: dev) else { return false }
            session.beginConfiguration()
            if let input { session.removeInput(input) }
            guard session.canAddInput(new) else { session.commitConfiguration(); return false }
            session.addInput(new); input = new
            session.commitConfiguration()
            self.front = front
            if let preview {
                observation?.invalidate()
                let c = AVCaptureDevice.RotationCoordinator(device: dev, previewLayer: preview)
                coordinator = c
                observation = c.observe(\.videoRotationAngleForHorizonLevelPreview, options: [.initial, .new]) { [weak self] _, _ in
                    DispatchQueue.main.async { self?.turn() }
                }
            }
            return true
        }
        func use(front: Bool) { if front != self.front, preview != nil { attach(front: front) } }
        private func turn() {
            guard let c = coordinator, let connection = preview?.connection else { return }
            let angle = c.videoRotationAngleForHorizonLevelPreview
            if connection.isVideoRotationAngleSupported(angle) { connection.videoRotationAngle = angle }
        }
        override func viewDidLayoutSubviews() { super.viewDidLayoutSubviews(); preview?.frame = view.bounds; turn() }
        override func viewDidDisappear(_ animated: Bool) {
            super.viewDidDisappear(animated)
            observation?.invalidate(); observation = nil
            let s = session
            DispatchQueue.global().async { if s.isRunning { s.stopRunning() } }
        }
        func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objs: [AVMetadataObject], from: AVCaptureConnection) {
            guard !done, let s = (objs.first as? AVMetadataMachineReadableCodeObject)?.stringValue else { return }
            done = true
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            onCode(s)
        }
    }
}

/// The Remote's scanner, in a sheet.
struct ScanSheet: View {
    var title: LocalizedStringKey
    var onCode: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var unavailable: Bool?
    var body: some View {
        NavigationStack {
            ZStack {
                QRScanner(onCode: { code in onCode(code); dismiss() }, onUnavailable: { unavailable = $0 })
                    .ignoresSafeArea()
                if let denied = unavailable {
                    Text(denied ? LocalizedStringKey("Allow the camera in Settings to scan a code, or paste the link instead.")
                                : LocalizedStringKey("This device has no camera. Paste the link instead."))
                        .font(.callout).foregroundStyle(.white).multilineTextAlignment(.center).padding(24)
                        .accessibilityIdentifier("scan-unavailable")
                }
            }
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
    }
}
